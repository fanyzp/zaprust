//! System tray residence (Linux): while the
//! setting is on and a StatusNotifier watcher actually
//! answers on the session bus, closing the window hides
//! ZapRust to the tray instead of quitting. The tray menu is
//! Open and Quit; the tray title carries the unread count.
//!
//! The liveness flag is the honesty bound of the feature:
//! the app must never hide into a tray that does not exist.
//! It is driven by the tray library's own watcher callbacks,
//! which fire when the item's registration with the
//! StatusNotifier watcher lands and when that watcher goes
//! away, so the close path's answer is never older than the
//! registration itself. The tray itself is ksni, a
//! pure-Rust StatusNotifierItem over D-Bus: no native
//! appindicator library is involved. Menu actions run on
//! the tray's D-Bus thread and act on the window through the
//! egui context directly, which is what wakes a hidden
//! window back up.
//!
//! Linux-only: ksni speaks StatusNotifierItem over D-Bus,
//! which macOS and Windows hosts do not run. On other
//! platforms this module compiles a no-op tray instead, so
//! the app builds and runs with no tray icon there. A native
//! tray for those platforms is a later round, not this one.

use crate::state::App;
#[cfg(target_os = "linux")]
use core::filter::total_unread;
use eframe::egui;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::sync::Arc;

/// The running tray: the ksni handle for title updates and
/// shutdown, plus the two flags shared with the tray thread
/// and the shell.
#[cfg(target_os = "linux")]
pub(crate) struct TrayRuntime {
    /// Title updates and shutdown go through the handle.
    handle: ksni::Handle<TrayState>,
    /// The tray item is registered with a live watcher
    /// (kept current by the tray's watcher callbacks): the
    /// window may hide on close.
    live: Arc<AtomicBool>,
    /// Quit was chosen in the tray menu: closes are real.
    quit: Arc<AtomicBool>,
}

/// Non-Linux builds have no tray host, so the runtime is an
/// empty marker: state.rs still stores `Option<TrayRuntime>`,
/// and the shell's per-frame tray step is a no-op.
#[cfg(not(target_os = "linux"))]
pub(crate) struct TrayRuntime;

/// The tray item's state, owned by the ksni service thread.
#[cfg(target_os = "linux")]
struct TrayState {
    /// The window's egui context: menu actions show, focus
    /// and close the window from the tray thread.
    ctx: egui::Context,
    /// The unread count in the tray title.
    unread: u32,
    /// Shared with the app: Quit was chosen.
    quit: Arc<AtomicBool>,
    /// Shared with the app: the item's registration with a
    /// live watcher, driven by the watcher callbacks below.
    live: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl TrayState {
    /// Shows the window again (the Open action, and a click
    /// on the tray icon itself).
    fn open(&self) {
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.ctx.request_repaint();
    }

    /// Quits for real (the Quit action): the shared flag
    /// tells the shell's close path not to intercept this
    /// close into a hide.
    fn quit(&self) {
        self.quit.store(true, Ordering::Relaxed);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

#[cfg(target_os = "linux")]
impl ksni::Tray for TrayState {
    fn id(&self) -> String {
        "zaprust".to_owned()
    }

    fn title(&self) -> String {
        if self.unread > 0 {
            format!("ZapRust ({})", self.unread)
        } else {
            "ZapRust".to_owned()
        }
    }

    fn icon_name(&self) -> String {
        // The themed icon the desktop integration installs
        // (desktop_install.rs), resolved by the tray host.
        "zaprust".to_owned()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.open();
    }

    /// The item's registration with the watcher landed:
    /// hiding on close has somewhere real to go.
    fn watcher_online(&self) {
        self.live.store(true, Ordering::Relaxed);
    }

    /// The watcher went away: the item is displayed
    /// nowhere, so closes must be real closes again. The
    /// service itself stays up (the true return) so it can
    /// register again when a watcher returns; only the hide
    /// decision stands down.
    fn watcher_offine(&self) -> bool {
        self.live.store(false, Ordering::Relaxed);
        true
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{MenuItem, StandardItem};
        vec![
            StandardItem {
                label: "Open ZapRust".to_owned(),
                activate: Box::new(|tray: &mut Self| tray.open()),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".to_owned(),
                activate: Box::new(|tray: &mut Self| tray.quit()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// The close decision, as a testable unit: a window close
/// hides to the tray only while the tray is live and no
/// real quit is in flight; every other close is a real
/// close. The tray menu's Quit and the account menu's Quit
/// both raise the quit flag first, so their closes land in
/// the real-close column.
#[cfg(target_os = "linux")]
pub(crate) fn hide_on_close(quit_requested: bool, tray_live: bool) -> bool {
    !quit_requested && tray_live
}

/// Whether this close is intercepted into a hide: only a
/// close aimed at a visible window can hide. A close that
/// arrives while the window is already hidden (a shell's
/// Quit aimed at the hidden window) is a real close, so a
/// hidden window always keeps a working exit.
#[cfg(target_os = "linux")]
pub(crate) fn intercept_close(quit_requested: bool, tray_live: bool, window_visible: bool) -> bool {
    window_visible && hide_on_close(quit_requested, tray_live)
}

#[cfg(target_os = "linux")]
impl App {
    /// The shell's per-frame tray step: starts or stops the
    /// service to match the setting, keeps the tray title's
    /// unread count current, and turns a window close into a
    /// hide while the tray is live and no real quit is in
    /// flight.
    pub(crate) fn tray_frame(&mut self, ctx: &egui::Context) {
        if self.tray_residence && self.tray.is_none() {
            let live = Arc::new(AtomicBool::new(false));
            let state = TrayState {
                ctx: ctx.clone(),
                unread: total_unread(&self.chats),
                quit: self.quit_requested.clone(),
                live: live.clone(),
            };
            let service = ksni::TrayService::new(state);
            let handle = service.handle();
            service.spawn();
            // Until the item's registration lands (the
            // tray's watcher_online callback), the tray is
            // not live and closes behave normally.
            self.tray_last_unread = total_unread(&self.chats);
            self.tray = Some(TrayRuntime { handle, live, quit: self.quit_requested.clone() });
        }
        if !self.tray_residence {
            if let Some(runtime) = self.tray.take() {
                runtime.handle.shutdown();
            }
            return;
        }
        let Some(runtime) = &self.tray else {
            return;
        };
        let unread = total_unread(&self.chats);
        if unread != self.tray_last_unread {
            self.tray_last_unread = unread;
            runtime.handle.update(|tray| tray.unread = unread);
        }
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        let window_visible = ctx.input(|i| i.viewport().visible()) != Some(false);
        if close_requested
            && intercept_close(
                runtime.quit.load(Ordering::Relaxed),
                runtime.live.load(Ordering::Relaxed),
                window_visible,
            )
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            // The first hide of a run says where the window
            // went and where Quit lives: a window that simply
            // vanishes reads as a quit that did not happen,
            // and the tray menu is otherwise undiscoverable
            // to anyone who does not already know it is there.
            if !self.tray_hide_notice_shown {
                self.tray_hide_notice_shown = true;
                crate::notify::fire_os_notification(
                    "ZapRust is still running".to_owned(),
                    "ZapRust moved to the system tray. Open it again from the tray icon, or quit from the tray icon's menu."
                        .to_owned(),
                    false,
                );
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl App {
    /// The shell's per-frame tray step on platforms with no
    /// tray host: nothing to start, update, or intercept, so
    /// the tray setting stays inert and closes behave
    /// normally. A native tray for these platforms is a
    /// later round.
    pub(crate) fn tray_frame(&mut self, _ctx: &egui::Context) {}
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// The close decision's truth table:
    /// a window close hides only for a live tray with no
    /// quit in flight; a chosen quit and a missing tray host
    /// both close for real.
    #[test]
    fn close_hides_only_for_a_live_tray_without_a_quit() {
        assert!(hide_on_close(false, true), "a plain close hides while the tray is live");
        assert!(!hide_on_close(true, true), "a chosen quit closes for real");
        assert!(!hide_on_close(false, false), "no tray host, no hide");
        assert!(!hide_on_close(true, false), "a quit with no tray closes");
    }

    /// The interception's truth table: a close hides only
    /// when it is aimed at a visible window with a live
    /// tray and no quit in flight. A close aimed at the
    /// already-hidden window (a shell Quit) closes for
    /// real, so the hidden state always keeps an exit.
    #[test]
    fn close_intercepts_only_a_visible_window_with_a_live_tray() {
        assert!(intercept_close(false, true, true), "a visible window hides into a live tray");
        assert!(
            !intercept_close(false, true, false),
            "a close aimed at the hidden window is a real close"
        );
        assert!(!intercept_close(true, true, true), "a chosen quit closes for real");
        assert!(!intercept_close(false, false, true), "no live tray, no hide");
        assert!(!intercept_close(false, false, false), "no tray and hidden, still a real close");
    }

    /// The liveness flag follows the tray library's watcher
    /// callbacks: registration raises it, the watcher going
    /// away drops it, and the callback keeps the service up
    /// (the true return) so a returning watcher can register
    /// the item again.
    #[test]
    fn watcher_callbacks_drive_the_liveness_flag() {
        let live = Arc::new(AtomicBool::new(false));
        let state = TrayState {
            ctx: egui::Context::default(),
            unread: 0,
            quit: Arc::new(AtomicBool::new(false)),
            live: live.clone(),
        };
        ksni::Tray::watcher_online(&state);
        assert!(live.load(Ordering::Relaxed), "registration raises liveness");
        assert!(ksni::Tray::watcher_offine(&state), "the service stays up for a returning watcher");
        assert!(!live.load(Ordering::Relaxed), "the watcher going away drops liveness");
    }

    /// The tray menu is the quit path of last resort while
    /// the window is hidden: it must keep offering Open and
    /// Quit, in that order.
    #[test]
    fn tray_menu_offers_open_and_quit() {
        let state = TrayState {
            ctx: egui::Context::default(),
            unread: 0,
            quit: Arc::new(AtomicBool::new(false)),
            live: Arc::new(AtomicBool::new(false)),
        };
        let labels: Vec<String> = ksni::Tray::menu(&state)
            .into_iter()
            .filter_map(|item| match item {
                ksni::menu::MenuItem::Standard(item) => Some(item.label),
                _ => None,
            })
            .collect();
        assert_eq!(labels, ["Open ZapRust", "Quit"]);
    }
}
