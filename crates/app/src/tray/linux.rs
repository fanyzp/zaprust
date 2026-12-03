//! Linux tray backend: ksni, a pure-Rust
//! StatusNotifierItem over D-Bus. No native appindicator
//! library is involved.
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
//! backend's hosted() therefore reads the conjunction,
//! and a window that is already hidden comes back on its
//! own if the hosting disappears under it, so the hidden
//! state can never strand the session.
//!
//! Menu actions run on the tray's D-Bus thread and act on
//! the window through the egui context directly, which is
//! what wakes a hidden window back up; that is why this
//! backend's poll_actions always drains empty.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui;

use super::{tray_title, TrayAction, TrayBackend, TraySession};

/// The Linux tray backend: the ksni handle for title
/// updates and shutdown, plus the two hosting flags the
/// tray thread and the host monitor keep current.
pub(crate) struct LinuxTray {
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
    /// Stops the host monitor thread when the tray stops.
    monitor_stop: Arc<AtomicBool>,
}

impl LinuxTray {
    /// Starts the ksni service and its host monitor.
    /// Until the item's registration lands (the tray's
    /// watcher_online callback) and a host is registered
    /// with the watcher, the tray is not genuinely hosted
    /// and closes behave normally. Creation itself does
    /// not fail on this platform: a missing session bus
    /// reads as no host, the safe direction.
    pub(crate) fn new(
        ctx: &egui::Context,
        quit: Arc<AtomicBool>,
        session: &TraySession,
        unread: u32,
    ) -> Option<Self> {
        let live = Arc::new(AtomicBool::new(false));
        let host = Arc::new(AtomicBool::new(false));
        let monitor_stop = Arc::new(AtomicBool::new(false));
        spawn_host_monitor(
            host.clone(),
            session.clone(),
            quit.clone(),
            monitor_stop.clone(),
            ctx.clone(),
        );
        let state = TrayState {
            ctx: ctx.clone(),
            unread,
            quit,
            live: live.clone(),
            session: session.clone(),
        };
        let service = ksni::TrayService::new(state);
        let handle = service.handle();
        service.spawn();
        Some(Self { handle, live, host, monitor_stop })
    }
}

impl TrayBackend for LinuxTray {
    fn loses_hosting(&self) -> bool {
        true
    }

    fn hosted(&self) -> bool {
        genuinely_hosted(self.live.load(Ordering::Relaxed), self.host.load(Ordering::Relaxed))
    }

    fn set_unread(&mut self, unread: u32) {
        self.handle.update(|tray| tray.unread = unread);
    }

    fn poll_actions(&mut self) -> Vec<TrayAction> {
        // The ksni service thread acts on menu actions
        // directly through the egui context (see the
        // module docs); nothing is queued for the frame
        // step.
        Vec::new()
    }

    fn shutdown(&mut self) {
        self.monitor_stop.store(true, Ordering::Relaxed);
        self.handle.shutdown();
    }
}

/// The tray item's state, owned by the ksni service
/// thread.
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
    /// Shared with the app: the run's tray decision state.
    /// Showing the window clears its recorded hide: the
    /// hide it timed is over, one way or the other.
    session: TraySession,
}

impl TrayState {
    /// Shows the window again (the Open action, and a
    /// click on the tray icon itself).
    fn open(&self) {
        self.session.record_show();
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

impl ksni::Tray for TrayState {
    fn id(&self) -> String {
        "whatsheaven".to_owned()
    }

    fn title(&self) -> String {
        tray_title(self.unread)
    }

    fn icon_name(&self) -> String {
        // The themed icon the desktop integration installs
        // (desktop_install.rs), resolved by the tray host.
        "whatsheaven".to_owned()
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
                label: "Open WhatsHeaven".to_owned(),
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

/// Whether the tray is genuinely there to hide into: the
/// watcher accepted the item's registration AND a host is
/// registered with that watcher to display it. The tray
/// library's watcher callback proves only the first half:
/// it fires when the registration call answers, and never
/// looks at whether any host registered. A watcher with
/// no host displays nothing, so the conjunction is the
/// only honest liveness.
fn genuinely_hosted(watcher_live: bool, host_registered: bool) -> bool {
    watcher_live && host_registered
}

/// How often the host monitor re-reads the watcher's host
/// property. The close path reads the shared flag, never
/// the bus, so a wedged bus cannot stall a frame; the
/// worst case is a sub-second stale answer, and the
/// resurface paths (the monitor itself first, the frame
/// step's net behind it) cover a hide that lands inside
/// that gap.
const HOST_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether a session bus is plausibly there to talk to:
/// an explicit address, or the well-known socket under
/// the runtime directory every desktop session sets.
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
fn spawn_host_monitor(
    host: Arc<AtomicBool>,
    session: TraySession,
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
                if !registered && !quit.load(Ordering::Relaxed) && session.hidden() {
                    // The window is back on screen: the
                    // hide it may have been timing is over,
                    // so its record clears with the show.
                    session.record_show();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The liveness flag follows the tray library's
    /// watcher callbacks: registration raises it, the
    /// watcher going away drops it, and the callback keeps
    /// the service up (the true return) so a returning
    /// watcher can register the item again.
    #[test]
    fn watcher_callbacks_drive_the_liveness_flag() {
        let live = Arc::new(AtomicBool::new(false));
        let state = TrayState {
            ctx: egui::Context::default(),
            unread: 0,
            quit: Arc::new(AtomicBool::new(false)),
            live: live.clone(),
            session: TraySession::default(),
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
            "a host without the item's registration shows no WhatsHeaven icon"
        );
        assert!(!genuinely_hosted(false, false), "neither half, no tray");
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
            session: TraySession::default(),
        };
        let labels: Vec<String> = ksni::Tray::menu(&state)
            .into_iter()
            .filter_map(|item| match item {
                ksni::menu::MenuItem::Standard(item) => Some(item.label),
                _ => None,
            })
            .collect();
        assert_eq!(labels, ["Open WhatsHeaven", "Quit"]);
    }
}
