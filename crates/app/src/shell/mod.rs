//! App shell: the root frame dispatch, the navigation rail, and the
//! collapsed-sidebar strip.

use crate::state::{effective_pixels_per_point, layout_mode_for_content, App, LayoutMode, Screen};
use crate::theme::{apply_visuals, rgb};
use eframe::egui::{self};

mod layout;
mod rail;
mod router;
mod titlebar;
mod viewer;

pub(crate) use layout::panel_key_str;
use titlebar::TITLEBAR_H;
pub(crate) use viewer::{video_size, VIEWER_TEXT, VIEWER_TEXT_SECONDARY};

/// How long the session-restore gate may hold the first paint
/// before it yields to the connect flow. A
/// healthy restore links in seconds; the bound exists only so
/// a wedged restore (no outcome event at all) can never trap
/// the user behind the spinner.
const RESTORE_GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

impl eframe::App for App {
    /// The hidden-window entry point: while the window is
    /// hidden (residing in the tray), eframe runs no egui
    /// pass, so ui is never called; logic is called
    /// instead whenever a repaint is requested, which is
    /// exactly what the tray backends' event handlers do
    /// when the user picks Open or Quit. Draining the tray
    /// actions here is what makes a hidden window answer
    /// its tray at all. Logic also runs before every ui
    /// call; the drain is idempotent (the frame step finds
    /// the channel already empty), so running it on both
    /// paths changes nothing while the window is shown.
    /// Deep links drain here for the same reason: a link
    /// queued by the macOS handler, a file the second
    /// process left in the inbox, and a parked cold-start
    /// link all wait for a frame that never comes while
    /// the window is hidden. The wakes that reach this pass
    /// are the macOS handler's repaint callback and the
    /// inbox watcher's repaint request; without one of
    /// them the pass never runs while hidden. This is the
    /// frame's only link drain: logic runs before every ui
    /// call, so a visible window takes its links here too,
    /// and the per-frame inbox budget is spent exactly once
    /// instead of once per pass.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_tray_actions(ctx);
        crate::deep_link::poll_link_inbox(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let _frame_guard = crate::profiling::FrameGuard::new();
        #[cfg(feature = "profiling")]
        puffin::profile_scope!("frame_ui");
        let ctx = ui.ctx().clone();
        // The titlebar and the resize borders come first, so
        // they exist in every shell state below, including
        // the early returns (lock screen, restore gate,
        // connect screen): a frameless window that cannot be
        // dragged or closed by mouse on exactly those screens
        // would trap the user.
        self.draw_titlebar(ui);
        self.paint_resize_borders(&ctx);
        self.step_restore_gate();
        self.step_theme_fade(&ctx);
        apply_visuals(&ctx, self.shell.tokens);
        // The shared wash helpers read the Motion setting from
        // the frame (they are free functions without App access).
        crate::anim::publish_motion(&ctx, self.settings.motion);
        // The layout mode follows the window size in the
        // points the width budget spends: below the breakpoint
        // the panes take turns (single-pane), above it they
        // share the width (two-pane), and a portrait
        // single-pane window takes the native phone
        // arrangement (portrait). The content rect is in
        // points rendered under the mode in effect, whose
        // density factor the helper scales by to recover the
        // budget-space size: the density applied below can
        // then never move the breakpoint, and a window on a
        // scaled display whose points fall below the
        // breakpoint goes single-pane instead of crushing both
        // panes. Refreshed every frame so a resize switches
        // behavior immediately. `single_pane` stays true in
        // portrait mode: every "not two-pane" behavior (pane
        // swapping, the back chevron, the full-width profile
        // dock) applies there too.
        let density_now = if self.shell.portrait {
            LayoutMode::Portrait.density_factor()
        } else if self.shell.single_pane {
            LayoutMode::SinglePane.density_factor()
        } else {
            LayoutMode::TwoPane.density_factor()
        };
        let mode = layout_mode_for_content(ctx.content_rect().size(), density_now);
        self.shell.single_pane = mode != LayoutMode::TwoPane;
        self.shell.portrait = mode == LayoutMode::Portrait;
        // The render scale: the user's font-size preference
        // composed with the mode's density factor (1.0 in
        // every mode, so text size never depends on the mode;
        // see state.rs), applied as egui's zoom factor so it
        // composes OVER the platform's native pixels-per-point
        // instead of replacing it (setting the absolute
        // pixels-per-point discarded the display's own scaling,
        // so a fractionally scaled desktop rendered at 1.0 and
        // everything read too small).
        ctx.set_zoom_factor(effective_pixels_per_point(self.settings.zoom_percent, mode));
        self.poll_backend(&ctx);
        self.poll_workers(&ctx);
        // Deep links are drained by logic, which ran before
        // this pass: polling here too would spend the frame's
        // inbox budget a second time.
        // The device color-emoji font loads lazily behind the
        // first frames: this starts its read on
        // a worker and registers the face when the bytes land.
        crate::emoji_font::poll_lazy_install(&ctx);
        self.poll_update(&ctx);
        self.drain_os_notifications(&ctx);
        // Window visibility, checked once per frame:
        // a hidden window skips the expiry sweep (nothing it
        // removes is visible, and the sweep's own cadence
        // catches up on the first visible frame), records the
        // answer for the backend wake hook, and coalesces its
        // repaints into a slow cadence instead of letting
        // every timed wake paint a frame nobody sees. An
        // unknown answer counts as visible, so platforms that
        // do not report occlusion behave exactly as before.
        let window_visible = crate::chat_list::window_visible(&ctx);
        crate::live::note_window_visibility(window_visible);
        if window_visible {
            self.tick_expiry();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
        }

        // The locked folder's session unlock lasts only while
        // the Locked screen is on screen: any frame spent
        // elsewhere re-locks the gate. A locked chat left open
        // in the conversation pane closes with the gate: its
        // content is what the code protects, so it must not
        // outlive the unlock that revealed it. (Archived chats
        // deliberately do not do this; a locked chat is a
        // privacy boundary, not a filing state.)
        if self.shell.screen != Screen::Locked && self.session.folder_unlocked {
            self.session.folder_unlocked = false;
            if self.chatlist.chats.iter().any(|c| c.id == self.chatlist.selected_chat && c.locked) {
                self.shell.conversation_open = false;
            }
        }
        // The app lock: the polls above keep the session live,
        // but the window shows only the lock screen until the
        // code passes. No shortcut acts, no tray close
        // intercepts, and nothing of the account paints.
        if self.session.app_locked_now {
            self.draw_lock_screen(ui);
            return;
        }
        self.handle_shortcuts(&ctx);
        self.tray_frame(&ctx);

        if self.shell.debug.mode {
            self.draw_debug_banner(ui);
        }
        if self.session.restore_gate.is_some() {
            // The restore gate holds the paint: the restoring
            // spinner is the whole frame until the gate yields
            // (see step_restore_gate).
            self.draw_restoring(ui);
            return;
        }
        if self.shell.screen == Screen::Connect {
            self.draw_connect(ui);
            let mut banners = self.banners_ui(ui);
            self.draw_banners_on_connect(&mut banners);
            // The house confirmation modal must be reachable
            // here too: the connect screen's start-fresh action
            // parks its confirmation in it.
            self.draw_ui_confirm(&ctx);
            return;
        }
        if self.shell.portrait {
            // No rail in the phone arrangement: the bottom
            // navigation bar takes its place. The bar is drawn
            // as an overlay after the screens, so portrait has
            // no rail here and the screens render full-width.
            // Every other mode keeps the rail, single-pane
            // included: below the phone shape the rail stays
            // the navigation, beside the one pane on screen.
        } else {
            self.draw_rail(ui);
        }
        if self.shell.screen.is_list_screen() {
            // The secondary screens swap the chat list for their
            // own left panel (Starred, Calls, the Communities
            // overview); the conversation on the right stays in
            // place either way (the owner's left-panel rule).
            // In single-pane mode only one of the two is drawn:
            // the list, or the open conversation (or community
            // home) over it, never both squeezed side by side.
            let show_list = !self.shell.single_pane || !self.content_visible();
            let show_content = !self.shell.single_pane || self.content_visible();
            if show_list {
                match self.shell.screen {
                    Screen::Starred => self.draw_starred_panel(ui),
                    Screen::Labels => self.draw_labels_panel(ui),
                    Screen::Calls => self.draw_calls_panel(ui),
                    Screen::Channels => self.draw_channels_panel(ui),
                    Screen::Communities => self.draw_communities_panel(ui),
                    _ if self.panels.new_chat.open => self.draw_new_chat_panel(ui),
                    _ => self.draw_chat_list(ui),
                }
            }
            if show_content {
                self.draw_content(ui);
            }
            if self.portrait_fab_visible() {
                self.draw_new_chat_fab(ui);
            }
            if self.portrait_calls_fab_visible() {
                self.draw_calls_fab(ui);
            }
        } else if self.shell.screen == Screen::Updates {
            self.draw_updates(ui);
            if self.portrait_updates_fab_visible() {
                self.draw_updates_fab(ui);
            }
        } else if self.shell.screen == Screen::Settings {
            // Settings lives in the left panel in both layouts:
            // the menu list, with a picked row's page drilled
            // into the same panel; single-pane shows the same
            // two steps full-width, one at a time (see
            // draw_settings).
            self.draw_settings(ui);
        } else if self.shell.screen == Screen::Debug {
            self.draw_simple_list_panel(ui, "Debug");
            self.draw_debug_screen(ui);
        }
        // The bottom navigation bar overlays the finished screens.
        if self.bottom_nav_visible() {
            self.draw_bottom_nav(ui);
        }
        self.paint_screen_fade(&ctx);
        // The account surfaces paint the signed-in user's photo
        // from the same state the profile editor maintains; keep
        // its texture current even while the editor is closed.
        let profile_mode = self.my_profile_mode();
        crate::profile::my_profile_sync_photo(&ctx, &mut self.panels.my_profile, profile_mode);
        self.draw_account_menu(ui);
        self.draw_label_picker(&ctx);
        self.draw_settings_dialogs(&ctx);
        self.draw_order_dialog(&ctx);
        self.draw_status_composer(&ctx);
        self.draw_status_viewer(&ctx);
        self.draw_photo_viewer(ui);
        self.draw_photo_editor(&ctx);
        self.draw_media_hub(ui);
        self.draw_call_overlay(&ctx);
        self.draw_invite_picker(&ctx);
        self.draw_link_dialogs(&ctx);
        let mut banners = self.banners_ui(ui);
        self.draw_banners(&mut banners);
        // The lock code prompt rides above every screen: the
        // folder gate is raised from the chat list, where no
        // conversation popup pass runs.
        self.draw_code_prompt(&ctx);
    }
}

impl App {
    /// The settings-family modal dialogs (the keyboard
    /// shortcuts dialog and the theme chooser), drawn over
    /// the finished screens like every other modal.
    fn draw_settings_dialogs(&mut self, ctx: &egui::Context) {
        self.draw_shortcuts_dialog(ctx);
        self.draw_theme_dialog(ctx);
    }

    /// The Ui the banner pass draws into: the
    /// notice strip positions itself from the Ui's top edge,
    /// and with the custom titlebar that edge must be the
    /// titlebar's bottom, not the window's, so the strip
    /// stacks below the bar instead of painting over it.
    fn banners_ui(&self, ui: &mut egui::Ui) -> egui::Ui {
        let rect = ui.max_rect();
        let offset =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + TITLEBAR_H), rect.max);
        ui.new_child(egui::UiBuilder::new().max_rect(offset))
    }
}

impl App {
    /// Advances the session-restore gate: the
    /// gate yields the moment the restore's outcome is known,
    /// and the bounded timeout yields it anyway, so the spinner
    /// can never trap the user. The outcomes are the session's
    /// own: linked (the Connected event also moves the screen
    /// to Chats), logged out, banned, failed or crashed (the
    /// connect flow presents each), a pairing outcome (a QR or
    /// pairing code on screen means the stored session is dead
    /// and the user must be able to scan before the code
    /// expires), a lost connection (the connect screen owns the
    /// reconnect status), a start failure recorded before a
    /// session existed (the connect screen owns it), the
    /// session ending, or anything else having moved the
    /// screen off Connect already.
    fn step_restore_gate(&mut self) {
        let Some(started) = self.session.restore_gate else {
            return;
        };
        let yielded = self.session.live_start_error.is_some()
            || self.shell.screen != Screen::Connect
            || self.session.live.is_none()
            || self.session.live.as_ref().is_some_and(|session| {
                session.status.is_linked()
                    || matches!(
                        session.status,
                        crate::live::LinkStatus::LoggedOut
                            | crate::live::LinkStatus::Banned(_)
                            | crate::live::LinkStatus::Failed(_)
                            | crate::live::LinkStatus::Crashed(_)
                            | crate::live::LinkStatus::WaitingQr
                            | crate::live::LinkStatus::CodeReady
                            | crate::live::LinkStatus::Lost(_)
                    )
            })
            || started.elapsed() > RESTORE_GATE_TIMEOUT;
        if yielded {
            self.session.restore_gate = None;
            crate::profiling::mark("session_restored");
        }
    }
}

impl App {
    /// The session-restore view: while a
    /// stored session restores, the first paint is this and
    /// only this: the shared spinner at the viewer size (design
    /// standard section 14's loading language) on the plain app
    /// background. No pairing composition, no QR, no chat-list
    /// skeleton: this device linked before, and the screen says
    /// nothing until the backend's outcome is known.
    fn draw_restoring(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                ui.centered_and_justified(|ui| {
                    crate::widgets::spinner(ui, 28.0);
                });
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Args;

    /// A demo-mode app with popup motion off, at the default
    /// window size the real binary opens with (1180x760, so the
    /// shell is in its two-pane arrangement with the rail).
    fn shell_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        // The fixture builds against a throwaway data home,
        // never the machine's real profile: the demo
        // constructor keeps App::new from starting a live
        // session at all, and the backend's data-dir
        // override points every data-dir read or write the
        // constructor still makes (settings, crash state)
        // at a temp directory instead of the user's own, on
        // every platform and without mutating the process
        // environment.
        let temp_home = std::env::temp_dir().join("whatsheaven-shell-test-home");
        let _ = std::fs::create_dir_all(&temp_home);
        backend::set_data_dir_override(Some(temp_home));
        let mut app = App::new(Args::for_test(), ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.screen = crate::state::Screen::Chats;
        app.settings.motion = crate::motion::MotionSetting::Off;
        app.shell.account_menu_open = false;
        app
    }

    /// One real frame through the shell's root draw entry
    /// (`eframe::App::ui`), with synthetic input.
    fn run_frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>, time: f64) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1180.0, 760.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut frame = eframe::Frame::_new_kittest();
            <App as eframe::App>::ui(app, ui, &mut frame);
        });
        out.textures_delta.clear();
    }

    fn run_empty(app: &mut App, ctx: &egui::Context, frames: usize, time: &mut f64) {
        for _ in 0..frames {
            *time += 0.05;
            run_frame(app, ctx, Vec::new(), *time);
        }
    }

    /// A full click (move, press in one frame, release in the
    /// next) at `at`, the same split the context-menu tests use:
    /// egui reports `clicked()` on the release frame.
    fn click_at(app: &mut App, ctx: &egui::Context, at: egui::Pos2, time: &mut f64) {
        *time += 0.05;
        run_frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            *time,
        );
        *time += 0.05;
        run_frame(
            app,
            ctx,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            *time,
        );
    }

    /// Clicks the rail avatar for real and returns the avatar
    /// position the rail recorded.
    fn click_avatar(app: &mut App, ctx: &egui::Context, time: &mut f64) -> egui::Pos2 {
        run_empty(app, ctx, 3, time);
        let avatar = app.shell.profile_anchor.expect("the rail records the avatar centre");
        click_at(app, ctx, avatar, time);
        avatar
    }

    /// Opens the account menu in the state its remaining door
    /// leaves it in: the Settings home's profile header sets
    /// the open flag (with the opening frame recorded; here the
    /// marker is cleared so the dismissal checks below read
    /// the test's clicks, not an opening one).
    fn open_account_menu(app: &mut App, ctx: &egui::Context, time: &mut f64) {
        app.shell.account_menu_open = true;
        app.shell.account_menu_open_frame = None;
        run_empty(app, ctx, 2, time);
        assert!(app.shell.account_menu_open, "precondition: the menu is open");
    }

    /// The rail avatar is the Settings door, the reference
    /// client's pattern: the click lands on the Settings
    /// screen, and no account menu opens with it (the menu's
    /// door is the Settings home's profile header).
    #[test]
    fn avatar_click_opens_settings_not_the_account_menu() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        click_avatar(&mut app, &ctx, &mut time);
        assert_eq!(app.shell.screen, Screen::Settings, "the avatar click opens Settings");
        assert!(!app.shell.account_menu_open, "the account menu does not open");
        run_empty(&mut app, &ctx, 3, &mut time);
        assert_eq!(app.shell.screen, Screen::Settings, "Settings stays up on later frames");
        assert!(!app.shell.account_menu_open, "the account menu stays closed");
    }

    /// A genuine outside click (well away from the centred
    /// modal) still dismisses the account menu.
    #[test]
    fn outside_click_closes_the_account_menu() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        open_account_menu(&mut app, &ctx, &mut time);
        click_at(&mut app, &ctx, egui::pos2(1000.0, 650.0), &mut time);
        assert!(!app.shell.account_menu_open, "an outside click closes the account menu");
    }

    /// Escape still dismisses the menu.
    #[test]
    fn escape_closes_the_account_menu() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        open_account_menu(&mut app, &ctx, &mut time);
        time += 0.05;
        run_frame(
            &mut app,
            &ctx,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            time,
        );
        assert!(!app.shell.account_menu_open, "Escape closes the account menu");
    }

    /// On a filtered destination the conversation pane shows
    /// the placeholder while the selection is outside the
    /// filter: frames run, the selection is never moved, and a
    /// member selection takes the conversation back.
    #[test]
    fn filtered_screen_keeps_a_foreign_selection_untouched() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        // The membership assertions below are about the demo
        // dataset (chat 1 a group, chat 5 a channel); the shell
        // fixture's own chat list depends on the machine's data
        // dir, so load the dataset explicitly.
        app.chatlist.chats = core::model::demo_chats();
        app.shell.screen = Screen::Channels;
        app.chatlist.filter = core::filter::ChatFilter::Channels;
        // The shell app starts on chat 1, a group: foreign here.
        assert_eq!(app.chatlist.selected_chat, 1);
        assert!(!app.selection_in_current_filter());
        let mut time = 0.0;
        run_empty(&mut app, &ctx, 3, &mut time);
        assert_eq!(app.chatlist.selected_chat, 1, "the placeholder never moves the selection");
        app.chatlist.selected_chat = 5;
        assert!(app.selection_in_current_filter(), "chat 5 is a channel");
        run_empty(&mut app, &ctx, 3, &mut time);
        assert_eq!(app.chatlist.selected_chat, 5);
    }

    /// A second avatar click is no toggle: Settings simply
    /// stays open and the account menu never appears.
    #[test]
    fn avatar_click_again_keeps_settings_open() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        let avatar = click_avatar(&mut app, &ctx, &mut time);
        assert_eq!(app.shell.screen, Screen::Settings, "precondition: Settings is open");
        click_at(&mut app, &ctx, avatar, &mut time);
        assert_eq!(app.shell.screen, Screen::Settings, "a second avatar click keeps Settings open");
        assert!(!app.shell.account_menu_open, "the account menu never opens");
    }

    /// A link the second process left in the inbox drains from
    /// the hidden-window pass (`logic`), not only from a visible
    /// frame: the file is gone after one logic call. The file
    /// assertion is the load-bearing one: a parallel shell
    /// test's frame could consume the file first, which still
    /// leaves it gone.
    #[test]
    fn logic_drains_a_forwarded_link_while_hidden() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let home = std::env::temp_dir().join("whatsheaven-shell-test-home");
        let _ = std::fs::remove_dir_all(crate::deep_link::inbox_dir(&home));
        assert!(crate::deep_link::forward_link(
            &home,
            "whatsheaven://chat/6281234567890@s.whatsapp.net"
        ));
        let mut frame = eframe::Frame::_new_kittest();
        <App as eframe::App>::logic(&mut app, &ctx, &mut frame);
        assert!(
            crate::deep_link::inbox_dir(&home)
                .read_dir()
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true),
            "the logic pass consumed the inbox file"
        );
    }

    /// A parked link retries from the hidden-window pass too:
    /// the slot is empty after one logic call, and the demo
    /// notice answers the link instead of dropping it.
    #[test]
    fn logic_retries_the_parked_link() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        app.services.pending_link =
            Some("whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned());
        let mut frame = eframe::Frame::_new_kittest();
        <App as eframe::App>::logic(&mut app, &ctx, &mut frame);
        assert!(app.services.pending_link.is_none(), "the logic pass took the parked link");
        assert!(app.shell.notice.is_some(), "the link is answered, not dropped");
    }

    /// The inbox watcher wakes the app for a forwarded link:
    /// with the watcher registered on a settled context, a
    /// link written into the data dir's inbox requests a
    /// repaint without any frame running, which is what lets
    /// the hidden-window pass take it. The context is settled
    /// first (egui's own initial repaint requests run out), so
    /// the flag afterwards can only come from the watcher. The
    /// registration is re-pinned each round: another test's
    /// `App::new` may have refreshed the watcher to its own
    /// context.
    #[test]
    fn inbox_watcher_wakes_the_app_for_a_forwarded_link() {
        let ctx = egui::Context::default();
        for _ in 0..10 {
            if !ctx.has_requested_repaint() {
                break;
            }
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(!ctx.has_requested_repaint(), "the settled context starts quiet");
        let mut woken = false;
        for _ in 0..20 {
            crate::deep_link::start_inbox_watcher(&ctx);
            let home = backend::data_dir();
            if !crate::deep_link::inbox_has_files(&home) {
                let _ = crate::deep_link::forward_link(
                    &home,
                    "whatsheaven://chat/6281234567890@s.whatsapp.net",
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            if ctx.has_requested_repaint() {
                woken = true;
                break;
            }
        }
        crate::deep_link::discard_link_inbox(&backend::data_dir());
        assert!(woken, "the watcher wakes the app for a forwarded link");
    }

    /// The hidden-window pass and the visible pass share one
    /// frame's inbox budget: logic drains eight files, the
    /// visible pass in the same frame takes nothing more, and
    /// the next frame's logic pass takes the rest, so a
    /// visible window never processes sixteen files per frame.
    /// The data-dir override is process-wide and last-wins, so
    /// a try redirected by a parallel fixture is retried with
    /// the override re-pinned, never trusted.
    #[test]
    fn logic_and_ui_share_one_inbox_budget_per_frame() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let home = std::env::temp_dir().join("whatsheaven-shell-budget-test-home");
        let _ = std::fs::create_dir_all(&home);
        let count = |home: &std::path::Path| {
            std::fs::read_dir(crate::deep_link::inbox_dir(home))
                .map(|entries| entries.count())
                .unwrap_or(0)
        };
        let mut time = 0.0;
        let mut held = false;
        for _ in 0..10 {
            backend::set_data_dir_override(Some(home.clone()));
            let inbox = crate::deep_link::inbox_dir(&home);
            let _ = std::fs::remove_dir_all(&inbox);
            std::fs::create_dir_all(&inbox).expect("inbox dir");
            for i in 0..12 {
                std::fs::write(
                    inbox.join(format!("link-{i:02}.link")),
                    "whatsheaven://chat/6281234567890@s.whatsapp.net",
                )
                .expect("write a link file");
            }
            let mut frame = eframe::Frame::_new_kittest();
            <App as eframe::App>::logic(&mut app, &ctx, &mut frame);
            if count(&home) != 4 {
                continue;
            }
            run_frame(&mut app, &ctx, Vec::new(), time);
            time += 0.05;
            if count(&home) != 4 {
                continue;
            }
            <App as eframe::App>::logic(&mut app, &ctx, &mut frame);
            if count(&home) != 0 {
                continue;
            }
            held = true;
            break;
        }
        assert!(held, "the frame budget is shared between logic and ui within ten tries");
        let _ = std::fs::remove_dir_all(crate::deep_link::inbox_dir(&home));
    }
}
