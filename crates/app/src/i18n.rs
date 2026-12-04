//! Interface language: user-facing strings live in the locale
//! files (`locales/<domain>.toml`, one per module domain),
//! never hardcoded in draw code.
//!
//! English (`en`) is the source locale and the fallback for
//! every other locale. Indonesian (`id`) ships alongside it in
//! `locales/id/<domain>.toml`, complete for the primary surfaces
//! (chat list, rail, menus, settings, new chat, empty states);
//! keys it lacks fall back to English, never to a raw key. See
//! docs/I18N.md for the key conventions and coverage.
//!
//! Which locale is active: the system locale by default (the
//! way the reference client follows the device language),
//! resolved once at startup by [`activate`]; a `language` key
//! stored in the settings document (the form older builds
//! wrote) overrides it, see [`set_language_override`]. Before
//! activation, lookups resolve to English so unit tests and
//! early startup are hermetic.
//!
//! Placeholders use `{name}` form and are filled by [`tf`].

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// The per-domain English locale files, merged at startup.
/// One file per module domain (MODULES.md rule 5); a key lives
/// in exactly one file, enforced by the module fences and by
/// the merge test below.
const EN_FILES: &[(&str, &str)] = &[
    ("common", include_str!("../locales/common.toml")),
    ("shell", include_str!("../locales/shell.toml")),
    ("chatlist", include_str!("../locales/chatlist.toml")),
    ("conversation", include_str!("../locales/conversation.toml")),
    ("calls", include_str!("../locales/calls.toml")),
    ("panels", include_str!("../locales/panels.toml")),
    ("settings", include_str!("../locales/settings.toml")),
];

/// The Indonesian files, one per translated domain (the calls
/// domain has no Indonesian file yet; its keys fall back to
/// English). Same domain split and key ownership as English.
const ID_FILES: &[(&str, &str)] = &[
    ("common", include_str!("../locales/id/common.toml")),
    ("shell", include_str!("../locales/id/shell.toml")),
    ("chatlist", include_str!("../locales/id/chatlist.toml")),
    ("conversation", include_str!("../locales/id/conversation.toml")),
    ("panels", include_str!("../locales/id/panels.toml")),
    ("settings", include_str!("../locales/id/settings.toml")),
];

/// A shipped interface locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locale {
    En,
    Id,
}

impl Locale {
    /// Parses a locale code (`id`, `id-ID`, `id_ID.UTF-8`,
    /// `en-US`) down to its language and maps it to a shipped
    /// locale; `None` for a language with no shipped catalog.
    /// The legacy Indonesian code `in` resolves too.
    pub(crate) fn from_code(code: &str) -> Option<Locale> {
        let language = code.trim().split(['_', '-', '.', '@']).next()?.to_ascii_lowercase();
        match language.as_str() {
            "en" => Some(Locale::En),
            "id" | "in" => Some(Locale::Id),
            _ => None,
        }
    }

    /// The settings-document code for this locale.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Id => "id",
        }
    }

    /// The locale the system environment names, from the
    /// standard locale variables (`countries.rs` reads the
    /// same set for its country preselection). A variable
    /// naming a language with no shipped catalog is skipped,
    /// so `LC_ALL=fr_FR` beside `LANG=id_ID` still finds
    /// Indonesian.
    fn system() -> Option<Locale> {
        for var in ["LC_ALL", "LC_MESSAGES", "LC_CTYPE", "LANG"] {
            if let Ok(value) = std::env::var(var) {
                if let Some(locale) = Locale::from_code(&value) {
                    return Some(locale);
                }
            }
        }
        None
    }
}

/// The stored manual choice (the settings document's
/// `language` key), recorded by the settings loader.
static LANGUAGE_OVERRIDE: RwLock<Option<Locale>> = RwLock::new(None);

/// The resolved active locale; `None` until [`activate`].
static ACTIVE: RwLock<Option<Locale>> = RwLock::new(None);

/// Records the manual language choice from the settings
/// document (`None` clears it). The choice wins over the
/// system locale at [`activate`] and is what
/// `settings_json` writes back, so a stored choice survives
/// saves instead of being scrubbed.
pub(crate) fn set_language_override(locale: Option<Locale>) {
    *LANGUAGE_OVERRIDE.write().expect("language override lock") = locale;
    // A load happens before activation in production, but a
    // late override still re-resolves an active session.
    if ACTIVE.read().expect("active locale lock").is_some() {
        *ACTIVE.write().expect("active locale lock") = Some(resolve(locale, Locale::system()));
    }
}

/// The stored manual choice, if any.
pub(crate) fn language_override() -> Option<Locale> {
    *LANGUAGE_OVERRIDE.read().expect("language override lock")
}

/// Records a settings document's `language` value as the
/// manual choice, when it names a shipped locale; any other
/// value (absent, null, an unknown code) leaves the choice
/// untouched, like a retired key.
pub(crate) fn note_settings_language(value: &serde_json::Value) {
    if let Some(locale) = value.as_str().and_then(Locale::from_code) {
        set_language_override(Some(locale));
    }
}

/// Resolves the active locale once, at startup: the stored
/// manual choice first, then the system locale, then English.
/// Later calls keep the first resolution (a system language
/// change applies on the next launch, like the reference
/// client).
pub(crate) fn activate() {
    let mut active = ACTIVE.write().expect("active locale lock");
    if active.is_none() {
        *active = Some(resolve(language_override(), Locale::system()));
    }
}

fn resolve(override_locale: Option<Locale>, system: Option<Locale>) -> Locale {
    override_locale.or(system).unwrap_or(Locale::En)
}

/// The locale lookups resolve in: English until activation.
fn active_locale() -> Locale {
    ACTIVE.read().expect("active locale lock").unwrap_or(Locale::En)
}

fn parse(source: &str) -> HashMap<String, String> {
    // A malformed bundled locale is a build-time bug; the tests
    // parse the files, and this fallback keeps the app alive with
    // an empty map (which falls back to keys) regardless.
    let Ok(value) = source.parse::<toml::Table>() else {
        return HashMap::new();
    };
    value.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned()))).collect()
}

fn merge(files: &[(&str, &str)]) -> HashMap<String, String> {
    let mut merged = HashMap::new();
    for (_, source) in files {
        merged.extend(parse(source));
    }
    merged
}

fn en_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| merge(EN_FILES))
}

fn id_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| merge(ID_FILES))
}

/// Looks up a UI string in one locale, falling back to
/// English and finally to the key itself (visible in
/// development, never a panic).
fn t_in(locale: Locale, key: &str) -> String {
    if locale == Locale::Id {
        if let Some(value) = id_map().get(key) {
            return value.clone();
        }
    }
    en_map().get(key).cloned().unwrap_or_else(|| key.to_owned())
}

/// Looks up a UI string in the active locale.
#[must_use]
pub(crate) fn t(key: &str) -> String {
    t_in(active_locale(), key)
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
        let summed: usize = EN_FILES.iter().map(|(_, source)| parse(source).len()).sum();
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

    #[test]
    fn locale_codes_parse_to_shipped_locales() {
        assert_eq!(Locale::from_code("id"), Some(Locale::Id));
        assert_eq!(Locale::from_code("id_ID.UTF-8"), Some(Locale::Id));
        assert_eq!(Locale::from_code("id-ID"), Some(Locale::Id));
        assert_eq!(Locale::from_code("in"), Some(Locale::Id));
        assert_eq!(Locale::from_code("en-US"), Some(Locale::En));
        assert_eq!(Locale::from_code("fr_FR.UTF-8"), None);
        assert_eq!(Locale::from_code("C"), None);
        assert_eq!(Locale::from_code(""), None);
        // The stored choice wins, then the system, then English.
        assert_eq!(resolve(Some(Locale::En), Some(Locale::Id)), Locale::En);
        assert_eq!(resolve(None, Some(Locale::Id)), Locale::Id);
        assert_eq!(resolve(None, None), Locale::En);
    }

    #[test]
    fn indonesian_files_merge_without_duplicate_keys() {
        let summed: usize = ID_FILES.iter().map(|(_, source)| parse(source).len()).sum();
        assert_eq!(summed, id_map().len(), "duplicate keys across Indonesian domain files");
    }

    #[test]
    fn indonesian_keys_exist_in_english_with_matching_placeholders() {
        // A translation may only translate keys English has,
        // and it must keep the source's placeholders exactly:
        // a dropped {count} would render the placeholder raw.
        fn placeholders(value: &str) -> Vec<String> {
            let mut found = Vec::new();
            let mut rest = value;
            while let Some(open) = rest.find('{') {
                let Some(close) = rest[open..].find('}') else { break };
                found.push(rest[open..=open + close].to_owned());
                rest = &rest[open + close + 1..];
            }
            found.sort();
            found
        }
        for (key, value) in id_map() {
            let en = en_map().get(key).unwrap_or_else(|| panic!("id key {key} has no en source"));
            assert_eq!(
                placeholders(value),
                placeholders(en),
                "placeholder mismatch for {key}: id {value:?} vs en {en:?}"
            );
        }
    }

    fn domain_map(files: &[(&str, &str)], domain: &str) -> HashMap<String, String> {
        let source = files.iter().find(|(name, _)| *name == domain).map(|(_, source)| *source);
        parse(source.unwrap_or_else(|| panic!("no {domain} domain file")))
    }

    /// The primary surfaces are fully translated: these domain
    /// files must carry every English key, so nothing on the
    /// chat list, in settings, or in shared chrome falls back
    /// to English on an Indonesian system.
    #[test]
    fn indonesian_primary_domains_are_complete() {
        for domain in ["common", "chatlist", "settings"] {
            let en = domain_map(EN_FILES, domain);
            let id = domain_map(ID_FILES, domain);
            let missing: Vec<&String> = en.keys().filter(|k| !id.contains_key(*k)).collect();
            assert!(missing.is_empty(), "id/{domain}.toml misses {missing:?}");
        }
    }

    /// The primary key sets inside the mixed domains: rail and
    /// account shell, conversation header and menus, and the
    /// panels' empty states and group flows must all have
    /// Indonesian entries.
    #[test]
    fn indonesian_primary_prefixes_are_complete() {
        const PRIMARY: &[(&str, &[&str], &[&str])] = &[
            ("shell", &["nav.", "sync.", "account.", "lockscreen.", "shortcuts."], &[]),
            ("conversation", &["conversation.", "menu.", "chat."], &[]),
            (
                "panels",
                &["empty.", "groups.", "group."],
                &["starred.empty", "channels.empty", "communities.empty", "updates.empty"],
            ),
        ];
        for entry in PRIMARY {
            let (domain, prefixes, extra) = *entry;
            let en = domain_map(EN_FILES, domain);
            let id = domain_map(ID_FILES, domain);
            for key in en.keys() {
                let primary =
                    prefixes.iter().any(|p| key.starts_with(p)) || extra.contains(&key.as_str());
                if primary {
                    assert!(id.contains_key(key), "id/{domain}.toml misses primary key {key}");
                }
            }
        }
    }

    #[test]
    fn indonesian_lookup_falls_back_to_english_not_the_key() {
        // A translated primary string resolves in Indonesian;
        // an untranslated secondary key (the calls domain has
        // no Indonesian file) falls back to its English string.
        assert_eq!(t_in(Locale::Id, "nav.chats"), id_map()["nav.chats"]);
        assert_ne!(t_in(Locale::Id, "nav.chats"), en_map()["nav.chats"]);
        let call_key = en_map().keys().find(|k| k.starts_with("call.")).unwrap();
        assert_eq!(t_in(Locale::Id, call_key), en_map()[call_key]);
    }
}
