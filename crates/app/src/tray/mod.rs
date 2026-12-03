//! System tray residence: while the setting is on and
//! the tray is genuinely hosted, closing the window hides
//! WhatsHeaven to the tray instead of quitting. The tray
//! menu is Open and Quit; the tray text carries the unread
//! count.
//!
//! The module is split by concern. This file owns the
//! platform-neutral decisions and the per-frame step that
//! drives them; the backends own only the icon, the menu,
//! and the tray text surface of their platform: Linux is
//! ksni, a pure-Rust StatusNotifierItem over D-Bus (see
//! linux.rs for what genuinely hosted means there),
//! Windows is tray-icon over Shell_NotifyIcon (windows.rs),
//! and macOS is tray-icon over NSStatusItem (macos.rs).
//! Platforms with no backend compile the no-op frame
//! step at the bottom of this file, so the app builds and
//! runs with no tray icon there.
//!
//! A hide is a request, not a fact: a compositor or shell
//! can silently keep a window it was asked to unmap, and
//! the windowing integration never confirms a hide either
//! way. The close path therefore verifies its own hide:
//! it remembers when it hid, and a later close that finds
//! the window still on screen past a short grace proves
//! the hide never took. That proof latches for the rest
//! of the run: closes are real closes from then on, and a
//! one-time notice says why, so a close request can never
//! be cancelled forever by a hide that did not happen.
//! The decision functions below exist exactly once, for
//! every backend: a second copy for any platform would
//! be a defect, because this logic is the safety-critical
//! part of the feature.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::state::App;

/// An action the user picked in the tray: the menu's Open
/// or Quit, or a click on the tray icon itself, which is
/// Open. Only the tray-icon backends (Windows, macOS)
/// construct these (their event handlers queue them for
/// the frame step); the Linux backend's service thread
/// acts on its actions directly, so on Linux the variants
/// are constructed nowhere.
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayAction {
    Open,
    Quit,
}

/// The tray text for a given unread count: the app name
/// alone, or the app name with the count in parentheses.
/// Linux shows this as the ksni title, Windows and macOS
/// as the tray tooltip (macOS also shows the bare count
/// as its status item title); the full text itself is
/// one formatter so the platforms cannot drift apart.
pub(crate) fn tray_title(unread: u32) -> String {
    if unread > 0 {
        format!("WhatsHeaven ({unread})")
    } else {
        "WhatsHeaven".to_owned()
    }
}

/// The per-run tray decision state, shared by the frame
/// step and the running backend. The facts are shared
/// behind the same synchronization the pre-seam Linux
/// runtime used, because the Linux backend's service
/// thread and host monitor read and write two of them
/// (Open clears the recorded hide; the monitor reads
/// hidden) while the frame step owns the rest.
#[derive(Clone, Default)]
pub(crate) struct TraySession {
    /// The window is currently hidden into the tray: set
    /// by the close intercept that hid it, cleared when
    /// the window is shown again. The app tracks this
    /// itself because the windowing integration never
    /// reports a programmatic hide back through the
    /// viewport info, so nothing else can be trusted to
    /// know the window is hidden.
    hidden: Arc<AtomicBool>,
    /// When the current hide was issued, for the hide
    /// verification: a close that finds the window still
    /// on screen past the grace from this moment proves
    /// the platform never hid it. Cleared when the window
    /// is shown again, so a hide that worked and was later
    /// undone by the user proves nothing.
    last_hide: Arc<Mutex<Option<Instant>>>,
    /// A hide has proven itself a failure on this
    /// platform (see `hide_proven_failed`): latched for
    /// the rest of the run, and while it stands the close
    /// path never intercepts, so closes are real closes.
    hide_failed: Arc<AtomicBool>,
}

impl TraySession {
    pub(crate) fn hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }

    pub(crate) fn hide_failed(&self) -> bool {
        self.hide_failed.load(Ordering::Relaxed)
    }

    pub(crate) fn last_hide(&self) -> Option<Instant> {
        *self.last_hide.lock().unwrap()
    }

    /// Records a hide the frame step just issued.
    pub(crate) fn record_hide(&self, now: Instant) {
        self.hidden.store(true, Ordering::Relaxed);
        *self.last_hide.lock().unwrap() = Some(now);
    }

    /// The window was shown again (tray Open, icon click,
    /// or the unhide rescue): the hide it may have been
    /// timing is over, one way or the other.
    pub(crate) fn record_show(&self) {
        self.hidden.store(false, Ordering::Relaxed);
        *self.last_hide.lock().unwrap() = None;
    }

    /// Latches the proven hide failure: no interception
    /// for the rest of the run, and the stale hide
    /// bookkeeping is dropped so the window is simply a
    /// visible window that closes.
    pub(crate) fn latch_hide_failed(&self) {
        self.hide_failed.store(true, Ordering::Relaxed);
        self.hidden.store(false, Ordering::Relaxed);
        *self.last_hide.lock().unwrap() = None;
    }
}

/// A platform tray backend: the icon, its menu, and its
/// text surface, nothing else. All hide decisions live in
/// this module and in the frame step that drives the
/// backend.
pub(crate) trait TrayBackend {
    /// Whether this backend can lose the hosting it hides
    /// into while the app runs (Linux: the watcher or its
    /// host can go away; Windows and macOS: the item, once
    /// created, is the shell's to keep while the app owns
    /// it, and Explorer restarts are absorbed by the
    /// Windows backend itself). Only a backend that can
    /// lose hosting gets the frame step's should_unhide
    /// rescue net.
    fn loses_hosting(&self) -> bool;

    /// The tray is really displayed: a close may hide
    /// into it. Linux: the watcher accepted the
    /// registration AND a host is registered with the
    /// watcher. Windows and macOS: the TrayIcon was
    /// created and has not been dropped.
    fn hosted(&self) -> bool;

    /// Pushes the current unread count to the tray text
    /// surface (the ksni title on Linux, the tooltip on
    /// Windows, the title and tooltip on macOS), via
    /// tray_title. The frame step calls this only when
    /// the count changed.
    fn set_unread(&mut self, unread: u32);

    /// Drains the actions the user picked since the last
    /// frame. Backends deliver actions through a channel
    /// and wake the egui context when one arrives, so a
    /// hidden window reacts instead of sleeping until an
    /// unrelated repaint. The Linux backend's service
    /// thread acts on its actions directly and always
    /// drains empty here.
    fn poll_actions(&mut self) -> Vec<TrayAction>;

    /// Removes the icon and stops any backend threads or
    /// monitors. Called when the tray setting turns off.
    fn shutdown(&mut self);
}

/// The running tray: the platform backend plus the shared
/// decision session the frame step drives it with. Stored
/// on App in state/services.rs, as before the seam.
pub(crate) struct TrayRuntime {
    backend: Box<dyn TrayBackend>,
    session: TraySession,
}

/// Builds the platform backend for this target, or None
/// when the tray cannot be created (no host on Linux, no
/// shell on Windows): the frame step then keeps no
/// runtime and closes behave normally, and creation is
/// retried on a later frame.
#[cfg(target_os = "linux")]
fn new_backend(
    ctx: &egui::Context,
    quit: Arc<AtomicBool>,
    session: &TraySession,
    unread: u32,
) -> Option<Box<dyn TrayBackend>> {
    linux::LinuxTray::new(ctx, quit, session, unread)
        .map(|backend| Box::new(backend) as Box<dyn TrayBackend>)
}

#[cfg(target_os = "windows")]
fn new_backend(
    ctx: &egui::Context,
    _quit: Arc<AtomicBool>,
    _session: &TraySession,
    unread: u32,
) -> Option<Box<dyn TrayBackend>> {
    windows::WindowsTray::new(ctx, unread).map(|backend| Box::new(backend) as Box<dyn TrayBackend>)
}

#[cfg(target_os = "macos")]
fn new_backend(
    ctx: &egui::Context,
    _quit: Arc<AtomicBool>,
    _session: &TraySession,
    unread: u32,
) -> Option<Box<dyn TrayBackend>> {
    macos::MacTray::new(ctx, unread).map(|backend| Box::new(backend) as Box<dyn TrayBackend>)
}

/// The close decision, as a testable unit: a window close
/// hides to the tray only while the tray is live and no
/// real quit is in flight; every other close is a real
/// close. The tray menu's Quit and the account menu's
/// Quit both raise the quit flag first, so their closes
/// land in the real-close column.
pub(crate) fn hide_on_close(quit_requested: bool, tray_live: bool) -> bool {
    !quit_requested && tray_live
}

/// Whether this close is intercepted into a hide: only a
/// close aimed at a visible window can hide. A close that
/// arrives while the window is already hidden (a shell's
/// Quit aimed at the hidden window) is a real close, so a
/// hidden window always keeps a working exit. And once a
/// hide has proven itself a failure on this platform, no
/// close is intercepted at all: the platform kept a
/// window it was asked to unmap, and intercepting again
/// would cancel this close the same way, forever.
pub(crate) fn intercept_close(
    quit_requested: bool,
    tray_live: bool,
    window_visible: bool,
    hide_failed: bool,
) -> bool {
    !hide_failed && window_visible && hide_on_close(quit_requested, tray_live)
}

/// Whether a hidden window must come back on its own: the
/// window is hidden, no quit is in flight, and the tray
/// it hid into is no longer genuinely hosted. The window
/// returns instead of stranding the session in a tray
/// that displays nothing.
pub(crate) fn should_unhide(window_visible: bool, quit_requested: bool, hosted: bool) -> bool {
    !window_visible && !quit_requested && !hosted
}

/// How long a hide gets to take effect before a close
/// that still finds the window on screen counts as proof
/// it never did. A compositor or shell that honors the
/// request unmaps within a frame or two; a second of
/// grace is far past that, and far short of a user's
/// patience for a close button that does nothing.
pub(crate) const HIDE_VERIFY_GRACE: Duration = Duration::from_secs(1);

/// Whether a hide the app issued has proven itself a
/// failure: the hide went out at least the grace ago and
/// the window is still reported visible for the close
/// being decided. The platform was asked to unmap the
/// window and the window is still there. Nothing else can
/// be trusted to say so: the windowing integration never
/// reports a programmatic hide back, so a window that is
/// simply gone reads exactly like one that never left,
/// and only a close aimed at the still-visible window
/// separates the two.
pub(crate) fn hide_proven_failed(
    last_hide: Option<Instant>,
    window_visible: bool,
    now: Instant,
) -> bool {
    window_visible
        && last_hide.is_some_and(|hid_at| now.duration_since(hid_at) >= HIDE_VERIFY_GRACE)
}

/// The frame step's close handling, written once for
/// every backend. It returns what the caller must do, so
/// the decision order is testable without a windowing
/// integration in the loop.
///
/// Order matters: the failure proof is checked before
/// the intercept decision, so the close that proves a
/// hide failed is itself a real close, not one more
/// cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    /// Let the close through: the app quits.
    RealClose,
    /// Cancel the close and hide the window into the tray.
    HideToTray,
    /// The recorded hide just proved failed and latched
    /// with this close: let the close through, and the
    /// caller fires the one-time failure notice (guarded
    /// by its own flag).
    HideFailedLatched,
}

pub(crate) fn decide_close(
    session: &TraySession,
    quit_requested: bool,
    tray_live: bool,
    window_visible: bool,
    now: Instant,
) -> CloseOutcome {
    if !session.hide_failed() && hide_proven_failed(session.last_hide(), window_visible, now) {
        session.latch_hide_failed();
        return CloseOutcome::HideFailedLatched;
    }
    if intercept_close(quit_requested, tray_live, window_visible, session.hide_failed()) {
        session.record_hide(now);
        return CloseOutcome::HideToTray;
    }
    CloseOutcome::RealClose
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
impl App {
    /// Drains the tray actions the user picked (Open,
    /// Quit) and applies them. Called from the frame step
    /// every frame, and from App::logic (see shell): while
    /// the window is hidden, eframe runs no egui pass at
    /// all, so ui never runs and actions queued by the
    /// tray-icon backends' handlers would sit in the
    /// channel forever; logic is the one entry point
    /// eframe still calls while hidden (on the handlers'
    /// repaint request), so the drain lives here where
    /// both paths reach it. The Linux backend's service
    /// thread acts on its actions directly, so on Linux
    /// this drains an always-empty channel.
    pub(crate) fn drain_tray_actions(&mut self, ctx: &egui::Context) {
        let Some(runtime) = &mut self.services.tray else {
            return;
        };
        for action in runtime.backend.poll_actions() {
            match action {
                TrayAction::Open => {
                    runtime.session.record_show();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                TrayAction::Quit => {
                    // The shared flag tells the close path
                    // not to intercept this close into a hide.
                    self.services.quit_requested.store(true, Ordering::Relaxed);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// The shell's per-frame tray step: starts or stops
    /// the backend to match the setting, acts on the tray
    /// actions the user picked, keeps the tray text's
    /// unread count current, turns a window close into a
    /// hide while the tray is genuinely hosted (with the
    /// hide-verify + latch check first), and, only for
    /// backends that can lose their hosting, brings a
    /// hidden window back when the hosting it hid into
    /// disappears.
    pub(crate) fn tray_frame(&mut self, ctx: &egui::Context) {
        use core::filter::total_unread;
        if self.services.tray_residence && self.services.tray.is_none() {
            let session = TraySession::default();
            if let Some(backend) = new_backend(
                ctx,
                self.services.quit_requested.clone(),
                &session,
                total_unread(&self.chatlist.chats),
            ) {
                self.services.tray_last_unread = total_unread(&self.chatlist.chats);
                self.services.tray = Some(TrayRuntime { backend, session });
            }
        }
        if !self.services.tray_residence {
            if let Some(mut runtime) = self.services.tray.take() {
                runtime.backend.shutdown();
            }
            return;
        }
        self.drain_tray_actions(ctx);
        // The runtime borrow scopes everything that reads
        // the backend or the session; a close decision made
        // inside it is applied after it ends, because
        // applying it reads the notice flags on App.
        let outcome = {
            let Some(runtime) = &mut self.services.tray else {
                return;
            };
            let unread = total_unread(&self.chatlist.chats);
            if unread != self.services.tray_last_unread {
                self.services.tray_last_unread = unread;
                runtime.backend.set_unread(unread);
            }
            let close_requested = ctx.input(|i| i.viewport().close_requested());
            let window_visible = ctx.input(|i| i.viewport().visible()) != Some(false);
            let quit = self.services.quit_requested.load(Ordering::Relaxed);
            let hosted = runtime.backend.hosted();
            if close_requested {
                Some(decide_close(&runtime.session, quit, hosted, window_visible, Instant::now()))
            } else if runtime.backend.loses_hosting()
                && should_unhide(!runtime.session.hidden(), quit, hosted)
            {
                // The tray this window hid into is no longer
                // genuinely hosted: bring the window back
                // rather than strand the session where
                // nothing is displayed and no Quit can be
                // reached. The Linux host monitor normally
                // beats this frame to it; this is the net
                // for a frame that runs anyway.
                runtime.session.record_show();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                None
            } else {
                None
            }
        };
        if let Some(outcome) = outcome {
            self.tray_close_step(ctx, outcome);
        }
    }

    /// Applies one close decision from the shared frame
    /// step: a hide cancels the close and unmaps the
    /// window, and each of the two one-time notices (the
    /// first hide, a proven hide failure) fires here,
    /// guarded by its own once-only flag.
    fn tray_close_step(&mut self, ctx: &egui::Context, outcome: CloseOutcome) {
        match outcome {
            CloseOutcome::HideToTray => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                // The first hide of a run says where the
                // window went and where Quit lives: a window
                // that simply vanishes reads as a quit that
                // did not happen, and the tray menu is
                // otherwise undiscoverable to anyone who
                // does not already know it is there.
                if !self.services.tray_hide_notice_shown {
                    self.services.tray_hide_notice_shown = true;
                    crate::notify::fire_os_notification(
                        "WhatsHeaven is still running".to_owned(),
                        "WhatsHeaven moved to the system tray. Open it again from the tray icon, or quit from the tray icon's menu."
                            .to_owned(),
                        false,
                    );
                }
            }
            CloseOutcome::HideFailedLatched => {
                // The close that proved the failure goes
                // through as a real close. Say why, once:
                // a close button that silently does nothing
                // is exactly the trap this replaces.
                if !self.services.tray_hide_failed_notice_shown {
                    self.services.tray_hide_failed_notice_shown = true;
                    crate::notify::fire_os_notification(
                        "WhatsHeaven cannot hide to the tray on this desktop".to_owned(),
                        "The window stayed visible when WhatsHeaven tried to move it to the tray, so closing the window now quits WhatsHeaven instead."
                            .to_owned(),
                        false,
                    );
                }
            }
            CloseOutcome::RealClose => {}
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
impl App {
    /// The shell's per-frame tray step on platforms with
    /// no tray backend: nothing to start, update, or
    /// intercept, so the tray setting stays inert and
    /// closes behave normally. A native tray for these
    /// platforms is a later round.
    pub(crate) fn tray_frame(&mut self, _ctx: &egui::Context) {}

    /// The tray action drain on platforms with no tray
    /// backend: no backend queues actions, so there is
    /// never anything to apply.
    pub(crate) fn drain_tray_actions(&mut self, _ctx: &egui::Context) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The close decision's truth table:
    /// a window close hides only for a live tray with no
    /// quit in flight; a chosen quit and a missing tray
    /// host both close for real.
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
    /// real, so the hidden state always keeps an exit. A
    /// proven-failed hide ends interception outright.
    #[test]
    fn close_intercepts_only_a_visible_window_with_a_live_tray() {
        assert!(
            intercept_close(false, true, true, false),
            "a visible window hides into a live tray"
        );
        assert!(
            !intercept_close(false, true, false, false),
            "a close aimed at the hidden window is a real close"
        );
        assert!(!intercept_close(true, true, true, false), "a chosen quit closes for real");
        assert!(!intercept_close(false, false, true, false), "no live tray, no hide");
        assert!(
            !intercept_close(false, false, false, false),
            "no tray and hidden, still a real close"
        );
        assert!(
            !intercept_close(false, true, true, true),
            "a proven-failed hide ends interception: the close is real"
        );
    }

    /// The unhide net: a hidden window returns when its
    /// hosting is gone, but a visible window is left alone,
    /// a hosted hidden window stays hidden, and a quit in
    /// flight is never fought.
    #[test]
    fn hidden_window_returns_when_its_hosting_disappears() {
        assert!(should_unhide(false, false, false), "hidden into a vanished tray: come back");
        assert!(!should_unhide(false, false, true), "hidden into a live tray: stay hidden");
        assert!(!should_unhide(true, false, false), "a visible window is not the net's business");
        assert!(!should_unhide(false, true, false), "a quit in flight closes, never unhides");
    }

    /// The hide verification's truth table: a hide proves
    /// failed only when the window is still reported
    /// visible at least the grace after the hide went out.
    /// A younger hide may still be landing, a window that
    /// is not visible is the hide working, and no hide at
    /// all proves nothing.
    #[test]
    fn a_hide_still_visible_past_its_grace_proves_failed() {
        let hid_at = Instant::now();
        let within = hid_at + HIDE_VERIFY_GRACE / 2;
        let past = hid_at + HIDE_VERIFY_GRACE + Duration::from_millis(50);
        assert!(
            hide_proven_failed(Some(hid_at), true, past),
            "visible past the grace: the hide never took"
        );
        assert!(
            !hide_proven_failed(Some(hid_at), true, within),
            "still within the grace: the hide may be landing"
        );
        assert!(
            !hide_proven_failed(Some(hid_at), false, past),
            "not visible past the grace: the hide worked"
        );
        assert!(!hide_proven_failed(None, true, past), "no hide issued: nothing to prove");
    }

    /// The owner's trap, as a decision sequence: a hosted
    /// close hides; the platform ignores the hide, so the
    /// window is still on screen; the next close, past the
    /// grace, must be a real close, not a second
    /// cancellation. The stateless decision this replaces
    /// intercepted the second close too, and every close
    /// after it, forever.
    #[test]
    fn a_close_after_an_ignored_hide_closes_for_real() {
        // Frame one: a hosted close aimed at the visible
        // window hides, and the hide's moment is recorded.
        let t0 = Instant::now();
        assert!(intercept_close(false, true, true, false), "the first close hides");
        let last_hide = Some(t0);
        let mut hide_failed = false;
        // Frame two, past the grace: the window never left
        // the screen, and the user closes again. The proof
        // check latches the failure...
        let t1 = t0 + HIDE_VERIFY_GRACE + Duration::from_millis(50);
        if hide_proven_failed(last_hide, true, t1) {
            hide_failed = true;
        }
        assert!(hide_failed, "the still-visible window proves the hide failed");
        // ...and the decision lets this close through.
        assert!(
            !intercept_close(false, true, true, hide_failed),
            "the second close is a real close, not another cancellation"
        );
    }

    /// The same trap through the shared frame-step entry
    /// point: the first close hides and records the hide;
    /// the second, past the grace, latches the failure and
    /// is reported as the latched outcome so the caller
    /// fires the one-time notice; every later close is a
    /// plain real close.
    #[test]
    fn decide_close_latches_a_proven_failed_hide() {
        let session = TraySession::default();
        let t0 = Instant::now();
        assert_eq!(
            decide_close(&session, false, true, true, t0),
            CloseOutcome::HideToTray,
            "the first close hides"
        );
        assert!(session.hidden(), "the hide is recorded");
        let t1 = t0 + HIDE_VERIFY_GRACE + Duration::from_millis(50);
        assert_eq!(
            decide_close(&session, false, true, true, t1),
            CloseOutcome::HideFailedLatched,
            "the second close proves the failure, latches it, and closes for real"
        );
        assert!(session.hide_failed(), "the failure is latched for the run");
        assert!(!session.hidden(), "the stale hidden bookkeeping is dropped");
        let t2 = t1 + Duration::from_secs(5);
        assert_eq!(
            decide_close(&session, false, true, true, t2),
            CloseOutcome::RealClose,
            "every later close is a real close"
        );
    }

    /// A hide that worked and was undone by the user
    /// proves nothing: showing the window clears the
    /// recorded hide, so a close long after a successful
    /// hide-and-show cycle hides again instead of latching
    /// a failure.
    #[test]
    fn a_shown_window_clears_the_hide_it_was_timing() {
        let session = TraySession::default();
        let t0 = Instant::now();
        assert_eq!(decide_close(&session, false, true, true, t0), CloseOutcome::HideToTray);
        session.record_show();
        let t1 = t0 + HIDE_VERIFY_GRACE + Duration::from_millis(50);
        assert_eq!(
            decide_close(&session, false, true, true, t1),
            CloseOutcome::HideToTray,
            "a fresh close after a show hides again; no failure was proven"
        );
        assert!(!session.hide_failed(), "no latch without a proven failure");
    }

    /// The tray text: the bare name at zero, the count in
    /// parentheses above zero. One formatter feeds the
    /// Linux title and the Windows and macOS tooltips.
    #[test]
    fn tray_title_carries_the_unread_count() {
        assert_eq!(tray_title(0), "WhatsHeaven");
        assert_eq!(tray_title(1), "WhatsHeaven (1)");
        assert_eq!(tray_title(23), "WhatsHeaven (23)");
    }
}
