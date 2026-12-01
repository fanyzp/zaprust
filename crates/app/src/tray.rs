//! System tray residence (Linux): while the
//! setting is on and the tray is genuinely hosted on the
//! session bus, closing the window hides WhatsHaven to the
//! tray instead of quitting. The tray menu is Open and
//! Quit; the tray title carries the unread count.
//!
//! Genuinely hosted is the honesty bound of the feature,
//! and it is two facts, not one: the StatusNotifier
//! watcher accepted the item's registration (the tray
//! library's watcher callbacks track that half), AND a
//! StatusNotifierHost is registered with that watcher to
//! display the item (a monitor thread polls the watcher's
//! host property for this half). A watcher that answers
//! with no host behind it displays nothing: the watcher
//! service can be running while the tray applet or
//! indicator host that would draw the icon is not, and a
//! window hidden on the watcher's say-so alone vanishes
//! with no visible way back and no reachable Quit. The
//! close path therefore reads the conjunction, and a
//! window that is already hidden comes back on its own
//! if the hosting disappears under it, so the hidden
//! state can never strand the session.
//!
//! A hide is a request, not a fact: a compositor can
//! silently keep a window it was asked to unmap, and the
//! windowing integration never confirms a hide either
//! way. The close path therefore verifies its own hide:
//! it remembers when it hid, and a later close that finds
//! the window still on screen past a short grace proves
//! the hide never took. That proof latches for the rest
//! of the run: closes are real closes from then on, and a
//! one-time notice says why, so a close request can never
//! be cancelled forever by a hide that did not happen.
//! The tray itself is
//! ksni, a pure-Rust StatusNotifierItem over D-Bus: no
//! native appindicator library is involved. Menu actions
//! run on the tray's D-Bus thread and act on the window
//! through the egui context directly, which is what wakes
//! a hidden window back up.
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
use std::sync::{Arc, Mutex};

/// The running tray: the ksni handle for title updates and
/// shutdown, plus the two flags shared with the tray thread
/// and the shell.
#[cfg(target_os = "linux")]
pub(crate) struct TrayRuntime {
    /// Title updates and shutdown go through the handle.
    handle: ksni::Handle<TrayState>,
    /// The tray item is registered with a live watcher
    /// (kept current by the tray's watcher callbacks): only
    /// half of the hide decision, see `genuinely_hosted`.
    live: Arc<AtomicBool>,
    /// A StatusNotifierHost is registered with the watcher
    /// (kept current by the host monitor thread): the
    /// registered item is actually displayed somewhere.
    host: Arc<AtomicBool>,
    /// The window is currently hidden into this tray: set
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
    /// is shown again from the tray (the Open action), so
    /// a hide that worked and was later undone by the
    /// user proves nothing.
    last_hide: Arc<Mutex<Option<std::time::Instant>>>,
    /// A hide has proven itself a failure on this desktop
    /// (see `hide_proven_failed`): latched for the rest of
    /// the run, and while it stands the close path never
    /// intercepts, so closes are real closes.
    hide_failed: Arc<AtomicBool>,
    /// Stops the host monitor thread when the tray stops.
    monitor_stop: Arc<AtomicBool>,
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
    /// Shared with the app: the window is currently hidden
    /// into this tray (see TrayRuntime::hidden).
    hidden: Arc<AtomicBool>,
    /// Shared with the app: when the current hide was
    /// issued (see TrayRuntime::last_hide). Showing the
    /// window clears it: the hide it timed is over, one
    /// way or the other.
    last_hide: Arc<Mutex<Option<std::time::Instant>>>,
}

#[cfg(target_os = "linux")]
impl TrayState {
    /// Shows the window again (the Open action, and a click
    /// on the tray icon itself).
    fn open(&self) {
        self.hidden.store(false, Ordering::Relaxed);
        *self.last_hide.lock().unwrap() = None;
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
        "whatshaven".to_owned()
    }

    fn title(&self) -> String {
        if self.unread > 0 {
            format!("WhatsHaven ({})", self.unread)
        } else {
            "WhatsHaven".to_owned()
        }
    }

    fn icon_name(&self) -> String {
        // The themed icon the desktop integration installs
        // (desktop_install.rs), resolved by the tray host.
        "whatshaven".to_owned()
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
                label: "Open WhatsHaven".to_owned(),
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
/// hidden window always keeps a working exit. And once a
/// hide has proven itself a failure on this desktop, no
/// close is intercepted at all: the platform kept a
/// window it was asked to unmap, and intercepting again
/// would cancel this close the same way, forever.
#[cfg(target_os = "linux")]
pub(crate) fn intercept_close(
    quit_requested: bool,
    tray_live: bool,
    window_visible: bool,
    hide_failed: bool,
) -> bool {
    !hide_failed && window_visible && hide_on_close(quit_requested, tray_live)
}

/// Whether the tray is genuinely there to hide into: the
/// watcher accepted the item's registration AND a host is
/// registered with that watcher to display it. The tray
/// library's watcher callback proves only the first half:
/// it fires when the registration call answers, and never
/// looks at whether any host registered. A watcher with no
/// host displays nothing, so the conjunction is the only
/// honest liveness.
#[cfg(target_os = "linux")]
pub(crate) fn genuinely_hosted(watcher_live: bool, host_registered: bool) -> bool {
    watcher_live && host_registered
}

/// Whether a hidden window must come back on its own: the
/// window is hidden, no quit is in flight, and the tray it
/// hid into is no longer genuinely hosted. The window
/// returns instead of stranding the session in a tray that
/// displays nothing.
#[cfg(target_os = "linux")]
pub(crate) fn should_unhide(window_visible: bool, quit_requested: bool, hosted: bool) -> bool {
    !window_visible && !quit_requested && !hosted
}

/// How long a hide gets to take effect before a close
/// that still finds the window on screen counts as proof
/// it never did. A compositor that honors the request
/// unmaps within a frame or two; a second of grace is far
/// past that, and far short of a user's patience for a
/// close button that does nothing.
#[cfg(target_os = "linux")]
pub(crate) const HIDE_VERIFY_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether a hide the app issued has proven itself a
/// failure: the hide went out at least the grace ago and
/// the window is still reported visible for the close
/// being decided. The platform was asked to unmap the
/// window and the window is still there. Nothing else
/// can be trusted to say so: the windowing integration
/// never reports a programmatic hide back, so a window
/// that is simply gone reads exactly like one that never
/// left, and only a close aimed at the still-visible
/// window separates the two.
#[cfg(target_os = "linux")]
pub(crate) fn hide_proven_failed(
    last_hide: Option<std::time::Instant>,
    window_visible: bool,
    now: std::time::Instant,
) -> bool {
    window_visible
        && last_hide.is_some_and(|hid_at| now.duration_since(hid_at) >= HIDE_VERIFY_GRACE)
}

/// How often the host monitor re-reads the watcher's host
/// property. The close path reads the shared flag, never
/// the bus, so a wedged bus cannot stall a frame; the
/// worst case is a sub-second stale answer, and the
/// resurface paths (the monitor itself first, the frame
/// step's net behind it) cover a hide that lands inside
/// that gap.
#[cfg(target_os = "linux")]
const HOST_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether a session bus is plausibly there to talk to:
/// an explicit address, or the well-known socket under
/// the runtime directory every desktop session sets.
#[cfg(target_os = "linux")]
fn session_bus_reachable() -> bool {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty()) {
        return true;
    }
    let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    std::path::Path::new(&runtime_dir).join("bus").exists()
}

/// How long one host-property read may take before it
/// counts as no host. The bus library has no call
/// timeout: a watcher that stays connected but stops
/// replying would otherwise block the read forever and
/// freeze the last answer into the shared flag, so the
/// reads run on a helper thread and this deadline is
/// what the monitor actually waits on.
#[cfg(target_os = "linux")]
const HOST_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Polls the StatusNotifier watcher's
/// IsStatusNotifierHostRegistered property into the
/// shared flag until told to stop. Any failure (no
/// session bus, no watcher, a watcher that does not
/// answer, a read past its deadline) reads as no host:
/// the safe direction, since a window that cannot prove
/// it would be displayed must not hide. When the hosting
/// disappears under a window hidden in this tray, the
/// monitor brings the window back itself, acting on the
/// window through the egui context the way the tray
/// menu's Open does: a hidden window's frame step may
/// not run soon enough to be the only rescue. A quit in
/// flight is never fought: no resurface then.
#[cfg(target_os = "linux")]
fn spawn_host_monitor(
    host: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        // Without a session bus there is no watcher to ask.
        // Skipping the connection keeps bus-less
        // environments (tests, recovery shells) from
        // spinning up the bus machinery at all, and a
        // panicking bus call reads like any other failed
        // one: no host.
        if !session_bus_reachable() {
            return;
        }
        // The reader thread owns the connection and does
        // the blocking reads; the monitor only ever waits
        // on it with a deadline, so a wedged watcher can
        // stall the reader but never the answer. Reads are
        // numbered, and a late answer to an older read is
        // dropped rather than mistaken for the current one.
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<u64>();
        let (tell_tx, tell_rx) = std::sync::mpsc::channel::<(u64, bool)>();
        std::thread::spawn(move || {
            let connection = std::panic::catch_unwind(zbus::blocking::Connection::session)
                .ok()
                .and_then(|result| result.ok());
            while let Ok(seq) = ask_rx.recv() {
                let registered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    connection.as_ref().and_then(host_registered)
                }))
                .ok()
                .flatten()
                .unwrap_or(false);
                if tell_tx.send((seq, registered)).is_err() {
                    return;
                }
            }
        });
        let mut seq = 0_u64;
        while !stop.load(Ordering::Relaxed) {
            seq += 1;
            if ask_tx.send(seq).is_err() {
                return;
            }
            // One deadline per read. A late answer to an
            // older read is dropped and the wait continues
            // for this read's own answer: taking the stale
            // answer as this cycle's result and moving on
            // would leave every later cycle one reply
            // behind, reading the previous answer, rejecting
            // it on its number, and recording no host
            // forever after a single slow read.
            let deadline = std::time::Instant::now() + HOST_READ_TIMEOUT;
            let mut registered = false;
            while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
                match tell_rx.recv_timeout(remaining) {
                    Ok((answered, value)) if answered == seq => {
                        registered = value;
                        break;
                    }
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
            if registered != host.load(Ordering::Relaxed) {
                host.store(registered, Ordering::Relaxed);
                if !registered
                    && !quit.load(Ordering::Relaxed)
                    && hidden.swap(false, Ordering::Relaxed)
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                // Wake the frame step so a window hidden in
                // this tray reacts to the change now, not
                // whenever the next unrelated repaint lands.
                ctx.request_repaint();
            }
            let mut waited = std::time::Duration::ZERO;
            while waited < HOST_POLL && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                waited += std::time::Duration::from_millis(50);
            }
        }
    });
}

/// One read of the watcher's host property through the
/// standard properties interface, uncached so every poll
/// asks the watcher as it is now.
#[cfg(target_os = "linux")]
fn host_registered(connection: &zbus::blocking::Connection) -> Option<bool> {
    let proxy: zbus::blocking::Proxy = zbus::blocking::ProxyBuilder::new(connection)
        .destination("org.kde.StatusNotifierWatcher")
        .ok()?
        .path("/StatusNotifierWatcher")
        .ok()?
        .interface("org.kde.StatusNotifierWatcher")
        .ok()?
        .cache_properties(zbus::CacheProperties::No)
        .build()
        .ok()?;
    proxy.get_property("IsStatusNotifierHostRegistered").ok()
}

#[cfg(target_os = "linux")]
impl App {
    /// The shell's per-frame tray step: starts or stops the
    /// service to match the setting, keeps the tray title's
    /// unread count current, turns a window close into a
    /// hide while the tray is genuinely hosted and no real
    /// quit is in flight, and brings a hidden window back
    /// when the hosting it hid into disappears.
    pub(crate) fn tray_frame(&mut self, ctx: &egui::Context) {
        if self.tray_residence && self.tray.is_none() {
            let live = Arc::new(AtomicBool::new(false));
            let host = Arc::new(AtomicBool::new(false));
            let hidden = Arc::new(AtomicBool::new(false));
            let last_hide = Arc::new(Mutex::new(None));
            let hide_failed = Arc::new(AtomicBool::new(false));
            let monitor_stop = Arc::new(AtomicBool::new(false));
            spawn_host_monitor(
                host.clone(),
                hidden.clone(),
                self.quit_requested.clone(),
                monitor_stop.clone(),
                ctx.clone(),
            );
            let state = TrayState {
                ctx: ctx.clone(),
                unread: total_unread(&self.chats),
                quit: self.quit_requested.clone(),
                live: live.clone(),
                hidden: hidden.clone(),
                last_hide: last_hide.clone(),
            };
            let service = ksni::TrayService::new(state);
            let handle = service.handle();
            service.spawn();
            // Until the item's registration lands (the
            // tray's watcher_online callback) and a host is
            // registered with the watcher, the tray is not
            // genuinely hosted and closes behave normally.
            self.tray_last_unread = total_unread(&self.chats);
            self.tray = Some(TrayRuntime {
                handle,
                live,
                host,
                hidden,
                last_hide,
                hide_failed,
                monitor_stop,
                quit: self.quit_requested.clone(),
            });
        }
        if !self.tray_residence {
            if let Some(runtime) = self.tray.take() {
                runtime.monitor_stop.store(true, Ordering::Relaxed);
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
        let window_hidden = runtime.hidden.load(Ordering::Relaxed);
        let quit = runtime.quit.load(Ordering::Relaxed);
        let hosted = genuinely_hosted(
            runtime.live.load(Ordering::Relaxed),
            runtime.host.load(Ordering::Relaxed),
        );
        if close_requested {
            // A hide issued at least the grace ago that
            // left the window on screen for this close
            // never took: the compositor kept a window it
            // was asked to unmap, and the app's hidden flag
            // alone would go on cancelling every close
            // forever. Latch the failure for the rest of
            // the run, so this close and every later one
            // are real closes, and say so once: a close
            // button that silently does nothing is exactly
            // the trap this replaces.
            if !runtime.hide_failed.load(Ordering::Relaxed)
                && hide_proven_failed(
                    *runtime.last_hide.lock().unwrap(),
                    window_visible,
                    std::time::Instant::now(),
                )
            {
                runtime.hide_failed.store(true, Ordering::Relaxed);
                runtime.hidden.store(false, Ordering::Relaxed);
                *runtime.last_hide.lock().unwrap() = None;
                if !self.tray_hide_failed_notice_shown {
                    self.tray_hide_failed_notice_shown = true;
                    crate::notify::fire_os_notification(
                        "WhatsHaven cannot hide to the tray on this desktop".to_owned(),
                        "The window stayed visible when WhatsHaven tried to move it to the tray, so closing the window now quits WhatsHaven instead."
                            .to_owned(),
                        false,
                    );
                }
            }
            if intercept_close(
                quit,
                hosted,
                window_visible,
                runtime.hide_failed.load(Ordering::Relaxed),
            ) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                runtime.hidden.store(true, Ordering::Relaxed);
                *runtime.last_hide.lock().unwrap() = Some(std::time::Instant::now());
                // The first hide of a run says where the window
                // went and where Quit lives: a window that simply
                // vanishes reads as a quit that did not happen,
                // and the tray menu is otherwise undiscoverable
                // to anyone who does not already know it is there.
                if !self.tray_hide_notice_shown {
                    self.tray_hide_notice_shown = true;
                    crate::notify::fire_os_notification(
                        "WhatsHaven is still running".to_owned(),
                        "WhatsHaven moved to the system tray. Open it again from the tray icon, or quit from the tray icon's menu."
                            .to_owned(),
                        false,
                    );
                }
            }
        } else if should_unhide(!window_hidden, quit, hosted) {
            // The tray this window hid into is no longer
            // genuinely hosted (the watcher or its host went
            // away under it): bring the window back rather
            // than strand the session where nothing is
            // displayed and no Quit can be reached. The
            // host monitor normally beats this frame to it;
            // this is the net for a frame that runs anyway.
            runtime.hidden.store(false, Ordering::Relaxed);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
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

    /// The hide verification's truth table: a hide proves
    /// failed only when the window is still reported
    /// visible at least the grace after the hide went out.
    /// A younger hide may still be landing, a window that
    /// is not visible is the hide working, and no hide at
    /// all proves nothing.
    #[test]
    fn a_hide_still_visible_past_its_grace_proves_failed() {
        let hid_at = std::time::Instant::now();
        let within = hid_at + HIDE_VERIFY_GRACE / 2;
        let past = hid_at + HIDE_VERIFY_GRACE + std::time::Duration::from_millis(50);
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
        let t0 = std::time::Instant::now();
        assert!(intercept_close(false, true, true, false), "the first close hides");
        let last_hide = Some(t0);
        let mut hide_failed = false;
        // Frame two, past the grace: the window never left
        // the screen, and the user closes again. The proof
        // check latches the failure...
        let t1 = t0 + HIDE_VERIFY_GRACE + std::time::Duration::from_millis(50);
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
            hidden: Arc::new(AtomicBool::new(false)),
            last_hide: Arc::new(Mutex::new(None)),
        };
        ksni::Tray::watcher_online(&state);
        assert!(live.load(Ordering::Relaxed), "registration raises liveness");
        assert!(ksni::Tray::watcher_offine(&state), "the service stays up for a returning watcher");
        assert!(!live.load(Ordering::Relaxed), "the watcher going away drops liveness");
    }

    /// Genuine hosting is a conjunction: registration with
    /// the watcher alone never suffices, because a watcher
    /// with no registered host displays nothing. This is
    /// the case the watcher-callback liveness missed: the
    /// watcher answered, the window hid, and no icon or
    /// menu existed anywhere to come back to.
    #[test]
    fn genuine_hosting_needs_a_watcher_and_a_host() {
        assert!(genuinely_hosted(true, true), "watcher and host: the tray is really there");
        assert!(!genuinely_hosted(true, false), "a watcher with no host displays nothing");
        assert!(
            !genuinely_hosted(false, true),
            "a host without the item's registration shows no WhatsHaven icon"
        );
        assert!(!genuinely_hosted(false, false), "neither half, no tray");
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
            hidden: Arc::new(AtomicBool::new(false)),
            last_hide: Arc::new(Mutex::new(None)),
        };
        let labels: Vec<String> = ksni::Tray::menu(&state)
            .into_iter()
            .filter_map(|item| match item {
                ksni::menu::MenuItem::Standard(item) => Some(item.label),
                _ => None,
            })
            .collect();
        assert_eq!(labels, ["Open WhatsHaven", "Quit"]);
    }
}
