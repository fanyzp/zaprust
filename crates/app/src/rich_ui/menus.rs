//! Conversation menus and dialogs: the message context menu, the reaction picker, message info, the rich-message menu, and the create-group dialog.

use super::*;

/// One message-info state row: the receipt's glyph from the
/// shared icon font beside its word, never a text checkmark.
fn receipt_state_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    icon: crate::icons::Icon,
    color: core::theme::Rgb,
    text: &str,
) {
    ui.horizontal(|ui| {
        let (rect, _) = ui
            .allocate_exact_size(egui::Vec2::splat(crate::icons::SIZE_BADGE), egui::Sense::hover());
        crate::icons::draw(
            ui.painter(),
            icon,
            rect.center(),
            crate::icons::SIZE_BADGE,
            rgb(color),
            rgb(t.bg_panel),
        );
        ui.label(RichText::new(text).size(12.0).color(rgb(t.text_secondary)));
    });
}

impl App {
    pub(crate) fn draw_context_menu(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        // While the menu is open, snapshot its message into temp
        // data: the exit animation keeps drawing the menu for a
        // few frames after `bubble_menu` clears, and by then the
        // id alone no longer says what the menu was for.
        if let Some(msg_id) = self.bubble_menu {
            if let Some(msg) = self.conversation.iter().find(|m| m.id == msg_id).cloned() {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("bubble_menu_snap"), msg));
            } else {
                self.bubble_menu = None;
            }
        }
        let Some(menu_p) =
            crate::anim::popup_phase(ctx, "bubble_menu", self.bubble_menu.is_some(), self.motion)
        else {
            return;
        };
        let exiting = self.bubble_menu.is_none();
        let Some(msg) = ctx.data(|d| d.get_temp::<Message>(egui::Id::unique("bubble_menu_snap")))
        else {
            return;
        };
        let mine = msg.sender.is_none();
        let is_text = msg.kind == MessageKind::Text;
        // An edit can only name a message the server already
        // holds: an echo still Sending has not landed yet and
        // a Failed one never did, so neither offers Edit (the
        // edit command is not routed through the chat's send
        // queue; it would race the queued original or name a
        // message that does not exist). `start_edit` refuses
        // the same states as the backstop behind this gate.
        let edit_settled = !matches!(
            msg.delivery,
            Some(core::model::Delivery::Sending | core::model::Delivery::Failed)
        );
        // An event message carries its own actions (edit and
        // cancel for its creator) below; a canceled event
        // offers neither, it can only be read.
        let event_state = match &msg.kind {
            MessageKind::Event { name, canceled, .. } => Some((name.clone(), *canceled)),
            _ => None,
        };
        // A channel update's menu is the subset the channel
        // contract backs: react, copy, and (for the channel's
        // own posts) edit and delete for everyone, plus media
        // save. Reply, forward, star, pin, report and
        // delete-for-me have no channel command behind them,
        // so they are not offered here instead of failing
        // after the click.
        let in_channel = self
            .chats
            .iter()
            .find(|c| c.id == self.selected_chat)
            .is_some_and(|c| c.kind == core::model::ChatKind::Channel);
        // A live group chat, by its wire address: the
        // report-to-admins item (row 65) exists only there.
        let in_group = self.live_jid(self.selected_chat).is_some_and(|j| j.ends_with("@g.us"));
        // Admin delete (design standard section 24): in a group
        // where my account is an admin, another member's message
        // can be deleted for everyone. The role comes from the
        // backend's own computation over the group metadata;
        // unknown (metadata not fetched yet) never offers it.
        let admin_can_delete = !mine
            && self.live_jid(self.selected_chat).is_some_and(|j| j.ends_with("@g.us"))
            && self.groups.own_admin.get(&self.selected_chat) == Some(&true);
        // A disappearing message (it carries an expiry) can be
        // kept in the chat; a kept one can be released again.
        let keepable = msg.expires_at != 0;
        // The open submenu group: which grouped
        // row's flyout is showing, keyed to the message the
        // menu is for, so a menu opened on another message
        // starts with no flyout. It lives in temp data beside
        // the exit snapshot for the same reason: the state
        // must survive the frames the close animation spans.
        let submenu_key = egui::Id::unique("bubble_menu_submenu");
        let submenu_owner_key = egui::Id::unique("bubble_menu_submenu_owner");
        let submenu_owner: u64 = ctx.data(|d| d.get_temp(submenu_owner_key).unwrap_or(0));
        let mut submenu: Option<&'static str> = if submenu_owner == msg.id {
            match ctx.data(|d| d.get_temp::<String>(submenu_key)).as_deref() {
                Some("pin") => Some("pin"),
                Some("delete") => Some("delete"),
                _ => None,
            }
        } else {
            None
        };
        let mut submenu_row_rect: Option<egui::Rect> = None;
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Escape closes one level at a time: an open
            // flyout first, the menu itself only once no
            // flyout is up.
            if submenu.is_some() {
                submenu = None;
            } else {
                close = true;
            }
        }
        // Fade and scale on the house curve while the menu's
        // layer grows from the screen center it is anchored to;
        // the exit is the same motion, shorter and reversed.
        egui::Area::new(egui::Id::unique("bubble_menu"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if menu_p < 0.999 {
                    ui.set_opacity(menu_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(220.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        // A failed own message whose payload the
                        // echo retains (text, location, contact)
                        // can be sent again from here; media and
                        // interactive echoes retain no reusable
                        // payload, so they get no Resend row
                        // instead of one that cannot work.
                        if mine
                            && !in_channel
                            && self.live.is_some()
                            && msg.delivery == Some(core::model::Delivery::Failed)
                            && matches!(
                                msg.kind,
                                MessageKind::Text
                                    | MessageKind::Location { .. }
                                    | MessageKind::Contact { .. }
                            )
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Send),
                                &crate::i18n::t("menu.resend"),
                                None,
                            )
                            .clicked()
                        {
                            self.resend_failed_message(msg.id);
                            close = true;
                        }
                        if !in_channel
                            && msg.kind != MessageKind::Unavailable
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Reply),
                                &crate::i18n::t("menu.reply"),
                                None,
                            )
                            .clicked()
                        {
                            self.composer.reply_to = Some((
                                msg.id,
                                msg.sender.clone().unwrap_or_else(|| crate::i18n::t("viewer.you")),
                                crate::widgets::truncate_chars(&msg.body, 80),
                            ));
                            close = true;
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::React),
                            &crate::i18n::t("menu.react"),
                            None,
                        )
                        .clicked()
                        {
                            self.reaction_picker_id = Some(msg.id);
                            close = true;
                        }
                        if is_text
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Copy),
                                &crate::i18n::t("menu.copy_text"),
                                None,
                            )
                            .clicked()
                        {
                            ui.ctx().copy_text(msg.body.clone());
                            close = true;
                        }
                        if mine
                            && is_text
                            && edit_settled
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Edit),
                                &crate::i18n::t("common.edit"),
                                None,
                            )
                            .clicked()
                        {
                            self.start_edit(msg.id);
                            close = true;
                        }
                        if mine && !in_channel {
                            if let Some((event_name, false)) = &event_state {
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Edit),
                                    &crate::i18n::t("event.edit"),
                                    None,
                                )
                                .clicked()
                                {
                                    self.open_event_edit(msg.id);
                                    close = true;
                                }
                                if crate::widgets::menu_item_danger(
                                    ui,
                                    t,
                                    crate::icons::Icon::CalendarMonth,
                                    &crate::i18n::t("event.cancel"),
                                )
                                .clicked()
                                {
                                    self.ui_confirm = Some(crate::state::UiConfirm::CancelEvent {
                                        chat_id: self.selected_chat,
                                        msg_id: msg.id,
                                        name: event_name.clone(),
                                    });
                                    close = true;
                                }
                            }
                        }
                        // The two delete forms group under one
                        // row when both are offered: the row
                        // opens the flyout carrying
                        // each form under its own visibility
                        // rule. When only one form exists, it
                        // stays a single direct row; a group of
                        // one is not a group. Both forms, grouped
                        // or collapsed, end in the house
                        // confirmation modal:
                        // the row asks, the modal's confirm
                        // button deletes.
                        let can_delete_everyone = mine || admin_can_delete;
                        let can_delete_for_me = !in_channel;
                        if can_delete_everyone && can_delete_for_me {
                            let row = crate::widgets::menu_item_submenu_danger(
                                ui,
                                t,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("common.delete"),
                            );
                            if row.clicked() {
                                submenu =
                                    if submenu == Some("delete") { None } else { Some("delete") };
                            }
                            if submenu == Some("delete") {
                                submenu_row_rect = Some(row.rect);
                            }
                        } else if can_delete_everyone
                            && crate::widgets::menu_item_danger(
                                ui,
                                t,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("menu.delete_for_everyone"),
                            )
                            .clicked()
                        {
                            self.request_delete_message(msg.id, true);
                            close = true;
                        } else if can_delete_for_me
                            && crate::widgets::menu_item_danger(
                                ui,
                                t,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("menu.delete_for_me"),
                            )
                            .clicked()
                        {
                            self.request_delete_message(msg.id, false);
                            close = true;
                        }
                        if mine
                            && !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Info),
                                &crate::i18n::t("menu.message_info"),
                                None,
                            )
                            .clicked()
                        {
                            self.message_info_id = Some(msg.id);
                            close = true;
                        }
                        let is_media = matches!(
                            msg.kind,
                            MessageKind::Image { .. }
                                | MessageKind::Video { .. }
                                | MessageKind::Voice { .. }
                                | MessageKind::Document { .. }
                        );
                        // View-once media gets neither Forward nor
                        // Save: it is viewed once, in place, and the
                        // client never offers a way to keep or relay
                        // it (the actions refuse as a backstop). An
                        // undecryptable placeholder has no content
                        // to relay either, so it gets no Forward
                        // (and no Reply above) for the same reason.
                        let view_once = msg.is_view_once();
                        if !view_once
                            && msg.kind != MessageKind::Unavailable
                            && !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Forward),
                                &crate::i18n::t("menu.forward"),
                                None,
                            )
                            .clicked()
                        {
                            self.forward_from = Some(msg.id);
                            close = true;
                        }
                        if !in_channel && msg.starred {
                            if crate::widgets::menu_item_icon_tinted(
                                ui,
                                t,
                                crate::icons::Icon::Star,
                                t.accent,
                                &crate::i18n::t("menu.unstar"),
                            )
                            .clicked()
                            {
                                self.toggle_star_message(msg.id);
                                close = true;
                            }
                        } else if !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Star),
                                &crate::i18n::t("menu.star"),
                                None,
                            )
                            .clicked()
                        {
                            self.toggle_star_message(msg.id);
                            close = true;
                        }
                        if keepable
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Bookmark),
                                &crate::i18n::t(if msg.kept {
                                    "menu.stop_keeping"
                                } else {
                                    "menu.keep_in_chat"
                                }),
                                None,
                            )
                            .clicked()
                        {
                            self.toggle_keep_message(msg.id);
                            close = true;
                        }
                        if !in_channel
                            && self.live.is_some()
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Label),
                                &crate::i18n::t("labels.menu"),
                                None,
                            )
                            .clicked()
                        {
                            self.business.label_picker =
                                Some(crate::state::LabelPickerTarget::Message(
                                    self.selected_chat,
                                    msg.id,
                                ));
                            close = true;
                        }
                        if !in_channel && msg.pinned {
                            if crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Pin),
                                &crate::i18n::t("menu.unpin_message"),
                                None,
                            )
                            .clicked()
                            {
                                self.toggle_pin_message(msg.id, backend::PinDuration::Days7);
                                close = true;
                            }
                        } else if !in_channel {
                            // Pinning takes one row here: the
                            // pin duration is part of
                            // the pin itself (section 24), and the
                            // three durations the wire offers live
                            // in the flyout this row opens, chosen
                            // there at pin time.
                            let row = crate::widgets::menu_item_submenu(
                                ui,
                                t,
                                crate::icons::Icon::Pin,
                                &crate::i18n::t("menu.pin_message"),
                            );
                            if row.clicked() {
                                submenu = if submenu == Some("pin") { None } else { Some("pin") };
                            }
                            if submenu == Some("pin") {
                                submenu_row_rect = Some(row.rect);
                            }
                        }
                        if !mine
                            && !in_channel
                            && self.live.is_some()
                            && crate::widgets::menu_item_danger(
                                ui,
                                t,
                                crate::icons::Icon::Shield,
                                &crate::i18n::t("menu.report"),
                            )
                            .clicked()
                        {
                            self.ui_confirm = Some(crate::state::UiConfirm::ReportSpam {
                                chat_id: self.selected_chat,
                                msg_id: msg.id,
                                name: msg
                                    .sender
                                    .clone()
                                    .unwrap_or_else(|| crate::i18n::t("menu.this_contact")),
                            });
                            close = true;
                        }
                        if !mine
                            && in_group
                            && self.live.is_some()
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Shield),
                                &crate::i18n::t("menu.report_to_admins"),
                                None,
                            )
                            .clicked()
                        {
                            self.ui_confirm = Some(crate::state::UiConfirm::ReportToAdmins {
                                chat_id: self.selected_chat,
                                msg_id: msg.id,
                                name: self
                                    .chats
                                    .iter()
                                    .find(|c| c.id == self.selected_chat)
                                    .map(|c| c.title.clone())
                                    .unwrap_or_default(),
                            });
                            close = true;
                        }
                        if is_media
                            && !view_once
                            && self.live.is_some()
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Download),
                                &crate::i18n::t("menu.save_to_device"),
                                None,
                            )
                            .clicked()
                        {
                            self.download_media(msg.id);
                            close = true;
                        }
                        crate::widgets::soft_separator(ui, t);
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::X),
                            &crate::i18n::t("common.close"),
                            Some("Esc"),
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        // The submenu flyout: a second popup
        // painted beside the grouped row that opened it, in
        // the same frame language as the parent menu. It is
        // painted only while the menu is live; the exit
        // animation runs on the parent alone, and picking a
        // flyout row closes the whole menu through the same
        // close path as any other row.
        if !exiting {
            if let (Some(group), Some(row_rect)) = (submenu, submenu_row_rect) {
                let flyout_w = 200.0;
                let content = ctx.content_rect();
                let x = if row_rect.right() + 6.0 + flyout_w <= content.right() {
                    row_rect.right() + 6.0
                } else {
                    row_rect.left() - 6.0 - flyout_w
                };
                egui::Area::new(egui::Id::unique("bubble_menu_flyout"))
                    .fixed_pos(egui::pos2(x, row_rect.top()))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                            ui.set_width(flyout_w);
                            match group {
                                "pin" => {
                                    for (label, duration) in [
                                        (
                                            crate::i18n::t("menu.pin_24h"),
                                            backend::PinDuration::Hours24,
                                        ),
                                        (
                                            crate::i18n::t("menu.pin_7d"),
                                            backend::PinDuration::Days7,
                                        ),
                                        (
                                            crate::i18n::t("menu.pin_30d"),
                                            backend::PinDuration::Days30,
                                        ),
                                    ] {
                                        if crate::widgets::menu_item_icon(
                                            ui,
                                            t,
                                            Some(crate::icons::Icon::Pin),
                                            &label,
                                            None,
                                        )
                                        .clicked()
                                        {
                                            self.toggle_pin_message(msg.id, duration);
                                            close = true;
                                        }
                                    }
                                }
                                _ => {
                                    if crate::widgets::menu_item_danger(
                                        ui,
                                        t,
                                        crate::icons::Icon::Delete,
                                        &crate::i18n::t("menu.delete_for_everyone"),
                                    )
                                    .clicked()
                                    {
                                        self.request_delete_message(msg.id, true);
                                        close = true;
                                    }
                                    if crate::widgets::menu_item_danger(
                                        ui,
                                        t,
                                        crate::icons::Icon::Delete,
                                        &crate::i18n::t("menu.delete_for_me"),
                                    )
                                    .clicked()
                                    {
                                        self.request_delete_message(msg.id, false);
                                        close = true;
                                    }
                                }
                            }
                        });
                    });
            }
        }
        crate::anim::menu_transform(
            ctx,
            egui::Id::unique("bubble_menu"),
            ctx.content_rect().center(),
            menu_p,
        );
        if close {
            submenu = None;
            self.bubble_menu = None;
        }
        // Persist the submenu state for the next frame,
        // owned by the message this menu is for.
        ctx.data_mut(|d| {
            d.insert_temp(submenu_key, submenu.unwrap_or_default().to_owned());
            d.insert_temp(submenu_owner_key, msg.id);
        });
    }

    pub(crate) fn draw_reaction_picker(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        // Snapshot the target id while open, like the context
        // menu: the exit animation outlives the state.
        if let Some(id) = self.reaction_picker_id {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("reaction_snap"), id));
        }
        let Some(pick_p) = crate::anim::popup_phase(
            ctx,
            "reaction_picker",
            self.reaction_picker_id.is_some(),
            self.motion,
        ) else {
            return;
        };
        let exiting = self.reaction_picker_id.is_none();
        let Some(msg_id) = ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("reaction_snap")))
        else {
            return;
        };
        let mut picked: Option<String> = None;
        let mut close = false;
        egui::Area::new(egui::Id::unique("reaction_picker"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if pick_p < 0.999 {
                    ui.set_opacity(pick_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.horizontal(|ui| {
                            for emoji in QUICK_REACTIONS {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(emoji).size(19.0))
                                            .frame(false),
                                    )
                                    .clicked()
                                {
                                    picked = Some(emoji.to_owned());
                                }
                            }
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                crate::icons::Icon::X,
                                26.0,
                                "Close",
                                None,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                });
            });
        crate::anim::menu_transform(
            ctx,
            egui::Id::unique("reaction_picker"),
            ctx.content_rect().center(),
            pick_p,
        );
        if let Some(emoji) = picked {
            self.apply_reaction(msg_id, &emoji);
        } else if close {
            self.reaction_picker_id = None;
        }
    }

    pub(crate) fn draw_message_info(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.message_info_id {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("info_snap"), id));
        }
        let Some(info_p) = crate::anim::popup_phase(
            ctx,
            "message_info",
            self.message_info_id.is_some(),
            self.motion,
        ) else {
            return;
        };
        let exiting = self.message_info_id.is_none();
        let Some(msg_id) = ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("info_snap"))) else {
            return;
        };
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        let t = self.tokens;
        let delivery = self.conversation.iter().find(|m| m.id == msg_id).and_then(|m| m.delivery);
        let entries = self.receipt_log.get(&msg_id).cloned().unwrap_or_default();
        egui::Area::new(egui::Id::unique("message_info"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if info_p < 0.999 {
                    ui.set_opacity(info_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(240.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("menu.message_info")).size(15.0).strong(),
                        );
                        ui.add_space(SP_1_5);
                        if entries.is_empty() {
                            // The state glyph comes from the icon
                            // font, like the ticks in the bubble
                            // meta row; the word beside it is
                            // plain text, never a text checkmark.
                            let state = match delivery {
                                Some(core::model::Delivery::Failed) => {
                                    Some((crate::icons::Icon::X, t.danger, "Failed to send"))
                                }
                                Some(core::model::Delivery::Sending) => {
                                    Some((crate::icons::Icon::Schedule, t.text_faint, "Sending…"))
                                }
                                Some(core::model::Delivery::Sent) => {
                                    Some((crate::icons::Icon::Done, t.text_faint, "Sent"))
                                }
                                Some(core::model::Delivery::Delivered) => {
                                    Some((crate::icons::Icon::DoneAll, t.text_faint, "Delivered"))
                                }
                                Some(core::model::Delivery::Read) => {
                                    Some((crate::icons::Icon::DoneAll, t.tick_read, "Read"))
                                }
                                None => None,
                            };
                            match state {
                                Some((icon, color, word)) => {
                                    receipt_state_row(ui, t, icon, color, word);
                                }
                                None => {
                                    ui.label(
                                        RichText::new("-").size(12.0).color(rgb(t.text_secondary)),
                                    );
                                }
                            }
                            ui.label(
                                RichText::new(crate::i18n::t("menu.message_info_live_only"))
                                    .size(12.0)
                                    .color(rgb(t.text_faint)),
                            );
                        } else {
                            for (kind, at) in &entries {
                                let (icon, color, word) = match kind {
                                    backend::ReceiptKind::Sent => {
                                        (crate::icons::Icon::Done, t.text_faint, "Sent")
                                    }
                                    backend::ReceiptKind::Delivered => {
                                        (crate::icons::Icon::DoneAll, t.text_faint, "Delivered")
                                    }
                                    backend::ReceiptKind::Read => {
                                        (crate::icons::Icon::DoneAll, t.tick_read, "Read")
                                    }
                                    backend::ReceiptKind::ReadSelf => {
                                        (crate::icons::Icon::DoneAll, t.tick_read, "Read")
                                    }
                                    backend::ReceiptKind::Played => {
                                        (crate::icons::Icon::Play, t.text_faint, "Played")
                                    }
                                    backend::ReceiptKind::PlayedSelf => {
                                        (crate::icons::Icon::Play, t.text_faint, "Played")
                                    }
                                };
                                receipt_state_row(ui, t, icon, color, &format!("{word} · {at}"));
                            }
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::X),
                            "Close",
                            Some("Esc"),
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("message_info"),
            ctx.content_rect().center(),
            info_p,
        );
        if close {
            self.message_info_id = None;
        }
    }

    pub(crate) fn draw_rich_menu(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        let Some(menu_p) =
            crate::anim::popup_phase(ctx, "rich_menu", self.composer.rich_menu_open, self.motion)
        else {
            return;
        };
        let exiting = !self.composer.rich_menu_open;
        let screen = ctx.content_rect();
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        // Fake-frost underlay behind the menu, from the rect the
        // menu occupied last frame (its height varies with the
        // feature rows, so the first frame of an entrance simply
        // has none yet). It fades with the menu and pads the rect
        // a little on every side, like the picker's.
        if let Some(last) =
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("rich_menu_rect")))
        {
            let under = crate::theme::glass_underlay(t);
            let faded = egui::Color32::from_rgba_unmultiplied(
                under.r(),
                under.g(),
                under.b(),
                (f32::from(under.a()) * menu_p) as u8,
            );
            ctx.layer_painter(egui::LayerId::background()).rect_filled(
                last.expand(10.0),
                CornerRadius::same(crate::theme::RADIUS_PANEL),
                faded,
            );
        }
        // Fade + scale from the menu's own top-left, the corner
        // nearest the composer button that opens it; the exit is
        // the same motion, shorter and reversed. The menu sits
        // tall enough for the four WhatsApp attach items plus the
        // feature extras.
        let anchor = egui::Pos2::new(screen.left() + 430.0, screen.bottom() - 320.0);
        let area = egui::Area::new(egui::Id::unique("rich_menu"))
            .fixed_pos(anchor)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if menu_p < 0.999 {
                    ui.set_opacity(menu_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(230.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        // In a channel, the attach menu keeps
                        // the items the channel contract backs
                        // (media, documents, polls): location
                        // and contact posts have no channel
                        // command behind them.
                        let in_channel = self
                            .chats
                            .iter()
                            .find(|c| c.id == self.selected_chat)
                            .is_some_and(|c| c.kind == core::model::ChatKind::Channel);
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Image),
                            &crate::i18n::t("attach.photo_video"),
                            None,
                        )
                        .clicked()
                        {
                            self.pick_photos(ctx);
                            close = true;
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Document),
                            &crate::i18n::t("attach.document"),
                            None,
                        )
                        .clicked()
                        {
                            self.pick_document(ctx);
                            close = true;
                        }
                        if !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::LocationOn),
                                &crate::i18n::t("attach.location"),
                                None,
                            )
                            .clicked()
                        {
                            self.composer.location_draft = Some(crate::state::LocationDraft {
                                name: String::new(),
                                latitude: "-6.200000".to_owned(),
                                longitude: "106.816666".to_owned(),
                            });
                            close = true;
                        }
                        if !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Person),
                                &crate::i18n::t("attach.contact"),
                                None,
                            )
                            .clicked()
                        {
                            self.contact_picker_open = true;
                            close = true;
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Poll),
                            &crate::i18n::t("attach.poll"),
                            None,
                        )
                        .clicked()
                        {
                            if in_channel {
                                // A channel poll posts through
                                // the channel contract, with
                                // its own composer.
                                self.channel_poll_for = Some(self.selected_chat);
                                self.channel_poll_question.clear();
                                self.channel_poll_options = vec![String::new(), String::new()];
                                self.channel_poll_multiple = false;
                            } else {
                                self.composer.poll_draft = Some(crate::state::PollDraft {
                                    question: String::new(),
                                    options: vec![String::new(), String::new()],
                                    multiple: false,
                                });
                            }
                            close = true;
                        }
                        if !in_channel
                            && crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::CalendarMonth),
                                &crate::i18n::t("attach.event"),
                                None,
                            )
                            .clicked()
                        {
                            // Events live in DM and group chats;
                            // channels have no library event
                            // support, so the item is not offered
                            // there (no dead controls).
                            self.composer.event_draft = Some(crate::state::EventDraft {
                                date: crate::state::today_string(),
                                start_time: "19:00".to_owned(),
                                ..Default::default()
                            });
                            close = true;
                        }
                    });
                });
            });
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique("rich_menu_rect"), area.response.rect);
        });
        crate::anim::menu_transform(ctx, egui::Id::unique("rich_menu"), anchor, menu_p);
        if close {
            self.composer.rich_menu_open = false;
        }
    }

    /// The "New group" dialog: name + comma-separated participants.
    /// Live mode creates the group through the backend; demo mode
    /// creates a local group entry. One group at a time, created by
    /// the user in the UI (no bulk creation path exists).
    pub(crate) fn draw_create_group_dialog(&mut self, ctx: &egui::Context) {
        let Some(grp_p) =
            crate::anim::popup_phase(ctx, "create_group", self.groups.create_open, self.motion)
        else {
            return;
        };
        let exiting = !self.groups.create_open;
        let t = self.tokens;
        let mut create = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("create_group"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if grp_p < 0.999 {
                    ui.set_opacity(grp_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(300.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("groups.new_title")).size(15.0).strong(),
                        );
                        ui.add_space(SP_1_5);
                        ui.label(
                            RichText::new(crate::i18n::t("groups.name_label"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        crate::widgets::text_field(ui, t, &mut self.groups.create_name, "", 280.0);
                        ui.label(
                            RichText::new(crate::i18n::t("groups.participants_label"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        crate::widgets::text_field(
                            ui,
                            t,
                            &mut self.groups.create_members,
                            "",
                            280.0,
                        );
                        if !self.live_mode {
                            ui.label(
                                RichText::new(crate::i18n::t("groups.demo_note"))
                                    .size(10.0)
                                    .color(rgb(t.text_faint)),
                            );
                        }
                        if let Some(error) = &self.groups.create_error {
                            ui.add_space(SP_1);
                            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
                        }
                        ui.add_space(SP_2);
                        ui.horizontal(|ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("common.cancel"),
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("groups.create"),
                                crate::widgets::Btn::Primary,
                            )
                            .clicked()
                            {
                                create = true;
                            }
                        });
                        ui.add_space(SP_1_5);
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("groups.join_with_link"),
                            crate::widgets::Btn::Secondary,
                        )
                        .clicked()
                        {
                            close = true;
                            self.groups.join_link_open = true;
                        }
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("create_group"),
            ctx.content_rect().center(),
            grp_p,
        );
        if create && self.do_create_group() {
            close = true;
        }
        if close {
            self.groups.create_open = false;
            self.groups.create_error = None;
        }
    }

    /// Sends the join-by-link command. Returns true when the
    /// dialog can close (the joined group arrives as a chat
    /// upsert; failures surface as backend error notices).
    pub(crate) fn do_join_group(&mut self) -> bool {
        let link = self.groups.join_link_input.trim().to_owned();
        if link.is_empty() {
            self.groups.join_link_error = Some(crate::i18n::t("groups.join_empty"));
            return false;
        }
        if !self.send_backend_outcome(backend::BackendCommand::JoinGroupByLink { link }) {
            return false;
        }
        self.groups.join_link_error = None;
        self.groups.join_link_input.clear();
        true
    }

    /// The "Join group" dialog: one invite link field. Joining
    /// needs a live session, so demo mode shows the honest note
    /// instead of a Join button.
    pub(crate) fn draw_join_group_dialog(&mut self, ctx: &egui::Context) {
        let Some(grp_p) =
            crate::anim::popup_phase(ctx, "join_group", self.groups.join_link_open, self.motion)
        else {
            return;
        };
        let exiting = !self.groups.join_link_open;
        let t = self.tokens;
        let mut join = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("join_group"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if grp_p < 0.999 {
                    ui.set_opacity(grp_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(300.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("groups.join_title")).size(15.0).strong(),
                        );
                        ui.add_space(SP_1_5);
                        ui.label(
                            RichText::new(crate::i18n::t("groups.join_label"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        crate::widgets::text_field(
                            ui,
                            t,
                            &mut self.groups.join_link_input,
                            "https://chat.whatsapp.com/...",
                            280.0,
                        );
                        if !self.live_mode {
                            ui.label(
                                RichText::new(crate::i18n::t("groups.join_live_only"))
                                    .size(10.0)
                                    .color(rgb(t.text_faint)),
                            );
                        }
                        if let Some(error) = &self.groups.join_link_error {
                            ui.add_space(SP_1);
                            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
                        }
                        ui.add_space(SP_2);
                        ui.horizontal(|ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("common.cancel"),
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            if self.live_mode
                                && crate::widgets::button(
                                    ui,
                                    t,
                                    &crate::i18n::t("groups.join"),
                                    crate::widgets::Btn::Primary,
                                )
                                .clicked()
                            {
                                join = true;
                            }
                        });
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("join_group"),
            ctx.content_rect().center(),
            grp_p,
        );
        if join && self.do_join_group() {
            close = true;
        }
        if close {
            self.groups.join_link_open = false;
            self.groups.join_link_error = None;
        }
    }

    /// The unified "New chat" popup: one popup for starting a
    /// chat, creating a group, and adding a contact (the flows
    /// the chat list used to split across a by-number dialog, a
    /// separate create-group entry, and nothing at all for
    /// contacts). The picker step carries the contact search,
    /// the New group and Add contact action rows, the self-chat
    /// entry, and the contact list (the saved contacts merged
    /// with the roster's direct chats; see
    /// `App::new_chat_contacts`). New group routes into the
    /// existing create-group dialog; Add contact opens the
    /// new-contact form as the popup's second step, whose
    /// Message action starts a chat with the number without
    /// saving anything and whose Save contact action writes the
    /// contact through the backend and then opens the chat.
    /// Lookups and saves need a session, so in demo mode the
    /// form shows the honest note instead of its action
    /// buttons, like the by-number dialog did before it.
    pub(crate) fn draw_new_chat_dialog(&mut self, ctx: &egui::Context) {
        let Some(grp_p) =
            crate::anim::popup_phase(ctx, "new_chat", self.new_chat.open, self.motion)
        else {
            return;
        };
        let exiting = !self.new_chat.open;
        let t = self.tokens;
        let mut close = false;
        let mut back = false;
        let mut open_group = false;
        let mut open_form = false;
        let mut open_self = false;
        let mut picked: Option<crate::state::NewChatContact> = None;
        let mut message = false;
        let mut save = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Escape leaves one level at a time: the form
            // returns to the picker, the picker closes.
            if self.new_chat.step == crate::state::NewChatStep::ContactForm {
                back = true;
            } else {
                close = true;
            }
        }
        egui::Area::new(egui::Id::unique("new_chat"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if grp_p < 0.999 {
                    ui.set_opacity(grp_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    // 360 at rest, but never wider than the
                    // window minus the frame margins and a
                    // breathing gap: at the app's minimum
                    // window width the close button must stay
                    // on screen.
                    let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 360.0);
                    ui.set_width(width);
                    ui.add_enabled_ui(!exiting, |ui| {
                        let title = match self.new_chat.step {
                            crate::state::NewChatStep::Picker => {
                                crate::i18n::t("chats.new_chat_title")
                            }
                            crate::state::NewChatStep::ContactForm => {
                                crate::i18n::t("chats.new_contact_title")
                            }
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(title).size(15.0).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::widgets::icon_button(
                                        ui,
                                        t,
                                        crate::icons::Icon::X,
                                        28.0,
                                        &crate::i18n::t("common.close"),
                                        None,
                                    )
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(SP_1_5);
                        match self.new_chat.step {
                            crate::state::NewChatStep::Picker => self.new_chat_picker_body(
                                ui,
                                t,
                                &mut open_group,
                                &mut open_form,
                                &mut open_self,
                                &mut picked,
                            ),
                            crate::state::NewChatStep::ContactForm => self.new_chat_form_body(
                                ui,
                                t,
                                width,
                                &mut back,
                                &mut message,
                                &mut save,
                            ),
                        }
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("new_chat"),
            ctx.content_rect().center(),
            grp_p,
        );
        if open_group {
            self.close_new_chat();
            self.groups.create_open = true;
        }
        if open_form {
            // The form's number starts from the picker search
            // when what was typed there is a number: the user
            // searched a number that is not a contact yet and
            // chose Add contact for exactly that number.
            let digits: String =
                self.new_chat.search.chars().filter(char::is_ascii_digit).collect();
            if digits.len() >= 7 {
                self.new_chat.phone = self.new_chat.search.trim().to_owned();
            }
            self.new_chat.step = crate::state::NewChatStep::ContactForm;
        }
        if open_self {
            self.open_new_chat_self();
        }
        if let Some(contact) = picked {
            self.open_new_chat_contact(&contact);
        }
        if message {
            self.do_new_contact_message();
        }
        if save {
            self.do_new_contact_save();
        }
        if back {
            // Back abandons what the form started: an
            // in-flight check or save loses its claim, so a
            // late outcome cannot open a chat or move the
            // picker after the user left the form.
            self.new_chat.step = crate::state::NewChatStep::Picker;
            self.new_chat.checking = None;
            self.new_chat.saving = None;
            self.new_chat.not_found = None;
            self.new_chat.error = None;
            self.new_chat.save_error = None;
        }
        if close {
            self.close_new_chat();
        }
    }

    /// The profile photo for one picker contact row,
    /// resolved through the same funnels the rest of the app
    /// paints from: a roster row resolves its chat's photo
    /// ([`App::chat_avatar_photo`], the chat list's own path),
    /// and a saved contact with no chat yet resolves by its
    /// number JID ([`App::member_avatar_photo`]). A contact
    /// with no photo anywhere resolves to `None`, and its row
    /// keeps the painted initials fallback.
    pub(crate) fn new_chat_contact_photo(
        &mut self,
        ctx: &egui::Context,
        contact: &crate::state::NewChatContact,
    ) -> Option<egui::TextureId> {
        if let Some(id) = contact.chat_id {
            let chat = self.chats.iter().find(|c| c.id == id).cloned()?;
            return self.chat_avatar_photo(ctx, &chat);
        }
        if contact.phone.is_empty() {
            return None;
        }
        let jid = format!("{}@s.whatsapp.net", contact.phone);
        self.member_avatar_photo(ctx, &jid, &contact.name)
    }

    /// The new-chat popup's picker step: the contact search,
    /// the New group and Add contact action rows, the
    /// self-chat entry, and the merged contact list. Clicks
    /// are reported through the out flags and applied by the
    /// caller after the popup has painted.
    fn new_chat_picker_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        open_group: &mut bool,
        open_form: &mut bool,
        open_self: &mut bool,
        picked: &mut Option<crate::state::NewChatContact>,
    ) {
        crate::widgets::search_pill(
            ui,
            t,
            egui::Id::unique("new_chat_search"),
            &crate::i18n::t("chats.search_contacts"),
            &mut self.new_chat.search,
        );
        ui.add_space(SP_1_5);
        if new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::GroupAdd,
            &crate::i18n::t("chats.new_group"),
        ) {
            *open_group = true;
        }
        if new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::Plus,
            &crate::i18n::t("chats.add_contact"),
        ) {
            *open_form = true;
        }
        // A lookup in flight for a contact whose chat does
        // not exist yet runs with the popup open; its answer
        // (the chat opens, or the number is not on WhatsApp,
        // or the lookup failed) lands here, above the list.
        if self.new_chat.checking.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.new_chat.not_found {
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.new_chat.error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        // The self-chat entry: the account's own name with
        // the (You) suffix, over the message-yourself line.
        let own_name = self.own_display_name();
        let own_jids = self.own_jids();
        if !own_name.is_empty() || !own_jids.is_empty() {
            let title = if own_name.is_empty() {
                own_jids
                    .iter()
                    .find(|j| j.ends_with("@s.whatsapp.net"))
                    .map(|j| format!("+{}", j.split('@').next().unwrap_or("")))
                    .unwrap_or_default()
            } else {
                crate::chat_list::self_chat_title("", &own_name, &crate::i18n::t("chat.you_suffix"))
            };
            let row = crate::widgets::list_row_std(
                ui,
                t,
                ("new_chat_self", title.clone()),
                false,
                egui::Sense::click(),
            );
            crate::widgets::paint_own_avatar(ui.painter(), row.avatar_center(), 25.0);
            crate::widgets::paint_row_title(
                ui,
                &row,
                &title,
                crate::theme::medium(17.0),
                rgb(t.text_primary),
                row.rect.width() - 86.0,
            );
            crate::widgets::paint_row_snippet(
                ui,
                &row,
                &crate::i18n::t("chats.message_yourself"),
                egui::FontId::proportional(14.0),
                rgb(t.text_secondary),
                row.rect.right() - 14.0,
            );
            if row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *open_self = true;
            }
        }
        let contacts =
            crate::live::filter_new_chat_contacts(&self.new_chat_contacts(), &self.new_chat.search);
        if contacts.is_empty() {
            ui.add_space(SP_2);
            ui.label(
                RichText::new(crate::i18n::t("chats.no_contacts"))
                    .size(13.0)
                    .color(rgb(t.text_faint)),
            );
            ui.add_space(SP_1);
        } else {
            ui.add_space(SP_1);
            // The list takes what the window leaves after the
            // popup's fixed rows (title, search, the two action
            // rows, the self row), capped at its resting
            // height: at the minimum window height the popup
            // still fits, close button and all.
            let list_max = (ui.ctx().content_rect().height() - 300.0).clamp(96.0, 290.0);
            // The rows' photos resolve up front, before the
            // scroll area paints: the resolver needs the app
            // mutably (its ensure pass starts fetches and
            // decodes into the shared texture caches), which
            // the paint closure cannot give it.
            let photos: Vec<Option<egui::TextureId>> = contacts
                .iter()
                .map(|contact| self.new_chat_contact_photo(ui.ctx(), contact))
                .collect();
            egui::ScrollArea::vertical().id_salt("new_chat_contacts").max_height(list_max).show(
                ui,
                |ui| {
                    for (contact, photo) in contacts.iter().zip(photos.iter()) {
                        if new_chat_contact_row(ui, t, contact, *photo) {
                            *picked = Some(contact.clone());
                        }
                    }
                },
            );
        }
    }

    /// The new-chat popup's new-contact form step: the phone
    /// number, the first name and surname, the also-save-to-
    /// phone switch, and the Cancel / Message / Save contact
    /// actions with the reference semantics (Message starts
    /// the chat saving nothing; Save contact writes the
    /// contact first and then opens the chat). Lookup and
    /// save outcomes show inline, as the by-number dialog
    /// showed them.
    fn new_chat_form_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        width: f32,
        back: &mut bool,
        message: &mut bool,
        save: &mut bool,
    ) {
        ui.label(
            RichText::new(crate::i18n::t("chats.new_contact_intro"))
                .size(13.0)
                .color(rgb(t.text_secondary)),
        );
        ui.add_space(SP_2);
        let busy = self.new_chat.checking.is_some() || self.new_chat.saving.is_some();
        // Field widths follow the popup's (possibly
        // window-clamped) width: the phone field spans the
        // content, the name pair splits what remains.
        let phone_w = width - 20.0;
        let name_w = (phone_w - 8.0) / 2.0;
        ui.add_enabled_ui(!busy, |ui| {
            crate::widgets::text_field(
                ui,
                t,
                &mut self.new_chat.phone,
                "+62 812 3456 7890",
                phone_w,
            );
            ui.add_space(SP_1_5);
            ui.horizontal(|ui| {
                crate::widgets::text_field(
                    ui,
                    t,
                    &mut self.new_chat.first_name,
                    &crate::i18n::t("chats.first_name"),
                    name_w,
                );
                crate::widgets::text_field(
                    ui,
                    t,
                    &mut self.new_chat.surname,
                    &crate::i18n::t("chats.surname"),
                    name_w,
                );
            });
            ui.add_space(SP_1);
            if crate::widgets::checkbox_row(
                ui,
                t,
                self.new_chat.also_save,
                &crate::i18n::t("chats.also_save_phone"),
            ) {
                self.new_chat.also_save = !self.new_chat.also_save;
            }
        });
        if !self.live_mode {
            ui.label(
                RichText::new(crate::i18n::t("chats.new_chat_live_only"))
                    .size(10.0)
                    .color(rgb(t.text_faint)),
            );
        }
        if self.new_chat.saving.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.saving_contact"),
                14.0,
                t.text_secondary,
            );
        }
        if self.new_chat.checking.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.new_chat.not_found {
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.new_chat.error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        if let Some(error) = &self.new_chat.save_error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        ui.add_space(SP_2);
        ui.horizontal(|ui| {
            if crate::widgets::button(
                ui,
                t,
                &crate::i18n::t("common.cancel"),
                crate::widgets::Btn::Secondary,
            )
            .clicked()
            {
                *back = true;
            }
            if self.live_mode {
                let can_act = !busy && !self.new_chat.phone.trim().is_empty();
                ui.add_enabled_ui(can_act, |ui| {
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("common.message"),
                        crate::widgets::Btn::Primary,
                    )
                    .clicked()
                    {
                        *message = true;
                    }
                });
                let can_save = can_act && !self.new_chat.first_name.trim().is_empty();
                ui.add_enabled_ui(can_save, |ui| {
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("chats.save_contact"),
                        crate::widgets::Btn::Secondary,
                    )
                    .clicked()
                    {
                        *save = true;
                    }
                });
            }
        });
    }
}

/// One action row of the new-chat popup's picker step: an
/// accent disc carrying the action's glyph in the avatar
/// slot, its label in the text column, on the shared list
/// row wash. Returns true when clicked.
fn new_chat_action_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    icon: crate::icons::Icon,
    label: &str,
) -> bool {
    let row = crate::widgets::list_row(
        ui,
        t,
        ("new_chat_action", label.to_owned()),
        56.0,
        false,
        egui::Sense::click(),
    );
    let center = row.avatar_center();
    ui.painter().circle_filled(center, 20.0, rgb(t.accent));
    crate::icons::draw(
        ui.painter(),
        icon,
        center,
        crate::icons::SIZE_MENU,
        rgb(t.on_accent()),
        rgb(t.accent),
    );
    ui.painter().text(
        egui::Pos2::new(row.text_left(), row.rect.center().y),
        Align2::LEFT_CENTER,
        label,
        crate::theme::medium(15.0),
        rgb(t.text_primary),
    );
    row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One contact row of the new-chat popup's picker step: the
/// contact's profile photo when one resolves (see
/// [`App::new_chat_contact_photo`]), else the initials
/// avatar, then the name and the number under it, on the
/// shared standard list row. Returns true when clicked.
fn new_chat_contact_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    contact: &crate::state::NewChatContact,
    photo: Option<egui::TextureId>,
) -> bool {
    let row = crate::widgets::list_row_std(
        ui,
        t,
        ("new_chat_contact", contact.name.clone(), contact.phone.clone()),
        false,
        egui::Sense::click(),
    );
    if let Some(tex) = photo {
        crate::widgets::paint_photo_avatar(ui.painter(), row.avatar_center(), 25.0, tex);
    } else {
        crate::widgets::paint_avatar(
            ui.painter(),
            row.avatar_center(),
            25.0,
            false,
            new_chat_seed(&contact.name, &contact.phone),
        );
    }
    crate::widgets::paint_row_title(
        ui,
        &row,
        &contact.name,
        crate::theme::medium(17.0),
        rgb(t.text_primary),
        row.rect.width() - 86.0,
    );
    if !contact.phone.is_empty() {
        crate::widgets::paint_row_snippet(
            ui,
            &row,
            &format!("+{}", contact.phone),
            egui::FontId::proportional(14.0),
            rgb(t.text_secondary),
            row.rect.right() - 14.0,
        );
    }
    row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The avatar color seed for a picker row: a stable hash of
/// the person's name and number, so a contact wears the
/// same disc color in every frame and session.
fn new_chat_seed(name: &str, phone: &str) -> u8 {
    let mut hash: u32 = 0;
    for byte in name.bytes().chain(phone.bytes()) {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(byte));
    }
    (hash % 251) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Args;

    /// A demo-mode app with the popup motion off, so the
    /// context menu paints at its final geometry on the
    /// first frame.
    fn menu_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        let mut app = App::new(Args::parse(), ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here and wants the plain demo shell.
        app.live = None;
        app.live_mode = false;
        app.motion = crate::motion::MotionSetting::Off;
        app
    }

    fn run_menu(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        time: f64,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.draw_context_menu(ctx));
        // No renderer will ever apply this frame's texture
        // deltas; clear them so dropping the output is quiet.
        out.textures_delta.clear();
        out
    }

    /// The centre of the painted label `label` in a frame's
    /// output shapes: where a user's pointer would land.
    fn label_centre(out: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        out.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                let size = text.galley.size();
                Some(egui::pos2(text.pos.x + size.x / 2.0, text.pos.y + size.y / 2.0))
            }
            _ => None,
        })
    }

    fn copied_texts(out: &egui::FullOutput) -> Vec<&str> {
        out.platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The Copy text row of the message context menu, clicked
    /// for real: the frame paints the menu, the test reads
    /// the row's painted position back out of the frame,
    /// presses and releases the pointer there, and the
    /// clipboard boundary must receive the message's exact
    /// body as a copy command.
    #[test]
    fn copy_text_menu_item_copies_the_exact_message_body() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        let body = "kopi tubruk, no sugar, 100% exact";
        app.conversation = vec![Message::theirs(4242, "Alice", body, "09:41")];
        app.bubble_menu = Some(4242);

        // The first frame only sizes the popup area (its shapes
        // are culled until the area has a stored rect), so the
        // menu becomes readable on the second frame.
        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Copy text")
            .expect("a text message's menu paints a Copy text row");

        let press = vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_menu(&mut app, &ctx, press, 0.10);
        let release = vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let clicked = run_menu(&mut app, &ctx, release, 0.15);

        assert_eq!(copied_texts(&clicked), [body], "the click copies the body verbatim");
        assert_eq!(app.bubble_menu, None, "the action closes the menu");
        assert!(app.composer.reply_to.is_none(), "the click did not land on Reply");
        assert_eq!(app.reaction_picker_id, None, "the click did not land on React");
        assert_eq!(app.forward_from, None, "the click did not land on Forward");
    }

    /// An undecryptable placeholder has no content to act
    /// on: its menu keeps the state rows (Star) but paints
    /// no Reply, no Forward, and no Copy text row, so the
    /// placeholder sentence can never be quoted, relayed,
    /// or copied as if it were the sender's words.
    #[test]
    fn undecryptable_menu_paints_no_content_action_rows() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        let mut msg = Message::theirs(4244, "Alice", "", "09:43");
        msg.kind = MessageKind::Unavailable;
        app.conversation = vec![msg];
        app.bubble_menu = Some(4244);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        assert!(label_centre(&painted, "Star").is_some(), "the menu itself painted");
        assert!(label_centre(&painted, "Reply").is_none(), "no reply row for a placeholder");
        assert!(label_centre(&painted, "Forward…").is_none(), "no forward row for a placeholder");
        assert!(label_centre(&painted, "Copy text").is_none(), "no copy row for a placeholder");
    }

    /// Copy text is a text-message action: a media message's
    /// menu paints its other rows but no Copy text row.
    #[test]
    fn media_message_menu_paints_no_copy_text_row() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        let mut msg = Message::theirs(4243, "Alice", "", "09:42");
        msg.kind = MessageKind::Image { caption: String::new(), view_once: false };
        app.conversation = vec![msg];
        app.bubble_menu = Some(4243);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        assert!(label_centre(&painted, "Star").is_some(), "the menu itself painted");
        assert!(label_centre(&painted, "Copy text").is_none(), "no copy row for media");
    }

    /// A demo-mode app carrying the demo dataset's chats, in
    /// the state a `--demo` launch builds: `App::new` under a
    /// plain launch starts live and discards the dataset, so
    /// the test installs it the same way the demo branch of
    /// `App::new` does.
    fn picker_app(ctx: &egui::Context) -> App {
        let mut app = menu_app(ctx);
        app.chats = core::model::demo_chats();
        app
    }

    fn picker_contact(app: &App, name: &str) -> crate::state::NewChatContact {
        app.new_chat_contacts()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("the demo picker lists {name}"))
    }

    /// A demo chat retitled to a name no portrait table
    /// knows: a roster contact with no photo anywhere.
    fn photo_less_chat(app: &App) -> core::model::Chat {
        let mut chat =
            app.chats.iter().find(|c| c.title == "Mom").expect("the demo set has Mom").clone();
        chat.id = 900;
        chat.title = "Aaron Novak".to_owned();
        chat
    }

    /// The owner's screenshot: Dexter Morgan's picker row
    /// painted his initials while the chat list behind the
    /// popup painted his portrait. The picker must resolve
    /// the same texture the chat list resolves for the same
    /// chat, for every roster row that has one (David Kim,
    /// the other row in that screenshot, included).
    #[test]
    fn picker_rows_resolve_the_chat_list_photo() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        for name in ["Dexter Morgan", "David Kim"] {
            let contact = picker_contact(&app, name);
            let chat = app
                .chats
                .iter()
                .find(|c| Some(c.id) == contact.chat_id)
                .unwrap_or_else(|| panic!("{name} is a roster row"))
                .clone();
            let list_photo = app.chat_avatar_photo(&ctx, &chat);
            assert!(list_photo.is_some(), "the chat list paints {name}'s portrait");
            assert_eq!(
                app.new_chat_contact_photo(&ctx, &contact),
                list_photo,
                "the picker row resolves the same photo as the chat list for {name}"
            );
        }
    }

    /// A roster contact with no photo anywhere keeps the
    /// fallback: the picker resolver invents nothing for a
    /// chat the chat list itself paints without a photo.
    #[test]
    fn picker_photos_invent_nothing_the_list_lacks() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let chat = photo_less_chat(&app);
        app.chats.push(chat.clone());
        assert!(app.chat_avatar_photo(&ctx, &chat).is_none());
        let contact = picker_contact(&app, "Aaron Novak");
        assert_eq!(app.new_chat_contact_photo(&ctx, &contact), None);
    }

    /// A saved contact with no chat resolves by its number
    /// JID through the member funnel: in demo mode that
    /// funnel serves the name-keyed portrait table, so a
    /// persona's saved row resolves her portrait, a
    /// stranger's resolves nothing, and a row with no number
    /// has no JID to resolve at all.
    #[test]
    fn picker_saved_rows_resolve_by_number_jid() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let mom = crate::state::NewChatContact {
            name: "Mom".to_owned(),
            phone: "15550101010".to_owned(),
            chat_id: None,
        };
        assert_eq!(
            app.new_chat_contact_photo(&ctx, &mom),
            app.demo_avatar(&ctx, "Mom"),
            "a saved row resolves the portrait the member funnel serves"
        );
        assert!(app.new_chat_contact_photo(&ctx, &mom).is_some());
        let stranger = crate::state::NewChatContact {
            name: "Aaron Novak".to_owned(),
            phone: "15559999999".to_owned(),
            chat_id: None,
        };
        assert_eq!(app.new_chat_contact_photo(&ctx, &stranger), None);
        let no_number = crate::state::NewChatContact {
            name: "Mom".to_owned(),
            phone: String::new(),
            chat_id: None,
        };
        assert_eq!(app.new_chat_contact_photo(&ctx, &no_number), None);
    }

    fn run_new_chat(app: &mut App, ctx: &egui::Context, time: f64) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.draw_new_chat_dialog(ctx));
        // No renderer will ever apply this frame's texture
        // deltas; clear them so dropping the output is quiet.
        out.textures_delta.clear();
        out
    }

    fn frame_has_text(out: &egui::FullOutput, text: &str) -> bool {
        out.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) => shape.galley.job.text == text,
            _ => false,
        })
    }

    fn frame_photo_textures(out: &egui::FullOutput) -> Vec<egui::TextureId> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.texture_id),
                _ => None,
            })
            .collect()
    }

    /// The painted picker itself, over the demo roster:
    /// Dexter Morgan's row paints his portrait mesh (the
    /// chat list's texture), not the "DM" initials, David
    /// Kim's row paints no "DK" either, and a roster contact
    /// with no portrait paints the silhouette fallback.
    #[test]
    fn picker_paints_photos_and_keeps_the_silhouette_fallback() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let extra = photo_less_chat(&app);
        app.chats.push(extra);
        app.new_chat.open = true;
        let dexter_tex =
            app.demo_avatar(&ctx, "Dexter Morgan").expect("Dexter has a demo portrait");
        // The first frames size the popup area and lay the
        // scroll area out; the third paints the settled rows.
        let _ = run_new_chat(&mut app, &ctx, 0.0);
        let _ = run_new_chat(&mut app, &ctx, 0.05);
        let painted = run_new_chat(&mut app, &ctx, 0.10);
        assert!(
            frame_photo_textures(&painted).contains(&dexter_tex),
            "Dexter's row paints his portrait"
        );
        assert!(!frame_has_text(&painted, "DM"), "no initials disc for Dexter");
        assert!(!frame_has_text(&painted, "DK"), "no initials disc for David Kim");
        assert!(!frame_has_text(&painted, "AN"), "the photo-less row paints no initials");
    }
}
