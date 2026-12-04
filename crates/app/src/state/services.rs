//! Service handles: the platform and process services the app
//! holds (egui frame context, tray runtime, the self-updater,
//! the quit latch). Owned by [`crate::state::App`] as
//! `app.services`; see MODULES.md rule 1 and
//! docs/STATE-FIELDS.md for the field partition map. The backend
//! command sender, store, and clock live inside
//! `crate::live::LiveSession` (reached via `app.session.live`);
//! they were never root `App` fields.

use super::UpdateState;

/// Service handles, partitioned out of the root `App` struct at
/// modularization step 3a.
pub(crate) struct Services {
    /// The egui context, kept so the account modal can start live
    /// mode (the backend wake hook needs it) after startup.
    pub(crate) egui_ctx: Option<egui::Context>,
    /// Whether WhatsHeaven stays resident in the system tray when
    /// its window closes (Settings > Notifications; only
    /// where a tray backend exists, and only while a tray
    /// host answers).
    pub(crate) tray_residence: bool,
    /// Whether WhatsHeaven starts at login (Settings >
    /// Notifications): the stored half of the autostart
    /// reconcile. The OS entry itself is written by
    /// `crate::autostart::sync_autostart`. Off by default:
    /// autostart is opt-in, unlike tray residence.
    pub(crate) autostart: bool,
    /// A deep link waiting for the live session to be able to
    /// act on it (a cold-start link, or one forwarded while the
    /// session was still syncing). Drained by the per-frame
    /// link poll in `crate::deep_link`.
    pub(crate) pending_link: Option<String>,
    /// A real quit was chosen (the tray menu's Quit): window
    /// close stops hiding to the tray and closes for real.
    /// Shared with the tray thread, which sets it from the
    /// tray menu.
    pub(crate) quit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The still-running notice has been shown for this
    /// run's first hide to the tray: the hide is silent after
    /// that, the first one must not be (a window that simply
    /// vanishes reads as a quit that did not happen).
    pub(crate) tray_hide_notice_shown: bool,
    /// The tray-hide failure notice has been shown for this
    /// run: the platform did not hide the window when the
    /// tray asked it to, closes turned into real closes (see
    /// tray.rs), and the user is told once, the same
    /// once-only rule as the still-running notice.
    pub(crate) tray_hide_failed_notice_shown: bool,
    /// The running tray service, while the tray setting is
    /// on: its handle (title updates, shutdown) and the
    /// watcher-liveness flag the close path consults.
    pub(crate) tray: Option<crate::tray::TrayRuntime>,
    /// The unread count last pushed to the tray title, so the
    /// title only changes when the count does.
    pub(crate) tray_last_unread: u32,
    /// Self-update state (see update.rs): the phase, the release on offer, worker results and check bookkeeping.
    pub(crate) update: UpdateState,
}
