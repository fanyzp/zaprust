//! Resolution of the per-user data directory, with one
//! explicit override seam: a host (today only the app test
//! fixtures) can pin the directory for the whole process
//! instead of mutating the process environment, which is
//! both racy under parallel tests and platform-dependent
//! (the platform directory lookup ignores `XDG_DATA_HOME`
//! on Windows and macOS). The production binary never sets
//! the override.
//!
//! The override is process-wide, last call wins, so a
//! fixture that pins it must hold the data-dir lock while
//! it pins and while the test can resolve the directory:
//! a parallel fixture pinning mid-test would otherwise
//! retarget the first test's settings load, persist, and
//! media cleanup at a home that is not its own. The lock
//! is re-entrant on the holding thread, so one test can
//! build a second harness app while the first is alive,
//! and it is released when the last guard on that thread
//! drops. [`set_data_dir_override`] asserts in debug
//! builds that the calling thread holds the lock.

use std::cell::Cell;
use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::MutexGuard;

static OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The mutex behind the test-only data-dir lock. One
/// thread holds it at a time; the guard lives in thread
/// local storage below, so the lock is re-entrant on the
/// holding thread.
static DATA_DIR_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// The mutex guard held on this thread, if any, and
    /// the re-entry depth: the guard is taken on the first
    /// acquire and released when the depth returns to zero.
    static DATA_DIR_HELD: RefCell<Option<MutexGuard<'static, ()>>> = RefCell::new(None);
    static DATA_DIR_DEPTH: Cell<u32> = Cell::new(0);
}

/// A hold on the process-wide data-dir override, for the
/// duration of one test. While a thread holds it, no other
/// thread can pin the override, so the holding test's
/// resolves keep landing on its own home. The guard is
/// re-entrant on the holding thread: a test that builds a
/// second harness app acquires it again instead of
/// deadlocking. It cannot be sent to another thread, so
/// the thread that acquired it is the one that releases
/// it, when the last guard on that thread drops.
pub struct DataDirGuard {
    /// The home this acquisition pinned, if the fixture
    /// recorded one with [`DataDirGuard::set_home`]: the
    /// home the harness app was given, as opposed to the
    /// live override, which another fixture can retarget.
    home: Option<PathBuf>,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl DataDirGuard {
    /// The home this acquisition pinned, if one was
    /// recorded. Tests compare these values to tell their
    /// harness apps apart; reading the live override
    /// instead would report whatever another fixture
    /// pinned last.
    #[must_use]
    pub fn pinned_home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    /// Records the home this hold pinned. The home is
    /// minted under the lock, after the acquire, so the
    /// record is set once the fixture knows it.
    pub fn set_home(&mut self, home: PathBuf) {
        self.home = Some(home);
    }
}

impl Drop for DataDirGuard {
    fn drop(&mut self) {
        DATA_DIR_DEPTH.with(|depth| {
            let next = depth.get().saturating_sub(1);
            depth.set(next);
            if next == 0 {
                DATA_DIR_HELD.with(|held| drop(held.borrow_mut().take()));
            }
        });
    }
}

/// Acquires the data-dir lock for the calling thread and
/// returns the guard that holds it until it drops. Test
/// support only: fixtures that pin the override, and
/// tests that read the directory expecting their own
/// home, hold the guard for the whole test. Re-entrant
/// on the holding thread.
#[must_use]
pub fn acquire_data_dir_lock() -> DataDirGuard {
    DATA_DIR_DEPTH.with(|depth| {
        if depth.get() == 0 {
            let guard = DATA_DIR_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            DATA_DIR_HELD.with(|held| *held.borrow_mut() = Some(guard));
        }
        depth.set(depth.get() + 1);
    });
    DataDirGuard { home: None, _not_send: std::marker::PhantomData }
}

/// Pins [`crate::data_dir`] to `dir` for this process (or
/// clears the pin with `None`). Test support only; the last
/// call wins. Callers must hold the data-dir lock (see
/// [`acquire_data_dir_lock`]) while pinning; the debug
/// assertion below enforces it.
pub fn set_data_dir_override(dir: Option<PathBuf>) {
    debug_assert!(
        DATA_DIR_DEPTH.with(|depth| depth.get() > 0),
        "the data-dir override must only be pinned while holding the data-dir lock"
    );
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
