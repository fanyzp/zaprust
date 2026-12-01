//! The single-pane phone arrangement: in every single-pane
//! window (see `LayoutMode` in state.rs) the rail gives way
//! to a floating bottom navigation bar with the four phone
//! tabs (Chat, Updates, Communities, Calls), and the chat
//! list grows a phone header and an archived row
//! (chat_list.rs). Portrait windows (taller than wide) go one
//! step further: a new-chat FAB floats over the chat list,
//! and the Calls tab is re-sliced to the phone reference
//! (calls.rs). Content (an open conversation, a community
//! home) plus the non-tab pages (Starred, Archived, Settings)
//! take the full screen with the bar hidden, the way a phone
//! app behaves. Two-pane windows keep the rail shell; the bar
//! never draws there.

use crate::state::{App, Screen};
use crate::theme::rgb;
use core::filter::total_unread;
use eframe::egui::{self, Align2, CornerRadius, FontId, Pos2, Rect, Sense, Vec2};

/// The floating bar's own height: the icon on its selected
/// pill and the label under it, nothing more.
const NAV_BAR_H: f32 = 64.0;

/// The bar's margin from the window's bottom edge (the liquid
/// float: the bar hovers over the panel ground instead of
/// being attached to the window's edges).
const NAV_BAR_BOTTOM: f32 = 14.0;

/// The bar's margin from the window's side edges.
const NAV_BAR_SIDE: f32 = 16.0;

/// The pill's maximum width: the bar hugs its four tabs instead
/// of stretching across the window, so on any window wider than
/// the cap it sits centered with growing side margins, the way
/// a floating pill reads. Narrower windows keep the plain side
/// margins.
const NAV_BAR_MAX_W: f32 = 320.0;

/// The bottom content margin scrollable tab screens carry
/// while the floating bar is up: the pill height plus its
/// margin from the window's bottom edge. The bar overlays
/// the screens and reserves no space, so screens render
/// full-height and their content passes behind the pill;
/// this inset extends the scrollable extent so the last row
/// can always scroll fully clear of the pill.
pub(crate) const NAV_SCROLL_INSET: f32 = NAV_BAR_H + NAV_BAR_BOTTOM;

/// The floating bar's rect inside the window: width capped
/// at NAV_BAR_MAX_W and centered, resting on the bottom
/// margin. Pure geometry, so the graded sizes can pin it in
/// tests: the bar is always fully inside the window, at any
/// width.
fn nav_bar_rect(window: Rect) -> Rect {
    let width = (window.width() - 2.0 * NAV_BAR_SIDE).min(NAV_BAR_MAX_W);
    let left = window.left() + (window.width() - width) / 2.0;
    Rect::from_min_max(
        Pos2::new(left, window.bottom() - NAV_BAR_BOTTOM - NAV_BAR_H),
        Pos2::new(left + width, window.bottom() - NAV_BAR_BOTTOM),
    )
}

/// One tab's slot inside the bar: the bar's inner rect (a
/// small horizontal inset so the end pills clear the bar's
/// rounded ends) split into four equal columns. The slots are
/// computed from the bar rect, never laid out by a horizontal
/// layout: egui's item spacing would stack on top of four
/// quarter-width slots and push the last tab 24 pt past the
/// window's right edge.
fn nav_slot(bar: Rect, index: usize) -> Rect {
    let inner = bar.shrink2(Vec2::new(8.0, 0.0));
    let slot_w = inner.width() / 4.0;
    Rect::from_min_size(
        Pos2::new(inner.left() + slot_w * index as f32, bar.top()),
        Vec2::new(slot_w, bar.height()),
    )
}

/// The one floating action button shape: a 56 pt circle, the
/// same shape as the conversation's scroll-to-bottom button.
/// Every FAB on every tab uses this size and shape, so the
/// floating action reads as one language across screens.
const FAB_SIZE: f32 = 56.0;

/// The floating action buttons' rect: bottom right, one gap
/// above the floating bar's top edge (the gap the attached
/// bar's FAB kept), the same side inset as the bar.
fn fab_rect(content: Rect, size: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            content.right() - size - 16.0,
            content.bottom() - NAV_BAR_BOTTOM - NAV_BAR_H - size - 16.0,
        ),
        Vec2::splat(size),
    )
}

impl App {
    /// Whether the bottom navigation bar is on screen this
    /// frame: single-pane mode, on one of the tab screens,
    /// with no full-screen content over it. An open
    /// conversation or community home hides the bar; so do
    /// Starred, Archived and Settings, which are full-screen
    /// pages, not tabs.
    pub(crate) fn bottom_nav_visible(&self) -> bool {
        self.shell.single_pane
            && !self.content_visible()
            && matches!(
                self.shell.screen,
                Screen::Chats
                    | Screen::Channels
                    | Screen::Groups
                    | Screen::Communities
                    | Screen::Calls
                    | Screen::Updates
            )
    }

    /// The bottom scroll inset for tab screens this frame:
    /// the overlay token while the bar is up, nothing while
    /// it is hidden, so full-screen pages keep their full
    /// scrollable extent.
    pub(crate) fn nav_scroll_inset(&self) -> f32 {
        if self.bottom_nav_visible() {
            NAV_SCROLL_INSET
        } else {
            0.0
        }
    }

    /// Whether the new-chat FAB floats over the chat list:
    /// portrait mode on a chats-family tab, no content open.
    pub(crate) fn portrait_fab_visible(&self) -> bool {
        self.shell.portrait
            && !self.content_visible()
            && matches!(self.shell.screen, Screen::Chats | Screen::Channels | Screen::Groups)
    }

    /// Whether the new-call FAB floats over the Calls tab:
    /// portrait mode on the Calls tab, no content open. The
    /// reference phone log carries its own call FAB, distinct
    /// from the chat list's compose FAB.
    pub(crate) fn portrait_calls_fab_visible(&self) -> bool {
        self.shell.portrait && !self.content_visible() && self.shell.screen == Screen::Calls
    }

    /// Bottom-bar navigation: the rail button's state changes,
    /// minus the rail. Lands on the tab's list (an open
    /// conversation closes back to it) with the tab's filter.
    fn portrait_tab_go(&mut self, screen: Screen) {
        self.shell.screen = screen;
        self.shell.conversation_open = false;
        self.chatlist.filter = screen.filter();
        self.panels.open_community = None;
        self.panels.community_home_from_overview = false;
        self.panels.community_origin = None;
    }

    /// The bottom navigation bar: four tabs in the phone order
    /// (Chat, Updates, Communities, Calls) on a floating pill.
    /// The pill is a foreground overlay: no panel, no reserved
    /// strip and no background behind or around it, so the
    /// pill itself is the only surface and the screens render
    /// full-height underneath it. The pill is a content-hugging
    /// capsule (width capped and centered, full-round ends)
    /// filled with the rail's surface token, carried by
    /// its soft shadow and the specular top edge alone. No
    /// hairline ring: the design standard gives floating
    /// surfaces their edge from value and shadow, not from an
    /// outline.
    pub(crate) fn draw_bottom_nav(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let motion = self.settings.motion;
        let unread = total_unread(&self.chatlist.chats);
        let mut go: Option<Screen> = None;
        let bar = nav_bar_rect(root.ctx().content_rect());
        egui::Area::new(egui::Id::unique("bottom_nav"))
            .fixed_pos(bar.min)
            .order(egui::Order::Foreground)
            .movable(false)
            .show(root.ctx(), |ui| {
                let (alloc, _) = ui.allocate_exact_size(bar.size(), egui::Sense::hover());
                let painter = ui.painter();
                let radius = CornerRadius::same((NAV_BAR_H / 2.0) as u8);
                painter.add(crate::theme::glass_shadow(t).as_shape(alloc, radius));
                painter.rect_filled(alloc, radius, crate::theme::glass_bar_fill(t));
                let chats_selected =
                    matches!(self.shell.screen, Screen::Chats | Screen::Channels | Screen::Groups);
                let tabs = [
                    (
                        Screen::Chats,
                        BottomTab {
                            key: "nav.chats",
                            icon: crate::icons::Icon::ChatLines,
                            label: crate::i18n::t("nav.chats"),
                            selected: chats_selected,
                            badge: unread,
                            dot: false,
                        },
                    ),
                    (
                        Screen::Updates,
                        BottomTab {
                            key: "nav.updates",
                            icon: crate::icons::Icon::Status,
                            label: crate::i18n::t("nav.updates"),
                            selected: self.shell.screen == Screen::Updates,
                            badge: 0,
                            dot: self.updates_has_unviewed(),
                        },
                    ),
                    (
                        Screen::Communities,
                        BottomTab {
                            key: "nav.communities",
                            icon: crate::icons::Icon::Communities,
                            label: crate::i18n::t("nav.communities"),
                            selected: self.shell.screen == Screen::Communities,
                            badge: 0,
                            dot: false,
                        },
                    ),
                    (
                        Screen::Calls,
                        BottomTab {
                            key: "nav.calls",
                            icon: crate::icons::Icon::Phone,
                            label: crate::i18n::t("nav.calls"),
                            selected: self.shell.screen == Screen::Calls,
                            badge: 0,
                            dot: false,
                        },
                    ),
                ];
                for (index, (screen, tab)) in tabs.into_iter().enumerate() {
                    if bottom_tab(ui, t, motion, nav_slot(alloc, index), tab) {
                        go = Some(screen);
                    }
                }
            });
        if let Some(screen) = go {
            self.portrait_tab_go(screen);
        }
    }

    /// The new-chat floating action button: floats at the chat
    /// list's bottom right, above the floating bar. It opens
    /// the unified new-chat popup, the same flow the chat list
    /// header's compose action opens, never a second flow.
    pub(crate) fn draw_new_chat_fab(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let motion = self.settings.motion;
        let size = FAB_SIZE;
        let rect = fab_rect(root.ctx().content_rect(), size);
        let mut clicked = false;
        egui::Area::new(egui::Id::unique("portrait_fab"))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                let fill = fab_fill_animated(ui, t, "portrait_fab", &resp);
                // The activation pop, on the painted body only:
                // the allocation never moves, so nothing around
                // the button shifts while it swells.
                let pop =
                    crate::anim::activation_pop(ui, "portrait_fab", false, resp.clicked(), motion);
                let body = Rect::from_center_size(r.center(), r.size() * pop);
                paint_fab(ui.painter(), t, body, fill);
                crate::icons::draw(
                    ui.painter(),
                    crate::icons::Icon::Edit,
                    r.center(),
                    26.0 * pop,
                    rgb(t.on_accent()),
                    fill,
                );
                if resp.clicked() {
                    clicked = true;
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::i18n::t("chats.new_chat"));
            });
        if clicked {
            self.panels.new_chat.open = true;
        }
    }

    /// The Calls tab's floating action button: the reference
    /// phone log's green phone-plus action, floating where the
    /// chat FAB floats on its tab, in the same circle shape and
    /// size. It opens the new call contact picker, the same flow
    /// the Calls header's new call button opens in the other modes.
    pub(crate) fn draw_calls_fab(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let motion = self.settings.motion;
        let size = FAB_SIZE;
        let rect = fab_rect(root.ctx().content_rect(), size);
        let mut clicked = false;
        egui::Area::new(egui::Id::unique("portrait_calls_fab"))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                let fill = fab_fill_animated(ui, t, "portrait_calls_fab", &resp);
                // The activation pop, on the painted body only:
                // the allocation never moves, so nothing around
                // the button shifts while it swells.
                let pop = crate::anim::activation_pop(
                    ui,
                    "portrait_calls_fab",
                    false,
                    resp.clicked(),
                    motion,
                );
                let body = Rect::from_center_size(r.center(), r.size() * pop);
                paint_fab(ui.painter(), t, body, fill);
                crate::icons::draw(
                    ui.painter(),
                    crate::icons::Icon::AddCall,
                    r.center(),
                    26.0 * pop,
                    rgb(t.on_accent()),
                    fill,
                );
                if resp.clicked() {
                    clicked = true;
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::i18n::t("calls.new_call"));
            });
        if clicked {
            self.calls.picker_search.clear();
            self.calls.picker_open = true;
        }
    }
}

/// Paints one FAB: the floating layer's soft card shadow under
/// an accent circle. Shared by every FAB so shape, size and lift
/// can never drift apart between tabs.
fn paint_fab(painter: &egui::Painter, t: core::theme::Tokens, r: Rect, fill: egui::Color32) {
    // The radius follows the rect, not the constant, so a
    // caller painting a popped (scaled) body still gets a true
    // circle; at rest the rect is exactly FAB_SIZE across.
    let radius = r.width() / 2.0;
    painter.add(crate::theme::overlay_shadow(t).as_shape(r, CornerRadius::same(radius as u8)));
    painter.circle_filled(r.center(), radius, fill);
}

/// The FABs' shared fill: accent at rest, crossfading toward
/// its hover and pressed steps through the shared factors, so
/// the wash eases on HOVER and PRESS (and snaps under Motion
/// Off) like the surfaces the buttons float over, instead of
/// jumping between hard steps.
fn fab_fill_animated(
    ui: &egui::Ui,
    t: core::theme::Tokens,
    key: &'static str,
    resp: &egui::Response,
) -> egui::Color32 {
    let hov = crate::anim::hover_factor(ui, ("fab", key), resp.hovered());
    let press = crate::anim::press_factor(ui, ("fab", key), resp.is_pointer_button_down_on());
    let hovered = core::theme::mix(t.accent, core::theme::hover_step(t.accent), hov);
    rgb(core::theme::mix(hovered, core::theme::pressed_step(t.accent), press))
}

/// One bottom navigation tab's content: its identity for the
/// interaction id, its glyph and label, and its state.
struct BottomTab<'a> {
    key: &'a str,
    icon: crate::icons::Icon,
    label: String,
    selected: bool,
    badge: u32,
    dot: bool,
}

/// One bottom navigation tab, painted inside its slot of the
/// floating bar: the icon on a filled pill while selected
/// (the rail's selected treatment: the top ladder rung with
/// the glyph in the primary tone), the label under
/// it (semibold while selected), an unread count pill at the
/// icon's top right in the chat row badge's language, or the
/// unviewed dot where the tab's state is a marker, not a
/// count.
/// Everything is positioned from the slot rect, so a tab can
/// never drift out of the bar. The icon pops once when the tab
/// is activated (the switch itself is instant; the pop is
/// paint-only, at the Motion setting's amplitude). Returns
/// true on click.
fn bottom_tab(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    motion: crate::motion::MotionSetting,
    slot: Rect,
    tab: BottomTab<'_>,
) -> bool {
    let BottomTab { key, icon, label, selected, badge: badge_count, dot } = tab;
    let label = label.as_str();
    let response = ui.interact(slot, egui::Id::unique(("portrait_tab", key)), Sense::click());
    let clicked = response.clicked();
    // The switch fires through the selection edge inside the
    // helper; a tap on the already-selected tab fires here.
    let pop = crate::anim::activation_pop(
        ui,
        ("portrait_tab", key),
        selected,
        selected && clicked,
        motion,
    );
    let icon_center = Pos2::new(slot.center().x, slot.top() + 21.0);
    let pill = egui::Rect::from_center_size(icon_center, Vec2::new(56.0, 30.0));
    // The background actually behind the glyph, handed to the
    // icon painter so knocked-out details (the chats bubble's
    // lines) open onto the surface the user sees: the selected
    // pill's fill when selected, the bar's own fill at rest,
    // the hover or pressed wash while those run.
    let mut glyph_bg = crate::theme::glass_bar_fill(t);
    if selected {
        // The selected pill: the rail's selected language, a
        // filled pill on the ladder's top rung (the bg_search
        // token stepped a touch toward the ink, the rail
        // button's exact fill), with the glyph in the primary
        // text tone. The accent survives only in the tab's
        // badge and dot markers, the rail's semantics. The
        // glyph background follows the same fill so knocked-out
        // details open onto the pill the user sees.
        glyph_bg = rgb(core::theme::mix(t.bg_search, t.text_primary, 0.03));
        ui.painter().rect_filled(
            pill,
            CornerRadius::same((pill.height() / 2.0).round() as u8),
            glyph_bg,
        );
    } else {
        // Unselected hover and pressed washes run through the
        // shared factors, crossfading on HOVER and PRESS like
        // the rail buttons instead of snapping between fills.
        let hov = crate::anim::hover_factor(ui, ("portrait_tab", key), response.hovered());
        let press = crate::anim::press_factor(
            ui,
            ("portrait_tab", key),
            response.is_pointer_button_down_on(),
        );
        if press > 0.001 {
            let pressed = core::theme::pressed_step(t.bg_panel_alt);
            let fill = core::theme::mix(t.bg_panel_alt, pressed, press);
            glyph_bg = rgb(fill);
            ui.painter().rect_filled(
                pill,
                CornerRadius::same((pill.height() / 2.0).round() as u8),
                rgb(fill),
            );
        } else if hov > 0.001 {
            let fill = core::theme::mix(t.bg_panel, t.bg_panel_alt, hov);
            glyph_bg = rgb(fill);
            ui.painter().rect_filled(
                pill,
                CornerRadius::same((pill.height() / 2.0).round() as u8),
                rgb(fill),
            );
        }
    }
    let color = if selected { rgb(t.text_primary) } else { rgb(t.text_secondary) };
    // The rail's two-style language: outline at rest, filled
    // while hovered or selected.
    if selected || response.hovered() {
        crate::icons::draw_filled(
            ui.painter(),
            icon,
            icon_center,
            crate::icons::SIZE_TAB * pop,
            color,
            glyph_bg,
        );
    } else {
        crate::icons::draw(
            ui.painter(),
            icon,
            icon_center,
            crate::icons::SIZE_TAB * pop,
            color,
            glyph_bg,
        );
    }
    if badge_count > 0 {
        // The count badge at the icon's top right, painted by
        // the shared badge component.
        let text = core::filter::format_count(u64::from(badge_count));
        let size = crate::widgets::badge_size(ui, &text, 1.0);
        crate::widgets::paint_badge(
            ui.painter(),
            icon_center + Vec2::new(16.0, -11.0),
            &text,
            size,
            t,
            false,
            1.0,
        );
    }
    if dot {
        // The unviewed dot at the icon's top right: a plain
        // accent disc, the reference bar's marker for a tab
        // with unseen content and no count to show.
        ui.painter().circle_filled(icon_center + Vec2::new(13.0, -9.0), 4.5, rgb(t.accent));
    }
    let (label_font, label_color) = if selected {
        (crate::theme::semibold(10.0), rgb(t.text_primary))
    } else {
        (FontId::proportional(10.0), rgb(t.text_secondary))
    };
    ui.painter().text(
        Pos2::new(slot.center().x, slot.top() + 47.0),
        Align2::CENTER_CENTER,
        label,
        label_font,
        label_color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label);
    clicked
}

#[cfg(test)]
mod tests {
    use super::{
        fab_rect, nav_bar_rect, nav_slot, NAV_BAR_BOTTOM, NAV_BAR_H, NAV_BAR_MAX_W, NAV_BAR_SIDE,
        NAV_SCROLL_INSET,
    };
    use eframe::egui::{Pos2, Rect, Vec2};

    /// A full window of the given physical width (a 844-tall
    /// window, the graded portrait height), in points.
    fn window(width: f32) -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(width, 844.0))
    }

    #[test]
    fn floating_bar_stays_inside_the_window() {
        // The graded portrait widths, in points at the portrait
        // density: the pill hugs its tabs at the capped width,
        // sits centered with side margins at least the minimum,
        // and never reaches a window edge.
        for width in [400.0, 433.3] {
            let bar = nav_bar_rect(window(width));
            assert_eq!(bar.width(), NAV_BAR_MAX_W);
            assert!((bar.left() - (width - bar.right())).abs() < 1e-4);
            assert!(bar.left() >= NAV_BAR_SIDE);
            assert_eq!(window(width).bottom() - bar.bottom(), NAV_BAR_BOTTOM);
            assert!(bar.width() < width);
        }
        // A window narrower than the cap plus margins: the
        // pill takes the width the side margins leave.
        let bar = nav_bar_rect(window(340.0));
        assert_eq!(bar.left(), NAV_BAR_SIDE);
        assert_eq!(bar.width(), 340.0 - 2.0 * NAV_BAR_SIDE);
    }

    #[test]
    fn tab_slots_are_equal_and_inside_the_bar() {
        // The round-4 crop, pinned shut: four slots of exactly
        // the inner width over four, the last slot ending at
        // the bar's inner right edge, never past it.
        for width in [400.0, 433.3] {
            let bar = nav_bar_rect(window(width));
            let slots: Vec<Rect> = (0..4).map(|i| nav_slot(bar, i)).collect();
            let w = slots[0].width();
            assert!(slots.iter().all(|s| (s.width() - w).abs() < 1e-4));
            assert_eq!(slots[0].left(), bar.left() + 8.0);
            assert!((slots[3].right() - (bar.right() - 8.0)).abs() < 1e-4);
            assert!(slots[3].right() < width);
            for pair in slots.windows(2) {
                assert!((pair[1].left() - pair[0].right()).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn fab_floats_one_gap_above_the_bar() {
        let content = Rect::from_min_max(Pos2::ZERO, Pos2::new(433.3, 937.8));
        let bar = nav_bar_rect(content);
        let fab = fab_rect(content, 56.0);
        assert!((bar.top() - fab.bottom() - 16.0).abs() < 1e-4);
        assert!((content.right() - fab.right() - 16.0).abs() < 1e-4);
        assert_eq!(fab.size(), Vec2::splat(56.0));
    }

    #[test]
    fn scroll_inset_is_the_pill_plus_its_bottom_margin() {
        assert_eq!(NAV_SCROLL_INSET, NAV_BAR_H + NAV_BAR_BOTTOM);
        assert_eq!(NAV_SCROLL_INSET, 78.0);
    }
}
