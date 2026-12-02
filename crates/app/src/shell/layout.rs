use crate::state::{effective_list_width, App, Screen};
use crate::theme::rgb;
use eframe::egui::{self, Sense};

impl App {
    /// Whether the content pane (the conversation, or the open
    /// community's home) is the pane on screen in single-pane
    /// mode: a chat was opened, or a community home is up.
    pub(crate) fn content_visible(&self) -> bool {
        self.shell.conversation_open || self.panels.open_community.is_some()
    }
}

impl App {
    /// The invisible resize borders of the frameless window
    /// Thin drag zones along the window's
    /// edges and corners that hand the gesture to the
    /// platform's native resize. A maximized window has no
    /// resize, so the zones are not painted then.
    pub(super) fn paint_resize_borders(&self, ctx: &egui::Context) {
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
}

impl App {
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
    pub(super) fn paint_screen_fade(&mut self, ctx: &egui::Context) {
        let key = (self.shell.screen, self.shell.single_pane && self.content_visible());
        match self.shell.anim.screen_key {
            None => self.shell.anim.screen_key = Some(key),
            Some(prev) if prev != key => {
                self.shell.anim.screen_key = Some(key);
                self.shell.anim.screen_fade =
                    Some(self.fresh_anim(crate::motion::dur::SWITCH, ctx));
            }
            _ => {}
        }
        let now = ctx.input(|i| i.time);
        let p = crate::motion::Anim::drive(&mut self.shell.anim.screen_fade, ctx, now);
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
}

impl App {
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
        if self.shell.single_pane {
            egui::Panel::left("chat_list").exact_size(root.available_width())
        } else {
            egui::Panel::left("chat_list").exact_size(effective_list_width(
                root.ctx().content_rect().width(),
                self.shell.list_panel_pref,
            ))
        }
    }
}

impl App {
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
    /// or portrait mode.
    pub(crate) fn draw_list_splitter(&mut self, root: &egui::Ui) {
        if self.shell.single_pane
            || self.shell.portrait
            || !(self.shell.screen.is_list_screen() || self.shell.screen == Screen::Updates)
        {
            return;
        }
        let ctx = root.ctx();
        let width = effective_list_width(ctx.content_rect().width(), self.shell.list_panel_pref);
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
            self.shell.list_panel_pref = Some(next);
        }
        if response.drag_stopped() && self.shell.list_panel_pref.is_some() {
            self.persist_settings();
        }
        response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
}
