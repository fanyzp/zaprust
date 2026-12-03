//! macOS tray backend: a status item via tray-icon, with
//! the muda menu the crate re-exports.
//!
//! Behavior parity with the Linux ksni backend is the
//! spec: the menu is Open WhatsHeaven, separator, Quit; a
//! click on the status item opens; the unread count rides
//! in the status item's title (macOS has no badge on a
//! status item, so the count is text beside the icon) and
//! the tooltip carries the full form through the shared
//! tray_title formatter. All hide decisions live in the
//! shared core (mod.rs); this module only owns the item,
//! the menu, and the delivery of user actions to the
//! frame step.
//!
//! Close behavior on macOS is the recorded platform
//! decision: setting-gated keep-in-tray. With the setting
//! on, a window close hides to the status item (the
//! shared core decides, with the hide-verify latch);
//! Cmd+Q raises the shared quit flag, so its close is
//! always a real close; with the setting off, a close
//! quits. eframe's single window cannot be destroyed and
//! recreated from the Dock, so true macOS
//! close-destroys-the-window semantics are structurally
//! unavailable; hide-to-tray under the explicit setting
//! is the closest honest behavior, and it keeps parity
//! with the other platforms.
//!
//! Threading: tray-icon's macOS backend requires the
//! item to be created on the main thread with the app's
//! event loop running. eframe runs the winit loop on the
//! main thread and the frame step runs there, so the
//! backend is created lazily inside the frame step,
//! exactly where the other backends start, and the
//! TrayIcon (not Send) never leaves that thread: it is
//! stored in the runtime the frame step owns.
//!
//! Waking a hidden window: while the window is hidden
//! the frame step may not run, so polling the event
//! receivers there could sleep through a menu click. The
//! backend therefore installs tray-icon's global event
//! handlers once: each handler pushes the action into
//! the backend's channel and requests a repaint on the
//! egui context, the same wake mechanism the other
//! backends use. The frame step drains the channel
//! through poll_actions.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;

use eframe::egui;

use super::{tray_title, TrayAction, TrayBackend};

/// Menu item ids, matched against muda MenuEvent ids. The
/// strings are internal routing keys, never displayed.
const MENU_ID_OPEN: &str = "whatsheaven.tray.open";
const MENU_ID_QUIT: &str = "whatsheaven.tray.quit";

/// The macOS tray backend: the status item itself plus
/// the channel its events arrive on.
pub(crate) struct MacTray {
    /// The status item. Dropping it removes the item from
    /// the menu bar; it is held here for exactly the
    /// runtime's lifetime and touched only from the frame
    /// step's thread. None after shutdown: hosted() reads
    /// this field, so a close can only hide into a tray
    /// whose item actually exists.
    icon: Option<tray_icon::TrayIcon>,
    /// Actions delivered by the global tray and menu event
    /// handlers (Open from a click or the menu, Quit from
    /// the menu).
    actions: Receiver<TrayAction>,
    /// The title and tooltip last pushed, so an unchanged
    /// count does not re-issue the updates (the frame step
    /// already diffs the count; this guards the backend's
    /// own first push).
    last_title: Option<Option<String>>,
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
        tray_icon::menu::MenuEvent::set_event_handler(Some(std::sync::Arc::new(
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

/// The status item image: the same bundled plate mark the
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

impl MacTray {
    /// Creates the backend: builds the menu, registers
    /// the action sink, installs the global handlers, and
    /// creates the status item with the current tooltip
    /// and title. Returns None when the item cannot be
    /// created (no GUI session, icon decode failure): the
    /// frame step then keeps no runtime and closes behave
    /// normally, the macOS analogue of the Linux tray
    /// never becoming genuinely hosted. Creation success
    /// is the genuine-hosting proof on this platform: a
    /// status item either exists on the menu bar or the
    /// builder failed, and hosted() reads exactly that.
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
        let title = title_for(unread);
        let mut builder = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(&tooltip)
            .with_icon(tray_icon_image()?);
        if let Some(title) = &title {
            builder = builder.with_title(title);
        }
        let icon = builder.build().ok()?;

        Some(Self {
            icon: Some(icon),
            actions: rx,
            last_title: Some(title),
            last_tooltip: Some(tooltip),
        })
    }
}

/// The status item title for a given unread count: the
/// count alone beside the icon, or no title at zero. The
/// tooltip carries the full tray_title form; the title is
/// the glanceable badge macOS status items have instead
/// of a count bubble.
fn title_for(unread: u32) -> Option<String> {
    if unread > 0 {
        Some(unread.to_string())
    } else {
        None
    }
}

impl TrayBackend for MacTray {
    /// macOS has one liveness fact: the status item was
    /// created and has not been dropped. The menu bar
    /// does not withdraw an item the app still owns, so
    /// the hosting a window hid into cannot disappear
    /// under it the way a Linux StatusNotifierHost can go
    /// away, and no unhide rescue is needed or wanted.
    fn loses_hosting(&self) -> bool {
        false
    }

    /// The real hosting state, read by the shared close
    /// decision: a close hides only while the status item
    /// actually exists.
    fn hosted(&self) -> bool {
        self.icon.is_some()
    }

    fn set_unread(&mut self, unread: u32) {
        let title = title_for(unread);
        let tooltip = tray_title(unread);
        if let Some(icon) = &self.icon {
            if self.last_title.as_ref() != Some(&title) {
                // A failed title update is cosmetic and
                // must never take the frame step down with
                // it.
                let _ = icon.set_title(title.as_deref());
                self.last_title = Some(title);
            }
            if self.last_tooltip.as_deref() != Some(tooltip.as_str()) {
                let _ = icon.set_tooltip(Some(&tooltip));
                self.last_tooltip = Some(tooltip);
            }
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
        // Dropping the TrayIcon removes the status item
        // from the menu bar. The sink is cleared so late
        // events forward nowhere.
        self.icon = None;
        *ACTION_SINK.lock().unwrap() = None;
    }
}

impl Drop for MacTray {
    fn drop(&mut self) {
        self.shutdown();
    }
}
