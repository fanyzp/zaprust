//! Dock building blocks for the profile panel: the card, row and
//! section primitives in the WhatsApp info layout language, the
//! shared header, and the per-kind body sections the panel in
//! `super::panel` composes.

use super::ProfileIntents;
use crate::icons::Icon;
use crate::theme::{medium, rgb, SP_1, SP_2, SP_3, SP_SECTION, TEXT_BODY};
use crate::widgets::{chip, paint_chat_avatar_photo, verified_badge};
use core::model::Chat;
use core::theme::Tokens;
use eframe::egui::{self, CornerRadius, RichText, Stroke};

/// The centered profile header shared by every variant: large
/// avatar, name with verified / AI badges, one status line under
/// it. `title` is the display title the caller resolved through
/// the shared `display_chat_title`, so the self chat carries its
/// "(You)" form here like every other surface;
/// `subtitle` is resolved by the caller (presence for users,
/// member count for groups, the AI line for AI contacts).
pub(super) fn profile_header(
    ui: &mut egui::Ui,
    t: Tokens,
    chat: &Chat,
    title: &str,
    subtitle: &str,
    photo: Option<egui::TextureId>,
    own_account: bool,
) {
    // The whole identity block centres on the dock's axis through
    // layout alone: the avatar is allocated inside a centred
    // layout and painted into the rect it was allocated (the old
    // code painted at a centre computed from a different rect),
    // and the name row centres as one unit, badges included, via
    // the layout's main alignment (the old code centred it by
    // hand-measured arithmetic that under-counted the badges and
    // forgot the item spacing, landing the group left of centre
    // whenever a badge was present).
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(96.0, 96.0), egui::Sense::hover());
        if own_account {
            crate::widgets::paint_chat_avatar_photo_own(
                ui.painter(),
                rect.center(),
                48.0,
                chat,
                photo,
            );
        } else {
            paint_chat_avatar_photo(ui.painter(), rect.center(), 48.0, chat, photo);
        }
    });
    ui.add_space(SP_2);
    // The name row is painted on one measured line. egui has no
    // primitive that centres a row of siblings as a group
    // (`main_align` aligns content inside a widget, not between
    // widgets), and nothing in this row is interactive, so the
    // group is composed directly: measure the name, add the real
    // badge widths and the real item spacing, and start the
    // group at centre minus half the total. Allocation and paint
    // use the same numbers, so the group is centred by
    // construction, badges or not.
    let name_font = crate::theme::semibold(19.0);
    let name_w = ui
        .painter()
        .layout_no_wrap(title.to_owned(), name_font.clone(), rgb(t.text_primary))
        .size()
        .x;
    let gap = ui.spacing().item_spacing.x;
    let mut total = name_w;
    if chat.verified {
        total += gap + 18.0;
    }
    if chat.meta_ai {
        total += gap + 22.0;
    }
    if title_scrolls(ui.available_width(), total) {
        // The overflowing title: the title
        // group scrolls horizontally inside a strip held off
        // the dock's edges by the title margin, so the full
        // name is reachable and the text never touches the
        // container's edge. Scrolling is the user's (wheel or
        // drag); nothing animates on its own.
        let viewport_w = ui.available_width() - 2.0 * DOCK_TITLE_MARGIN;
        ui.horizontal(|ui| {
            ui.add_space(DOCK_TITLE_MARGIN);
            egui::ScrollArea::horizontal()
                .id_salt(("dock_title", chat.id))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .scroll_source(egui::scroll_area::ScrollSource {
                    drag: egui::scroll_area::DragScroll::Always,
                    ..Default::default()
                })
                .max_width(viewport_w)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let (content, _) =
                        ui.allocate_exact_size(egui::vec2(total, 24.0), egui::Sense::hover());
                    paint_title_group(
                        ui.painter(),
                        content.left(),
                        content.center().y,
                        chat,
                        title,
                        &name_font,
                        name_w,
                        gap,
                        t,
                    );
                });
        });
    } else {
        let (row, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
        paint_title_group(
            ui.painter(),
            row.center().x - total / 2.0,
            row.center().y,
            chat,
            title,
            &name_font,
            name_w,
            gap,
            t,
        );
    }
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(subtitle).size(12.0).color(rgb(t.text_secondary)));
    });
}

/// The margin the header title keeps from the dock's edges:
/// a fitting title centres inside this
/// margin box (symmetric, so the centre is the dock's), and
/// an overflowing title scrolls inside it; in neither case
/// does title text reach the container's edge.
pub(super) const DOCK_TITLE_MARGIN: f32 = 16.0;

/// Whether the title group scrolls for a dock row of `row_w`
/// and a measured title group of `content_w`: it scrolls
/// exactly when the group is wider than the margin box.
/// Pure, so the decision is testable without a frame.
pub(super) fn title_scrolls(row_w: f32, content_w: f32) -> bool {
    content_w > row_w - 2.0 * DOCK_TITLE_MARGIN
}

/// Paints the title group (name, then the verified badge,
/// then the AI chip) starting at `x` on the line centred at
/// `cy`: the one paint both the centred layout and the
/// scrolling strip use, so the two can never drift apart.
#[allow(clippy::too_many_arguments)]
fn paint_title_group(
    painter: &egui::Painter,
    mut x: f32,
    cy: f32,
    chat: &Chat,
    title: &str,
    name_font: &egui::FontId,
    name_w: f32,
    gap: f32,
    t: Tokens,
) {
    painter.text(
        egui::pos2(x, cy),
        egui::Align2::LEFT_CENTER,
        title,
        name_font.clone(),
        rgb(t.text_primary),
    );
    x += name_w;
    if chat.verified {
        x += gap;
        verified_badge(painter, egui::pos2(x + 9.0, cy), 8.0, t);
        x += 18.0;
    }
    if chat.meta_ai {
        x += gap;
        crate::widgets::ai_chip(painter, egui::pos2(x, cy), t);
    }
}

// Dock layout metrics: one grid for the whole info dock, so every
// section lines up on the same axes instead of each section
// hand-rolling its own row. The icon axis and label line reuse
// the app-wide popup-row convention (`menu_item_row` in
// widgets.rs centres its icon 19 px in and puts the label at
// 38 px), so the dock reads as part of the same system. Member
// avatars centre on the icon axis and their names start on the
// label line, like every other row.

/// Height of one simple dock row (action rows, stat rows).
pub(super) const DOCK_ROW_H: f32 = 42.0;

/// X of the row icon axis, from the dock content edge.
pub(super) const DOCK_ICON_X: f32 = 19.0;

/// X of the row label line, from the dock content edge.
pub(super) const DOCK_LABEL_X: f32 = 38.0;

/// The least width a member row's name keeps, however long
/// the member label beside it runs. At TEXT_BODY
/// (15 px) 72 px fits a short name, or the head of a longer
/// one plus its ellipsis, so the name always reads as a name
/// and never as nothing; the geometry leaves the
/// column 206 px with the kebab alone (172 with the admin
/// badge too), so the reserve binds only when a label would
/// otherwise eat the whole column.
pub(super) const DOCK_MEMBER_NAME_MIN: f32 = 72.0;

/// Glyph size for row icons.
pub(super) const DOCK_ICON_SIZE: f32 = 20.0;

/// The resting fill rows paint their hover and pressed states
/// from: the dock panel itself. Sections are flat, in the
/// settings page language, so a row's states step from the
/// panel fill the row rests on.
pub(super) fn dock_card_fill(t: Tokens) -> core::theme::Rgb {
    t.bg_panel
}

/// A hairline between two rows of one section, inset to the
/// label line so it runs under the row text, painted at the
/// standard soft alpha (the soft_right_edge recipe): dock
/// sections are long and flat, so their row splits survive,
/// but never at full border contrast (design standard,
/// hairline discipline).
pub(super) fn dock_separator(ui: &mut egui::Ui, t: Tokens) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    let c = rgb(t.border);
    ui.painter().hline(
        (rect.left() + DOCK_LABEL_X)..=rect.right(),
        rect.center().y,
        Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 100)),
    );
}

/// One grouped dock section, flat on the panel: no fill, border
/// or padding of its own. Sections separate by spacing, rows
/// inside a section by hairlines, exactly like a settings page.
/// The grid constants (icon axis, label line) are measured from
/// the dock's content edge, so rows in every section share one
/// alignment. The name keeps the call sites readable; it groups
/// rows, it no longer draws a card.
pub(super) fn dock_card<R>(
    ui: &mut egui::Ui,
    _t: Tokens,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new().show(ui, |ui| {
        // Every section spans the dock's full content width:
        // a section whose body is one short row must not hug
        // its content while its neighbours stretch.
        ui.set_min_width(ui.available_width());
        body(ui)
    })
}

/// Prose on the dock's label line (section captions, the
/// About and description texts): indented by a margin frame,
/// never by a horizontal row. A label inside a horizontal row
/// takes its unwrapped width, so a long caption would size the
/// row, and with it the whole dock, to hundreds of pixels
/// beyond the panel; in a margin frame the same label wraps at
/// the section's width like prose should.
pub(super) fn dock_prose<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin { left: DOCK_LABEL_X as i8, right: 0, top: 0, bottom: 0 })
        .show(ui, body)
        .inner
}

/// A flat dock section with its heading on the label line and
/// an optional one-line caption under it: the standard grouped
/// section of the dock.
pub(super) fn dock_card_section<R>(
    ui: &mut egui::Ui,
    t: Tokens,
    title: &str,
    caption: Option<&str>,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.add_space(SP_SECTION);
    dock_card(ui, t, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(DOCK_LABEL_X);
            ui.label(RichText::new(title).size(12.0).strong().color(rgb(t.text_primary)));
        });
        if let Some(caption) = caption {
            dock_prose(ui, |ui| {
                ui.label(RichText::new(caption).size(12.0).color(rgb(t.text_faint)));
            });
        }
        ui.add_space(SP_1);
        body(ui)
    })
    .inner
}

/// One full-width tappable dock row: an optional icon centred on
/// the shared icon axis, the label on the shared label line, an
/// optional chevron (only for rows that navigate somewhere;
/// action rows pass `false`). Rows without an icon keep the
/// empty column, so every label in the dock starts on the same
/// vertical line.
pub(super) fn dock_row(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Option<(Icon, core::theme::Rgb)>,
    label: &str,
    label_color: core::theme::Rgb,
    chevron: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, DOCK_ROW_H), egui::Sense::click());
    // The fills crossfade through the shared hover and press
    // factors between the same step endpoints.
    let base = dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("dock_row", label), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("dock_row", label), resp.is_pointer_button_down_on());
    if press > 0.001 {
        let fill = core::theme::mix(base, core::theme::pressed_step(base), press);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    }
    if let Some((icon, color)) = icon {
        crate::icons::draw(
            ui.painter(),
            icon,
            egui::pos2(rect.left() + DOCK_ICON_X, rect.center().y),
            DOCK_ICON_SIZE,
            rgb(color),
            rgb(t.bg_panel),
        );
    }
    // The label is laid out as a truncating galley bounded
    // before the chevron:
    // an unbounded text paints past the chevron for
    // ordinary-length titles, such as the Community
    // sibling-group rows that pass raw chat titles.
    let label_x = rect.left() + DOCK_LABEL_X;
    let label_max = if chevron { rect.right() - 28.0 - label_x } else { rect.right() - label_x };
    let mut job = egui::text::LayoutJob::single_section(
        label.to_owned(),
        egui::TextFormat {
            font_id: crate::theme::medium(TEXT_BODY),
            color: rgb(label_color),
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
        egui::TextWrapMode::Truncate,
        label_max.max(0.0),
    );
    let galley = ui.painter().layout_job(job);
    let origin = egui::pos2(label_x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(origin, galley, rgb(label_color));
    if chevron {
        crate::icons::draw(
            ui.painter(),
            Icon::ChevronRight,
            egui::pos2(rect.right() - 14.0, rect.center().y),
            crate::icons::SIZE_ROW,
            rgb(t.text_faint),
            rgb(t.bg_panel),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One dock stat row that navigates (section 25): the same
/// geometry as [`dock_row`], with a right-aligned value and a
/// chevron at the edge, and the shared row's hover and press
/// fills. Returns the row's response.
pub(super) fn dock_stat_row(
    ui: &mut egui::Ui,
    t: Tokens,
    label: &str,
    value: &str,
    separator: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, DOCK_ROW_H), egui::Sense::click());
    let base = dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("dock_stat_row", label), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("dock_stat_row", label), resp.is_pointer_button_down_on());
    if press > 0.001 {
        let fill = core::theme::mix(base, core::theme::pressed_step(base), press);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    }
    ui.painter().text(
        egui::pos2(rect.left() + DOCK_LABEL_X, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crate::theme::medium(TEXT_BODY),
        rgb(t.text_primary),
    );
    ui.painter().text(
        egui::pos2(rect.right() - 26.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        value,
        crate::theme::medium(TEXT_BODY),
        rgb(t.text_secondary),
    );
    crate::icons::draw(
        ui.painter(),
        Icon::ChevronRight,
        egui::pos2(rect.right() - 14.0, rect.center().y),
        crate::icons::SIZE_ROW,
        rgb(t.text_faint),
        rgb(t.bg_panel),
    );
    if separator {
        let c = rgb(t.border);
        ui.painter().hline(
            (rect.left() + DOCK_LABEL_X)..=rect.right(),
            rect.bottom() - 0.5,
            Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 100)),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One native info row: an optional icon on the shared icon
/// axis, the label on the label line, and an optional subtitle
/// under the label (the state line the native info panels put
/// under rows like Disappearing messages, Chat lock and
/// Encryption), with an optional right-aligned value. Two-line
/// rows are taller than [`dock_row`]; the geometry otherwise
/// matches it, hover and press fills included.
#[allow(clippy::too_many_arguments)]
pub(super) fn dock_info_row(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Option<(Icon, core::theme::Rgb)>,
    label: &str,
    subtitle: Option<&str>,
    value: Option<&str>,
    label_color: core::theme::Rgb,
) -> egui::Response {
    let height = if subtitle.is_some() { 56.0 } else { DOCK_ROW_H };
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let base = dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("dock_info_row", label), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("dock_info_row", label), resp.is_pointer_button_down_on());
    if press > 0.001 {
        let fill = core::theme::mix(base, core::theme::pressed_step(base), press);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    }
    if let Some((icon, color)) = icon {
        crate::icons::draw(
            ui.painter(),
            icon,
            egui::pos2(rect.left() + DOCK_ICON_X, rect.center().y),
            DOCK_ICON_SIZE,
            rgb(color),
            rgb(t.bg_panel),
        );
    }
    let label_x = rect.left() + DOCK_LABEL_X;
    let text_max = (rect.right() - 40.0 - label_x).max(0.0);
    let label_y = if subtitle.is_some() { rect.top() + 10.0 } else { rect.center().y - 9.0 };
    let mut job = egui::text::LayoutJob::single_section(
        label.to_owned(),
        egui::TextFormat {
            font_id: crate::theme::medium(TEXT_BODY),
            color: rgb(label_color),
            ..Default::default()
        },
    );
    job.wrap =
        egui::text::TextWrapping::from_wrap_mode_and_width(egui::TextWrapMode::Truncate, text_max);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(label_x, label_y), galley, rgb(label_color));
    if let Some(subtitle) = subtitle {
        let mut job = egui::text::LayoutJob::single_section(
            subtitle.to_owned(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.0),
                color: rgb(t.text_secondary),
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
            egui::TextWrapMode::Truncate,
            text_max,
        );
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(label_x, label_y + 22.0), galley, rgb(t.text_secondary));
    }
    if let Some(value) = value {
        ui.painter().text(
            egui::pos2(rect.right() - 26.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            value,
            crate::theme::medium(TEXT_BODY),
            rgb(t.text_secondary),
        );
        crate::icons::draw(
            ui.painter(),
            Icon::ChevronRight,
            egui::pos2(rect.right() - 14.0, rect.center().y),
            crate::icons::SIZE_ROW,
            rgb(t.text_faint),
            rgb(t.bg_panel),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The on/off word a native info row shows for a boolean
/// state (disappearing messages, chat lock).
pub(super) fn on_off(on: bool) -> String {
    crate::i18n::t(if on { "profile.on" } else { "profile.off" })
}

/// The duration word under the Disappearing messages row:
/// Off, or the picked duration in the picker's own words.
pub(super) fn ephemeral_value(secs: u32) -> String {
    if secs == 0 {
        crate::i18n::t("profile.off")
    } else {
        crate::extras::ephemeral_duration_label(secs)
    }
}

/// The duration picker the native Disappearing row opens,
/// anchored to the row's response: one menu item per duration
/// the wire carries, the current one checked. A pick lands in
/// `intents.ephemeral_pick`, applied by the panel like the old
/// radio section's picks.
pub(super) fn ephemeral_menu(
    t: Tokens,
    resp: &egui::Response,
    current: u32,
    intents: &mut ProfileIntents,
) {
    egui::Popup::menu(resp)
        .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
        .width(208.0)
        .show(|ui| {
            for secs in core::model::EPHEMERAL_OPTIONS {
                let label = crate::extras::ephemeral_duration_label(secs);
                let check = if secs == current { Some("✓") } else { None };
                if crate::widgets::menu_item_icon(ui, t, None, &label, check).clicked() {
                    intents.ephemeral_pick = Some(secs);
                    ui.close();
                }
            }
        });
}

/// The verify-security-code panel body. It paints only real
/// safety-number material: the backend exposes no safety
/// number for any chat in demo or live mode today, so the
/// caller passes `None` and the panel carries the honest
/// empty state below instead of an invented code or QR. When
/// the backend learns to report a safety number, pass its 60
/// digits here and the panel renders the native layout: the
/// code in three lines of four five-digit groups under a
/// white disc carrying the QR of the same material (the QR
/// paint lands with the material, never before it).
pub(crate) fn verify_body(
    ui: &mut egui::Ui,
    t: Tokens,
    chat_title: &str,
    own_chat: bool,
    code: Option<&[String; 12]>,
) {
    ui.add_space(SP_SECTION);
    match code {
        Some(groups) => {
            // The white disc the QR sits in on the native panel.
            ui.vertical_centered(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(208.0, 208.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 104.0, egui::Color32::WHITE);
            });
            ui.add_space(SP_3);
            ui.vertical_centered(|ui| {
                for line in 0..3 {
                    let text = groups[line * 4..line * 4 + 4].join("  ");
                    ui.label(RichText::new(text).size(15.0).color(rgb(t.text_primary)));
                }
            });
        }
        None => {
            ui.vertical_centered(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(96.0, 96.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 48.0, rgb(t.bg_panel_alt));
                crate::icons::draw(
                    ui.painter(),
                    Icon::Lock,
                    rect.center(),
                    32.0,
                    rgb(t.text_secondary),
                    rgb(t.bg_panel_alt),
                );
            });
        }
    }
    ui.add_space(SP_3);
    let text = if own_chat {
        crate::i18n::t("profile.verify_self")
    } else {
        crate::i18n::tf("profile.verify_other", "name", chat_title)
    };
    dock_prose(ui, |ui| {
        ui.label(RichText::new(text).size(12.0).color(rgb(t.text_secondary)));
    });
    if code.is_none() {
        ui.add_space(SP_2);
        dock_prose(ui, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("profile.verify_unavailable"))
                    .size(12.0)
                    .color(rgb(t.text_faint)),
            );
        });
    }
}

/// One member row: the avatar centred on the shared icon axis,
/// the name (and the address, in live lists) on the shared label
/// line, the admin tag and, when the row carries actions, ONE
/// kebab button at the right edge. Per-member actions live in
/// the kebab's menu (progressive disclosure): a member row is a
/// single visual unit, never a row of buttons. Returns the
/// kebab's response so the caller can anchor the menu to it;
/// rows without actions (demo lists) pass `kebab: false` and
/// get `None`.
pub(crate) fn dock_member_row(
    ui: &mut egui::Ui,
    t: Tokens,
    name: &str,
    address: Option<&str>,
    admin: bool,
    kebab: bool,
    photo: Option<egui::TextureId>,
) -> Option<egui::Response> {
    dock_member_row_labeled(ui, t, name, address, admin, kebab, photo, None)
}

/// [`dock_member_row`] with the member's self-chosen label
/// (row 65) riding beside the name, when they set one. The
/// labeled form takes the label as an eighth argument; the
/// row's inputs are all borrowed view data with no natural
/// grouping struct, so the count is allowed here.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dock_member_row_labeled(
    ui: &mut egui::Ui,
    t: Tokens,
    name: &str,
    address: Option<&str>,
    admin: bool,
    kebab: bool,
    photo: Option<egui::TextureId>,
    member_label: Option<&str>,
) -> Option<egui::Response> {
    let seed = (name.bytes().map(u32::from).sum::<u32>() % 8) as u8;
    let mut kebab_resp = None;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), DOCK_ROW_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let row_w = ui.available_width();
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(DOCK_LABEL_X, DOCK_ROW_H), egui::Sense::hover());
            let center = egui::pos2(r.left() + DOCK_ICON_X, r.center().y);
            match photo {
                Some(tex) => crate::widgets::paint_photo_avatar(ui.painter(), center, 15.0, tex),
                None => crate::widgets::paint_avatar(ui.painter(), center, 15.0, false, seed),
            }
            // The text column's budget: the row
            // width minus the avatar reserve, the layout
            // spacings around the column, the member label's
            // measured width and the right controls' measured
            // width (kebab plus the admin badge it paints).
            let spacing = ui.spacing().item_spacing.x;
            let admin_w = if admin {
                ui.ctx().fonts_mut(|f| {
                    f.layout_no_wrap(
                        crate::i18n::t("profile.admin"),
                        medium(10.0),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
                })
            } else {
                0.0
            };
            let mut right_w = 0.0;
            if kebab {
                right_w += 28.0;
            }
            if admin {
                if kebab {
                    right_w += SP_1;
                }
                right_w += admin_w;
            }
            let col_max = (row_w
                - DOCK_LABEL_X
                - spacing
                - if kebab || admin { spacing + right_w } else { 0.0 })
            .max(0.0);
            // The label's charge against the name budget is
            // capped at what the column leaves after the
            // name's own minimum: an uncapped
            // charge lets a long peer-set label drive the
            // name's budget to zero, and the row paints the
            // avatar, the label and the address with no name
            // at all. The label galley below is bounded by
            // the same capped charge, so the label truncates
            // instead of the name vanishing.
            let label_w = member_label
                .map(|label| {
                    let natural = ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(
                            label.to_owned(),
                            egui::FontId::proportional(crate::theme::TEXT_CAPTION),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                    });
                    (spacing + natural).min((col_max - DOCK_MEMBER_NAME_MIN).max(0.0))
                })
                .unwrap_or(0.0);
            let name_max = (col_max - label_w).max(0.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    // The name is a truncating galley bounded
                    // by the column budget: an unbounded
                    // label paints past
                    // the row and over the kebab.
                    let mut job = egui::text::LayoutJob::single_section(
                        name.to_owned(),
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(TEXT_BODY),
                            color: rgb(t.text_primary),
                            ..Default::default()
                        },
                    );
                    job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
                        egui::TextWrapMode::Truncate,
                        name_max,
                    );
                    let galley = ui.painter().layout_job(job);
                    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                    ui.painter().galley(rect.min, galley, rgb(t.text_primary));
                    // The member's own label in this group
                    // (row 65): their words, shown as they set
                    // them, never invented here. Its galley is
                    // bounded by the same capped charge the
                    // name budget paid above, so
                    // name plus spacing plus label never spend
                    // more than the column.
                    if let Some(label) = member_label {
                        let mut job = egui::text::LayoutJob::single_section(
                            label.to_owned(),
                            egui::TextFormat {
                                font_id: egui::FontId::proportional(crate::theme::TEXT_CAPTION),
                                color: rgb(t.accent),
                                ..Default::default()
                            },
                        );
                        job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
                            egui::TextWrapMode::Truncate,
                            (label_w - spacing).max(0.0),
                        );
                        let galley = ui.painter().layout_job(job);
                        let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                        ui.painter().galley(rect.min, galley, rgb(t.accent));
                    }
                });
                if let Some(address) = address {
                    let mut job = egui::text::LayoutJob::single_section(
                        address.to_owned(),
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(crate::theme::TEXT_CAPTION),
                            color: rgb(t.text_faint),
                            ..Default::default()
                        },
                    );
                    job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
                        egui::TextWrapMode::Truncate,
                        col_max,
                    );
                    let galley = ui.painter().layout_job(job);
                    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                    ui.painter().galley(rect.min, galley, rgb(t.text_faint));
                }
            });
            if kebab || admin {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kebab {
                        kebab_resp = Some(crate::widgets::icon_button_on(
                            ui,
                            t,
                            Icon::MoreVert,
                            28.0,
                            &crate::i18n::t("profile.member_actions"),
                            None,
                            core::theme::hover_step(dock_card_fill(t)),
                            core::theme::pressed_step(dock_card_fill(t)),
                        ));
                    }
                    if admin {
                        if kebab {
                            ui.add_space(SP_1);
                        }
                        ui.label(
                            RichText::new(crate::i18n::t("profile.admin"))
                                .font(medium(10.0))
                                .color(rgb(t.accent)),
                        );
                    }
                });
            }
        },
    );
    kebab_resp
}

/// The "Media, links and docs" section: counts computed by the
/// caller from the loaded conversation. Each row opens the
/// gallery on its section (section 25): the counts were always
/// the gallery's index, and now they lead where they promise.
pub(super) fn profile_counts_section(
    ui: &mut egui::Ui,
    t: Tokens,
    media: usize,
    links: usize,
    docs: usize,
    intents: &mut super::ProfileIntents,
) {
    dock_card_section(ui, t, &crate::i18n::t("profile.media"), None, |ui| {
        let media_label = crate::i18n::t("profile.counts_media");
        let links_label = crate::i18n::t("profile.counts_links");
        let docs_label = crate::i18n::t("profile.counts_docs");
        let rows = [
            (media_label.as_str(), media, crate::state::GallerySection::Media),
            (links_label.as_str(), links, crate::state::GallerySection::Links),
            (docs_label.as_str(), docs, crate::state::GallerySection::Docs),
        ];
        for (i, (label, count, section)) in rows.iter().enumerate() {
            if dock_stat_row(ui, t, label, &count.to_string(), i + 1 < rows.len()).clicked() {
                intents.gallery = Some(*section);
            }
        }
    });
}

/// The phone-number block under a contact's name: the small
/// "Phone number" caption and the number itself, at the dock's
/// left edge the way the native contact info panel prints it.
/// The number is the user part of the chat's live JID; demo
/// chats carry no address, so the block is absent there rather
/// than invented.
pub(super) fn phone_block(ui: &mut egui::Ui, t: Tokens, jid: &str) {
    let number = jid.split(['@', ':']).next().unwrap_or(jid);
    let formatted = if number.starts_with('+') || !number.chars().all(|c| c.is_ascii_digit()) {
        number.to_owned()
    } else {
        format!("+{number}")
    };
    ui.add_space(SP_3);
    ui.label(
        RichText::new(crate::i18n::t("profile.phone_number"))
            .size(12.0)
            .color(rgb(t.text_secondary)),
    );
    ui.add_space(SP_1);
    ui.label(RichText::new(formatted).size(14.0).color(rgb(t.text_primary)));
}

/// The shared settings rows of the native info panels, in
/// native order: Starred messages, Disappearing messages
/// (value under the label, picker on click), Chat lock (state
/// under the label, click flips it), Encryption (subtitle
/// variant picked by the caller, click opens the verify
/// panel). Used by the contact body; the group body composes
/// the same rows around its own Notification settings row.
pub(super) fn info_settings_rows(
    ui: &mut egui::Ui,
    t: Tokens,
    ephemeral_secs: u32,
    locked: bool,
    encryption_key: &'static str,
    intents: &mut ProfileIntents,
) {
    if dock_info_row(
        ui,
        t,
        Some((Icon::Star, t.text_secondary)),
        &crate::i18n::t("profile.starred_messages"),
        None,
        None,
        t.text_primary,
    )
    .clicked()
    {
        intents.open_starred = true;
    }
    let resp = dock_info_row(
        ui,
        t,
        Some((Icon::Schedule, t.text_secondary)),
        &crate::i18n::t("profile.disappearing"),
        Some(&ephemeral_value(ephemeral_secs)),
        None,
        t.text_primary,
    );
    ephemeral_menu(t, &resp, ephemeral_secs, intents);
    if dock_info_row(
        ui,
        t,
        Some((Icon::Shield, t.text_secondary)),
        &crate::i18n::t("profile.chat_lock"),
        Some(&on_off(locked)),
        None,
        t.text_primary,
    )
    .clicked()
    {
        intents.toggle_lock = true;
    }
    if dock_info_row(
        ui,
        t,
        Some((Icon::Lock, t.text_secondary)),
        &crate::i18n::t("profile.encryption"),
        Some(&crate::i18n::t(encryption_key)),
        None,
        t.text_primary,
    )
    .clicked()
    {
        intents.open_verify = true;
    }
}

/// The bottom action group of the native info panels:
/// favorites, export, then the danger rows the caller picks
/// (Delete chat for a contact, Exit group for a group). The
/// native Add to list row is absent: this client has no chat
/// lists to add a chat to, and a row that does nothing is
/// worse than no row.
pub(super) fn info_bottom_rows(
    ui: &mut egui::Ui,
    t: Tokens,
    favorite: bool,
    danger: InfoDanger,
    intents: &mut ProfileIntents,
) {
    ui.add_space(SP_2);
    let fav_label =
        crate::i18n::t(if favorite { "profile.remove_favorite" } else { "profile.add_favorite" });
    if dock_info_row(
        ui,
        t,
        Some((Icon::Bookmark, t.text_secondary)),
        &fav_label,
        None,
        None,
        t.text_primary,
    )
    .clicked()
    {
        intents.toggle_favorite = true;
    }
    if dock_info_row(
        ui,
        t,
        Some((Icon::Download, t.text_secondary)),
        &crate::i18n::t("common.export_chat"),
        None,
        None,
        t.text_primary,
    )
    .clicked()
    {
        intents.export = true;
    }
    if dock_info_row(
        ui,
        t,
        Some((Icon::Minus, t.danger)),
        &crate::i18n::t("profile.clear_chat"),
        None,
        None,
        t.danger,
    )
    .clicked()
    {
        intents.clear_chat = true;
    }
    match danger {
        InfoDanger::DeleteChat => {
            if dock_info_row(
                ui,
                t,
                Some((Icon::Delete, t.danger)),
                &crate::i18n::t("profile.delete_chat"),
                None,
                None,
                t.danger,
            )
            .clicked()
            {
                intents.delete_chat = true;
            }
        }
        InfoDanger::ExitGroup => {
            if dock_info_row(
                ui,
                t,
                Some((Icon::LogOut, t.danger)),
                &crate::i18n::t("profile.exit_group"),
                None,
                None,
                t.danger,
            )
            .clicked()
            {
                intents.exit_group = true;
            }
        }
    }
}

/// Which trailing danger row an info panel carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InfoDanger {
    /// A contact panel: Delete chat under Clear chat.
    DeleteChat,
    /// A group panel: Exit group under Clear chat. (The
    /// native Report group row is absent: reports in this
    /// client are per message, there is no group report.)
    ExitGroup,
}

/// The user (DM contact) body in the native contact-info
/// structure: the phone-number block, the About text when the
/// contact carries one, the single Media, links, and docs row
/// with its total count, the settings rows, and the bottom
/// action group. (The native Chat theme row is deferred in
/// this program and absent, like every unbacked row.)
#[allow(clippy::too_many_arguments)]
pub(crate) fn profile_user_body(
    ui: &mut egui::Ui,
    t: Tokens,
    id_line: Option<&str>,
    about: Option<&str>,
    counts: (usize, usize, usize),
    favorite: bool,
    locked: bool,
    ephemeral_secs: u32,
    intents: &mut ProfileIntents,
) {
    if let Some(line) = id_line {
        phone_block(ui, t, line);
    }
    if let Some(about) = about {
        dock_card_section(ui, t, &crate::i18n::t("profile.about"), None, |ui| {
            dock_prose(ui, |ui| {
                ui.label(RichText::new(about).size(12.0).color(rgb(t.text_secondary)));
            });
        });
    }
    ui.add_space(SP_SECTION);
    let total = counts.0 + counts.1 + counts.2;
    if dock_info_row(
        ui,
        t,
        Some((Icon::Image, t.text_secondary)),
        &crate::i18n::t("profile.media"),
        None,
        Some(&total.to_string()),
        t.text_primary,
    )
    .clicked()
    {
        intents.gallery = Some(crate::state::GallerySection::Media);
    }
    dock_separator(ui, t);
    info_settings_rows(ui, t, ephemeral_secs, locked, "profile.encryption_verify", intents);
    dock_separator(ui, t);
    info_bottom_rows(ui, t, favorite, InfoDanger::DeleteChat, intents);
}

/// The AI profile body, in the style of Meta AI's profile: a short
/// capability description under the header, then suggestion chips
/// that drop a starter prompt into the composer. Flat fills only,
/// no gradients: the sparkle avatar in the header carries the AI
/// identity. `description` and `suggestions` are resolved by the
/// caller (the description differs between demo and live data).
pub(crate) fn profile_ai_body(
    ui: &mut egui::Ui,
    t: Tokens,
    description: &str,
    suggestions: &[String],
    intents: &mut ProfileIntents,
) {
    ui.add_space(SP_2);
    ui.label(RichText::new(description).size(12.0).color(rgb(t.text_secondary)));
    ui.add_space(SP_3);
    ui.label(
        RichText::new(crate::i18n::t("profile.ai_suggest_label"))
            .size(12.0)
            .strong()
            .color(rgb(t.text_primary)),
    );
    ui.add_space(SP_1);
    ui.horizontal_wrapped(|ui| {
        for s in suggestions {
            if chip(ui, s, false, t).clicked() {
                intents.suggestion = Some(s.clone());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{dock_member_row, dock_row, title_scrolls, DOCK_TITLE_MARGIN};
    use crate::icons::Icon;

    #[test]
    fn dock_title_scrolls_only_when_it_overflows_the_margin_box() {
        // The dock is 360 wide; the margin box is 328.
        let row = 360.0;
        let box_w = row - 2.0 * DOCK_TITLE_MARGIN;
        assert!(!title_scrolls(row, 120.0), "a short name centres");
        assert!(!title_scrolls(row, box_w), "a name exactly filling the margin box still centres");
        assert!(title_scrolls(row, box_w + 1.0), "one point over the margin box scrolls");
        assert!(title_scrolls(row, 900.0), "a very long name scrolls");
        // The margins take room on both sides: title text
        // can never reach the container's edge in either
        // layout.
        assert!(box_w < row, "the margin box is narrower than the row");
    }

    /// dock_row paints its label
    /// unbounded, so an ordinary sibling-group title overruns
    /// the chevron at the minimum window's 288-wide dock row
    /// (x 16 to 304 in window coordinates). The chevron glyph
    /// is centred at row right - 14, so the label must end by
    /// 280.5 to stay clear of it.
    #[test]
    fn dock_row_truncates_a_long_label_before_its_chevron() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let t = core::theme::Tokens::dark();
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| {
            let rect = eframe::egui::Rect::from_min_max(
                eframe::egui::pos2(16.0, 0.0),
                eframe::egui::pos2(304.0, 42.0),
            );
            let mut row_ui = eframe::egui::Ui::new(
                ctx.clone(),
                eframe::egui::Id::unique("adj19-dock-row"),
                eframe::egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(eframe::egui::Layout::top_down(eframe::egui::Align::Min)),
            );
            dock_row(
                &mut row_ui,
                t,
                Some((Icon::Group, t.text_secondary)),
                "Keluarga Besar Wijaya Kusuma 2026",
                t.text_primary,
                true,
            );
        });
        out.textures_delta.clear();
        let label = out
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                eframe::egui::Shape::Text(text)
                    if text.galley.job.text == "Keluarga Besar Wijaya Kusuma 2026" =>
                {
                    Some(clipped.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("the label paints");
        assert!(
            label.right() <= 280.5,
            "the label ends at {:.1}, past the chevron's left edge (280.5)",
            label.right()
        );
    }

    /// The member row paints its name as
    /// an unbounded label in a non-wrapping horizontal row,
    /// so an ordinary 33-char name ends past the dock's right
    /// edge (304) and over the kebab zone at the minimum
    /// window's 288-wide dock row (x 16 to 304).
    #[test]
    fn dock_member_row_truncates_a_long_name_before_the_kebab() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let t = core::theme::Tokens::dark();
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut kebab_rect = None;
        let mut out = ctx.run_pass(input, |ctx| {
            let rect = eframe::egui::Rect::from_min_max(
                eframe::egui::pos2(16.0, 0.0),
                eframe::egui::pos2(304.0, 42.0),
            );
            let mut row_ui = eframe::egui::Ui::new(
                ctx.clone(),
                eframe::egui::Id::unique("adj20-member-row"),
                eframe::egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(eframe::egui::Layout::top_down(eframe::egui::Align::Min)),
            );
            let kebab = dock_member_row(
                &mut row_ui,
                t,
                "Keluarga Besar Wijaya Kusuma 2026",
                None,
                true,
                true,
                None,
            );
            kebab_rect = kebab.map(|resp| resp.rect);
        });
        out.textures_delta.clear();
        let kebab_rect = kebab_rect.expect("the kebab paints");
        // The kebab's position is not a control. On the defective
        // tree the unbounded name pushes the kebab off the row
        // (302.5..330.5), so its placement is a second
        // discriminating assert below, after the name asserts.
        let name = out
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                eframe::egui::Shape::Text(text)
                    if text.galley.job.text == "Keluarga Besar Wijaya Kusuma 2026" =>
                {
                    Some(clipped.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("the member name paints");
        assert!(
            name.right() <= 268.0,
            "the member name ends at {:.1}, past the kebab's reserve (268)",
            name.right()
        );
        assert!(
            name.right() <= 304.5,
            "the member name ends at {:.1}, past the dock's right edge (304)",
            name.right()
        );
        assert!(
            kebab_rect.right() <= 304.5,
            "the kebab ends at {:.1}, past the dock's right edge (304)",
            kebab_rect.right()
        );
    }
}
