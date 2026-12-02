//! The group member section of the profile dock and the
//! group Media row's thumbnail-strip resolver, split out of
//! `super::panel` at the wave B1 landing so the panel file
//! keeps its legacy size. The member section is a free
//! function over the app: it paints the native member list
//! (header with search toggle, Add member row, self row with
//! its tag action, the capped list with its See all tail)
//! and the demo name list, and returns true when a member
//! action asked to close the dock (opening a DM).

use super::dock::{dock_member_row, dock_member_row_labeled, dock_separator, DOCK_LABEL_X};
use super::MemberAction;
use crate::icons::Icon;
use crate::state::{App, Notice, UiConfirm};
use crate::theme::{rgb, SP_1, SP_2};
use crate::widgets::{button, text_field, Btn};
use core::model::ChatKind;
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// The group Media row's thumbnail strip: the newest
/// four gallery media of this chat, resolved through
/// the same texture path the gallery tiles use (wire
/// thumbnails, decoded textures, the demo photo in demo
/// mode). View-once media never paints. A message with
/// no pixels yet paints the gallery's neutral tile and,
/// in live mode, queues its display fetch below.
pub(super) fn group_strip_tiles(
    app: &mut App,
    chat: &core::model::Chat,
    strip_msgs: &[core::model::Message],
    demo_allowed: bool,
    ctx: &egui::Context,
) -> Vec<Option<(egui::TextureId, f32)>> {
    if chat.kind != ChatKind::Group {
        return Vec::new();
    }
    {
        let mut tiles: Vec<Option<(egui::TextureId, f32)>> = Vec::new();
        let mut fetch_ids = Vec::new();
        for msg in strip_msgs {
            let tex = match &msg.kind {
                core::model::MessageKind::Image { .. } => {
                    App::photo_thumb_texture(&mut app.media, app.session.live.as_ref(), ctx, msg.id)
                        .or_else(|| {
                            app.media
                                .textures
                                .get(&msg.id)
                                .map(|h| (h.id(), h.size_vec2().x / h.size_vec2().y.max(1.0)))
                        })
                        .or_else(|| {
                            demo_allowed.then(|| {
                                let handle = app
                                    .media
                                    .photo_texture
                                    .get_or_insert_with(|| crate::media::demo_photo(ctx));
                                (handle.id(), 1.0)
                            })
                        })
                }
                core::model::MessageKind::Video { .. } => {
                    App::video_thumb_texture(&mut app.media, app.session.live.as_ref(), ctx, msg.id)
                }
                core::model::MessageKind::Sticker => app
                    .media
                    .textures
                    .get(&msg.id)
                    .map(|h| (h.id(), h.size_vec2().x / h.size_vec2().y.max(1.0))),
                _ => None,
            };
            if tex.is_none()
                && app.session.live.is_some()
                && matches!(msg.kind, core::model::MessageKind::Image { .. })
                && !app.media.photo_fetch.contains_key(&msg.id)
            {
                fetch_ids.push(msg.id);
            }
            tiles.push(tex);
        }
        for id in fetch_ids {
            app.ensure_photo_fetch(id);
        }
        tiles
    }
}

/// The member section of the group info panel (live list
/// wins over demo names). Each row is one clean unit; every
/// per-member action lives in the row's kebab menu. Returns
/// true when the dock should close (a member's Message
/// action opened their DM).
#[allow(clippy::too_many_arguments)]
pub(super) fn members_section(
    app: &mut App,
    ui: &mut egui::Ui,
    t: Tokens,
    chat: &core::model::Chat,
    live_members: &Option<Vec<crate::state::MemberRow>>,
    members: &[String],
    extra_members: usize,
    ctx: &egui::Context,
) -> bool {
    let mut close_requested = false;
    // Members (live list wins over demo names).
    // Each row is one clean unit; every per-member
    // action lives in the row's kebab menu.
    if chat.kind == ChatKind::Group {
        if let Some(live_list) = &live_members {
            // The painted list is capped:
            // a group can exceed 1,000 members,
            // and painting every row (plus a
            // per-member avatar lookup) every
            // frame degrades the whole panel. The
            // "See all" tail below is a real
            // action: it lifts the cap.
            const MEMBER_LIST_CAP: usize = 200;
            if super::dock::member_header(ui, t, live_list.len()) {
                app.panels.groups.member_search_open = !app.panels.groups.member_search_open;
            }
            if app.panels.groups.member_search_open {
                let w = ui.available_width();
                text_field(
                    ui,
                    t,
                    &mut app.panels.groups.member_search,
                    &crate::i18n::t("profile.search_members"),
                    w,
                );
                ui.add_space(SP_1);
            }
            // The native Add member row
            // leads the live list too: it
            // opens the inline add form
            // here, in the member section,
            // not only in the settings card.
            if super::dock::add_member_row(ui, t).clicked() {
                app.panels.add_member_open = !app.panels.add_member_open;
                app.panels.add_participant_input.clear();
            }
            if app.panels.add_member_open {
                ui.add_space(SP_1);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if button(ui, t, "Add", Btn::Primary).clicked() {
                            app.group_participant_op(chat.id, None, backend::ParticipantOp::Add);
                            app.panels.add_participant_input.clear();
                            app.panels.add_member_open = false;
                        }
                        let w = ui.available_width();
                        text_field(
                            ui,
                            t,
                            &mut app.panels.add_participant_input,
                            "Phone number or address",
                            w,
                        );
                    },
                );
            }
            let query = app.panels.groups.member_search.trim().to_lowercase();
            let filtered: Vec<&crate::state::MemberRow> = live_list
                .iter()
                .filter(|row| {
                    query.is_empty()
                        || row.label.to_lowercase().contains(&query)
                        || row.detail.as_deref().is_some_and(|d| d.to_lowercase().contains(&query))
                })
                .collect();
            let shown = if app.panels.groups.members_expanded {
                filtered.len()
            } else {
                filtered.len().min(MEMBER_LIST_CAP)
            };
            let member_photos: Vec<Option<egui::TextureId>> = filtered
                .iter()
                .take(shown)
                .map(|row| app.member_avatar_photo(ctx, &row.address, &row.label))
                .collect();
            let own_jids = app.own_jids();
            let mut member_action: Option<MemberAction> = None;
            {
                for (row, photo) in filtered.iter().take(shown).zip(member_photos.iter()) {
                    // The self row: the
                    // account's own addresses
                    // against the row's, never
                    // a name guess. It reads
                    // "You", carries no kebab,
                    // and offers the native
                    // member-tag action while
                    // no label is set.
                    let is_self = own_jids.iter().any(|j| {
                        j == &row.address
                            || j.split(['@', ':']).next() == row.address.split(['@', ':']).next()
                    });
                    let display_name =
                        if is_self { crate::i18n::t("profile.you") } else { row.label.clone() };
                    let (kebab, tag_clicked) = dock_member_row_labeled(
                        ui,
                        t,
                        &display_name,
                        row.detail.as_deref(),
                        row.admin,
                        !is_self,
                        *photo,
                        row.member_label.as_deref(),
                        is_self && row.member_label.is_none(),
                    );
                    if tag_clicked {
                        app.panels.groups.member_label_open = true;
                    }
                    let Some(kebab) = kebab else {
                        ui.add_space(SP_1);
                        continue;
                    };
                    egui::Popup::menu(&kebab)
                        .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
                        .width(208.0)
                        .show(|ui| {
                            // Message is offered
                            // only when a DM chat
                            // with this member
                            // actually exists.
                            let dm_id = app.session.live.as_ref().and_then(|s| {
                                s.jids
                                    .iter()
                                    .find(|(_, jid)| **jid == row.address)
                                    .map(|(id, _)| *id)
                            });
                            if let Some(dm_id) = dm_id {
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(Icon::Chat),
                                    &crate::i18n::t("profile.message"),
                                    None,
                                )
                                .clicked()
                                {
                                    member_action = Some(MemberAction::Message(dm_id));
                                    ui.close();
                                }
                            }
                            let (label_key, op) = if row.admin {
                                ("profile.remove_admin", backend::ParticipantOp::Demote)
                            } else {
                                ("profile.make_admin", backend::ParticipantOp::Promote)
                            };
                            if crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(Icon::Shield),
                                &crate::i18n::t(label_key),
                                None,
                            )
                            .clicked()
                            {
                                member_action = Some(MemberAction::Op(row.address.clone(), op));
                                ui.close();
                            }
                            // A painted hairline, not
                            // ui.separator(): the split
                            // before the danger item
                            // takes the standard soft
                            // form, inset to the item
                            // text line at the soft
                            // alpha (design standard,
                            // hairline discipline).
                            ui.add_space(SP_1);
                            let (line, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 1.0),
                                egui::Sense::hover(),
                            );
                            let inset = crate::theme::LIST_PANEL_INSET_X as f32;
                            let c = rgb(t.border);
                            ui.painter().hline(
                                (line.left() + inset)..=(line.right() - inset),
                                line.center().y,
                                egui::Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 100),
                                ),
                            );
                            ui.add_space(SP_1);
                            if crate::widgets::menu_item_danger(
                                ui,
                                t,
                                Icon::Delete,
                                &crate::i18n::t("common.remove"),
                            )
                            .clicked()
                            {
                                member_action = Some(MemberAction::Remove(
                                    row.address.clone(),
                                    row.label.clone(),
                                ));
                                ui.close();
                            }
                        });
                    crate::anim::stock_popup_enter(
                        ui.ctx(),
                        egui::Popup::default_response_id(&kebab),
                        kebab.rect.center(),
                    );
                    ui.add_space(SP_1);
                }
                if filtered.len() > shown {
                    // The native "See all
                    // (N more)": a real
                    // action that expands
                    // the full list in
                    // place.
                    let resp = ui.add(
                        egui::Label::new(
                            RichText::new(crate::i18n::tf(
                                "profile.see_all_more",
                                "count",
                                &(filtered.len() - shown).to_string(),
                            ))
                            .size(12.0)
                            .color(rgb(t.accent)),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        app.panels.groups.members_expanded = true;
                    }
                }
            }
            // The self row's member-label
            // editor, opened by its "Add
            // member tag" action: the same
            // draft and save path the Group
            // settings card uses.
            if app.panels.groups.member_label_open {
                ui.add_space(SP_2);
                if app.panels.groups.member_label_draft_chat != Some(chat.id) {
                    app.panels.groups.member_label_draft = app
                        .panels
                        .groups
                        .own_member_labels
                        .get(&chat.id)
                        .cloned()
                        .unwrap_or_default();
                    app.panels.groups.member_label_draft_chat = Some(chat.id);
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if button(
                            ui,
                            t,
                            &crate::i18n::t("profile.member_label_save"),
                            Btn::Secondary,
                        )
                        .clicked()
                        {
                            app.set_own_member_label(chat.id);
                            app.panels.groups.member_label_open = false;
                        }
                        let w = ui.available_width();
                        text_field(
                            ui,
                            t,
                            &mut app.panels.groups.member_label_draft,
                            &crate::i18n::t("profile.member_label_hint"),
                            w,
                        );
                    },
                );
            }
            match member_action {
                Some(MemberAction::Message(dm_id)) => {
                    app.select_chat_now(dm_id);
                    close_requested = true;
                }
                Some(MemberAction::Op(address, op)) => {
                    app.group_participant_op(chat.id, Some(address), op);
                }
                Some(MemberAction::Remove(address, name)) => {
                    app.shell.ui_confirm =
                        Some(UiConfirm::RemoveMember { chat_id: chat.id, address, name });
                }
                None => {}
            }
        }
    }
    // Members (demo names from the subtitle).
    // Demo rows carry no actions (there is no
    // backend behind them), so they render
    // without a kebab: a menu with no working
    // items would be a dead control.
    if chat.kind == ChatKind::Group && live_members.is_none() && !members.is_empty() {
        if super::dock::member_header(ui, t, members.len() + extra_members) {
            app.panels.groups.member_search_open = !app.panels.groups.member_search_open;
        }
        {
            if app.panels.groups.member_search_open {
                let w = ui.available_width();
                text_field(
                    ui,
                    t,
                    &mut app.panels.groups.member_search,
                    &crate::i18n::t("profile.search_members"),
                    w,
                );
                ui.add_space(SP_1);
            }
            // Add member row, in the
            // native form: a filled
            // accent circle with the
            // person-plus glyph. In live
            // groups it opens the inline
            // add form right here; demo
            // mode says group management
            // is live-only.
            if super::dock::add_member_row(ui, t)
                .on_hover_text(crate::i18n::t("profile.add_member_caption"))
                .clicked()
            {
                if app.session.live.is_some() {
                    app.panels.add_member_open = !app.panels.add_member_open;
                    app.panels.add_participant_input.clear();
                } else {
                    app.shell.notice =
                        Some(Notice::info(crate::i18n::t("profile.add_member_caption")));
                }
            }
            if app.panels.add_member_open && app.session.live.is_some() {
                ui.add_space(SP_1);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if button(ui, t, "Add", Btn::Primary).clicked() {
                            app.group_participant_op(chat.id, None, backend::ParticipantOp::Add);
                            app.panels.add_participant_input.clear();
                            app.panels.add_member_open = false;
                        }
                        let w = ui.available_width();
                        text_field(
                            ui,
                            t,
                            &mut app.panels.add_participant_input,
                            "Phone number or address",
                            w,
                        );
                    },
                );
            }
            // Demo rows carry no admin
            // data at all: the subtitle
            // names are just names, so no
            // row wears an admin pill
            // here. (The old code badged
            // the first name by
            // construction; that was
            // decoration, not data.)
            let query = app.panels.groups.member_search.trim().to_lowercase();
            let shown_names: Vec<&String> = members
                .iter()
                .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
                .collect();
            for (i, name) in shown_names.iter().enumerate() {
                if i > 0 {
                    dock_separator(ui, t);
                }
                let photo = app.demo_avatar(ctx, name);
                dock_member_row(ui, t, name, None, false, false, photo);
                ui.add_space(SP_1);
            }
            if extra_members > 0 {
                // The demo tail is a
                // plain statement, not a
                // link-styled action: the
                // extra members are a
                // count in the subtitle,
                // with no rows behind it
                // to expand to.
                ui.horizontal(|ui| {
                    ui.add_space(DOCK_LABEL_X);
                    ui.label(
                        RichText::new(crate::i18n::tf(
                            "profile.and_more",
                            "count",
                            &extra_members.to_string(),
                        ))
                        .size(12.0)
                        .color(rgb(t.text_faint)),
                    );
                });
            }
        }
    }

    close_requested
}
