use crate::state::{App, LIST_PANEL_WIDTH};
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
    /// in the two-pane shell its width is the fixed measured
    /// native width ([`LIST_PANEL_WIDTH`], state.rs): the
    /// owner's layout ruling fixes the panel there, with no
    /// drag splitter and no stored split position. The width
    /// is set exactly on every frame rather than offered as
    /// the panel's default size: egui's resizable panel
    /// prefers its stored size over the default after the
    /// first frame, so a default would freeze the panel at
    /// whatever width the window happened to open with. In
    /// single-pane mode the panel spans the full available
    /// width (in portrait the whole window, since the rail
    /// gives way to the bottom navigation bar there; in the
    /// plainer single-pane mode the width beside the rail),
    /// since the list is then
    /// the only pane. Resizable is off in both shapes:
    /// egui's panel defaults it on, which registers a resize
    /// handle on the panel's right edge (the resize cursor
    /// and a highlighted seam on hover) even at an exact
    /// size, the drag affordance the owner's ruling removed.
    pub(crate) fn list_panel(&self, root: &egui::Ui) -> egui::Panel {
        if self.shell.single_pane {
            egui::Panel::left("chat_list").exact_size(root.available_width()).resizable(false)
        } else {
            egui::Panel::left("chat_list").exact_size(LIST_PANEL_WIDTH).resizable(false)
        }
    }
}
