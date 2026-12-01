//! App shell: the root frame dispatch, the navigation rail, and the
//! collapsed-sidebar strip.

use crate::state::{
    effective_list_width, effective_pixels_per_point, layout_mode_for_content, App, LayoutMode,
    Screen, RAIL_WIDTH,
};
use crate::theme::{apply_visuals, rgb, SP_1, SP_2, SP_2_5, SP_4, TEXT_DISPLAY};
use crate::widgets::rail_button;
use core::filter::total_unread;
use eframe::egui::{self, Align, Layout, Margin, RichText, Sense, Vec2};

/// How long the session-restore gate may hold the first paint
/// before it yields to the connect flow. A
/// healthy restore links in seconds; the bound exists only so
/// a wedged restore (no outcome event at all) can never trap
/// the user behind the spinner.
const RESTORE_GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The custom titlebar's height: the window
/// is frameless (`with_decorations(false)` in main.rs), so
/// the app paints this strip itself at the top of every
/// shell state, with the brand, the drag surface and the
/// window controls.
pub(crate) const TITLEBAR_H: f32 = 36.0;

/// The bundled plate mark the titlebar paints beside the
/// title, the same PNG the OS window icon uses.
const TITLEBAR_ICON_BYTES: &[u8] =
    include_bytes!("../../../packaging/icons/whatshaven-plate-256.png");

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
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
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::B)) {
            self.sidebar_collapsed = !self.sidebar_collapsed;
        }
        self.step_theme_fade(&ctx);
        apply_visuals(&ctx, self.tokens);
        // The shared wash helpers read the Motion setting from
        // the frame (they are free functions without App access).
        crate::anim::publish_motion(&ctx, self.motion);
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
        let density_now = if self.portrait {
            LayoutMode::Portrait.density_factor()
        } else if self.single_pane {
            LayoutMode::SinglePane.density_factor()
        } else {
            LayoutMode::TwoPane.density_factor()
        };
        let mode = layout_mode_for_content(ctx.content_rect().size(), density_now);
        self.single_pane = mode != LayoutMode::TwoPane;
        self.portrait = mode == LayoutMode::Portrait;
        // The render scale: the user's font-size preference
        // composed with the mode's automatic density factor
        // (the small modes step down a touch; see state.rs),
        // applied as egui's zoom factor so it composes OVER
        // the platform's native pixels-per-point instead of
        // replacing it (setting the absolute
        // pixels-per-point discarded the display's own scaling,
        // so a fractionally scaled desktop rendered at 1.0 and
        // everything read too small).
        ctx.set_zoom_factor(effective_pixels_per_point(self.zoom_percent, mode));
        self.poll_backend(&ctx);
        self.poll_workers(&ctx);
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
        if self.screen != Screen::Locked && self.folder_unlocked {
            self.folder_unlocked = false;
            if self.chats.iter().any(|c| c.id == self.selected_chat && c.locked) {
                self.conversation_open = false;
            }
        }
        // The app lock: the polls above keep the session live,
        // but the window shows only the lock screen until the
        // code passes. No shortcut acts, no tray close
        // intercepts, and nothing of the account paints.
        if self.app_locked_now {
            self.draw_lock_screen(ui);
            return;
        }
        self.handle_shortcuts(&ctx);
        self.tray_frame(&ctx);

        if self.debug.mode {
            self.draw_debug_banner(ui);
        }
        if self.restore_gate.is_some() {
            // The restore gate holds the paint: the restoring
            // spinner is the whole frame until the gate yields
            // (see step_restore_gate).
            self.draw_restoring(ui);
            return;
        }
        if self.screen == Screen::Connect {
            self.draw_connect(ui);
            let mut banners = self.banners_ui(ui);
            self.draw_banners_on_connect(&mut banners);
            // The house confirmation modal must be reachable
            // here too: the connect screen's start-fresh action
            // parks its confirmation in it.
            self.draw_ui_confirm(&ctx);
            return;
        }
        if self.single_pane {
            // No rail in single-pane mode: the bottom
            // navigation bar takes its place. The bar is drawn
            // as an overlay after the screens, so single-pane
            // has no rail here and the screens render
            // full-width.
        } else {
            self.draw_rail(ui);
            if self.sidebar_collapsed && self.screen.is_list_screen() {
                self.draw_collapsed_strip(ui);
                self.draw_content(ui);
                self.paint_screen_fade(&ctx);
                return;
            }
        }
        // The two-pane splitter rides the list panel's edge;
        // it resolves before the panes so a drag moves the
        // split in the same frame (it self-guards to the
        // modes and screens that show the panel).
        self.draw_list_splitter(ui);
        if self.screen.is_list_screen() {
            // The secondary screens swap the chat list for their
            // own left panel (Starred, Calls, the Communities
            // overview); the conversation on the right stays in
            // place either way (the owner's left-panel rule).
            // In single-pane mode only one of the two is drawn:
            // the list, or the open conversation (or community
            // home) over it, never both squeezed side by side.
            let show_list = !self.single_pane || !self.content_visible();
            let show_content = !self.single_pane || self.content_visible();
            if show_list {
                match self.screen {
                    Screen::Starred => self.draw_starred_panel(ui),
                    Screen::Labels => self.draw_labels_panel(ui),
                    Screen::Calls => self.draw_calls_panel(ui),
                    Screen::Channels => self.draw_channels_panel(ui),
                    Screen::Communities => self.draw_communities_panel(ui),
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
        } else if self.screen == Screen::Updates {
            self.draw_updates(ui);
        } else if self.screen == Screen::Settings {
            // Settings fills the content area: nav and page side
            // by side in two-pane mode, one at a time in
            // single-pane mode (see draw_settings).
            self.draw_settings(ui);
        } else if self.screen == Screen::Debug {
            self.draw_simple_list_panel(ui, "Debug");
            self.draw_debug_screen(ui);
        }
        // The bottom navigation bar overlays the finished screens.
        if self.bottom_nav_visible() {
            self.draw_bottom_nav(ui);
        }
        self.paint_screen_fade(&ctx);
        // The account surfaces (menu header, rail button) paint
        // the signed-in user's photo from the same state the
        // profile editor maintains; keep its texture current
        // even while the editor is closed.
        let profile_mode = self.my_profile_mode();
        crate::profile::my_profile_sync_photo(&ctx, &mut self.my_profile, profile_mode);
        self.draw_account_menu(ui);
        self.draw_label_picker(&ctx);
        self.draw_order_dialog(&ctx);
        self.draw_my_profile(&ctx);
        self.draw_status_composer(&ctx);
        self.draw_status_viewer(&ctx);
        self.draw_photo_viewer(ui);
        self.draw_photo_editor(&ctx);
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

/// The media viewer's stage palette: the viewer is a
/// fixed dark stage in both themes (the WhatsApp viewer
/// convention), so its greys do not come from the theme
/// tokens; they are named once here instead of scattered as
/// literals across the paint code.
fn viewer_backdrop() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(8, 10, 12, 242)
}
/// Primary text on the viewer stage.
pub(crate) const VIEWER_TEXT: egui::Color32 = egui::Color32::from_rgb(234, 238, 241);
/// Secondary text on the viewer stage.
pub(crate) const VIEWER_TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(200, 208, 214);
/// Faint text on the viewer stage.
pub(crate) const VIEWER_TEXT_FAINT: egui::Color32 = egui::Color32::from_rgb(160, 170, 178);

impl App {
    /// Whether the content pane (the conversation, or the open
    /// community's home) is the pane on screen in single-pane
    /// mode: a chat was opened, or a community home is up.
    pub(crate) fn content_visible(&self) -> bool {
        self.conversation_open || self.open_community.is_some()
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

    /// The custom titlebar: a strip at the top
    /// of the window carrying the app mark, the title, and the
    /// minimize / maximize / close controls, drawn in every
    /// shell state. The strip is the window's drag surface
    /// (dragging starts the platform move, a double click
    /// toggles maximization); the close control sends the
    /// ordinary close command, so the tray's close handling
    /// intercepts it exactly as it intercepts a platform
    /// frame's close. The maximized state is read from the
    /// viewport info each frame, so the middle control swaps
    /// between its maximize and restore forms on the real
    /// state, never on a remembered one.
    fn draw_titlebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = self.tokens();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        // The cached icon handle reads out first and the
        // decode runs outside any context lock: in this egui
        // version every context accessor takes the same write
        // lock, so decoding (which loads a texture) inside a
        // data_mut closure deadlocks the first frame.
        let icon_id = egui::Id::unique("titlebar_icon");
        let icon_tex: Option<egui::TextureHandle> =
            ctx.data(|d| d.get_temp::<egui::TextureHandle>(icon_id)).or_else(|| {
                let tex = crate::media::decode_photo(&ctx, TITLEBAR_ICON_BYTES);
                if let Some(tex) = &tex {
                    ctx.data_mut(|d| d.insert_temp(icon_id, tex.clone()));
                }
                tex
            });
        let mut command: Option<egui::ViewportCommand> = None;
        egui::Panel::top("titlebar")
            .exact_size(TITLEBAR_H)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)))
            .show(ui, |ui| {
                let strip = ui.available_rect_before_wrap();
                let button_w = 46.0;
                let buttons_left = strip.right() - button_w * 3.0;
                // The drag surface: everything left of the
                // window controls.
                let drag_rect =
                    egui::Rect::from_min_max(strip.min, egui::pos2(buttons_left, strip.bottom()));
                let drag = ui.interact(
                    drag_rect,
                    egui::Id::unique("titlebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    command = Some(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    command = Some(egui::ViewportCommand::Maximized(!maximized));
                }
                let painter = ui.painter();
                if let Some(tex) = &icon_tex {
                    let icon_rect = egui::Rect::from_min_size(
                        egui::pos2(strip.left() + 10.0, strip.center().y - 10.0),
                        Vec2::splat(20.0),
                    );
                    painter.image(
                        tex.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                painter.text(
                    egui::pos2(strip.left() + 38.0, strip.center().y),
                    egui::Align2::LEFT_CENTER,
                    "WhatsHaven",
                    crate::theme::medium(12.0),
                    rgb(t.text_secondary),
                );
                // The window controls, right to left in
                // platform order: minimize, maximize or
                // restore, close.
                let controls: [(bool, &str); 3] =
                    [(false, "minimize"), (maximized, "maximize"), (false, "close")];
                for (index, (is_restore, name)) in controls.iter().enumerate() {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(buttons_left + button_w * index as f32, strip.top()),
                        Vec2::new(button_w, strip.height()),
                    );
                    let resp = ui.interact(
                        rect,
                        egui::Id::unique(("titlebar_control", name)),
                        Sense::click(),
                    );
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        let wash =
                            if *name == "close" { rgb(t.danger) } else { rgb(t.bg_panel_alt) };
                        painter.rect_filled(rect, egui::CornerRadius::ZERO, wash);
                    }
                    let glyph_color = if *name == "close" && resp.hovered() {
                        egui::Color32::WHITE
                    } else {
                        rgb(t.text_secondary)
                    };
                    let center = rect.center();
                    match *name {
                        "minimize" => {
                            painter.line_segment(
                                [
                                    egui::pos2(center.x - 5.0, center.y),
                                    egui::pos2(center.x + 5.0, center.y),
                                ],
                                egui::Stroke::new(1.0, glyph_color),
                            );
                        }
                        "close" => {
                            crate::icons::draw(
                                painter,
                                crate::icons::Icon::X,
                                center,
                                crate::icons::SIZE_ROW,
                                glyph_color,
                                rgb(t.bg_panel),
                            );
                        }
                        _ => {
                            // Maximize and restore are drawn as
                            // window rectangles: the icon font
                            // subset carries no square glyph.
                            let stroke = egui::Stroke::new(1.0, glyph_color);
                            if *is_restore {
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(
                                        egui::pos2(center.x + 2.0, center.y - 2.0),
                                        Vec2::splat(7.0),
                                    ),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(
                                        egui::pos2(center.x - 2.0, center.y + 2.0),
                                        Vec2::splat(7.0),
                                    ),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                            } else {
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(center, Vec2::splat(9.0)),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    if resp.clicked() {
                        command = Some(match *name {
                            "minimize" => egui::ViewportCommand::Minimized(true),
                            "close" => egui::ViewportCommand::Close,
                            _ => egui::ViewportCommand::Maximized(!maximized),
                        });
                    }
                }
            });
        if let Some(command) = command {
            ctx.send_viewport_cmd(command);
        }
    }

    /// The invisible resize borders of the frameless window
    /// Thin drag zones along the window's
    /// edges and corners that hand the gesture to the
    /// platform's native resize. A maximized window has no
    /// resize, so the zones are not painted then.
    fn paint_resize_borders(&self, ctx: &egui::Context) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        let rect = ctx.content_rect();
        let edge = 5.0;
        let corner = 10.0;
        use egui::ResizeDirection as Dir;
        let zones: [(egui::Rect, Dir, egui::CursorIcon); 8] = [
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + corner, rect.top()),
                    egui::pos2(rect.right() - corner, rect.top() + edge),
                ),
                Dir::North,
                egui::CursorIcon::ResizeVertical,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + corner, rect.bottom() - edge),
                    egui::pos2(rect.right() - corner, rect.bottom()),
                ),
                Dir::South,
                egui::CursorIcon::ResizeVertical,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.right() - edge, rect.top() + corner),
                    egui::pos2(rect.right(), rect.bottom() - corner),
                ),
                Dir::East,
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.left(), rect.top() + corner),
                    egui::pos2(rect.left() + edge, rect.bottom() - corner),
                ),
                Dir::West,
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.left() + corner, rect.top() + corner),
                ),
                Dir::NorthWest,
                egui::CursorIcon::ResizeNwSe,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.right() - corner, rect.top()),
                    egui::pos2(rect.right(), rect.top() + corner),
                ),
                Dir::NorthEast,
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.left(), rect.bottom() - corner),
                    egui::pos2(rect.left() + corner, rect.bottom()),
                ),
                Dir::SouthWest,
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                egui::Rect::from_min_max(
                    egui::pos2(rect.right() - corner, rect.bottom() - corner),
                    rect.max,
                ),
                Dir::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            ),
        ];
        for (index, (zone, direction, cursor)) in zones.into_iter().enumerate() {
            let response = egui::Area::new(egui::Id::unique(("window_resize", index)))
                .fixed_pos(zone.min)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| ui.allocate_exact_size(zone.size(), Sense::drag()))
                .inner
                .1;
            if response.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
            }
            response.on_hover_cursor(cursor);
        }
    }

    /// The shell screen-switch fade: rail and bottom-tab
    /// switches (and, in single-pane mode, the list giving way
    /// to an open conversation) crossfade on the motion
    /// system's SWITCH duration, the conversation switch fade's
    /// language one level up. The key is compared at the end of
    /// the frame, after every switch site has run, so the first
    /// frame of the new screen is already covered by the
    /// overlay and never flashes uncovered. The first frame of
    /// the app only records the key: opening never fades.
    /// Motion Off collapses the run to zero duration, so the
    /// switch is instant and no overlay is painted.
    fn paint_screen_fade(&mut self, ctx: &egui::Context) {
        let key = (self.screen, self.single_pane && self.content_visible());
        match self.anim.screen_key {
            None => self.anim.screen_key = Some(key),
            Some(prev) if prev != key => {
                self.anim.screen_key = Some(key);
                self.anim.screen_fade = Some(self.fresh_anim(crate::motion::dur::SWITCH, ctx));
            }
            _ => {}
        }
        let now = ctx.input(|i| i.time);
        let p = crate::motion::Anim::drive(&mut self.anim.screen_fade, ctx, now);
        if p < 1.0 {
            let t = self.tokens();
            let alpha = ((1.0 - p) * 220.0) as u8;
            let layer =
                egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("screen_fade_layer"));
            ctx.layer_painter(layer).rect_filled(
                ctx.content_rect(),
                egui::CornerRadius::ZERO,
                egui::Color32::from_rgba_unmultiplied(t.bg_app.0, t.bg_app.1, t.bg_app.2, alpha),
            );
        }
    }

    /// The left list panel in the shape the layout mode needs:
    /// in the two-pane shell its width is the effective split
    /// position (state.rs): the user's dragged position when
    /// one is stored, the automatic width budget otherwise,
    /// always yielding so the conversation keeps its minimum.
    /// The width is set exactly on every frame rather than
    /// offered as the panel's default size: egui's resizable
    /// panel prefers its stored size over the default after
    /// the first frame, so a default would freeze the split
    /// at whatever width the window happened to open with and
    /// crush the conversation when the window shrank. The
    /// drag itself lives in [`App::draw_list_splitter`]. In
    /// single-pane mode the panel spans the full available
    /// width (the whole window: the rail gives way to the
    /// bottom navigation bar there), since the list is then
    /// the only pane.
    pub(crate) fn list_panel(&self, root: &egui::Ui) -> egui::Panel {
        if self.single_pane {
            egui::Panel::left("chat_list").exact_size(root.available_width())
        } else {
            egui::Panel::left("chat_list").exact_size(effective_list_width(
                root.ctx().content_rect().width(),
                self.list_panel_pref,
            ))
        }
    }

    /// The two-pane splitter: an 8-point drag strip centred
    /// on the list panel's right edge, shown before the panes
    /// so a drag moves the split in the same frame. Dragging
    /// stores the split position (persisted to settings.json
    /// when the drag ends); the panel itself only ever renders
    /// the budget-clamped effective width, so a drag can widen
    /// the list only while the conversation keeps its minimum,
    /// and the strip sits at the rendered edge either way.
    /// Hovering or dragging paints the edge in the accent and
    /// switches to the horizontal-resize cursor; idle, the
    /// panel's own separator line is the only mark. Shown only
    /// where the list panel is on screen beside a conversation:
    /// two-pane list screens and Updates, never in single-pane
    /// or portrait mode, and never over the collapsed strip.
    pub(crate) fn draw_list_splitter(&mut self, root: &egui::Ui) {
        if self.single_pane
            || self.portrait
            || self.sidebar_collapsed
            || !(self.screen.is_list_screen() || self.screen == Screen::Updates)
        {
            return;
        }
        let ctx = root.ctx();
        let width = effective_list_width(ctx.content_rect().width(), self.list_panel_pref);
        let avail = root.available_rect_before_wrap();
        let strip = egui::Rect::from_min_size(
            egui::pos2(avail.left() + width - 4.0, avail.top()),
            egui::Vec2::new(8.0, avail.height()),
        );
        let response = egui::Area::new(egui::Id::unique("list_splitter"))
            .fixed_pos(strip.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(strip.size(), Sense::drag());
                if response.hovered() || response.dragged() {
                    let t = self.tokens();
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(rect.center().x - 1.0, rect.top()),
                            egui::Vec2::new(2.0, rect.height()),
                        ),
                        egui::CornerRadius::ZERO,
                        rgb(t.accent),
                    );
                }
                response
            })
            .inner;
        if response.dragged() {
            // The delta applies to the rendered width, not
            // the stored preference: where the conversation
            // minimum has yielded the panel narrower than the
            // preference, a drag must respond from the visible
            // edge at once instead of first crossing the
            // hidden difference.
            let next = (width + response.drag_delta().x)
                .clamp(crate::state::LIST_PANEL_MIN, crate::state::LIST_PANEL_MAX);
            self.list_panel_pref = Some(next);
        }
        if response.drag_stopped() && self.list_panel_pref.is_some() {
            self.persist_settings();
        }
        response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// The content area next to the rail and chat list: the open
    /// community's home while one is open, otherwise the
    /// conversation. On a filtered list destination (Channels,
    /// Groups, Archived) whose filter does not contain the
    /// selected chat, the empty conversation placeholder takes
    /// the conversation's place, so the two panes never disagree
    /// about what is selected.
    fn draw_content(&mut self, root: &mut egui::Ui) {
        if self.open_community.is_some() {
            self.draw_community_home(root);
        } else if !self.selection_in_current_filter() {
            self.draw_conversation_placeholder(root);
        } else {
            self.draw_conversation(root);
        }
    }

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
        let Some(started) = self.restore_gate else {
            return;
        };
        let yielded = self.live_start_error.is_some()
            || self.screen != Screen::Connect
            || self.live.is_none()
            || self.live.as_ref().is_some_and(|session| {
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
            self.restore_gate = None;
        }
    }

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

    /// The empty conversation placeholder: the chat background
    /// with the product name and one quiet GitHub link centred
    /// on it, the same presentation the pane takes when no chat
    /// is selected at all. Shown on the
    /// filtered list destinations while the selection sits
    /// outside the filter; the selection is left untouched, so
    /// it never opens, marks read, or disturbs the foreign chat.
    /// In single-pane mode a back chevron at the top returns to
    /// the filtered list, mirroring the conversation header.
    pub(crate) fn draw_conversation_placeholder(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_chat))).show(
            root,
            |ui| {
                if self.single_pane {
                    ui.horizontal(|ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ChevronLeft,
                            32.0,
                            &crate::i18n::t("common.back"),
                            None,
                        )
                        .clicked()
                        {
                            self.conversation_open = false;
                        }
                    });
                }
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.36).max(0.0));
                    // The empty state is exactly three elements:
                    // the brand mark, the product name, and one
                    // quiet link, nothing more (the owner's
                    // minimalism ruling:
                    // no tagline, no call to action, no copy
                    // explaining the pane). The mark's presence
                    // here is the recorded reason design standard
                    // section 15 requires for a brand placement
                    // outside About: the owner named empty states
                    // for it. It is the
                    // shared adaptive texture (black on light,
                    // white on dark), so the emptiest surface in
                    // the app never carries an invisible mark.
                    if let Some(mark) = crate::widgets::brand_texture(ui.ctx(), t) {
                        ui.add(egui::Image::new((mark, egui::Vec2::splat(64.0))));
                        ui.add_space(SP_4);
                    }
                    ui.label(
                        RichText::new("WhatsHaven").size(TEXT_DISPLAY).color(rgb(t.text_primary)),
                    );
                    ui.add_space(SP_2);
                    ui.hyperlink_to(
                        RichText::new("GitHub").size(15.0).color(rgb(t.text_secondary)),
                        "https://github.com/t3z4/whatshaven",
                    );
                });
            },
        );
    }

    /// The "My profile" editor (account menu entry): drawn while
    /// open, its intents applied here. What Save and the photo
    /// picker do depends on the editor's mode (demo, live,
    /// not-linked); see `App::save_my_profile` and
    /// `App::pick_my_profile_photo` in live.rs. `remove_photo`
    /// needs nothing here: the state already reflects the
    /// removal, and it takes effect with the next save.
    fn draw_my_profile(&mut self, ctx: &egui::Context) {
        let mode = self.my_profile_mode();
        let intents = crate::profile::draw_my_profile_panel(
            ctx,
            self.tokens(),
            &mut self.my_profile,
            self.my_profile_open,
            self.motion,
            mode,
        );
        if intents.pick_photo {
            self.pick_my_profile_photo();
        }
        if intents.save {
            self.save_my_profile();
        }
        if intents.close {
            self.my_profile_open = false;
        }
    }
}

impl App {
    // Rail. WhatsHaven's layout signature: the navigation rail
    // stands on the right edge of the window, so the chat list
    // owns the left edge where reading starts. Single-pane mode
    // has no rail at all (the bottom bar takes its place).
    pub(crate) fn draw_rail(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let unread = total_unread(&self.chats);
        let archived_unread = core::filter::archived_unread_count(&self.chats);
        egui::Panel::right("rail")
            .exact_size(RAIL_WIDTH)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)))
            .show(root, |ui| {
                ui.vertical_centered(|ui| {
                    // No app logo, the rail starts straight with navigation.
                    ui.add_space(SP_2);
                    let rail_labels = [
                        (Screen::Chats, crate::icons::Icon::Chat, crate::i18n::t("nav.chats")),
                        (Screen::Calls, crate::icons::Icon::Phone, crate::i18n::t("nav.calls")),
                        (
                            Screen::Channels,
                            crate::icons::Icon::Megaphone,
                            crate::i18n::t("nav.channels"),
                        ),
                        (Screen::Groups, crate::icons::Icon::Users, crate::i18n::t("nav.groups")),
                        (
                            Screen::Communities,
                            crate::icons::Icon::Group,
                            crate::i18n::t("nav.communities"),
                        ),
                        (Screen::Starred, crate::icons::Icon::Star, crate::i18n::t("nav.starred")),
                        (
                            Screen::Archived,
                            crate::icons::Icon::Archive,
                            crate::i18n::t("nav.archived"),
                        ),
                    ];
                    for (screen, icon, label) in &rail_labels {
                        let screen = *screen;
                        // One badge language: a numeric pill
                        // wherever a count is known (Chats carries
                        // the total unread, Archived its own unread
                        // count), no marker anywhere else.
                        let count = match screen {
                            Screen::Chats => unread,
                            Screen::Archived => archived_unread,
                            _ => 0,
                        };
                        if rail_button(ui, *icon, label, self.screen == screen, count, t) {
                            self.screen = screen;
                            // Rail navigation lands on the new
                            // screen's list: in single-pane mode
                            // an open conversation closes back to
                            // it (the two-pane layout ignores this).
                            self.conversation_open = false;
                            self.filter = screen.filter();
                            self.open_community = None;
                            self.community_home_from_overview = false;
                            self.community_origin = None;
                            // Entering the Archived view only
                            // switches the list filter above: the
                            // open conversation is left exactly as
                            // it was (owner's ruling; the selection
                            // sync an earlier version ran here was
                            // removed on purpose).
                        }
                        ui.add_space(SP_1);
                    }
                    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                        ui.add_space(SP_2);
                        // Profile lives at the very bottom, like a desktop client should.
                        {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
                            self.profile_anchor = Some(rect.center());
                            // Pointer feedback: a halo wash
                            // behind the disc, crossfading on the
                            // shared factors like every other
                            // rail control (the avatar itself used
                            // to sit silent under the pointer).
                            let hov = crate::anim::hover_factor(
                                ui,
                                "rail_profile_avatar",
                                resp.hovered(),
                            );
                            let press = crate::anim::press_factor(
                                ui,
                                "rail_profile_avatar",
                                resp.is_pointer_button_down_on(),
                            );
                            if press > 0.001 {
                                ui.painter().circle_filled(
                                    rect.center(),
                                    21.5,
                                    crate::theme::glass_wash(
                                        t,
                                        t.bg_panel_alt,
                                        (press * 170.0) as u8,
                                    ),
                                );
                            } else if hov > 0.001 {
                                ui.painter().circle_filled(
                                    rect.center(),
                                    21.5,
                                    crate::theme::glass_wash(
                                        t,
                                        t.bg_panel_alt,
                                        (hov * 115.0) as u8,
                                    ),
                                );
                            }
                            crate::profile::paint_my_avatar_disc(
                                ui.painter(),
                                rect.center(),
                                19.0,
                                &self.my_profile,
                                t,
                            );
                            if resp.clicked() {
                                self.account_menu_open = !self.account_menu_open;
                                if self.account_menu_open {
                                    // Record the opening frame:
                                    // the account menu is drawn
                                    // later in this same frame and
                                    // its outside-click check must
                                    // not read this click as a
                                    // dismissal.
                                    self.account_menu_open_frame =
                                        Some(ui.ctx().cumulative_frame_nr());
                                }
                            }
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(crate::i18n::t("nav.accounts"));
                        }
                        ui.add_space(SP_1);
                        let settings_label = crate::i18n::t("nav.settings");
                        if rail_button(
                            ui,
                            crate::icons::Icon::Sliders,
                            &settings_label,
                            self.screen == Screen::Settings,
                            0,
                            t,
                        ) {
                            self.screen = Screen::Settings;
                        }
                        ui.add_space(SP_1);
                    });
                });
            });
    }

    pub(crate) fn draw_collapsed_strip(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let panel = egui::Panel::left("collapsed_strip")
            .exact_size(42.0)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)).inner_margin(Margin::symmetric(4, 8)))
            .show(root, |ui| {
                ui.vertical_centered(|ui| {
                    if crate::widgets::icon_button(
                        ui,
                        t,
                        crate::icons::Icon::ChevronRight,
                        30.0,
                        "Expand chat list (Ctrl+B)",
                        None,
                    )
                    .clicked()
                    {
                        self.sidebar_collapsed = false;
                    }
                    ui.add_space(SP_2_5);
                    // The list marker under the expand button:
                    // the bundled menu glyph, not a text
                    // hamburger character.
                    let (mrect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    crate::icons::draw(
                        ui.painter(),
                        crate::icons::Icon::Menu,
                        mrect.center(),
                        crate::icons::SIZE_ROW,
                        rgb(t.text_secondary),
                        rgb(t.bg_panel),
                    );
                });
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
    }
}

impl App {
    /// Full-screen photo viewer. Regular photos open freely; a
    /// view-once photo consumes its allowance on close, and only
    /// when its real pixels were actually shown during the
    /// viewing: the bubble then collapses to the "Opened" receipt
    /// and can never be viewed again, like the real thing. A
    /// view-once photo whose bytes never arrived keeps its
    /// allowance (see `App::close_photo_viewer`).
    pub(crate) fn draw_photo_viewer(&mut self, root: &mut egui::Ui) {
        // Snapshot the photo id while open: the exit animation
        // outlives the state, like the other popups.
        if let Some(id) = self.media.viewing_photo {
            root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("photo_snap"), id));
        }
        let Some(view_p) = crate::anim::popup_phase(
            root.ctx(),
            "photo_viewer",
            self.media.viewing_photo.is_some(),
            self.motion,
        ) else {
            return;
        };
        let exiting = self.media.viewing_photo.is_none();
        let Some(id) = root.ctx().data(|d| d.get_temp::<u64>(egui::Id::unique("photo_snap")))
        else {
            return;
        };
        let t = self.tokens();
        // The reveal run restarts on every open: a short loading
        // phase, then the photo crossfades in. Closing stays manual
        // (Close button or Escape); nothing here auto-closes.
        let open_now = !exiting;
        let was_open: bool =
            root.ctx().data(|d| d.get_temp(egui::Id::unique("viewer_was_open"))).unwrap_or(false);
        // Navigation inside the viewer swaps the viewed item
        // without closing: the reveal and the fetch trigger below
        // key on the item changing, not only on the viewer
        // opening, so a stepped-to photo loads and reveals
        // exactly like a freshly opened one.
        let last_id: Option<u64> =
            root.ctx().data(|d| d.get_temp(egui::Id::unique("viewer_last_id")));
        let id_changed = open_now && was_open && last_id != Some(id);
        if open_now && (!was_open || id_changed) {
            self.anim.viewer_reveal = Some(self.fresh_anim(crate::motion::dur::VIEWER, root.ctx()));
        }
        root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("viewer_was_open"), open_now));
        root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("viewer_last_id"), id));
        let now = root.ctx().input(|i| i.time);
        let reveal_p = crate::motion::Anim::drive(&mut self.anim.viewer_reveal, root.ctx(), now);
        let (caption, view_once, is_photo, video_secs, sender_name, day_label, time_label) = self
            .conversation
            .iter()
            .find(|m| m.id == id)
            .map(|m| {
                let (caption, view_once, is_photo, video_secs) = match &m.kind {
                    core::model::MessageKind::Image { caption, view_once } => {
                        (caption.clone(), *view_once, true, 0)
                    }
                    core::model::MessageKind::Video { caption, view_once, secs } => {
                        (caption.clone(), *view_once, false, *secs)
                    }
                    _ => (String::new(), false, false, 0),
                };
                // The metadata row's sender: the message's own
                // sender, or the account itself for outgoing media
                // (Message::sender is None for "me" by contract).
                let sender_name = m.sender.clone().unwrap_or_else(|| crate::i18n::t("viewer.you"));
                (
                    caption,
                    view_once,
                    is_photo,
                    video_secs,
                    sender_name,
                    m.day.clone(),
                    m.time.clone(),
                )
            })
            .unwrap_or_default();
        // The conversation's media items in stream order: the
        // viewer's navigation set. A view-once item that was
        // already opened (and so collapsed to its receipt) is not
        // part of it; the item currently open always is, because
        // its single view is spent only when this viewing ends.
        let media_ids: Vec<u64> = self
            .conversation
            .iter()
            .filter(|m| {
                matches!(
                    m.kind,
                    core::model::MessageKind::Image { .. } | core::model::MessageKind::Video { .. }
                ) && !(m.is_view_once()
                    && m.id != id
                    && self.media.opened_view_once.contains(&m.id))
            })
            .map(|m| m.id)
            .collect();
        let media_index = media_ids.iter().position(|&mid| mid == id);
        let prev_id = media_index.and_then(|i| i.checked_sub(1)).map(|i| media_ids[i]);
        let next_id = media_index.and_then(|i| media_ids.get(i + 1)).copied();
        // The size half of the metadata row, where the session
        // actually holds the bytes: a fetched video's byte count.
        // Photos keep no byte store (textures only), and the
        // Image/Video kinds carry no file name, so those parts of
        // the row are simply absent rather than invented.
        let size_label = if is_photo {
            None
        } else {
            self.media
                .video_bytes
                .get(&id)
                .map(|b| b.len() as u64)
                .or_else(|| {
                    self.media
                        .video_files
                        .get(&id)
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| m.len())
                })
                .map(video_size)
        };
        // Opening the viewer on a photo is what starts (or
        // retries) its display fetch: bubbles fetch regular
        // photos on sight, but a view-once photo is fetched only
        // once the user actually opens it.
        if open_now && (!was_open || id_changed) && is_photo {
            match self.photo_tile(id) {
                crate::media::PhotoTile::Idle => self.ensure_photo_fetch(id),
                crate::media::PhotoTile::Failed => self.retry_photo_fetch(id),
                _ => {}
            }
        }
        let tile = self.photo_tile(id);
        let paintable =
            matches!(tile, crate::media::PhotoTile::Real | crate::media::PhotoTile::Demo);
        // 0.0-0.55: loading only. 0.55-1.0: the photo crossfades in
        // with a slight scale-up. The reveal completes only when
        // there is something true to reveal: while a live photo is
        // still being fetched the loading phase holds, and a
        // failed fetch never reveals a substitute image.
        let photo_a =
            if paintable || exiting { ((reveal_p - 0.55) / 0.45).clamp(0.0, 1.0) } else { 0.0 };
        let spinner_a = if exiting || tile == crate::media::PhotoTile::Failed {
            0.0
        } else if paintable {
            (1.0 - photo_a * 1.6).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if tile == crate::media::PhotoTile::Demo && self.media.photo_texture.is_none() {
            self.media.photo_texture = Some(crate::media::demo_photo(root.ctx()));
        }
        let header = if is_photo {
            if view_once {
                crate::i18n::t("viewer.view_once")
            } else {
                crate::i18n::t("viewer.photo")
            }
        } else if view_once {
            crate::i18n::t("viewer.view_once_video")
        } else {
            crate::i18n::t("viewer.video")
        };
        let screen_rect = root.ctx().content_rect();
        let mut close = !exiting && root.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        // Keyboard navigation rides the same focus the Escape
        // close already assumes: while the viewer is up, the
        // arrow keys step through the conversation's media.
        let mut nav_to: Option<u64> = None;
        let mut download_clicked = false;
        if open_now {
            if root.ctx().input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                nav_to = prev_id.or(nav_to);
            }
            if root.ctx().input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                nav_to = next_id.or(nav_to);
            }
        }
        egui::Area::new(egui::Id::unique("photo_viewer"))
            .fixed_pos(screen_rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                if view_p < 0.999 {
                    ui.set_opacity(view_p);
                }
                let (rect, _) = ui.allocate_exact_size(screen_rect.size(), egui::Sense::hover());
                ui.painter().rect_filled(rect, egui::CornerRadius::ZERO, viewer_backdrop());
                // Videos paint through their own body (the real
                // thumbnail, real decoded frames, honest states);
                // photos keep the reveal sequence below.
                let mut video_a = 0.0;
                if !is_photo {
                    video_a = self.draw_video_body(ui, rect, id, view_once, video_secs, exiting);
                }
                // The loading phase: a small spinner where the
                // photo will sit, fading out as the photo reveals.
                if is_photo && spinner_a > 0.001 {
                    ui.set_opacity(spinner_a * view_p);
                    let spinner_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                        egui::Vec2::splat(40.0),
                    );
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spinner_rect)
                            .layout(egui::Layout::top_down(egui::Align::Center)),
                    );
                    crate::widgets::spinner(&mut slot, 28.0);
                    ui.set_opacity(view_p);
                }
                // The photo's own pixels: the decoded real bytes,
                // or the demo fixture where that is the disclosed
                // content. A live photo whose bytes are not here
                // paints nothing in this block; the loading phase
                // or the failure note speaks for it instead.
                let mut photo_bottom: Option<f32> = None;
                if is_photo && photo_a > 0.001 {
                    ui.set_opacity(photo_a);
                    let tex = self.media.textures.get(&id).cloned().or_else(|| {
                        if tile == crate::media::PhotoTile::Demo {
                            self.media.photo_texture.clone()
                        } else {
                            None
                        }
                    });
                    if let Some(tex) = &tex {
                        if view_once && tile == crate::media::PhotoTile::Real {
                            // The real pixels are on screen: this
                            // viewing is what spends the single
                            // view, recorded for the close path.
                            self.media.view_once_shown = Some(id);
                        }
                        let max_w = (rect.width() - 120.0).min(620.0);
                        let scale = crate::motion::MODAL_SCALE
                            + (1.0 - crate::motion::MODAL_SCALE) * photo_a;
                        // Fit the texture's real aspect inside
                        // the stage, letterboxed: a portrait or
                        // square photo must never be stretched
                        // into a fixed landscape frame.
                        let tex_size = tex.size_vec2();
                        let aspect = if tex_size.y > 0.0 {
                            (tex_size.x / tex_size.y).clamp(0.05, 20.0)
                        } else {
                            1.0
                        };
                        let max_h = (rect.height() - 180.0).max(80.0);
                        let mut size = egui::Vec2::new(max_w, max_w / aspect);
                        if size.y > max_h {
                            size = egui::Vec2::new(max_h * aspect, max_h);
                        }
                        size *= scale;
                        let img_rect = egui::Rect::from_center_size(
                            egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                            size,
                        );
                        photo_bottom = Some(img_rect.bottom());
                        ui.painter().image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(
                                egui::Pos2::new(0.0, 0.0),
                                egui::Pos2::new(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                    }
                    ui.set_opacity(view_p);
                }
                // A failed fetch says so, in place of any image.
                if is_photo && !exiting && tile == crate::media::PhotoTile::Failed {
                    ui.painter().text(
                        egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("viewer.photo_failed"),
                        egui::FontId::proportional(15.0),
                        VIEWER_TEXT_SECONDARY,
                    );
                }
                // The caption reveals with the content, not
                // before it. It renders through the SAME
                // markdown pipeline the bubble caption uses
                // (markdown::galley: WhatsApp formatting, mention
                // color, wrapped at a width), so a long caption
                // wraps inside the stage instead of running off
                // it as the old single painter run did.
                let content_a = if is_photo { photo_a } else { video_a };
                if content_a > 0.001 && !caption.is_empty() {
                    let cap_y = photo_bottom.map_or_else(
                        || rect.center().y + (rect.width().min(740.0) * 400.0 / 600.0) / 2.0 + 2.0,
                        |bottom| bottom + 8.0,
                    );
                    ui.set_opacity(content_a * view_p);
                    let galley = crate::markdown::galley(
                        ui,
                        &core::bidi::display(&caption),
                        crate::theme::TEXT_BODY,
                        egui::Color32::from_rgb(230, 235, 240),
                        egui::Color32::from_rgb(38, 42, 46),
                        rgb(t.tick_read),
                        (rect.width() - 120.0).clamp(80.0, 620.0),
                    );
                    ui.painter().galley(
                        egui::Pos2::new(rect.center().x - galley.size().x / 2.0, cap_y),
                        galley,
                        egui::Color32::from_rgb(230, 235, 240),
                    );
                    ui.set_opacity(view_p);
                }
                ui.painter().text(
                    egui::Pos2::new(rect.center().x, rect.top() + 18.0),
                    egui::Align2::CENTER_TOP,
                    header,
                    egui::FontId::proportional(12.0),
                    VIEWER_TEXT_FAINT,
                );
                // The metadata row: who sent this, and when, in
                // the stage's secondary voice, under the kind
                // header. The size joins when the session holds
                // the bytes (see size_label); the media kinds
                // carry no file name, so none is shown.
                if !exiting {
                    let mut meta_parts = vec![sender_name.clone()];
                    let when = if day_label.is_empty() {
                        time_label.clone()
                    } else {
                        format!("{} {time_label}", crate::live::day_label_display(&day_label))
                    };
                    if !when.trim().is_empty() {
                        meta_parts.push(when);
                    }
                    if let Some(size) = &size_label {
                        meta_parts.push(size.clone());
                    }
                    ui.painter().text(
                        egui::Pos2::new(rect.center().x, rect.top() + 38.0),
                        egui::Align2::CENTER_TOP,
                        meta_parts.join("  ·  "),
                        egui::FontId::proportional(12.0),
                        VIEWER_TEXT_SECONDARY,
                    );
                }
                // Filmstrip: one thumbnail per media item in
                // the conversation, windowed around the current
                // position, each thumb a click target that steps
                // the viewer to it. The current thumb rides at
                // full strength with an accent bar under it; the
                // rest are dimmed, so the position reads without
                // a frame stroke (section 8: tone, not lines).
                if !exiting && media_ids.len() > 1 {
                    const THUMB: f32 = 40.0;
                    const THUMB_GAP: f32 = 6.0;
                    let idx = media_index.unwrap_or(0);
                    let visible = media_ids.len().min(11);
                    let start = idx.saturating_sub(visible / 2).min(media_ids.len() - visible);
                    let strip_w = visible as f32 * THUMB + (visible - 1) as f32 * THUMB_GAP;
                    let mut x = rect.center().x - strip_w / 2.0;
                    let strip_y = rect.bottom() - 108.0;
                    for (off, mid) in media_ids.iter().skip(start).take(visible).enumerate() {
                        let thumb_rect = egui::Rect::from_min_size(
                            egui::Pos2::new(x, strip_y),
                            egui::Vec2::splat(THUMB),
                        );
                        x += THUMB + THUMB_GAP;
                        let current = start + off == idx;
                        // The best pixels already on hand for
                        // this item: its decoded texture, its
                        // wire thumbnail or poster, or the demo
                        // fixture in demo mode. Nothing is
                        // fetched for the strip's sake.
                        let tex_id = self
                            .media
                            .textures
                            .get(mid)
                            .or_else(|| self.media.photo_thumb_textures.get(mid))
                            .or_else(|| self.media.video_textures.get(mid))
                            .map(|h| h.id())
                            .or_else(|| {
                                if self.photo_tile(*mid) == crate::media::PhotoTile::Demo {
                                    self.media.photo_texture.as_ref().map(|h| h.id())
                                } else {
                                    None
                                }
                            });
                        ui.painter().rect_filled(
                            thumb_rect,
                            egui::CornerRadius::same(crate::theme::RADIUS_MICRO),
                            egui::Color32::from_rgb(38, 42, 46),
                        );
                        if let Some(tex) = tex_id {
                            let tint = if current {
                                egui::Color32::WHITE
                            } else {
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 150)
                            };
                            ui.painter().image(
                                tex,
                                thumb_rect,
                                egui::Rect::from_min_max(
                                    egui::Pos2::new(0.0, 0.0),
                                    egui::Pos2::new(1.0, 1.0),
                                ),
                                tint,
                            );
                        }
                        if current {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    egui::Pos2::new(thumb_rect.left(), thumb_rect.bottom() + 4.0),
                                    egui::Vec2::new(THUMB, 3.0),
                                ),
                                egui::CornerRadius::same(2),
                                rgb(t.accent),
                            );
                        }
                        let resp = ui
                            .interact(
                                thumb_rect,
                                egui::Id::unique(("viewer_thumb", *mid)),
                                egui::Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() && !current {
                            nav_to = Some(*mid);
                        }
                    }
                }
                // Chrome row (bottom centre): the shared button
                // components, hosted in child Uis at absolute
                // rects because the stage paints in absolute
                // coordinates. Previous and next are the shared
                // icon button (absent at the ends of the media
                // list, never painted dead), download is the
                // shared icon button over download_media (absent
                // for view-once media, which is never saved), and
                // Close is the shared Primary button.
                if !exiting {
                    let row_y = rect.bottom() - 64.0;
                    // The Close button's own width is its label
                    // plus the component's padding (14 per side,
                    // see widgets::button), so its slot is sized
                    // to the component instead of cropping it.
                    let close_label = crate::i18n::t("common.close");
                    let close_w = ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(
                            close_label.clone(),
                            crate::theme::medium(12.0),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                    }) + 28.0;
                    // The row centres on the segments actually
                    // present (prev/next/download come and go
                    // with position and kind), 8 px apart.
                    let mut widths: Vec<f32> = Vec::new();
                    if prev_id.is_some() {
                        widths.push(36.0);
                    }
                    if !view_once {
                        widths.push(36.0);
                    }
                    widths.push(close_w);
                    if next_id.is_some() {
                        widths.push(36.0);
                    }
                    let total_w = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
                    let mut slot_x = rect.center().x - total_w / 2.0;
                    let slot = |ui: &mut egui::Ui, x: f32, w: f32| {
                        ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(egui::Rect::from_min_size(
                                    egui::Pos2::new(x, row_y),
                                    egui::Vec2::new(w, 40.0),
                                ))
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        )
                    };
                    if prev_id.is_some() {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::ChevronLeft,
                            36.0,
                            &crate::i18n::t("viewer.previous"),
                            None,
                        )
                        .clicked()
                        {
                            nav_to = prev_id;
                        }
                        slot_x += 44.0;
                    }
                    if !view_once {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::Download,
                            36.0,
                            &crate::i18n::t("viewer.download"),
                            None,
                        )
                        .clicked()
                        {
                            download_clicked = true;
                        }
                        slot_x += 44.0;
                    }
                    {
                        let mut s = slot(ui, slot_x, close_w);
                        if crate::widgets::button(
                            &mut s,
                            t,
                            &close_label,
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    }
                    slot_x += close_w + 8.0;
                    if next_id.is_some() {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::ChevronRight,
                            36.0,
                            &crate::i18n::t("viewer.next"),
                            None,
                        )
                        .clicked()
                        {
                            nav_to = next_id;
                        }
                    }
                }
            });
        if download_clicked && !exiting {
            // The same save-to-device path the bubble's context
            // menu owns: it fetches through the backend and
            // speaks its outcome as a notice.
            self.download_media(id);
        }
        if let Some(target) = nav_to.filter(|&target| target != id && !close) {
            if !exiting {
                // Stepping away from a view-once item ends its
                // viewing exactly like closing does (the spend
                // decision and cleanup live in
                // close_photo_viewer); the viewer then reopens
                // on the target item in the same frame, so the
                // popup phase never sees the viewer close.
                self.close_photo_viewer(id, view_once);
                self.media.viewing_photo = Some(target);
            }
        }
        if close && !exiting {
            // Only a view-once photo consumes its allowance, and
            // only when its real pixels were actually shown;
            // regular photos reopen freely. The decision and the
            // cleanup live in close_photo_viewer.
            self.close_photo_viewer(id, view_once);
        }
    }

    /// The video half of the media viewer. The video's own
    /// thumbnail is its poster; once its bytes are here the real
    /// player presents decoded frames with a working play/pause
    /// and seek bar; while the bytes are missing the states are
    /// honest (loading, failed with a retry, the test-mode note
    /// in demo mode). No substitute image is ever painted.
    /// Returns 1.0 when real content (the thumbnail or a decoded
    /// frame) is on screen, else 0.0; presenting real content of
    /// a view-once video is recorded here for the close path's
    /// spend decision.
    fn draw_video_body(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: u64,
        view_once: bool,
        secs: u32,
        exiting: bool,
    ) -> f32 {
        let route = self.video_play_route(id);
        // A GIF loops and wears no transport: the player starts
        // playing on sight and restarts at the end.
        let is_gif = self.live.as_ref().is_some_and(|s| s.gif_videos.contains(&id));
        // Opening the viewer is what starts the byte fetch, and
        // landed bytes start the player (paused on its first
        // frame).
        if !exiting {
            match route {
                crate::media::VideoPlayRoute::Idle => self.ensure_video_fetch(id, view_once),
                crate::media::VideoPlayRoute::Ready => self.start_video_player(id, secs),
                _ => {}
            }
        }
        let (content_a, retry) =
            self.paint_video_stage(ui, rect, id, view_once, secs, exiting, route, is_gif);
        if retry {
            self.retry_video_fetch(id, view_once);
        }
        content_a
    }

    /// Paints the video stage itself: the poster or decoded
    /// frame, the transport when a player is running, and the
    /// loading / failed / demo states of the fetch. Shared by
    /// the photo viewer's video body and the status viewer:
    /// the two surfaces differ in chrome and in which fetch a
    /// retry re-runs, never in how a video presents. The retry
    /// click is reported back (`true` in the second return
    /// value) for the caller to dispatch against its own
    /// message source; the first value is the painted
    /// content's opacity factor, as in `draw_video_body`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_video_stage(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: u64,
        view_once: bool,
        secs: u32,
        exiting: bool,
        route: crate::media::VideoPlayRoute,
        is_gif: bool,
    ) -> (f32, bool) {
        let t = self.tokens();
        let mut retry_clicked = false;
        // The poster: the video's own thumbnail.
        let thumb = Self::video_thumb_texture(&mut self.media, self.live.as_ref(), ui.ctx(), id)
            .map(|(id, _aspect)| id);
        let thumb_aspect = self
            .media
            .video_textures
            .get(&id)
            .map(|h| h.aspect_ratio())
            .filter(|a| a.is_finite() && *a > 0.05);
        // Pump the player and upload its presented frame.
        let mut playing = false;
        let mut position = 0.0;
        let mut duration = f64::from(secs);
        let mut player_failed: Option<String> = None;
        let mut audio_note: Option<String> = None;
        let mut has_player = false;
        if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
            has_player = true;
            player.pump();
            if is_gif && player.ended {
                // The loop: an ended GIF starts over at once.
                player.play();
            }
            if let Some(frame) = &player.current {
                let key = (id, frame.pts.to_bits());
                if self.media.video_frame_key != Some(key) {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [frame.width as usize, frame.height as usize],
                        &frame.rgba,
                    );
                    match &mut self.media.video_frame {
                        Some(handle) => handle.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            self.media.video_frame = Some(ui.ctx().load_texture(
                                "video-frame",
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.media.video_frame_key = Some(key);
                }
            }
            playing = player.is_playing();
            position = player.position();
            duration = player.info.duration_secs;
            player_failed = player.failed.clone();
            audio_note = player.audio_note.clone();
            if player.current.is_some() && view_once {
                self.media.video_presented = Some(id);
            }
            if playing {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            } else if player.current.is_none() && player_failed.is_none() {
                // The first frame is still decoding.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        // A player that exists but has presented no frame and
        // has not failed is still decoding its first frame: a
        // wait the body must show, not a silent neutral tile.
        let player_waiting_frame = has_player
            && player_failed.is_none()
            && self
                .media
                .video_player
                .as_ref()
                .filter(|p| p.key == id)
                .is_some_and(|p| p.current.is_none());
        let frame_aspect = self
            .media
            .video_player
            .as_ref()
            .filter(|p| p.key == id)
            .and_then(|p| p.current.as_ref())
            .map(|f| f.width as f32 / f.height.max(1) as f32)
            .filter(|a| a.is_finite() && *a > 0.05);
        let aspect = frame_aspect.or(thumb_aspect).unwrap_or(600.0 / 400.0);
        let max_w = (rect.width() - 120.0).min(620.0);
        let mut frame_rect = egui::Rect::from_center_size(
            egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
            egui::Vec2::new(max_w, max_w / aspect),
        );
        // A tall video in a short stage (a portrait status in a
        // short window) must fit the stage's height too: the
        // frame shrinks to the height the stage can spare,
        // keeping its aspect, instead of painting over the
        // chrome above and below it.
        let max_h = (rect.height() - 120.0).max(80.0);
        if frame_rect.height() > max_h {
            frame_rect = egui::Rect::from_center_size(
                frame_rect.center(),
                egui::Vec2::new(max_h * aspect, max_h),
            );
        }
        let painter = ui.painter().clone();
        painter.rect_filled(frame_rect, egui::CornerRadius::same(8), rgb(t.bg_panel_alt));
        let mut content_a = 0.0;
        // A decoded frame wins; the thumbnail is the poster
        // until (and unless) the player presents.
        let frame_tex = if self.media.video_frame_key.is_some_and(|(mid, _)| mid == id) {
            self.media.video_frame.as_ref().map(egui::TextureHandle::id)
        } else {
            None
        };
        if let Some(tex) = frame_tex {
            painter.image(
                tex,
                frame_rect,
                egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            content_a = 1.0;
        } else if let Some(tex) = thumb {
            painter.image(
                tex,
                frame_rect,
                egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            content_a = 1.0;
            if view_once {
                self.media.video_presented = Some(id);
            }
        } else {
            // The neutral tile: a video glyph on the panel, the
            // same presentation as the bubble without a
            // thumbnail.
            crate::icons::draw(
                &painter,
                crate::icons::Icon::Video,
                frame_rect.center(),
                crate::icons::SIZE_DISPLAY,
                rgb(t.text_faint),
                rgb(t.bg_panel_alt),
            );
        }
        let note_color = VIEWER_TEXT_SECONDARY;
        if let Some(message) = &player_failed {
            // A decode or read failure, in the player's own
            // user-facing words.
            painter.text(
                frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(12.0),
                note_color,
            );
        } else if player_waiting_frame {
            // The first frame is still decoding: the same shared
            // spinner the byte-loading state uses, in the frame
            // centre, instead of transport controls for a frame
            // that is not on screen yet.
            let spinner_rect =
                egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(36.0));
            let mut slot = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(spinner_rect)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            crate::widgets::spinner(&mut slot, 28.0);
        } else if has_player && is_gif {
            // A GIF wears no transport: it plays and loops. The
            // badge at the frame's corner is its whole chrome.
            painter.text(
                frame_rect.left_bottom() + egui::Vec2::new(10.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "GIF",
                egui::FontId::proportional(12.0),
                note_color,
            );
        } else if has_player {
            // Transport: a play/pause disc over the frame, and a
            // seek bar with real positions under it.
            let disc = egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(56.0));
            let resp = ui
                .interact(disc, egui::Id::unique("video_toggle"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.circle_filled(frame_rect.center(), 28.0, rgb(t.accent));
            crate::icons::draw(
                &painter,
                if playing { crate::icons::Icon::Pause } else { crate::icons::Icon::Play },
                frame_rect.center(),
                crate::icons::SIZE_TAB,
                egui::Color32::WHITE,
                rgb(t.accent),
            );
            if resp.clicked() && !exiting {
                if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
                    player.toggle();
                }
            }
            // Seek bar: the filled part is the presented
            // position over the real duration; clicking or
            // dragging seeks there.
            let bar = egui::Rect::from_min_size(
                egui::Pos2::new(frame_rect.left(), frame_rect.bottom() + 14.0),
                egui::Vec2::new(frame_rect.width(), 4.0),
            );
            painter.rect_filled(
                bar,
                egui::CornerRadius::same(2),
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 60),
            );
            if duration > 0.0 {
                let frac = (position / duration).clamp(0.0, 1.0) as f32;
                let filled =
                    egui::Rect::from_min_size(bar.min, egui::Vec2::new(bar.width() * frac, 4.0));
                painter.rect_filled(filled, egui::CornerRadius::same(2), rgb(t.accent));
            }
            let bar_resp = ui
                .interact(
                    bar.expand2(egui::Vec2::new(0.0, 6.0)),
                    egui::Id::unique("video_seek"),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if !exiting && (bar_resp.clicked() || bar_resp.dragged()) {
                if let Some(pos) = bar_resp.interact_pointer_pos() {
                    let frac = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                    if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
                        player.seek(f64::from(frac) * duration);
                    }
                }
            }
            painter.text(
                egui::Pos2::new(bar.left(), bar.bottom() + 8.0),
                egui::Align2::LEFT_TOP,
                format!("{} / {}", video_clock(position), video_clock(duration)),
                egui::FontId::proportional(12.0),
                note_color,
            );
            if let Some(note) = &audio_note {
                // The sound situation, stated plainly under the
                // transport: a sound track that exists but is
                // not playing is never left as unexplained
                // silence.
                painter.text(
                    egui::Pos2::new(bar.left(), bar.bottom() + 26.0),
                    egui::Align2::LEFT_TOP,
                    note,
                    egui::FontId::proportional(12.0),
                    note_color,
                );
            }
        } else {
            match route {
                crate::media::VideoPlayRoute::DemoUnavailable => {
                    painter.text(
                        frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("video.demo_unavailable"),
                        egui::FontId::proportional(12.0),
                        note_color,
                    );
                }
                crate::media::VideoPlayRoute::Failed => {
                    painter.text(
                        frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("viewer.video_failed"),
                        egui::FontId::proportional(12.0),
                        note_color,
                    );
                    // Clicking the tile retries the fetch.
                    let resp = ui
                        .interact(frame_rect, egui::Id::unique("video_retry"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() && !exiting {
                        retry_clicked = true;
                    }
                }
                crate::media::VideoPlayRoute::Loading | crate::media::VideoPlayRoute::Idle => {
                    // The bytes are on their way: a spinner over
                    // the poster, and a repaint tick so it lands
                    // without waiting for input.
                    let spinner_rect =
                        egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(36.0));
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spinner_rect)
                            .layout(egui::Layout::top_down(egui::Align::Center)),
                    );
                    crate::widgets::spinner(&mut slot, 28.0);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                }
                crate::media::VideoPlayRoute::Ready => {}
            }
            // The video's facts, under the poster: duration and,
            // once the bytes are here, their size.
            let size_bytes =
                self.media.video_bytes.get(&id).map(|b| b.len() as u64).or_else(|| {
                    self.media
                        .video_files
                        .get(&id)
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| m.len())
                });
            let facts = match size_bytes {
                Some(bytes) => {
                    format!("{}  ·  {}", video_clock(f64::from(secs)), video_size(bytes))
                }
                None => video_clock(f64::from(secs)),
            };
            painter.text(
                egui::Pos2::new(frame_rect.center().x, frame_rect.bottom() + 12.0),
                egui::Align2::CENTER_TOP,
                facts,
                egui::FontId::proportional(12.0),
                note_color,
            );
        }
        (content_a, retry_clicked)
    }
}

/// A playback clock reading: `m:ss` under an hour, `h:mm:ss`
/// above it. Pure formatting for the viewer's transport line.
fn video_clock(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, (total % 3600) / 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// A byte count in the viewer's facts line.
pub(crate) fn video_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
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
        let mut app = App::new(Args::parse(), ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here and wants the plain demo shell.
        app.live = None;
        app.live_mode = false;
        app.screen = crate::state::Screen::Chats;
        app.motion = crate::motion::MotionSetting::Off;
        app.account_menu_open = false;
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

    /// Opens the account menu by clicking the rail avatar for
    /// real and returns the avatar position the rail recorded.
    fn open_via_avatar(app: &mut App, ctx: &egui::Context, time: &mut f64) -> egui::Pos2 {
        run_empty(app, ctx, 3, time);
        let avatar = app.profile_anchor.expect("the rail records the avatar centre");
        click_at(app, ctx, avatar, time);
        avatar
    }

    /// Clicking the rail avatar opened the
    /// account menu and closed it again in the same frame,
    /// because the rail toggle runs before `draw_account_menu`
    /// in the frame and the menu's outside-click check read
    /// that same opening click (the avatar sits outside the
    /// centred modal) as a dismissal.
    #[test]
    fn avatar_click_opens_account_menu_and_it_stays_open() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        open_via_avatar(&mut app, &ctx, &mut time);
        assert!(app.account_menu_open, "the avatar click opens the account menu");
        run_empty(&mut app, &ctx, 3, &mut time);
        assert!(app.account_menu_open, "the account menu stays open on later frames");
    }

    /// A genuine outside click (well away from both the avatar
    /// and the centred modal) still dismisses the menu.
    #[test]
    fn outside_click_closes_the_account_menu() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        open_via_avatar(&mut app, &ctx, &mut time);
        assert!(app.account_menu_open, "precondition: the menu is open");
        click_at(&mut app, &ctx, egui::pos2(1000.0, 650.0), &mut time);
        assert!(!app.account_menu_open, "an outside click closes the account menu");
    }

    /// Escape still dismisses the menu.
    #[test]
    fn escape_closes_the_account_menu() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        open_via_avatar(&mut app, &ctx, &mut time);
        assert!(app.account_menu_open, "precondition: the menu is open");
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
        assert!(!app.account_menu_open, "Escape closes the account menu");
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
        app.chats = core::model::demo_chats();
        app.screen = Screen::Channels;
        app.filter = core::filter::ChatFilter::Channels;
        // The shell app starts on chat 1, a group: foreign here.
        assert_eq!(app.selected_chat, 1);
        assert!(!app.selection_in_current_filter());
        let mut time = 0.0;
        run_empty(&mut app, &ctx, 3, &mut time);
        assert_eq!(app.selected_chat, 1, "the placeholder never moves the selection");
        app.selected_chat = 5;
        assert!(app.selection_in_current_filter(), "chat 5 is a channel");
        run_empty(&mut app, &ctx, 3, &mut time);
        assert_eq!(app.selected_chat, 5);
    }

    /// Clicking the avatar again toggles the menu closed.
    #[test]
    fn avatar_click_again_toggles_the_account_menu_closed() {
        let ctx = egui::Context::default();
        let mut app = shell_app(&ctx);
        let mut time = 0.0;
        let avatar = open_via_avatar(&mut app, &ctx, &mut time);
        assert!(app.account_menu_open, "precondition: the menu is open");
        click_at(&mut app, &ctx, avatar, &mut time);
        assert!(!app.account_menu_open, "a second avatar click toggles the menu closed");
    }
}
