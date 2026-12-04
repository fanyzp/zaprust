use crate::state::App;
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
        let p = crate::motion::Anim::drive_with(
            &mut self.shell.anim.screen_fade,
            ctx,
            now,
            crate::motion::ease_wa_signature,
        );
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

/// Which drill family a sliding page belongs to: families keep
/// separate key and run state, so a page drilling inside itself
/// (the privacy sub-pages) never fights the panel-level drill
/// that brought the page in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelFamily {
    Panel,
    Sub,
}

/// A stable key for a named panel page (FNV-1a over the name):
/// keys only need to be equal across frames for the same page
/// and different between pages.
pub(crate) fn panel_key_str(name: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl App {
    /// The three state slots of one drill family.
    fn slide_slots(
        &mut self,
        family: PanelFamily,
    ) -> (&mut Option<crate::motion::Anim>, &mut Option<(u64, u8)>, &mut f32) {
        let anim = &mut self.shell.anim;
        match family {
            PanelFamily::Panel => (&mut anim.panel_slide, &mut anim.panel_key, &mut anim.panel_dir),
            PanelFamily::Sub => {
                (&mut anim.subpanel_slide, &mut anim.subpanel_key, &mut anim.subpanel_dir)
            }
        }
    }

    /// Draws one left-panel page with the WA drill slide: when
    /// the family's page key changes between frames, the new
    /// page slides in over the panel on the motion system's
    /// PANEL span (300 ms, WA Web's panel family: transform at
    /// .3s on the signature easing), entering from the right on
    /// a forward step (deeper `depth` than the page it replaces)
    /// and from the left on a back step. WA keeps the old page
    /// static underneath the sliding one; egui cannot snapshot
    /// the old page, so the new page slides over the panel
    /// background the panel frame already painted. The Motion
    /// setting gates the slide: Reduced and Off record the key
    /// and draw the page at rest, instantly. While the run is in
    /// flight the content draws into a clipped child Ui shifted
    /// by the remaining distance, so hit-testing follows the
    /// painted position; at rest the body draws into the
    /// caller's Ui untouched and nothing requests repaints.
    pub(crate) fn with_panel_slide<R>(
        &mut self,
        ui: &mut egui::Ui,
        key: u64,
        depth: u8,
        body: impl FnOnce(&mut Self, &mut egui::Ui) -> R,
    ) -> R {
        self.panel_slide_impl(ui, PanelFamily::Panel, key, depth, body)
    }

    /// The sub-family drill: a page's own inner pages (the
    /// privacy sub-pages) sliding inside the page. Same
    /// treatment as [`Self::with_panel_slide`], separate state.
    pub(crate) fn with_subpanel_slide<R>(
        &mut self,
        ui: &mut egui::Ui,
        key: u64,
        depth: u8,
        body: impl FnOnce(&mut Self, &mut egui::Ui) -> R,
    ) -> R {
        self.panel_slide_impl(ui, PanelFamily::Sub, key, depth, body)
    }

    fn panel_slide_impl<R>(
        &mut self,
        ui: &mut egui::Ui,
        family: PanelFamily,
        key: u64,
        depth: u8,
        body: impl FnOnce(&mut Self, &mut egui::Ui) -> R,
    ) -> R {
        if !self.settings.motion.slides() {
            let (anim_slot, key_slot, _) = self.slide_slots(family);
            *key_slot = Some((key, depth));
            *anim_slot = None;
            return self.slide_scoped(ui, ui.max_rect(), 0.0, body);
        }
        let mut start_run = false;
        {
            let (_, key_slot, dir_slot) = self.slide_slots(family);
            match *key_slot {
                None => *key_slot = Some((key, depth)),
                Some((prev_key, prev_depth)) if prev_key != key => {
                    *dir_slot = if depth >= prev_depth { 1.0 } else { -1.0 };
                    *key_slot = Some((key, depth));
                    start_run = true;
                }
                _ => {}
            }
        }
        if start_run {
            let anim = self.fresh_anim(crate::motion::dur::PANEL, ui.ctx());
            *self.slide_slots(family).0 = Some(anim);
        }
        let now = ui.ctx().input(|i| i.time);
        let (anim_slot, _, dir_slot) = self.slide_slots(family);
        let p = crate::motion::Anim::drive_with(
            anim_slot,
            ui.ctx(),
            now,
            crate::motion::ease_wa_signature,
        );
        let dir = *dir_slot;
        let rect = ui.max_rect();
        if p >= 0.999 {
            return self.slide_scoped(ui, rect, 0.0, body);
        }
        let dx = dir * (1.0 - p) * rect.width();
        self.slide_scoped(ui, rect, dx, body)
    }

    /// Runs a slide body in a child scope over `rect`,
    /// translated by `dx`, then reserves the space the body
    /// actually used in the parent, with the translation
    /// removed. Every slide branch (disabled, resting, moving)
    /// goes through here, so the body's widgets keep one scope
    /// identity whatever the phase (a scope change mid-visit
    /// would re-key the page's scroll state and visibly jump
    /// it when the slide completes), and a hosting scroll area
    /// keeps the body's full extent even mid-slide: a child
    /// scope alone allocates nothing in its parent, so without
    /// the reservation a long page loses its scrollable extent
    /// until it comes to rest.
    fn slide_scoped<R>(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        dx: f32,
        body: impl FnOnce(&mut Self, &mut egui::Ui) -> R,
    ) -> R {
        let shifted = rect.translate(egui::vec2(dx, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(shifted).layout(*ui.layout()));
        // Clip to the page's own rect, never wider than the
        // clip the caller already had (a scroll area's viewport
        // must keep clipping the sliding content).
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        let out = body(self, &mut child);
        let used = child.min_rect().translate(egui::vec2(-dx, 0.0));
        if used.is_positive() {
            ui.allocate_rect(used, egui::Sense::hover());
        }
        out
    }
}

impl App {
    /// The left list panel in the shape the layout mode needs:
    /// in the two-pane shell its width follows the reference
    /// client's horizontal rule
    /// ([`crate::state::list_panel_width`], state.rs): the
    /// measured desktop floor, the share growth on wide
    /// windows, the yield in the narrow band, with no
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
            let width = crate::state::list_panel_width(root.ctx().content_rect().width());
            egui::Panel::left("chat_list").exact_size(width).resizable(false)
        }
    }
}
