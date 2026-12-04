//! The phone arrangement: in a phone-shaped window
//! (portrait mode, see `LayoutMode` in state.rs) the rail
//! gives way
//! to the phone bottom navigation bar with the four phone
//! tabs (Chat, Updates, Communities, Calls), and the chat
//! list grows a phone header and an archived row
//! (chat_list.rs). Portrait windows go one
//! step further than the plainer single-pane mode: a new-chat FAB floats over the chat list,
//! and the Calls tab is re-sliced to the phone reference
//! (calls.rs). Content (an open conversation, a community
//! home) plus the non-tab pages (Starred, Archived, Settings)
//! take the full screen with the bar hidden, the way a phone
//! app behaves. Every other window, two-pane and single-pane
//! alike, keeps the rail shell; the bar never draws there.

use crate::state::{App, Screen};
use crate::theme::rgb;
use core::filter::total_unread;
use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Vec2};

/// The bottom bar's own height: the icon on its selected
/// pill and the label under it, at the phone bar's
/// proportions, nothing more.
const NAV_BAR_H: f32 = 80.0;

/// The tab glyph's size: the phone bar's icon, a step above
/// the rail tab size.
const TAB_GLYPH_SIZE: f32 = 24.0;

/// The bottom content margin scrollable tab screens carry
/// while the bar is up: the bar's height. The bar overlays
/// the screens and reserves no space, so screens render
/// full-height and their content passes behind the bar;
/// this inset extends the scrollable extent so the last row
/// can always scroll fully clear of the bar.
pub(crate) const NAV_SCROLL_INSET: f32 = NAV_BAR_H;

/// The bottom bar's rect inside the window: the full window
/// width, attached to the bottom edge, the phone bar's own
/// construction. Pure geometry, so the graded sizes can pin
/// it in tests.
fn nav_bar_rect(window: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(window.left(), window.bottom() - NAV_BAR_H),
        Pos2::new(window.right(), window.bottom()),
    )
}

/// One tab's slot inside the bar: the bar split into four
/// equal columns across its full width. The slots are
/// computed from the bar rect, never laid out by a horizontal
/// layout: egui's item spacing would stack on top of four
/// quarter-width slots and push the last tab 24 pt past the
/// window's right edge.
fn nav_slot(bar: Rect, index: usize) -> Rect {
    let slot_w = bar.width() / 4.0;
    Rect::from_min_size(
        Pos2::new(bar.left() + slot_w * index as f32, bar.top()),
        Vec2::new(slot_w, bar.height()),
    )
}

/// The one floating action button shape: a 56 pt circle, the
/// same shape as the conversation's scroll-to-bottom button.
/// Every FAB on every tab uses this size and shape, so the
/// floating action reads as one language across screens.
const FAB_SIZE: f32 = 56.0;

/// The floating action buttons' rect: bottom right, one gap
/// above the bottom bar's top edge, the same side inset the
/// FABs have always kept.
fn fab_rect(content: Rect, size: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(content.right() - size - 16.0, content.bottom() - NAV_BAR_H - size - 16.0),
        Vec2::splat(size),
    )
}

impl App {
    /// Whether the bottom navigation bar is on screen this
    /// frame: portrait mode (the phone shape), on one of the
    /// tab screens,
    /// with no full-screen content over it. An open
    /// conversation or community home hides the bar; so do
    /// Starred, Archived and Settings, which are full-screen
    /// pages, not tabs. The bar follows the portrait flag
    /// alone, so it and the phone arrangement always switch
    /// together: a plainer single-pane window keeps its rail
    /// and never grows the bar.
    pub(crate) fn bottom_nav_visible(&self) -> bool {
        self.shell.portrait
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
        if screen != Screen::Updates {
            // The Updates search is a state of that surface:
            // leaving the tab closes it, like the phone
            // client's search, so it never greets the user
            // stale on return.
            self.panels.updates.portrait_search_open = false;
            self.panels.updates.portrait_search.clear();
        }
    }

    /// The portrait Updates surface: the phone client's
    /// anatomy. The surface's own header rides at the top
    /// (the Pembaruan title with the search icon and the
    /// kebab, or the search state with its back arrow and
    /// the one search field), then the Status card row and
    /// the Channels section in one scroll under it, both
    /// filtered by that one search. The desktop panels'
    /// headers never appear here. The channel create and
    /// find pages, while open, replace the surface whole,
    /// the way they replace the channels panel. The scroll
    /// carries the bottom bar's inset at its foot, so the
    /// last channel row can scroll clear of the bar.
    pub(crate) fn draw_updates_portrait(&mut self, root: &mut egui::Ui) {
        self.channels_request_list();
        if self.panels.channel_create_open {
            self.draw_channel_create_page(root);
            return;
        }
        if self.panels.channel_find_page_open {
            self.draw_channel_find_page(root);
            return;
        }
        let t = self.tokens();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(root, |ui| {
                self.updates_portrait_header(ui);
                ui.add_space(crate::theme::SP_3);
                let query = self.panels.updates.portrait_search.clone();
                crate::widgets::show_scroll_area(
                    ui,
                    "updates_combined",
                    egui::ScrollArea::vertical().auto_shrink([false, false]),
                    |ui| {
                        self.updates_status_section_portrait(ui, &query);
                        ui.add_space(crate::theme::SP_4);
                        self.channels_section(ui, &query);
                        ui.add_space(self.nav_scroll_inset());
                    },
                );
            });
    }

    /// The portrait Updates header: the title bar (the
    /// surface title, the search icon, and the kebab with
    /// Status privacy, the desktop header's one honest
    /// item) or, while the surface search is open, the
    /// search bar: a back arrow and the one field that
    /// filters both sections. Creation lives on the Add
    /// status card and the compose FAB, not here.
    fn updates_portrait_header(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens();
        if self.panels.updates.portrait_search_open {
            ui.horizontal(|ui| {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::ArrowBack,
                    32.0,
                    &crate::i18n::t("common.back"),
                    None,
                )
                .clicked()
                {
                    self.panels.updates.portrait_search_open = false;
                    self.panels.updates.portrait_search.clear();
                }
                ui.add_space(crate::theme::SP_1);
                crate::widgets::search_pill(
                    ui,
                    t,
                    egui::Id::unique("updates_portrait_search"),
                    &crate::i18n::t("updates.search_hint"),
                    &mut self.panels.updates.portrait_search,
                );
            });
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                self.panels.updates.portrait_search_open = false;
                self.panels.updates.portrait_search.clear();
            }
            return;
        }
        let mut privacy = false;
        ui.horizontal(|ui| {
            crate::widgets::panel_title(ui, t, &crate::i18n::t("updates.surface_title"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kebab = crate::widgets::panel_kebab(
                    ui,
                    t,
                    &crate::i18n::t("conversation.more_options"),
                );
                egui::Popup::menu(&kebab)
                    .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
                    .width(220.0)
                    .show(|ui| {
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Lock),
                            &crate::i18n::t("updates.status_privacy"),
                            None,
                        )
                        .clicked()
                        {
                            privacy = true;
                            ui.close();
                        }
                    });
                crate::anim::stock_popup_enter(
                    ui.ctx(),
                    egui::Popup::default_response_id(&kebab),
                    kebab.rect.center(),
                );
                ui.add_space(crate::theme::SP_1);
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::Search,
                    32.0,
                    &crate::i18n::t("updates.search"),
                    None,
                )
                .clicked()
                {
                    self.panels.updates.portrait_search_open = true;
                    ui.ctx().memory_mut(|m| {
                        m.request_focus(egui::Id::unique("updates_portrait_search"));
                    });
                }
            });
        });
        if privacy {
            // Status privacy lives on the Settings privacy
            // page: land there, not on the Settings root
            // (the desktop header kebab's own route).
            self.shell.screen = Screen::Settings;
            self.settings.settings_tab = "Privacy & Security";
            self.shell.settings_page_open = true;
            self.shell.settings_dest_open = true;
            self.shell.conversation_open = false;
        }
    }

    /// Whether the Updates compose FAB floats over the
    /// portrait Updates surface: the phone client carries
    /// a compose action on Updates; ours floats where the
    /// other tabs' FABs float, and yields to the surface's
    /// own pages and its search state.
    pub(crate) fn portrait_updates_fab_visible(&self) -> bool {
        self.shell.portrait
            && !self.content_visible()
            && self.shell.screen == Screen::Updates
            && !self.panels.channel_create_open
            && !self.panels.channel_find_page_open
            && !self.panels.updates.portrait_search_open
    }

    /// The bottom navigation bar: four tabs in the phone order
    /// (Chat, Updates, Communities, Calls) on a full-width bar
    /// attached to the window's bottom edge, the phone
    /// client's own construction. The bar is a foreground
    /// overlay: it reserves no strip, so the screens render
    /// full-height underneath it and the tab screens carry
    /// the scroll inset that clears it. Its fill is the phone
    /// bar's own surface token, the mobile client's measured
    /// bar tone; the value step against the panel ground is
    /// its edge.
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
                painter.rect_filled(
                    alloc,
                    CornerRadius::default(),
                    crate::theme::glass_bar_fill(t),
                );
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

    /// The Updates compose floating action button: the
    /// phone client's compose action on Updates, in the
    /// one FAB shape and float the other tabs use. It opens
    /// the status create menu (Photos & videos, Text), the
    /// Add status card's own menu, anchored to the button.
    pub(crate) fn draw_updates_fab(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let motion = self.settings.motion;
        let size = FAB_SIZE;
        let rect = fab_rect(root.ctx().content_rect(), size);
        let mut media = false;
        let mut composer = false;
        egui::Area::new(egui::Id::unique("portrait_updates_fab"))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                let fill = fab_fill_animated(ui, t, "portrait_updates_fab", &resp);
                let pop = crate::anim::activation_pop(
                    ui,
                    "portrait_updates_fab",
                    false,
                    resp.clicked(),
                    motion,
                );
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
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::i18n::t("updates.composer_title"));
                crate::updates::status_create_menu(ui, t, &resp, &mut media, &mut composer);
            });
        self.open_status_create(media, composer);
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
/// bottom bar: the icon on the native selected tint pill
/// while selected (the chip_active fill, with the glyph in
/// the bar's selected glyph tone, sampled from the owner's
/// mobile reference), the
/// label under it (semibold while selected), an unread
/// count pill at the icon's top right in the chat row
/// badge's language, or the unviewed dot where the tab's
/// state is a marker, not a count.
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
    let icon_center = Pos2::new(slot.center().x, slot.top() + 26.0);
    let pill = egui::Rect::from_center_size(icon_center, Vec2::new(64.0, 32.0));
    // The background actually behind the glyph, handed to the
    // icon painter so knocked-out details (the chats bubble's
    // lines) open onto the surface the user sees: the selected
    // pill's fill when selected, the bar's own fill at rest,
    // the hover or pressed wash while those run.
    let mut glyph_bg = crate::theme::glass_bar_fill(t);
    if selected {
        // The selected pill: the native selected tint, the
        // chip_active token the selected filter chip rests on
        // (measured on the native dark scheme), with the glyph
        // in the bar's own selected glyph tone, sampled from
        // the owner's mobile reference (the pale green the
        // phone bar's active tab wears). The glyph background
        // follows the same fill so knocked-out details open
        // onto the pill the user sees.
        glyph_bg = rgb(t.chip_active);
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
    let color = if selected { rgb(t.nav_selected_glyph) } else { rgb(t.text_secondary) };
    // The rail's two-style language: outline at rest, filled
    // while hovered or selected.
    if selected || response.hovered() {
        crate::icons::draw_filled(
            ui.painter(),
            icon,
            icon_center,
            TAB_GLYPH_SIZE * pop,
            color,
            glyph_bg,
        );
    } else {
        crate::icons::draw(ui.painter(), icon, icon_center, TAB_GLYPH_SIZE * pop, color, glyph_bg);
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
        (crate::theme::semibold(12.0), rgb(t.text_primary))
    } else {
        (crate::theme::medium(12.0), rgb(t.text_secondary))
    };
    ui.painter().text(
        Pos2::new(slot.center().x, slot.top() + 62.0),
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
    use super::{fab_rect, nav_bar_rect, nav_slot, NAV_BAR_H, NAV_SCROLL_INSET};
    use eframe::egui::{Pos2, Rect, Vec2};

    /// A full window of the given physical width (a 844-tall
    /// window, the graded portrait height), in points.
    fn window(width: f32) -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(width, 844.0))
    }

    #[test]
    fn attached_bar_spans_the_window_bottom() {
        // The graded portrait widths, in points at the portrait
        // density: the bar takes the full window width and
        // rests on the bottom edge at its fixed height, the
        // phone bar's construction.
        for width in [340.0, 400.0, 433.3] {
            let bar = nav_bar_rect(window(width));
            assert_eq!(bar.width(), width);
            assert_eq!(bar.left(), window(width).left());
            assert_eq!(bar.right(), window(width).right());
            assert_eq!(bar.bottom(), window(width).bottom());
            assert_eq!(bar.height(), NAV_BAR_H);
        }
    }

    #[test]
    fn tab_slots_are_equal_and_tile_the_bar() {
        // Four slots of exactly the bar width over four, the
        // first starting at the bar's left edge and the last
        // ending at its right edge, no gaps between them.
        for width in [400.0, 433.3] {
            let bar = nav_bar_rect(window(width));
            let slots: Vec<Rect> = (0..4).map(|i| nav_slot(bar, i)).collect();
            let w = slots[0].width();
            assert!(slots.iter().all(|s| (s.width() - w).abs() < 1e-4));
            assert_eq!(slots[0].left(), bar.left());
            assert!((slots[3].right() - bar.right()).abs() < 1e-4);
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
    fn scroll_inset_is_the_bar_height() {
        assert_eq!(NAV_SCROLL_INSET, NAV_BAR_H);
        assert_eq!(NAV_SCROLL_INSET, 80.0);
    }
}
