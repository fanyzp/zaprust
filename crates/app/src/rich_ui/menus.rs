//! Conversation menus and dialogs: the message context menu, the reaction picker, message info, the rich-message menu, and the create-group dialog.

/// Where the message context menu hangs from its anchor
/// bubble: the pivot corner for the menu's area and the point
/// that corner lands on. The menu prefers to hang below the
/// bubble's top-right corner; when the space below cannot
/// hold it, it flips above the bubble; when neither side
/// fits whole, it hangs below with its bottom clamped to the
/// window. The horizontal edge stays inside the window with
/// an 8 px margin on both sides.
fn menu_placement(
    anchor: egui::Rect,
    content: egui::Rect,
    size: egui::Vec2,
) -> (Align2, egui::Pos2) {
    let mut x = anchor.right() - 4.0;
    if x - size.x < content.left() + 8.0 {
        x = content.left() + 8.0 + size.x;
    }
    if x > content.right() - 8.0 {
        x = content.right() - 8.0;
    }
    let below_y = anchor.top() + 4.0;
    if below_y + size.y <= content.bottom() - 8.0 {
        (Align2::RIGHT_TOP, egui::pos2(x, below_y))
    } else if anchor.top() - 4.0 - size.y >= content.top() + 8.0 {
        (Align2::RIGHT_BOTTOM, egui::pos2(x, anchor.top() - 4.0))
    } else {
        let y = (content.bottom() - 8.0 - size.y).max(content.top() + 8.0);
        (Align2::RIGHT_TOP, egui::pos2(x, y))
    }
}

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
        // The menu hangs from its message: the stream stores
        // the anchor bubble's rect in temp data beside the
        // snapshot, refreshed every frame the message paints.
        // A menu whose message has not painted since it opened
        // (a programmatic open) has no anchor yet and falls
        // back to the screen centre for that frame.
        let anchor_rect: Option<egui::Rect> = ctx
            .data(|d| d.get_temp::<(u64, egui::Rect)>(egui::Id::unique("bubble_menu_anchor")))
            .filter(|(id, _)| *id == msg.id)
            .map(|(_, rect)| rect);
        // The menu's last painted rect, its own record from
        // the previous frame: it sizes the placement (the flip
        // decision needs the height before this frame paints)
        // and it is the hit area for click-away dismissal.
        let menu_rect_key = egui::Id::unique("bubble_menu_rect");
        let last_rect: Option<egui::Rect> = ctx
            .data(|d| d.get_temp::<(u64, egui::Rect)>(menu_rect_key))
            .filter(|(id, _)| *id == msg.id)
            .map(|(_, rect)| rect);
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        // Click-away dismissal: a primary press anywhere
        // outside the menu's painted rect closes it, the way
        // the official client's menus dismiss on an outside
        // tap. The opening click cannot trip this: it landed
        // before the menu existed, and presses on the menu
        // itself are inside the rect.
        if !exiting {
            if let Some(rect) = last_rect {
                let pressed_outside = ctx.input(|i| {
                    i.pointer.primary_pressed()
                        && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
                });
                if pressed_outside {
                    close = true;
                }
            }
        }
        // Placement: below the anchor bubble's top-right
        // corner, flipped above it when the space below runs
        // out, clamped inside the window either way. Without
        // an anchor, the historical centre placement.
        let content = ctx.content_rect();
        let menu_size = last_rect.map_or(egui::vec2(244.0, 320.0), |r| r.size());
        let (pivot, anchor_pt) = match anchor_rect {
            Some(anchor) => menu_placement(anchor, content, menu_size),
            None => (Align2::CENTER_CENTER, content.center()),
        };
        // Fade and scale on the house curve while the menu's
        // layer grows from the anchor point it hangs from;
        // the exit is the same motion, shorter and reversed.
        let mut area = egui::Area::new(egui::Id::unique("bubble_menu"))
            .pivot(pivot)
            .order(egui::Order::Foreground);
        area = match anchor_rect {
            Some(_) => area.fixed_pos(anchor_pt),
            None => area.anchor(Align2::CENTER_CENTER, Vec2::ZERO),
        };
        let area_out = area.show(ctx, |ui| {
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
                            msg.body.chars().take(80).collect(),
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
                    // One direct Delete row, the official
                    // client's shape: when both delete forms
                    // apply, the row closes the menu and the
                    // follow-up dialog (draw_menu_choice)
                    // names each form, and picking one
                    // performs it. When only one form
                    // exists, the row names it and ends in
                    // the house confirmation modal: the row
                    // asks, the modal's confirm button
                    // deletes.
                    let can_delete_everyone = mine || admin_can_delete;
                    let can_delete_for_me = !in_channel;
                    if can_delete_everyone && can_delete_for_me {
                        if crate::widgets::menu_item_danger(
                            ui,
                            t,
                            crate::icons::Icon::Delete,
                            &crate::i18n::t("common.delete"),
                        )
                        .clicked()
                        {
                            self.menu_choice = Some(crate::state::MenuChoice::DeleteForms {
                                msg_id: msg.id,
                                chat_id: self.selected_chat,
                            });
                            close = true;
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
                    // it (the actions refuse as a backstop).
                    let view_once = msg.is_view_once();
                    if !view_once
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
                        self.business.label_picker = Some(
                            crate::state::LabelPickerTarget::Message(self.selected_chat, msg.id),
                        );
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
                        // Pinning takes one direct row here:
                        // the row closes the menu and the
                        // follow-up dialog (draw_menu_choice)
                        // offers the three durations the wire
                        // carries, chosen there at pin time.
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Pin),
                            &crate::i18n::t("menu.pin_message"),
                            None,
                        )
                        .clicked()
                        {
                            self.menu_choice = Some(crate::state::MenuChoice::PinDuration {
                                msg_id: msg.id,
                                chat_id: self.selected_chat,
                            });
                            close = true;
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
                    if crate::widgets::menu_item_icon(
                        ui,
                        t,
                        Some(crate::icons::Icon::X),
                        &crate::i18n::t("common.close"),
                        None,
                    )
                    .clicked()
                    {
                        close = true;
                    }
                });
            });
        });
        // Record the painted rect for the next frame's
        // placement and click-away dismissal.
        ctx.data_mut(|d| d.insert_temp(menu_rect_key, (msg.id, area_out.response.rect)));
        crate::anim::menu_transform(ctx, egui::Id::unique("bubble_menu"), anchor_pt, menu_p);
        if close {
            self.bubble_menu = None;
        }
    }

    /// The context menu's follow-up choice dialog: the menu's
    /// Delete row parks here when both delete forms apply, and
    /// its Pin row parks here to offer the pin durations. The
    /// shape follows the official client: the menu row asks,
    /// this dialog names each option, and picking one performs
    /// it; Cancel and the dim around the card walk away. It
    /// wears the confirmation modal's frame language (dim,
    /// elevated card) because it carries the same weight.
    pub(crate) fn draw_menu_choice(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        // Snapshot the choice while it is open, like the other
        // popups: the exit animation outlives the state.
        if let Some(choice) = self.menu_choice {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("menu_choice_snap"), choice));
        }
        let Some(p) =
            crate::anim::popup_phase(ctx, "menu_choice", self.menu_choice.is_some(), self.motion)
        else {
            return;
        };
        let exiting = self.menu_choice.is_none();
        let Some(choice) = ctx
            .data(|d| d.get_temp::<crate::state::MenuChoice>(egui::Id::unique("menu_choice_snap")))
        else {
            return;
        };
        let mut cancel = false;
        let mut delete_pick: Option<bool> = None;
        let mut pin_pick: Option<backend::PinDuration> = None;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        egui::Area::new(egui::Id::unique("menu_choice_dim"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ui.ctx().content_rect();
                let resp = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(screen, 0.0, crate::theme::modal_dim(p));
                if resp.clicked() && !exiting {
                    cancel = true;
                }
            });
        egui::Area::new(egui::Id::unique("menu_choice"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                let frame = self.popup_frame().fill(rgb(core::theme::elevated_step(t.bg_panel)));
                show_popup(frame, t, ui, |ui| {
                    ui.set_width(280.0);
                    ui.add_enabled_ui(!exiting, |ui| match choice {
                        crate::state::MenuChoice::DeleteForms { .. } => {
                            ui.label(
                                RichText::new(crate::i18n::t("menu.delete_title"))
                                    .size(15.0)
                                    .strong(),
                            );
                            ui.add_space(SP_2);
                            if crate::widgets::menu_item_danger(
                                ui,
                                t,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("menu.delete_for_everyone"),
                            )
                            .clicked()
                            {
                                delete_pick = Some(true);
                            }
                            if crate::widgets::menu_item_danger(
                                ui,
                                t,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("menu.delete_for_me"),
                            )
                            .clicked()
                            {
                                delete_pick = Some(false);
                            }
                        }
                        crate::state::MenuChoice::PinDuration { .. } => {
                            ui.label(
                                RichText::new(crate::i18n::t("menu.pin_message"))
                                    .size(15.0)
                                    .strong(),
                            );
                            ui.add_space(SP_2);
                            for (label, duration) in [
                                (crate::i18n::t("menu.pin_24h"), backend::PinDuration::Hours24),
                                (crate::i18n::t("menu.pin_7d"), backend::PinDuration::Days7),
                                (crate::i18n::t("menu.pin_30d"), backend::PinDuration::Days30),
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
                                    pin_pick = Some(duration);
                                }
                            }
                        }
                    });
                    ui.add_space(SP_1);
                    ui.add_enabled_ui(!exiting, |ui| {
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::X),
                            &crate::i18n::t("common.cancel"),
                            None,
                        )
                        .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });
        match choice {
            crate::state::MenuChoice::DeleteForms { msg_id, chat_id } => {
                if let Some(everyone) = delete_pick {
                    self.menu_choice = None;
                    // Bound to the chat the dialog opened in:
                    // a pick after a chat switch dispatches
                    // nothing instead of aiming this message's
                    // id at the new chat.
                    if chat_id == self.selected_chat {
                        if everyone {
                            // Eligibility is recomputed at pick
                            // time with the menu's own rule: if
                            // the account's admin status was
                            // revoked while the dialog was parked,
                            // the everyone form dispatches
                            // nothing instead of a revoke the
                            // account no longer holds.
                            let eligible =
                                self.conversation.iter().find(|m| m.id == msg_id).is_some_and(
                                    |m| {
                                        let mine = m.sender.is_none();
                                        mine || (!mine
                                            && self
                                                .live_jid(chat_id)
                                                .is_some_and(|j| j.ends_with("@g.us"))
                                            && self.groups.own_admin.get(&chat_id) == Some(&true))
                                    },
                                );
                            if eligible {
                                self.delete_for_everyone(msg_id);
                            }
                        } else {
                            self.delete_for_me(msg_id);
                        }
                    }
                } else if cancel {
                    self.menu_choice = None;
                }
            }
            crate::state::MenuChoice::PinDuration { msg_id, chat_id } => {
                if let Some(duration) = pin_pick {
                    self.menu_choice = None;
                    // The intent is pinning, never a blind
                    // toggle: if the message has been pinned
                    // meanwhile (another device) or is gone,
                    // the pick is stale and dispatches nothing
                    // rather than unpinning it.
                    if chat_id == self.selected_chat
                        && self.conversation.iter().any(|m| m.id == msg_id && !m.pinned)
                    {
                        self.toggle_pin_message(msg_id, duration);
                    }
                } else if cancel {
                    self.menu_choice = None;
                }
            }
        }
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
                                Some(crate::icons::Icon::Blocks),
                                &crate::i18n::t("attach.interactive"),
                                None,
                            )
                            .clicked()
                        {
                            self.composer.interactive_draft =
                                Some(crate::state::InteractiveDraft::new());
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

    /// The "New chat" dialog: one phone number field (design
    /// standard section 23). Checking asks the backend whether
    /// the number is on WhatsApp; a resolved person opens
    /// their conversation (the ContactResolved handler), a
    /// number that is not on WhatsApp gets a plain inline
    /// answer (not an error), and a failed lookup gets an
    /// inline error (never reported as not found). Looking up
    /// needs a session, so demo mode shows the honest note
    /// instead of a Check button, like the join dialog.
    pub(crate) fn draw_new_chat_dialog(&mut self, ctx: &egui::Context) {
        let Some(grp_p) =
            crate::anim::popup_phase(ctx, "new_chat", self.new_chat.open, self.motion)
        else {
            return;
        };
        let exiting = !self.new_chat.open;
        let t = self.tokens;
        let mut check = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("new_chat"))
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
                            RichText::new(crate::i18n::t("chats.new_chat_title"))
                                .size(15.0)
                                .strong(),
                        );
                        ui.add_space(SP_1_5);
                        ui.label(
                            RichText::new(crate::i18n::t("chats.phone_label"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        ui.add_enabled_ui(self.new_chat.checking.is_none(), |ui| {
                            crate::widgets::text_field(
                                ui,
                                t,
                                &mut self.new_chat.phone,
                                "+62 812 3456 7890",
                                280.0,
                            );
                        });
                        if !self.live_mode {
                            ui.label(
                                RichText::new(crate::i18n::t("chats.new_chat_live_only"))
                                    .size(10.0)
                                    .color(rgb(t.text_faint)),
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
                                RichText::new(crate::i18n::tf(
                                    "chats.not_on_whatsapp",
                                    "phone",
                                    phone,
                                ))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                            );
                        }
                        if let Some(error) = &self.new_chat.error {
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
                                && self.new_chat.checking.is_none()
                                && crate::widgets::button(
                                    ui,
                                    t,
                                    &crate::i18n::t("chats.start_chat"),
                                    crate::widgets::Btn::Primary,
                                )
                                .clicked()
                            {
                                check = true;
                            }
                        });
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("new_chat"),
            ctx.content_rect().center(),
            grp_p,
        );
        if check {
            self.start_new_chat_lookup();
        }
        if close {
            // Closing abandons any in-flight check: its
            // outcome events key off the tracked input, which
            // is cleared here, so a late answer changes
            // nothing.
            self.new_chat.open = false;
            self.new_chat.checking = None;
            self.new_chat.not_found = None;
            self.new_chat.error = None;
        }
    }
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

    /// Runs the follow-up choice dialog for a frame, the
    /// `run_menu` twin for `draw_menu_choice`.
    fn run_choice(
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
        let mut out = ctx.run_pass(input, |ctx| app.draw_menu_choice(ctx));
        out.textures_delta.clear();
        out
    }

    /// Presses and releases the primary button at `at` over
    /// two frames of the given draw pass.
    fn click(
        app: &mut App,
        ctx: &egui::Context,
        draw: fn(&mut App, &egui::Context, Vec<egui::Event>, f64) -> egui::FullOutput,
        at: egui::Pos2,
        time: f64,
    ) {
        let press = vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        draw(app, ctx, press, time);
        let release = vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }];
        draw(app, ctx, release, time + 0.05);
    }

    /// The frame's painted word rows, top to bottom: every
    /// text shape whose job text starts with a letter (the
    /// icon glyphs are private-use codepoints and fall out),
    /// sorted by vertical position.
    fn rows_in_order(out: &egui::FullOutput) -> Vec<String> {
        let mut texts: Vec<(f32, String)> = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text)
                    if text.galley.job.text.chars().next().is_some_and(|c| c.is_alphabetic()) =>
                {
                    Some((text.pos.y, text.galley.job.text.clone()))
                }
                _ => None,
            })
            .collect();
        texts.sort_by(|a, b| a.0.total_cmp(&b.0));
        texts.into_iter().map(|(_, s)| s).collect()
    }

    /// A received text message's menu is the official menu
    /// from the owner's reference, row for row in order:
    /// Reply, React…, Copy text, Delete for me (direct, not
    /// behind a submenu), Forward…, Star, Pin message
    /// (direct), Close, with no shortcut chip anywhere. The
    /// live-only rows (Labels, Report) cannot paint in this
    /// demo harness; their order in the row sequence is fixed
    /// by the same draw order this list pins.
    #[test]
    fn received_text_menu_rows_match_the_official_menu() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.bubble_menu = Some(4242);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        assert_eq!(
            rows_in_order(&painted),
            [
                "Reply",
                "React\u{2026}",
                "Copy text",
                "Delete for me",
                "Forward\u{2026}",
                "Star",
                "Pin message",
                "Close",
            ]
        );
    }

    /// An own message's menu carries one direct Delete row;
    /// the two forms live in the follow-up dialog it opens,
    /// and picking Delete for me there performs it.
    #[test]
    fn own_message_delete_row_opens_the_delete_choice_dialog() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::mine(4244, "my own words", "09:43")];
        app.bubble_menu = Some(4244);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        assert!(label_centre(&painted, "Delete").is_some(), "one direct Delete row");
        assert!(label_centre(&painted, "Delete for me").is_none(), "the forms are not menu rows");
        assert!(label_centre(&painted, "Delete for everyone").is_none());

        let chat_id = app.selected_chat;
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert_eq!(app.bubble_menu, None, "the menu closed");
        assert_eq!(
            app.menu_choice,
            Some(crate::state::MenuChoice::DeleteForms { msg_id: 4244, chat_id }),
            "the choice dialog is parked"
        );

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for me").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.menu_choice, None, "the dialog closed");
        assert!(app.conversation.iter().all(|m| m.id != 4244), "delete for me removed the message");
    }

    /// The Pin row is direct too: it opens the duration
    /// dialog, and picking a duration pins the message.
    #[test]
    fn pin_row_opens_the_duration_choice_and_picking_one_pins() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4245, "Alice", "pin me", "09:44")];
        app.bubble_menu = Some(4245);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let chat_id = app.selected_chat;
        let at = label_centre(&painted, "Pin message").expect("the Pin row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert_eq!(
            app.menu_choice,
            Some(crate::state::MenuChoice::PinDuration { msg_id: 4245, chat_id })
        );

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Pin for 7 days").expect("the dialog names the durations");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.menu_choice, None);
        assert!(app.conversation[0].pinned, "the picked duration pinned the message");
    }

    /// The delete choice is bound to the chat it opened in:
    /// if the selected chat changes behind the dialog (the
    /// next/previous chat shortcuts stay live), picking a
    /// form closes the dialog and deletes nothing.
    #[test]
    fn delete_choice_does_not_apply_after_the_chat_changes() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::mine(4246, "do not lose me", "09:45")];
        app.bubble_menu = Some(4246);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.menu_choice.is_some(), "the choice dialog is parked");

        app.selected_chat += 999;
        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for me").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.menu_choice, None, "the dialog closed");
        assert!(
            app.conversation.iter().any(|m| m.id == 4246),
            "nothing was deleted in the wrong chat"
        );
    }

    /// The everyone form recomputes eligibility at pick
    /// time (an admin demotion while the dialog is parked
    /// closes it); the eligible path still performs: an own
    /// message picked as Delete for everyone tombstones.
    #[test]
    fn delete_for_everyone_pick_still_performs_for_an_eligible_message() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::mine(4248, "revoke me", "09:47")];
        app.bubble_menu = Some(4248);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.menu_choice.is_some(), "the choice dialog is parked");

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for everyone").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.menu_choice, None, "the dialog closed");
        assert!(app.conversation[0].deleted, "the revoke tombstoned the message");
    }

    /// The pin choice means pin, never a blind toggle: if
    /// the message has been pinned while the dialog was
    /// open (another device), picking a duration leaves it
    /// pinned instead of unpinning it.
    #[test]
    fn pin_choice_does_not_unpin_a_message_pinned_meanwhile() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4247, "Alice", "pin me later", "09:46")];
        app.bubble_menu = Some(4247);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Pin message").expect("the Pin row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.menu_choice.is_some(), "the choice dialog is parked");

        app.conversation[0].pinned = true;
        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Pin for 7 days").expect("the dialog names the durations");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.menu_choice, None, "the dialog closed");
        assert!(app.conversation[0].pinned, "the message stayed pinned");
    }

    /// With an anchor bubble stored by the stream, the menu
    /// hangs from the bubble's top-right corner instead of
    /// the screen centre, and flips above the bubble when
    /// the space below runs out.
    #[test]
    fn menu_hangs_from_the_anchor_bubble_and_flips_at_the_bottom() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.bubble_menu = Some(4242);
        let anchor = egui::Rect::from_min_max(egui::pos2(600.0, 200.0), egui::pos2(760.0, 260.0));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique("bubble_menu_anchor"), (4242u64, anchor));
        });
        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Reply").expect("the menu painted");
        assert!(
            at.x > 520.0 && (205.0..280.0).contains(&at.y),
            "the menu hangs below the anchor's top-right corner, got {at:?}"
        );

        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.bubble_menu = Some(4242);
        let anchor = egui::Rect::from_min_max(egui::pos2(600.0, 600.0), egui::pos2(760.0, 660.0));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique("bubble_menu_anchor"), (4242u64, anchor));
        });
        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Reply").expect("the menu painted");
        assert!(
            at.x > 520.0 && (280.0..420.0).contains(&at.y),
            "the menu flipped above the anchor bubble, got {at:?}"
        );
    }

    /// A press outside the menu's painted rect dismisses
    /// it; a press on the menu itself does not.
    #[test]
    fn clicking_away_dismisses_the_menu() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation = vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.bubble_menu = Some(4242);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Reply").expect("the menu painted");
        let press_on_menu = vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = run_menu(&mut app, &ctx, press_on_menu, 0.10);
        assert_eq!(app.bubble_menu, Some(4242), "a press on the menu keeps it open");

        let away = egui::pos2(850.0, 650.0);
        let press_away = vec![
            egui::Event::PointerMoved(away),
            egui::Event::PointerButton {
                pos: away,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = run_menu(&mut app, &ctx, press_away, 0.15);
        assert_eq!(app.bubble_menu, None, "a press outside dismisses the menu");
    }

    /// The placement rule itself: below preferred, above
    /// when below cannot fit, clamped inside the window.
    #[test]
    fn placement_prefers_below_then_flips_then_clamps() {
        let content = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let size = egui::vec2(244.0, 300.0);
        let (pivot, pt) = menu_placement(
            egui::Rect::from_min_max(egui::pos2(600.0, 200.0), egui::pos2(760.0, 260.0)),
            content,
            size,
        );
        assert_eq!(pivot, egui::Align2::RIGHT_TOP);
        assert_eq!(pt, egui::pos2(756.0, 204.0));

        let (pivot, pt) = menu_placement(
            egui::Rect::from_min_max(egui::pos2(600.0, 600.0), egui::pos2(760.0, 660.0)),
            content,
            size,
        );
        assert_eq!(pivot, egui::Align2::RIGHT_BOTTOM);
        assert_eq!(pt, egui::pos2(756.0, 596.0));

        let (_, pt) = menu_placement(
            egui::Rect::from_min_max(egui::pos2(10.0, 200.0), egui::pos2(120.0, 260.0)),
            content,
            size,
        );
        assert_eq!(pt.x, 252.0, "the menu's left edge clamps to the 8 px margin");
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
}
