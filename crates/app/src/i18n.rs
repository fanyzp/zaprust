//! Interface language: user-facing strings live in the locale
//! files (`locales/<domain>.toml`, one per module domain),
//! never hardcoded in draw code.
//!
//! English (`en`) is the only shipped locale for now. An
//! Indonesian locale shipped until late 2026 and was removed
//! by owner order; it can be restored from git history. See
//! docs/I18N.md for the key conventions.
//!
//! Placeholders use `{name}` form and are filled by [`tf`].

use std::collections::HashMap;
use std::sync::OnceLock;

/// The per-domain English locale files, merged at startup.
/// One file per module domain (MODULES.md rule 5); a key lives
/// in exactly one file, enforced by the module fences and by
/// the merge test below.
const EN_TOML_FILES: &[&str] = &[
    include_str!("../locales/common.toml"),
    include_str!("../locales/shell.toml"),
    include_str!("../locales/chatlist.toml"),
    include_str!("../locales/conversation.toml"),
    include_str!("../locales/calls.toml"),
    include_str!("../locales/panels.toml"),
    include_str!("../locales/settings.toml"),
];

fn parse(source: &str) -> HashMap<String, String> {
    // A malformed bundled locale is a build-time bug; the tests
    // parse the files, and this fallback keeps the app alive with
    // an empty map (which falls back to keys) regardless.
    let Ok(value) = source.parse::<toml::Table>() else {
        return HashMap::new();
    };
    value.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned()))).collect()
}

fn en_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut merged = HashMap::new();
        for source in EN_TOML_FILES {
            merged.extend(parse(source));
        }
        merged
    })
}

/// Looks up a UI string, with the key itself as the last
/// resort (visible in development, never a panic).
#[must_use]
pub(crate) fn t(key: &str) -> String {
    en_map().get(key).cloned().unwrap_or_else(|| key.to_owned())
}

/// [`t`] with one named placeholder filled (`{name}` in the
/// string). Additional placeholders can be filled by chaining
/// `replace` on the result.
#[must_use]
pub(crate) fn tf(key: &str, name: &str, value: &str) -> String {
    t(key).replace(&format!("{{{name}}}"), value)
}

/// The active locale's name for a month (1 = January). The
/// names live in the locale files (`time.month_<n>`) so a date
/// never renders another language's months; an out-of-range
/// month yields an empty string rather than a raw key.
#[must_use]
pub(crate) fn month_name(month: u32) -> String {
    if (1..=12).contains(&month) {
        t(&format!("time.month_{month}"))
    } else {
        String::new()
    }
}

/// The active locale's name for a weekday (0 = Sunday, the
/// order the call-history rows index by). Names live in the
/// locale files (`time.weekday_<n>`); an out-of-range weekday
/// yields an empty string rather than a raw key.
#[must_use]
pub(crate) fn weekday_name(weekday: u32) -> String {
    if weekday <= 6 {
        t(&format!("time.weekday_{weekday}"))
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_locale_file_parses_and_is_substantial() {
        assert!(en_map().len() > 60, "en is the complete source locale: {}", en_map().len());
    }

    #[test]
    fn locale_files_merge_without_duplicate_keys() {
        // A key defined in two domain files would silently
        // shadow in the merge; the per-file sum must equal the
        // merged length exactly.
        let summed: usize = EN_TOML_FILES.iter().map(|source| parse(source).len()).sum();
        assert_eq!(summed, en_map().len(), "duplicate keys across locale domain files");
    }

    #[test]
    fn nav_title_keys_resolve_to_real_strings() {
        // The rail labels and panel headers look these keys up; a
        // missing entry would render the raw key as the title
        // (this is how "nav.calls.entries" once shipped).
        const NAV_TITLE_KEYS: &[&str] = &[
            "nav.chats",
            "nav.calls",
            "nav.channels",
            "nav.groups",
            "nav.communities",
            "nav.starred",
            "nav.archived",
            "nav.settings",
            "nav.updates",
        ];
        for key in NAV_TITLE_KEYS {
            let value = en_map().get(*key).unwrap_or_else(|| panic!("{key} missing from en"));
            assert_ne!(*value, *key, "{key} resolves to itself");
            assert!(!value.is_empty(), "{key} is empty");
        }
    }

    #[test]
    fn known_keys_resolve_and_unknown_keys_surface_as_themselves() {
        let shared = en_map().keys().next().unwrap().clone();
        assert_eq!(t(&shared), en_map()[&shared], "a known key resolves to its string");
        assert_eq!(t("no.such.key"), "no.such.key", "unknown keys surface as themselves");
    }
}
