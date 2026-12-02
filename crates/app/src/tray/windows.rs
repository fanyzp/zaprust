//! Windows tray backend: a notification-area icon via
//! tray-icon, with the muda menu the crate re-exports.
//!
//! Behavior parity with the Linux ksni backend is the
//! spec: the menu is Open WhatsHeaven, separator, Quit; a
//! left click on the icon opens; the tooltip carries the
//! unread count through the shared tray_title formatter.
//! All hide decisions live in the shared core (mod.rs);
//! this module only owns the icon, the menu, and the
//! delivery of user actions to the frame step.
//!
//! Threading: tray-icon requires a running Win32 event
//! loop on the thread that creates the icon. eframe runs
//! the winit loop on the main thread and the frame step
//! runs there, so the backend is created lazily inside
//! the frame step, exactly where the Linux backend starts
//! its ksni service, and the TrayIcon (not Send) never
//! leaves that thread: it is stored in the runtime the
//! frame step owns.
//!
//! Waking a hidden window: while the window is hidden the
//! frame step may not run, so polling the event receivers
//! there could sleep through a menu click. The backend
//! therefore installs tray-icon's global event handlers
//! once: each handler pushes the action into the backend's
//! channel and requests a repaint on the egui context, the
//! same wake mechanism the Linux ksni thread and host
//! monitor use. The frame step drains the channel through
//! poll_actions.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui;

use super::{tray_title, TrayAction, TrayBackend};

/// Menu item ids, matched against muda MenuEvent ids. The
/// strings are internal routing keys, never displayed.
const MENU_ID_OPEN: &str = "whatsheaven.tray.open";
const MENU_ID_QUIT: &str = "whatsheaven.tray.quit";

/// The Windows tray backend: the tray icon itself plus
/// the channel its events arrive on.
pub(crate) struct WindowsTray {
    /// The notification-area icon. Dropping it removes
    /// the icon from the tray; it is held here for exactly
    /// the runtime's lifetime and touched only from the
    /// frame step's thread.
    icon: Option<tray_icon::TrayIcon>,
    /// Actions delivered by the global tray and menu event
    /// handlers (Open from a click or the menu, Quit from
    /// the menu).
    actions: Receiver<TrayAction>,
    /// The tooltip last pushed, so an unchanged count does
    /// not re-issue the update (the frame step already
    /// diffs the count; this guards the backend's own
    /// first push).
    last_tooltip: Option<String>,
}

/// The action senders the global handlers write to.
/// tray-icon's set_event_handler installs a process-global
/// callback, so the current backend registers its sender
/// here on creation and the handlers (installed once)
/// forward to whichever backend is live. One backend
/// exists at a time: the frame step owns it.
static ACTION_SINK: Mutex<Option<Sender<TrayAction>>> = Mutex::new(None);

/// Installs the process-global tray-icon and muda event
/// handlers exactly once. Each handler forwards the action
/// to the live backend's channel and wakes the egui
/// context the backend was created with, so a hidden
/// window's frame step runs and drains the channel.
fn install_event_handlers(ctx: egui::Context) {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(move || {
        let click_ctx = ctx.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
            let is_open_click = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if is_open_click {
                forward(TrayAction::Open);
                click_ctx.request_repaint();
            }
        }));
        tray_icon::menu::MenuEvent::set_event_handler(Some(Arc::new(
            move |event: tray_icon::menu::MenuEvent| {
                let action = if event.id() == MENU_ID_OPEN {
                    Some(TrayAction::Open)
                } else if event.id() == MENU_ID_QUIT {
                    Some(TrayAction::Quit)
                } else {
                    None
                };
                if let Some(action) = action {
                    forward(action);
                    ctx.request_repaint();
                }
            },
        )));
    });
}

/// Sends an action to the live backend, if one is
/// registered. Events that arrive with no backend (the
/// setting was just turned off) are dropped: there is no
/// tray to act from then.
fn forward(action: TrayAction) {
    if let Some(sink) = ACTION_SINK.lock().unwrap().as_ref() {
        let _ = sink.send(action);
    }
}

/// The tray icon image: the same bundled plate mark the
/// window icon uses (main.rs window_icon decodes the same
/// PNG for the viewport), decoded here through the image
/// crate the app already depends on, in the RGBA form
/// tray-icon consumes.
fn tray_icon_image() -> Option<tray_icon::Icon> {
    const BYTES: &[u8] = include_bytes!("../../../../packaging/icons/whatsheaven-plate-256.png");
    let image = image::load_from_memory(BYTES).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    tray_icon::Icon::from_rgba(image.into_raw(), width, height).ok()
}

impl WindowsTray {
    /// Creates the backend: builds the menu, registers
    /// the action sink, installs the global handlers, and
    /// creates the icon with the current tooltip. Returns
    /// None when the icon cannot be created (no shell to
    /// host it): the frame step then keeps no runtime and
    /// closes behave normally, the Windows analogue of the
    /// Linux tray never becoming genuinely hosted.
    pub(crate) fn new(ctx: &egui::Context, unread: u32) -> Option<Self> {
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};

        let (tx, rx) = std::sync::mpsc::channel::<TrayAction>();
        *ACTION_SINK.lock().unwrap() = Some(tx);
        install_event_handlers(ctx.clone());

        let open = MenuItem::with_id(MENU_ID_OPEN, "Open WhatsHeaven", true, None);
        let quit = MenuItem::with_id(MENU_ID_QUIT, "Quit", true, None);
        let menu = Menu::new();
        // Menu construction failure reads as no tray: the
        // same safe direction as every other liveness
        // failure in the tray design.
        menu.append(&open).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&quit).ok()?;

        let tooltip = tray_title(unread);
        let mut builder = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(&tooltip)
            .with_icon(tray_icon_image()?);
        // Left click shows the menu on Windows by default
        // in tray-icon; the Linux behavior is click opens,
        // menu on right click. Match Linux: a left click is
        // Open (the handler above), the menu stays on the
        // context click.
        builder = builder.with_menu_on_left_click(false);
        let icon = builder.build().ok()?;

        Some(Self { icon: Some(icon), actions: rx, last_tooltip: Some(tooltip) })
    }
}

impl TrayBackend for WindowsTray {
    /// Windows has one liveness fact: the icon was
    /// created. Explorer displays what Shell_NotifyIcon
    /// accepted, and when Explorer itself restarts,
    /// tray-icon re-registers the icon on TaskbarCreated,
    /// so the hosting the window hid into comes back on
    /// its own and no unhide rescue is needed or wanted.
    fn loses_hosting(&self) -> bool {
        false
    }

    fn hosted(&self) -> bool {
        self.icon.is_some()
    }

    fn set_unread(&mut self, unread: u32) {
        let tooltip = tray_title(unread);
        if self.last_tooltip.as_deref() != Some(tooltip.as_str()) {
            if let Some(icon) = &self.icon {
                // A failed tooltip update is cosmetic and
                // must never take the frame step down with
                // it.
                let _ = icon.set_tooltip(Some(&tooltip));
            }
            self.last_tooltip = Some(tooltip);
        }
    }

    fn poll_actions(&mut self) -> Vec<TrayAction> {
        let mut drained = Vec::new();
        while let Ok(action) = self.actions.try_recv() {
            drained.push(action);
        }
        drained
    }

    fn shutdown(&mut self) {
        // Dropping the TrayIcon removes it from the
        // notification area. The sink is cleared so late
        // events forward nowhere.
        self.icon = None;
        *ACTION_SINK.lock().unwrap() = None;
    }
}

impl Drop for WindowsTray {
    fn drop(&mut self) {
        self.shutdown();
    }
}
