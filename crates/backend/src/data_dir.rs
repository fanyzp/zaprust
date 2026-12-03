//! Resolution of the per-user data directory, with one
//! explicit override seam: a host (today only the app test
//! fixtures) can pin the directory for the whole process
//! instead of mutating the process environment, which is
//! both racy under parallel tests and platform-dependent
//! (the platform directory lookup ignores `XDG_DATA_HOME`
//! on Windows and macOS). The production binary never sets
//! the override.

use std::path::PathBuf;
use std::sync::Mutex;

static OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Pins [`crate::data_dir`] to `dir` for this process (or
/// clears the pin with `None`). Test support only; the last
/// call wins.
pub fn set_data_dir_override(dir: Option<PathBuf>) {
    *OVERRIDE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

/// The data directory: the pinned override when one is set,
/// otherwise the platform directory for the product, with
/// the pre-rename directory migrated into place on first
/// resolve.
pub(crate) fn resolve() -> PathBuf {
    if let Some(dir) = OVERRIDE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return dir;
    }
    let dir = directories::ProjectDirs::from("", "", "Whatsheaven")
        .map_or_else(|| PathBuf::from(".whatsheaven"), |d| d.data_dir().to_path_buf());
    crate::downloads::migrate_legacy_data_dir(&dir);
    dir
}
