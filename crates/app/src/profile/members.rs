//! The member-list building blocks of the profile dock:
//! the native member rows (avatar, name, the filled admin
//! pill over the phone number, the self row's tag action),
//! the member section header with its search toggle, the
//! filled-circle Add member row, the mute toggle row, and
//! the group Media row's thumbnail strip. Split out of
//! `super::dock` at the wave B1 landing so the dock file
//! keeps its legacy size; `super::dock` re-exports the row
//! functions so existing call paths are unchanged.

use super::dock::{
    dock_card_fill, DOCK_ICON_SIZE, DOCK_ICON_X, DOCK_LABEL_X, DOCK_MEMBER_NAME_MIN, DOCK_ROW_H,
};
use super::ProfileIntents;
use crate::icons::Icon;
use crate::theme::{medium, rgb, SP_1, SP_SECTION, TEXT_BODY};
use core::theme::Tokens;
use eframe::egui::{self, CornerRadius, RichText};

/// One native toggle row: an icon and label like
/// [`dock_info_row`], with the shared switch hosted at the
/// right edge (the native mute-notifications row on business
/// contact panels and group panels). The whole row is the
/// switch's interaction; returns true on the click that
/// flips it, and the caller applies the flip through the
/// chat-action path.
pub(super) fn dock_toggle_row(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Option<(Icon, core::theme::Rgb)>,
    label: &str,
    on: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, DOCK_ROW_H), egui::Sense::click());
    let base = dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("dock_toggle_row", label), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("dock_toggle_row", label), resp.is_pointer_button_down_on());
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
    ui.painter().text(
        egui::pos2(rect.left() + DOCK_LABEL_X, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crate::theme::medium(TEXT_BODY),
        rgb(t.text_primary),
    );
    let switch_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.right() - crate::widgets::SWITCH_W - 8.0,
            rect.center().y - crate::widgets::SWITCH_H / 2.0,
        ),
        egui::vec2(crate::widgets::SWITCH_W, crate::widgets::SWITCH_H),
    );
    crate::widgets::switch_hosted(
        ui,
        switch_rect,
        t,
        on,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
        resp.has_focus(),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The native thumbnail strip under a group's Media row:
/// up to four square tiles, the chat's newest gallery media
/// as resolved by the caller through the gallery's own
/// texture path. A tile with no pixels yet paints the
/// gallery's neutral tile (never invented imagery); any
/// tile's click opens the gallery on Media, like the row
/// above it.
pub(super) fn media_thumb_strip(
    ui: &mut egui::Ui,
    t: Tokens,
    tiles: &[Option<(egui::TextureId, f32)>],
    intents: &mut ProfileIntents,
) {
    if tiles.is_empty() {
        return;
    }
    ui.add_space(SP_1);
    let gap = 4.0;
    let cell = ((ui.available_width() - gap * (tiles.len() as f32 - 1.0)) / tiles.len() as f32)
        .clamp(48.0, 84.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for tex in tiles {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(cell, cell), egui::Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_MICRO),
                rgb(t.bg_panel_alt),
            );
            match tex {
                Some((id, aspect)) => {
                    super::gallery::paint_cover(ui.painter(), *id, rect, *aspect);
                }
                None => {
                    crate::icons::draw(
                        ui.painter(),
                        Icon::Image,
                        rect.center(),
                        crate::icons::SIZE_CONTROL,
                        rgb(t.text_faint),
                        rgb(t.bg_panel_alt),
                    );
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                intents.gallery = Some(crate::state::GallerySection::Media);
            }
        }
    });
    ui.add_space(SP_1);
}

/// The member section's native header: the "{count} members"
/// title on the label line and the search icon at the right
/// edge. Returns true when the search icon was clicked (the
/// caller toggles its filter field).
pub(super) fn member_header(ui: &mut egui::Ui, t: Tokens, count: usize) -> bool {
    ui.add_space(SP_SECTION);
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_space(DOCK_LABEL_X);
            ui.label(
                RichText::new(crate::i18n::tf(
                    "profile.members_count",
                    "count",
                    &count.to_string(),
                ))
                .size(12.0)
                .strong()
                .color(rgb(t.text_primary)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    Icon::Search,
                    28.0,
                    &crate::i18n::t("profile.search_members"),
                    None,
                )
                .clicked()
                {
                    clicked = true;
                }
            });
        },
    );
    clicked
}

/// The native "Add member" row: a filled accent circle
/// carrying the person-plus glyph, the label in the accent
/// colour. Returns the row's response.
pub(super) fn add_member_row(ui: &mut egui::Ui, t: Tokens) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, DOCK_ROW_H), egui::Sense::click());
    let base = dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("add_member_row",), resp.hovered());
    if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_SMALL), rgb(fill));
    }
    let center = egui::pos2(rect.left() + DOCK_ICON_X, rect.center().y);
    ui.painter().circle_filled(center, 15.0, rgb(t.accent));
    crate::icons::draw(
        ui.painter(),
        Icon::GroupAdd,
        center,
        18.0,
        rgb(t.on_accent()),
        rgb(t.accent),
    );
    ui.painter().text(
        egui::pos2(rect.left() + DOCK_LABEL_X, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::i18n::t("profile.add_member"),
        crate::theme::medium(TEXT_BODY),
        rgb(t.accent),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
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
    dock_member_row_labeled(ui, t, name, address, admin, kebab, photo, None, false).0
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
    self_tag: bool,
) -> (Option<egui::Response>, bool) {
    let seed = (name.bytes().map(u32::from).sum::<u32>() % 8) as u8;
    let mut kebab_resp = None;
    let mut tag_clicked = false;
    // Rows carrying the native right column (the admin pill
    // over the phone number) or the self row's tag action are
    // taller than a plain row.
    let row_h = if admin || address.is_some() || self_tag { 52.0 } else { DOCK_ROW_H };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row_h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let row_w = ui.available_width();
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(DOCK_LABEL_X, DOCK_ROW_H), egui::Sense::hover());
            let center = egui::pos2(r.left() + DOCK_ICON_X, r.center().y);
            match photo {
                Some(tex) => crate::widgets::paint_photo_avatar(ui.painter(), center, 15.0, tex),
                None => crate::widgets::paint_person_avatar(ui.painter(), center, 15.0, name, seed),
            }
            // The text column's budget: the row
            // width minus the avatar reserve, the layout
            // spacings around the column, the member label's
            // measured width and the right controls' measured
            // width (kebab plus the admin badge it paints).
            let spacing = ui.spacing().item_spacing.x;
            // The native right column: the filled "Group
            // admin" pill on top, the phone number under it,
            // both right-aligned. Its width is the wider of
            // the pill (text plus its padding) and the number.
            let pill_w = if admin {
                ui.ctx().fonts_mut(|f| {
                    f.layout_no_wrap(
                        crate::i18n::t("profile.group_admin"),
                        medium(10.0),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
                }) + 18.0
            } else {
                0.0
            };
            let detail_w = address
                .map(|text| {
                    ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(
                            text.to_owned(),
                            egui::FontId::proportional(crate::theme::TEXT_CAPTION),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                    })
                })
                .unwrap_or(0.0);
            let right_col_w = pill_w.max(detail_w);
            let mut right_w = 0.0;
            if kebab {
                right_w += 28.0;
            }
            if right_col_w > 0.0 {
                if kebab {
                    right_w += SP_1;
                }
                right_w += right_col_w;
            }
            let col_max = (row_w
                - DOCK_LABEL_X
                - spacing
                - if kebab || right_col_w > 0.0 { spacing + right_w } else { 0.0 })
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
                if self_tag {
                    // The self row's native green action:
                    // opens the member-label editor for this
                    // group (the caller renders it under the
                    // list when this click lands).
                    let resp = ui.add(
                        egui::Label::new(
                            RichText::new(crate::i18n::t("profile.add_member_tag"))
                                .size(12.0)
                                .color(rgb(t.accent)),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        tag_clicked = true;
                    }
                }
            });
            if kebab || right_col_w > 0.0 {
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
                    if right_col_w > 0.0 {
                        if kebab {
                            ui.add_space(SP_1);
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                            if admin {
                                // The filled admin pill: accent
                                // fill, its on-colour text,
                                // fully rounded.
                                let (pill, _) = ui.allocate_exact_size(
                                    egui::vec2(pill_w, 18.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    pill,
                                    CornerRadius::same(9),
                                    rgb(t.accent),
                                );
                                ui.painter().text(
                                    pill.center(),
                                    egui::Align2::CENTER_CENTER,
                                    crate::i18n::t("profile.group_admin"),
                                    medium(10.0),
                                    rgb(t.on_accent()),
                                );
                                ui.add_space(2.0);
                            }
                            if let Some(address) = address {
                                ui.label(
                                    RichText::new(address)
                                        .size(crate::theme::TEXT_CAPTION)
                                        .color(rgb(t.text_faint)),
                                );
                            }
                        });
                    }
                });
            }
        },
    );
    (kebab_resp, tag_clicked)
}
