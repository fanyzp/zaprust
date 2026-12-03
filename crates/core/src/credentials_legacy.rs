//! Pre-rename fallbacks for the credential store, kept for
//! one upgrade cycle after the product rename: environment
//! overrides spelled with the old prefix, and keyring
//! entries saved under the old service name, must not die
//! silently on upgrade. Everything here is a fallback only;
//! the current spelling always wins.

use std::collections::BTreeMap;

use crate::credentials::{env_var_name, CredentialError};

/// The pre-rename keyring service name.
#[cfg(feature = "keyring-store")]
pub(crate) const LEGACY_KEYRING_SERVICE: &str = "whatshaven-credentials";

/// The pre-rename spelling of the environment variable that
/// overrides a slot: `WHATSHAVEN_CRED_<SLOT>`.
#[must_use]
pub(crate) fn legacy_env_var_name(slot: &str) -> String {
    env_var_name(slot).replacen("WHATSHEAVEN_CRED_", "WHATSHAVEN_CRED_", 1)
}

/// The environment override for a slot: the current variable
/// first (real environment, then the host-loaded override
/// map), then the pre-rename variable in the same order.
#[must_use]
pub(crate) fn env_override(slot: &str, overrides: &BTreeMap<String, String>) -> Option<String> {
    let name = env_var_name(slot);
    let legacy_name = legacy_env_var_name(slot);
    std::env::var(&name)
        .ok()
        .or_else(|| overrides.get(&name).cloned())
        .or_else(|| std::env::var(&legacy_name).ok())
        .or_else(|| overrides.get(&legacy_name).cloned())
}

/// Loads the slot map from the current keyring service,
/// falling back to the pre-rename service when the current
/// one has never been written: keys saved before the rename
/// live under the old service name and must not be hidden
/// by an upgrade. A current service whose index exists but
/// is empty is authoritative (the user removed the last
/// key after migrating); only an absent index counts as
/// unmigrated. A legacy read that fails is propagated, not
/// dropped: reporting the store as empty would let a later
/// save make the current service non-empty, after which
/// the legacy keys would never be consulted again.
#[cfg(feature = "keyring-store")]
pub(crate) fn load_all_with_fallback(
    current: &dyn crate::credentials::SlotStore,
    legacy: &dyn crate::credentials::SlotStore,
) -> Result<BTreeMap<String, Vec<String>>, CredentialError> {
    let loaded = crate::credentials::load_all_slots(current)?;
    if !loaded.is_empty() || current.read_slot("__slots__")?.is_some() {
        return Ok(loaded);
    }
    crate::credentials::load_all_slots(legacy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{CredentialStore, FileBackend};

    /// In-memory [`crate::credentials::SlotStore`] standing in
    /// for one keyring service.
    #[cfg(feature = "keyring-store")]
    #[derive(Default)]
    struct FakeSlotStore {
        entries: std::sync::Mutex<BTreeMap<String, Vec<String>>>,
    }

    #[cfg(feature = "keyring-store")]
    impl FakeSlotStore {
        fn seed(&self, slot: &str, keys: &[&str]) {
            self.entries
                .lock()
                .expect("fake slot store mutex")
                .insert(slot.to_string(), keys.iter().map(ToString::to_string).collect());
        }

        fn stored(&self, slot: &str) -> Option<Vec<String>> {
            self.entries.lock().expect("fake slot store mutex").get(slot).cloned()
        }
    }

    #[cfg(feature = "keyring-store")]
    impl crate::credentials::SlotStore for FakeSlotStore {
        fn read_slot(&self, slot: &str) -> Result<Option<Vec<String>>, CredentialError> {
            Ok(self.stored(slot))
        }

        fn write_slot(&self, slot: &str, keys: &[String]) -> Result<(), CredentialError> {
            self.entries
                .lock()
                .expect("fake slot store mutex")
                .insert(slot.to_string(), keys.to_vec());
            Ok(())
        }

        fn delete_slot(&self, slot: &str) -> Result<(), CredentialError> {
            self.entries.lock().expect("fake slot store mutex").remove(slot);
            Ok(())
        }
    }

    #[cfg(feature = "keyring-store")]
    #[test]
    fn keyring_load_falls_back_to_the_legacy_service_on_a_miss() {
        let current = FakeSlotStore::default();
        let legacy = FakeSlotStore::default();
        legacy.seed("__slots__", &["example_api_key"]);
        legacy.seed("example_api_key", &["legacy-secret"]);
        let loaded = load_all_with_fallback(&current, &legacy).expect("load");
        assert_eq!(
            loaded.get("example_api_key"),
            Some(&vec!["legacy-secret".to_string()]),
            "keys saved under the pre-rename service stay visible"
        );
        // A non-empty current store wins and the legacy one is
        // not consulted for content.
        current.seed("__slots__", &["example_api_key"]);
        current.seed("example_api_key", &["current-secret"]);
        let loaded = load_all_with_fallback(&current, &legacy).expect("load");
        assert_eq!(loaded.get("example_api_key"), Some(&vec!["current-secret".to_string()]));
    }

    /// A legacy service whose reads fail: the fallback must
    /// surface the failure instead of reporting an empty
    /// store.
    #[cfg(feature = "keyring-store")]
    struct FailingSlotStore;

    #[cfg(feature = "keyring-store")]
    impl crate::credentials::SlotStore for FailingSlotStore {
        fn read_slot(&self, _slot: &str) -> Result<Option<Vec<String>>, CredentialError> {
            Err(CredentialError::Corrupt("keyring locked".to_owned()))
        }

        fn write_slot(&self, _slot: &str, _keys: &[String]) -> Result<(), CredentialError> {
            Ok(())
        }

        fn delete_slot(&self, _slot: &str) -> Result<(), CredentialError> {
            Ok(())
        }
    }

    #[cfg(feature = "keyring-store")]
    #[test]
    fn an_empty_current_index_is_authoritative_and_legacy_errors_propagate() {
        // The current service holds an explicitly empty
        // index (the last migrated key was removed): the
        // legacy key must not come back.
        let current = FakeSlotStore::default();
        current.seed("__slots__", &[]);
        let legacy = FakeSlotStore::default();
        legacy.seed("__slots__", &["example_api_key"]);
        legacy.seed("example_api_key", &["legacy-secret"]);
        let loaded = load_all_with_fallback(&current, &legacy).expect("load");
        assert!(loaded.is_empty(), "a removed key stays removed, got {loaded:?}");
        // No current index at all and a legacy read that
        // fails: the error surfaces instead of an empty map.
        let current = FakeSlotStore::default();
        let err = load_all_with_fallback(&current, &FailingSlotStore).unwrap_err();
        assert!(matches!(err, CredentialError::Corrupt(_)), "got {err:?}");
    }

    #[test]
    fn legacy_env_override_is_read_when_the_current_prefix_is_absent() {
        assert_eq!(legacy_env_var_name("example_api_key"), "WHATSHAVEN_CRED_EXAMPLE_API_KEY");
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-cred-legacy-test-{}", std::process::id()));
        let path = dir.join("secrets.json");
        let backend = FileBackend::new(path.clone());
        let mut store = CredentialStore::open(Box::new(backend)).expect("open");
        store.set_overrides(BTreeMap::from([(
            "WHATSHAVEN_CRED_EXAMPLE_API_KEY".to_string(),
            "legacy-env-key".to_string(),
        )]));
        assert_eq!(store.keys_for("example_api_key"), vec!["legacy-env-key".to_string()]);
        // The current prefix wins over the legacy one.
        store.set_overrides(BTreeMap::from([
            ("WHATSHAVEN_CRED_EXAMPLE_API_KEY".to_string(), "legacy-env-key".to_string()),
            ("WHATSHEAVEN_CRED_EXAMPLE_API_KEY".to_string(), "current-env-key".to_string()),
        ]));
        assert_eq!(store.keys_for("example_api_key"), vec!["current-env-key".to_string()]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
