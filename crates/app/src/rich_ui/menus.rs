//! Conversation menus and dialogs: the message context menu, the reaction picker, message info, and the rich-message menu.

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

/// One level of leaving inside the new-chat panel: from the
/// picker step the panel closes, from any sub-step it goes
/// back to the picker. The Escape key and the header's back
/// button mean the same thing and share this.
fn panel_back_or_close(step: crate::state::NewChatStep, close: &mut bool, back: &mut bool) {
    if step == crate::state::NewChatStep::Picker {
        *close = true;
    } else {
        *back = true;
    }
}

use super::*;
use crate::conversation::{mute_apply, mute_sheet, pin_sheet};
use crate::state::MenuChoice;

mod new_chat;
pub(crate) use new_chat::{new_chat_section_key, new_chat_seed};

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
        let t = self.shell.tokens;
        // While the menu is open, snapshot its message into temp
        // data: the exit animation keeps drawing the menu for a
        // few frames after `bubble_menu` clears, and by then the
        // id alone no longer says what the menu was for.
        if let Some(msg_id) = self.conversation.bubble_menu {
            if let Some(msg) =
                self.conversation.conversation.iter().find(|m| m.id == msg_id).cloned()
            {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("bubble_menu_snap"), msg));
            } else {
                self.conversation.bubble_menu = None;
            }
        }
        let Some(menu_p) = crate::anim::popup_phase(
            ctx,
            "bubble_menu",
            self.conversation.bubble_menu.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.conversation.bubble_menu.is_none();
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
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == self.chatlist.selected_chat)
            .is_some_and(|c| c.kind == core::model::ChatKind::Channel);
        // A live group chat, by its wire address: the
        // report-to-admins item (row 65) exists only there.
        let in_group =
            self.live_jid(self.chatlist.selected_chat).is_some_and(|j| j.ends_with("@g.us"));
        // Admin delete (design standard section 24): in a group
        // where my account is an admin, another member's message
        // can be deleted for everyone. The role comes from the
        // backend's own computation over the group metadata;
        // unknown (metadata not fetched yet) never offers it.
        let admin_can_delete = !mine
            && self.live_jid(self.chatlist.selected_chat).is_some_and(|j| j.ends_with("@g.us"))
            && self.panels.groups.own_admin.get(&self.chatlist.selected_chat) == Some(&true);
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
            show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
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
                        && self.session.live.is_some()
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
                        self.conversation.composer.reply_to = Some((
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
                        self.conversation.reaction_picker_id = Some(msg.id);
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
                                self.shell.ui_confirm =
                                    Some(crate::state::UiConfirm::CancelEvent {
                                        chat_id: self.chatlist.selected_chat,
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
                            self.conversation.menu_choice =
                                Some(crate::state::MenuChoice::DeleteForms {
                                    msg_id: msg.id,
                                    chat_id: self.chatlist.selected_chat,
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
                        self.conversation.message_info_id = Some(msg.id);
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
                    // to relay either, so it gets no Forward.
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
                        self.conversation.forward_from = Some(msg.id);
                        self.conversation.forward_source_chat = None;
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
                        && self.session.live.is_some()
                        && crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Label),
                            &crate::i18n::t("labels.menu"),
                            None,
                        )
                        .clicked()
                    {
                        self.panels.business.label_picker =
                            Some(crate::state::LabelPickerTarget::Message(
                                self.chatlist.selected_chat,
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
                            self.conversation.menu_choice =
                                Some(crate::state::MenuChoice::PinDuration {
                                    msg_id: msg.id,
                                    chat_id: self.chatlist.selected_chat,
                                });
                            close = true;
                        }
                    }
                    if !mine
                        && !in_channel
                        && self.session.live.is_some()
                        && crate::widgets::menu_item_danger(
                            ui,
                            t,
                            crate::icons::Icon::Shield,
                            &crate::i18n::t("menu.report"),
                        )
                        .clicked()
                    {
                        self.shell.ui_confirm = Some(crate::state::UiConfirm::ReportSpam {
                            chat_id: self.chatlist.selected_chat,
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
                        && self.session.live.is_some()
                        && crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Shield),
                            &crate::i18n::t("menu.report_to_admins"),
                            None,
                        )
                        .clicked()
                    {
                        self.shell.ui_confirm = Some(crate::state::UiConfirm::ReportToAdmins {
                            chat_id: self.chatlist.selected_chat,
                            msg_id: msg.id,
                            name: self
                                .chatlist
                                .chats
                                .iter()
                                .find(|c| c.id == self.chatlist.selected_chat)
                                .map(|c| c.title.clone())
                                .unwrap_or_default(),
                        });
                        close = true;
                    }
                    if is_media
                        && !view_once
                        && self.session.live.is_some()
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
            self.conversation.bubble_menu = None;
        }
    }

    /// The context menu's follow-up choice dialog: the
    /// Delete, Pin and Mute rows park here to offer their
    /// forms and durations; picking one performs it, and
    /// Cancel and the dim around the card walk away. It
    /// wears the confirmation modal's frame language (dim,
    /// elevated card) because it carries the same weight.
    pub(crate) fn draw_menu_choice(&mut self, ctx: &egui::Context) {
        let t = self.shell.tokens;
        // Snapshot the choice while it is open, like the other
        // popups: the exit animation outlives the state.
        if let Some(choice) = self.conversation.menu_choice {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("menu_choice_snap"), choice));
            // A list pick draws the message's own sections,
            // which the choice enum does not carry: snapshot
            // them alongside, so the exit animation still has
            // the rows after the state clears.
            if let crate::state::MenuChoice::ListPick { msg_id, .. } = choice {
                let data =
                    self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| {
                        match &m.kind {
                            core::model::MessageKind::ListMsg { sections, .. } => {
                                Some((m.body.clone(), sections.clone()))
                            }
                            _ => None,
                        }
                    });
                if let Some(data) = data {
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::unique("menu_choice_list"), data);
                    });
                }
            }
        }
        let Some(p) = crate::anim::popup_phase(
            ctx,
            "menu_choice",
            self.conversation.menu_choice.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.conversation.menu_choice.is_none();
        let Some(choice) = ctx
            .data(|d| d.get_temp::<crate::state::MenuChoice>(egui::Id::unique("menu_choice_snap")))
        else {
            return;
        };
        let mut cancel = false;
        let mut delete_pick: Option<bool> = None;
        let mut pin_pick: Option<backend::PinDuration> = None;
        let mut mute_pick: Option<crate::live::MuteChoice> = None;
        let mut list_pick: Option<(String, String)> = None;
        let list_data = ctx.data(|d| {
            d.get_temp::<(String, Vec<core::model::MsgListSection>)>(egui::Id::unique(
                "menu_choice_list",
            ))
        });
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
                let frame = self.popup_frame().fill(crate::theme::popup_fill(t));
                show_popup(frame, t, ui, |ui| {
                    // The list sheet is wider than the menu's
                    // own choice dialogs: its rows carry a
                    // title and a description side by side in
                    // one line each.
                    ui.set_width(match choice {
                        crate::state::MenuChoice::ListPick { .. } => 400.0,
                        _ => 280.0,
                    });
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
                        MenuChoice::PinDuration { .. } => pin_sheet(ui, t, &mut pin_pick),
                        MenuChoice::MuteDuration { .. } => mute_sheet(ui, t, &mut mute_pick),
MenuChoice::ListPick { .. } => {
                            // The selection sheet of a list
                            // message: its title, then each
                            // section's rows under the
                            // section's own heading, read from
                            // the snapshot taken while the
                            // sheet was open. A pick answers
                            // the message with that row.
                            if let Some((title, sections)) = &list_data {
                                ui.label(RichText::new(title).size(15.0).strong());
                                ui.add_space(SP_2);
                                egui::ScrollArea::vertical()
                                    .max_height(360.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        for section in sections {
                                            if !section.title.is_empty() {
                                                ui.label(
                                                    RichText::new(&section.title)
                                                        .size(12.0)
                                                        .color(rgb(t.text_faint)),
                                                );
                                                ui.add_space(SP_1);
                                            }
                                            for row in &section.rows {
                                                if crate::widgets::menu_item_stacked(
                                                    ui,
                                                    t,
                                                    &row.title,
                                                    &row.description,
                                                )
                                                .clicked()
                                                {
                                                    list_pick =
                                                        Some((row.id.clone(), row.title.clone()));
                                                }
                                            }
                                            ui.add_space(SP_1);
                                        }
                                    });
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
                    self.conversation.menu_choice = None;
                    // Bound to the chat the dialog opened in:
                    // a pick after a chat switch dispatches
                    // nothing instead of aiming this message's
                    // id at the new chat.
                    if chat_id == self.chatlist.selected_chat {
                        if everyone {
                            // Eligibility is recomputed at pick
                            // time with the menu's own rule: if
                            // the account's admin status was
                            // revoked while the dialog was parked,
                            // the everyone form dispatches
                            // nothing instead of a revoke the
                            // account no longer holds.
                            let eligible = self
                                .conversation
                                .conversation
                                .iter()
                                .find(|m| m.id == msg_id)
                                .is_some_and(|m| {
                                    let mine = m.sender.is_none();
                                    mine || (!mine
                                        && self
                                            .live_jid(chat_id)
                                            .is_some_and(|j| j.ends_with("@g.us"))
                                        && self.panels.groups.own_admin.get(&chat_id)
                                            == Some(&true))
                                });
                            if eligible {
                                self.delete_for_everyone(msg_id);
                            }
                        } else {
                            self.delete_for_me(msg_id);
                        }
                    }
                } else if cancel {
                    self.conversation.menu_choice = None;
                }
            }
            crate::state::MenuChoice::ListPick { msg_id, chat_id } => {
                if let Some((row_id, row_title)) = list_pick {
                    self.conversation.menu_choice = None;
                    // Bound to the chat the sheet opened in,
                    // like the other choices: a pick after a
                    // chat switch dispatches nothing. The pick
                    // is also revalidated against the live
                    // message, like the pin pick below: the
                    // sheet renders from a snapshot taken when
                    // it opened, and a message revoked or
                    // edited meanwhile must not be answered
                    // with a row it no longer offers.
                    if chat_id == self.chatlist.selected_chat
                        && self.conversation.conversation.iter().any(|m| {
                            m.id == msg_id
                                && matches!(
                                    &m.kind,
                                    core::model::MessageKind::ListMsg { sections, .. }
                                        if sections
                                            .iter()
                                            .flat_map(|s| &s.rows)
                                            .any(|r| r.id == row_id)
                                )
                        })
                    {
                        self.answer_interactive(msg_id, true, row_id, row_title);
                    }
                } else if cancel {
                    self.conversation.menu_choice = None;
                }
            }
            crate::state::MenuChoice::PinDuration { msg_id, chat_id } => {
                if let Some(duration) = pin_pick {
                    self.conversation.menu_choice = None;
                    // The intent is pinning, never a blind
                    // toggle: if the message has been pinned
                    // meanwhile (another device) or is gone,
                    // the pick is stale and dispatches nothing
                    // rather than unpinning it.
                    if chat_id == self.chatlist.selected_chat
                        && self
                            .conversation
                            .conversation
                            .iter()
                            .any(|m| m.id == msg_id && !m.pinned)
                    {
                        self.toggle_pin_message(msg_id, duration);
                    }
                } else if cancel {
                    self.conversation.menu_choice = None;
                }
            }
            MenuChoice::MuteDuration { chat_id } => mute_apply(self, chat_id, mute_pick, cancel),
        }
    }

    pub(crate) fn draw_reaction_picker(&mut self, ctx: &egui::Context) {
        let t = self.shell.tokens;
        // Snapshot the target id while open, like the context
        // menu: the exit animation outlives the state.
        if let Some(id) = self.conversation.reaction_picker_id {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("reaction_snap"), id));
        }
        let Some(pick_p) = crate::anim::popup_phase(
            ctx,
            "reaction_picker",
            self.conversation.reaction_picker_id.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.conversation.reaction_picker_id.is_none();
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
                show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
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
            self.conversation.reaction_picker_id = None;
        }
    }

    pub(crate) fn draw_message_info(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.conversation.message_info_id {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("info_snap"), id));
        }
        let Some(info_p) = crate::anim::popup_phase(
            ctx,
            "message_info",
            self.conversation.message_info_id.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.conversation.message_info_id.is_none();
        let Some(msg_id) = ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("info_snap"))) else {
            return;
        };
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        let t = self.shell.tokens;
        let delivery =
            self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| m.delivery);
        let entries = self.session.receipt_log.get(&msg_id).cloned().unwrap_or_default();
        egui::Area::new(egui::Id::unique("message_info"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if info_p < 0.999 {
                    ui.set_opacity(info_p);
                }
                show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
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
            self.conversation.message_info_id = None;
        }
    }

    pub(crate) fn draw_rich_menu(&mut self, ctx: &egui::Context) {
        let t = self.shell.tokens;
        let Some(menu_p) = crate::anim::popup_phase(
            ctx,
            "rich_menu",
            self.conversation.composer.rich_menu_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.conversation.composer.rich_menu_open;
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
                show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
                    ui.set_width(230.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        // In a channel, the attach menu keeps
                        // the items the channel contract backs
                        // (media, documents, polls): location
                        // and contact posts have no channel
                        // command behind them.
                        let in_channel = self
                            .chatlist
                            .chats
                            .iter()
                            .find(|c| c.id == self.chatlist.selected_chat)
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
                            // The draft opens empty: the
                            // fields carry grey example hints,
                            // and a send with real numbers the
                            // user typed is the only way the
                            // dialog dispatches. A prefilled
                            // coordinate pair would send a place
                            // the user never chose.
                            self.conversation.composer.location_draft =
                                Some(crate::state::LocationDraft {
                                    name: String::new(),
                                    latitude: String::new(),
                                    longitude: String::new(),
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
                            self.panels.contact_picker_open = true;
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
                                self.panels.channel_poll_for = Some(self.chatlist.selected_chat);
                                self.panels.channel_poll_question.clear();
                                self.panels.channel_poll_options =
                                    vec![String::new(), String::new()];
                                self.panels.channel_poll_multiple = false;
                            } else {
                                self.conversation.composer.poll_draft =
                                    Some(crate::state::PollDraft {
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
                            self.conversation.composer.event_draft =
                                Some(crate::state::EventDraft {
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
            self.conversation.composer.rich_menu_open = false;
        }
    }

    /// The join dialog's action. The first press fetches the
    /// invite preview (what the link points at, like the
    /// official client shows before a join) and keeps the
    /// dialog open; pressing again with the preview for this
    /// exact link showing sends the join. Returns true when
    /// the dialog can close (the joined group arrives as a
    /// chat upsert; failures surface as backend error
    /// notices).
    pub(crate) fn do_join_group(&mut self) -> bool {
        super::group_join::do_join_group(self)
    }

    /// The "Join group" dialog: one invite link field. Joining
    /// needs a live session, so demo mode shows the honest note
    /// instead of a Join button.
    pub(crate) fn draw_join_group_dialog(&mut self, ctx: &egui::Context) {
        let Some(grp_p) = crate::anim::popup_phase(
            ctx,
            "join_group",
            self.panels.groups.join_link_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.panels.groups.join_link_open;
        let t = self.shell.tokens;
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
                show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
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
                            &mut self.panels.groups.join_link_input,
                            "https://chat.whatsapp.com/...",
                            280.0,
                        );
                        if !self.session.live_mode {
                            ui.label(
                                RichText::new(crate::i18n::t("groups.join_live_only"))
                                    .size(10.0)
                                    .color(rgb(t.text_faint)),
                            );
                        }
                        super::group_join::draw_join_preview(self, t, ui);
                        if let Some(error) = &self.panels.groups.join_link_error {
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
                            if self.session.live_mode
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
            self.panels.groups.join_link_open = false;
            self.panels.groups.join_link_error = None;
            self.panels.groups.join_preview = None;
        }
    }

    /// The "New chat" left panel: the native client's
    /// replacement for the old unified new-chat popup. It
    /// occupies the chat list's panel slot (the shell draws it
    /// instead of the chat list while `new_chat.open` holds)
    /// and carries the contact search, the New group, New
    /// contact and New community action rows, the self-chat
    /// entry, and the contact list in alphabetical sections
    /// (the saved contacts merged with the roster's direct
    /// chats; see `App::new_chat_contacts`). New group routes
    /// into the existing create-group dialog; New contact
    /// opens the new-contact form as the panel's second step;
    /// New community routes to the Communities screen's
    /// existing create flow. The header's grid button opens
    /// the phone-number dialpad step.
    pub(crate) fn draw_new_chat_panel(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let mut back = false;
        let mut close = false;
        let mut open_group = false;
        let mut open_form = false;
        let mut open_community = false;
        let mut open_dialpad = false;
        let mut open_self = false;
        let mut picked: Option<crate::state::NewChatContact> = None;
        let mut message = false;
        let mut save = false;
        let mut dial_start = false;
        let mut lookup_username = false;
        let mut retry_username_key = false;
        let mut group_next = false;
        let mut group_create = false;
        if root.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            // Escape leaves one level at a time.
            panel_back_or_close(self.panels.new_chat.step, &mut close, &mut back);
        }
        let step = self.panels.new_chat.step;
        // The drill key for the panel slide, the settings
        // shell's scheme on the shared panel family: the
        // picker is this panel's landing at depth 1 (it
        // drills in over the chat list's root), and the
        // dialpad and the contact form sit one step deeper.
        let (page_key, page_depth) = match step {
            crate::state::NewChatStep::Picker => (crate::shell::panel_key_str("new_chat"), 1),
            crate::state::NewChatStep::Dialpad => {
                (crate::shell::panel_key_str("new_chat_dialpad"), 2)
            }
            crate::state::NewChatStep::ContactForm => {
                (crate::shell::panel_key_str("new_chat_form"), 2)
            }
            crate::state::NewChatStep::GroupParticipants => {
                (crate::shell::panel_key_str("new_chat_group"), 2)
            }
            crate::state::NewChatStep::GroupInfo => {
                (crate::shell::panel_key_str("new_chat_group_info"), 3)
            }
        };
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(egui::Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                self.with_panel_slide(ui, page_key, page_depth, |this, ui| {
                    // Header: back arrow, the step's title, and on
                    // the picker step the dialpad grid button at
                    // the top-right, the native construction.
                    ui.horizontal(|ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ArrowBack,
                            28.0,
                            &crate::i18n::t("common.back"),
                            None,
                        )
                        .clicked()
                        {
                            if step == crate::state::NewChatStep::Picker {
                                close = true;
                            } else {
                                back = true;
                            }
                        }
                        let title = match step {
                            crate::state::NewChatStep::Picker => {
                                crate::i18n::t("chats.new_chat_title")
                            }
                            crate::state::NewChatStep::ContactForm => {
                                crate::i18n::t("chats.new_contact_title")
                            }
                            crate::state::NewChatStep::Dialpad => {
                                crate::i18n::t("chats.phone_number")
                            }
                            crate::state::NewChatStep::GroupParticipants => {
                                crate::i18n::t("groups.add_participants")
                            }
                            crate::state::NewChatStep::GroupInfo => {
                                crate::i18n::t("groups.new_title")
                            }
                        };
                        ui.label(
                            RichText::new(title)
                                .font(crate::theme::medium(15.0))
                                .color(rgb(t.text_primary)),
                        );
                        if step == crate::state::NewChatStep::Picker {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // The dialpad button: a 3x3 dot grid,
                                    // painted (the bundled icon font has
                                    // no dialpad glyph in its subset).
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::splat(32.0),
                                        egui::Sense::click(),
                                    );
                                    let hov = crate::anim::hover_factor(
                                        ui,
                                        "new_chat_dialpad",
                                        resp.hovered(),
                                    );
                                    if hov > 0.001 {
                                        ui.painter().circle_filled(
                                            rect.center(),
                                            16.0,
                                            crate::theme::glass_wash(
                                                t,
                                                t.bg_panel_alt,
                                                (hov * 115.0) as u8,
                                            ),
                                        );
                                    }
                                    let c = rect.center();
                                    for row in 0..3 {
                                        for col in 0..3 {
                                            ui.painter().circle_filled(
                                                egui::pos2(
                                                    c.x + (col as f32 - 1.0) * 7.0,
                                                    c.y + (row as f32 - 1.0) * 7.0,
                                                ),
                                                1.8,
                                                rgb(t.text_primary),
                                            );
                                        }
                                    }
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(crate::i18n::t("chats.phone_number"))
                                        .clicked()
                                    {
                                        open_dialpad = true;
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(SP_2);
                    match step {
                        crate::state::NewChatStep::Picker => this.new_chat_picker_body(
                            ui,
                            t,
                            &mut open_group,
                            &mut open_form,
                            &mut open_community,
                            &mut open_self,
                            &mut picked,
                            &mut lookup_username,
                            &mut retry_username_key,
                        ),
                        crate::state::NewChatStep::ContactForm => {
                            let width = ui.available_width() + 20.0;
                            this.new_chat_form_body(
                                ui,
                                t,
                                width,
                                &mut back,
                                &mut message,
                                &mut save,
                            );
                        }
                        crate::state::NewChatStep::Dialpad => {
                            this.new_chat_dialpad_body(ui, t, &mut dial_start);
                        }
                        crate::state::NewChatStep::GroupParticipants => {
                            super::group_create::draw_participants_page(
                                this,
                                ui,
                                t,
                                &mut group_next,
                            );
                        }
                        crate::state::NewChatStep::GroupInfo => {
                            super::group_create::draw_info_page(
                                this,
                                ui,
                                t,
                                &mut group_create,
                            );
                        }
                    }
                });
            });
        let _ = panel;
        if open_group {
            // The group flow is two more pages of this same
            // panel (see rich_ui::group_create): the panel
            // stays open and the step moves, so the flow
            // renders with no conversation open.
            super::group_create::start_new_group(self);
        }
        if open_form {
            // The form's number starts from the picker search
            // when what was typed there is a number: the user
            // searched a number that is not a contact yet and
            // chose New contact for exactly that number.
            let digits: String =
                self.panels.new_chat.search.chars().filter(char::is_ascii_digit).collect();
            if digits.len() >= 7 {
                self.panels.new_chat.phone = self.panels.new_chat.search.trim().to_owned();
            }
            self.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
        }
        if open_community {
            self.close_new_chat();
            self.shell.screen = crate::state::Screen::Communities;
            self.panels.community_create_open = true;
        }
        if open_dialpad {
            self.panels.new_chat.step = crate::state::NewChatStep::Dialpad;
        }
        if open_self {
            self.open_new_chat_self();
        }
        if let Some(contact) = picked {
            self.open_new_chat_contact(&contact);
        }
        // The group flow's transitions and Back, applied by
        // the flow's own module; on the group pages it owns
        // Back, so the generic outcome pass must not also
        // consume it.
        if matches!(
            step,
            crate::state::NewChatStep::GroupParticipants
                | crate::state::NewChatStep::GroupInfo
        ) {
            super::group_create::apply_panel_actions(
                self, step, back, group_next, group_create,
            );
            back = false;
        }
        new_chat::apply_new_chat_outcomes(
            self,
            lookup_username,
            retry_username_key,
            message,
            save,
            dial_start,
            back,
            close,
        );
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
            let chat = self.chatlist.chats.iter().find(|c| c.id == id).cloned()?;
            return self.chat_avatar_photo(ctx, &chat);
        }
        if contact.phone.is_empty() {
            return None;
        }
        let jid = format!("{}@s.whatsapp.net", contact.phone);
        self.member_avatar_photo(ctx, &jid, &contact.name)
    }

    /// The new-chat panel's picker step: the contact search,
    /// the New group, New contact and New community action
    /// rows, the self-chat entry, and the merged contact list
    /// in alphabetical sections. Clicks are reported through
    /// the out flags and applied by the caller after the
    /// panel has painted.
    #[allow(clippy::too_many_arguments)]
    fn new_chat_picker_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        open_group: &mut bool,
        open_form: &mut bool,
        open_community: &mut bool,
        open_self: &mut bool,
        picked: &mut Option<crate::state::NewChatContact>,
        lookup_username: &mut bool,
        retry_username_key: &mut bool,
    ) {
        crate::widgets::search_pill(
            ui,
            t,
            egui::Id::unique("new_chat_search"),
            &crate::i18n::t("chats.search_name_number_username"),
            &mut self.panels.new_chat.search,
        );
        ui.add_space(SP_1_5);
        new_chat::username_lookup_block(
            ui,
            t,
            &mut self.panels.new_chat,
            lookup_username,
            retry_username_key,
        );
        if new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::GroupAdd,
            crate::icons::SIZE_MENU,
            &crate::i18n::t("chats.new_group"),
        ) {
            *open_group = true;
        }
        if new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::PersonAdd,
            crate::icons::SIZE_MENU,
            &crate::i18n::t("chats.new_contact_row"),
        ) {
            *open_form = true;
        }
        // The communities trio fills its disc in the native panel: measured on
        // the native frame, the trio's ink spans 35 px of the 58 px disc (0.60),
        // and the vector construction spans 0.87 of its draw size, so the trio
        // draws at 28 (ink 24.4 of the 40 px disc, 0.61), the font glyphs at SIZE_MENU.
        if new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::Communities,
            28.0,
            &crate::i18n::t("community.new"),
        ) {
            *open_community = true;
        }
        // A lookup in flight for a contact whose chat does not exist yet runs
        // with the panel open; its answer (the chat opens, or the number is
        // not on WhatsApp, or the lookup failed) lands here, above the list.
        if self.panels.new_chat.checking.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.panels.new_chat.not_found {
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.panels.new_chat.error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        // The self-chat entry: always present, as in the native panel. Its
        // title is the native "@username (You)" form when the account carries
        // a username (demo mode seeds one; the live backend model has no
        // username field, see `App::own_username`), else the account's own
        // name with the (You) suffix, else its own number, over the line.
        let own_name = self.own_display_name();
        let own_username = self.own_username();
        let own_jids = self.own_jids();
        let you_suffix = crate::i18n::t("chat.you_suffix");
        let title = if !own_username.is_empty() {
            crate::chat_list::self_chat_title("", &format!("@{own_username}"), &you_suffix)
        } else if !own_name.is_empty() {
            crate::chat_list::self_chat_title("", &own_name, &you_suffix)
        } else if let Some(pn) = own_jids
            .iter()
            .find(|j| j.ends_with("@s.whatsapp.net"))
            .map(|j| j.split('@').next().unwrap_or(""))
        {
            crate::chat_list::self_chat_title("", &format!("+{pn}"), &you_suffix)
        } else {
            // No identity has landed yet (a live session whose
            // profile read-back is still in flight): the row
            // still renders, under the profile editor's
            // default name for the unnamed account.
            crate::i18n::t("profile.my_default_name")
        };
        let row = crate::widgets::list_row_std(
            ui,
            t,
            ("new_chat_self", title.clone()),
            false,
            egui::Sense::click(),
        );
        crate::widgets::paint_own_avatar_new_chat(ui.painter(), row.avatar_center(), 25.0);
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
        let contacts = crate::live::filter_new_chat_contacts(
            &self.new_chat_contacts(),
            &self.panels.new_chat.search,
        );
        if contacts.is_empty() {
            ui.add_space(SP_2);
            ui.label(
                RichText::new(crate::i18n::t("chats.no_contacts"))
                    .size(13.0)
                    .color(rgb(t.text_faint)),
            );
            ui.add_space(SP_1);
        } else {
            // The rows' photos resolve up front, before the
            // scroll area paints: the resolver needs the app
            // mutably (its ensure pass starts fetches and
            // decodes into the shared texture caches), which
            // the paint closure cannot give it.
            let photos: Vec<Option<egui::TextureId>> = contacts
                .iter()
                .map(|contact| self.new_chat_contact_photo(ui.ctx(), contact))
                .collect();
            crate::widgets::show_scroll_area_at_panel_edge(
                ui,
                "new_chat_contacts",
                egui::ScrollArea::vertical(),
                |ui| {
                    // Alphabetical sections: '#' first (names
                    // starting with a digit or symbol, including
                    // a raw-number contact), then one section per
                    // initial letter. The list arrives sorted by
                    // name, so sections emerge in order.
                    let mut section: Option<char> = None;
                    for (contact, photo) in contacts.iter().zip(photos.iter()) {
                        let key = new_chat_section_key(&contact.name);
                        if section != Some(key) {
                            section = Some(key);
                            ui.add_space(SP_2);
                            ui.label(
                                RichText::new(key.to_string())
                                    .size(13.0)
                                    .color(rgb(t.text_secondary)),
                            );
                            ui.add_space(SP_1);
                        }
                        if new_chat_contact_row(ui, t, contact, *photo) {
                            *picked = Some(contact.clone());
                        }
                    }
                },
            );
        }
    }

    /// The new-chat panel's dialpad step: a number input with
    /// the accent outline, the start-a-chat subtitle, and the
    /// full on-screen keypad (digits with their letter groups,
    /// '+', 0, backspace). Keys append to the input; Enter in
    /// the input (its confirm affordance) starts the chat
    /// through the same number lookup the contact form's
    /// Message action runs, reported through `start`.
    fn new_chat_dialpad_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        start: &mut bool,
    ) {
        // The whole step scrolls: input, subtitle, and the
        // four keypad rows together are taller than the
        // minimum window height, so without a scroll area the
        // last row is painted past the panel and no pointer
        // can reach it.
        egui::ScrollArea::vertical().id_salt("new_chat_dialpad").show(ui, |ui| {
            self.new_chat_dialpad_content(ui, t, start);
        });
    }

    fn new_chat_dialpad_content(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        start: &mut bool,
    ) {
        // The number input: a rounded field with the green
        // outline, the native dialpad construction.
        let width = ui.available_width();
        let frame = egui::Frame::new()
            .stroke(egui::Stroke::new(1.5, rgb(t.accent)))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 10));
        frame.show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.panels.new_chat.phone)
                    .id(egui::Id::unique("new_chat_dialpad_input"))
                    .hint_text(crate::i18n::t("chats.phone_number"))
                    .font(egui::FontId::proportional(15.0))
                    .frame(egui::Frame::NONE)
                    .desired_width(width - 24.0),
            )
        });
        // Enter confirms, on its own: the dialpad step has no
        // other Enter consumer, so the key press submits a
        // valid number directly. (The old rule also demanded
        // the input lose focus on that same frame, which made
        // the one confirm path depend on a focus race.)
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Enter))
            && crate::live::dialpad_can_submit(&self.panels.new_chat.phone)
        {
            *start = true;
        }
        ui.add_space(SP_2);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(crate::i18n::t("chats.enter_phone_start"))
                    .size(13.0)
                    .color(rgb(t.text_secondary)),
            );
        });
        if self.panels.new_chat.checking.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.panels.new_chat.not_found {
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.panels.new_chat.error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        ui.add_space(SP_2);
        // The keypad: three columns, digits carrying their
        // letter groups, then '+', 0 and backspace.
        const KEYS: [(&str, &str); 12] = [
            ("1", ""),
            ("2", "ABC"),
            ("3", "DEF"),
            ("4", "GHI"),
            ("5", "JKL"),
            ("6", "MNO"),
            ("7", "PQRS"),
            ("8", "TUV"),
            ("9", "WXYZ"),
            ("+", ""),
            ("0", ""),
            ("<", ""),
        ];
        let mut pressed: Option<&str> = None;
        for row in KEYS.chunks(3) {
            ui.columns(3, |cols| {
                for (col, (main, sub)) in cols.iter_mut().zip(row.iter()) {
                    let (rect, resp) = col.allocate_exact_size(
                        Vec2::new(col.available_width(), 64.0),
                        egui::Sense::click(),
                    );
                    let hov =
                        crate::anim::hover_factor(col, ("dialpad_key", *main), resp.hovered());
                    if hov > 0.001 {
                        col.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(8),
                            crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                        );
                    }
                    let center = rect.center();
                    if *main == "<" {
                        // Backspace: a tag outline with an X,
                        // painted (no glyph in the icon subset).
                        let outline = egui::Rect::from_center_size(center, Vec2::new(26.0, 18.0));
                        let stroke = egui::Stroke::new(1.5, rgb(t.text_primary));
                        let tip = egui::pos2(outline.left() - 6.0, center.y);
                        col.painter()
                            .line_segment([egui::pos2(outline.left(), outline.top()), tip], stroke);
                        col.painter().line_segment(
                            [tip, egui::pos2(outline.left(), outline.bottom())],
                            stroke,
                        );
                        col.painter().rect_stroke(
                            egui::Rect::from_min_max(
                                egui::pos2(outline.left(), outline.top()),
                                outline.max,
                            ),
                            egui::CornerRadius::same(3),
                            stroke,
                            egui::StrokeKind::Outside,
                        );
                        let x = 4.5;
                        col.painter().line_segment(
                            [
                                egui::pos2(center.x - x + 3.0, center.y - x),
                                egui::pos2(center.x + x + 3.0, center.y + x),
                            ],
                            stroke,
                        );
                        col.painter().line_segment(
                            [
                                egui::pos2(center.x - x + 3.0, center.y + x),
                                egui::pos2(center.x + x + 3.0, center.y - x),
                            ],
                            stroke,
                        );
                    } else {
                        col.painter().text(
                            egui::pos2(center.x, center.y - 6.0),
                            Align2::CENTER_CENTER,
                            main,
                            egui::FontId::proportional(24.0),
                            rgb(t.text_primary),
                        );
                        if !sub.is_empty() {
                            col.painter().text(
                                egui::pos2(center.x, center.y + 14.0),
                                Align2::CENTER_CENTER,
                                sub,
                                egui::FontId::proportional(11.0),
                                rgb(t.text_secondary),
                            );
                        }
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        pressed = Some(main);
                    }
                }
            });
        }
        if let Some(key) = pressed {
            crate::live::dialpad_press(&mut self.panels.new_chat.phone, key);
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
        let busy = self.panels.new_chat.checking.is_some() || self.panels.new_chat.saving.is_some();
        // Field widths follow the popup's (possibly
        // window-clamped) width: the phone field spans the
        // content, the name pair splits what remains.
        let phone_w = width - 20.0;
        let name_w = (phone_w - 8.0) / 2.0;
        ui.add_enabled_ui(!busy, |ui| {
            crate::widgets::text_field(
                ui,
                t,
                &mut self.panels.new_chat.phone,
                "+62 812 3456 7890",
                phone_w,
            );
            ui.add_space(SP_1_5);
            ui.horizontal(|ui| {
                crate::widgets::text_field(
                    ui,
                    t,
                    &mut self.panels.new_chat.first_name,
                    &crate::i18n::t("chats.first_name"),
                    name_w,
                );
                crate::widgets::text_field(
                    ui,
                    t,
                    &mut self.panels.new_chat.surname,
                    &crate::i18n::t("chats.surname"),
                    name_w,
                );
            });
            ui.add_space(SP_1);
            if crate::widgets::checkbox_row(
                ui,
                t,
                self.panels.new_chat.also_save,
                &crate::i18n::t("chats.also_save_phone"),
            ) {
                self.panels.new_chat.also_save = !self.panels.new_chat.also_save;
            }
        });
        if self.panels.new_chat.saving.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.saving_contact"),
                14.0,
                t.text_secondary,
            );
        }
        if self.panels.new_chat.checking.is_some() {
            ui.add_space(SP_1);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.panels.new_chat.not_found {
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.panels.new_chat.error {
            ui.add_space(SP_1);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        if let Some(error) = &self.panels.new_chat.save_error {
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
            if self.session.live_mode {
                let can_act = !busy && !self.panels.new_chat.phone.trim().is_empty();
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
                let can_save = can_act && !self.panels.new_chat.first_name.trim().is_empty();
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

/// One action row of the new-chat popup's picker step: an accent disc
/// carrying the action's glyph in the avatar slot, its label in the text
/// column, on the shared list row wash. Returns true when clicked.
fn new_chat_action_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    icon: crate::icons::Icon,
    glyph_size: f32,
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
    // Native person_add and group_add are filled silhouettes, so those rows
    // take the filled draw; the WDS trio keeps its measured resting draw.
    let draw = if matches!(icon, crate::icons::Icon::PersonAdd | crate::icons::Icon::GroupAdd) {
        crate::icons::draw_filled
    } else {
        crate::icons::draw
    };
    draw(ui.painter(), icon, center, glyph_size, rgb(t.on_accent()), rgb(t.accent));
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
/// avatar, then the name alone (the native row carries no
/// number under it; the number still searches and dials),
/// on the shared standard list row. Returns true when clicked.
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
        crate::widgets::paint_person_avatar(
            ui.painter(),
            row.avatar_center(),
            25.0,
            &contact.name,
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
    row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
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
        app.session.live = None;
        app.session.live_mode = false;
        app.settings.motion = crate::motion::MotionSetting::Off;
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
        app.conversation.conversation = vec![Message::theirs(4242, "Alice", body, "09:41")];
        app.conversation.bubble_menu = Some(4242);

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
        assert_eq!(app.conversation.bubble_menu, None, "the action closes the menu");
        assert!(app.conversation.composer.reply_to.is_none(), "the click did not land on Reply");
        assert_eq!(app.conversation.reaction_picker_id, None, "the click did not land on React");
        assert_eq!(app.conversation.forward_from, None, "the click did not land on Forward");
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
        app.conversation.conversation =
            vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.conversation.bubble_menu = Some(4242);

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
        app.conversation.conversation = vec![Message::mine(4244, "my own words", "09:43")];
        app.conversation.bubble_menu = Some(4244);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        assert!(label_centre(&painted, "Delete").is_some(), "one direct Delete row");
        assert!(label_centre(&painted, "Delete for me").is_none(), "the forms are not menu rows");
        assert!(label_centre(&painted, "Delete for everyone").is_none());

        let chat_id = app.chatlist.selected_chat;
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert_eq!(app.conversation.bubble_menu, None, "the menu closed");
        assert_eq!(
            app.conversation.menu_choice,
            Some(crate::state::MenuChoice::DeleteForms { msg_id: 4244, chat_id }),
            "the choice dialog is parked"
        );

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for me").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.conversation.menu_choice, None, "the dialog closed");
        assert!(
            app.conversation.conversation.iter().all(|m| m.id != 4244),
            "delete for me removed the message"
        );
    }

    /// The Pin row is direct too: it opens the duration
    /// dialog, and picking a duration pins the message.
    #[test]
    fn pin_row_opens_the_duration_choice_and_picking_one_pins() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation.conversation = vec![Message::theirs(4245, "Alice", "pin me", "09:44")];
        app.conversation.bubble_menu = Some(4245);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let chat_id = app.chatlist.selected_chat;
        let at = label_centre(&painted, "Pin message").expect("the Pin row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert_eq!(
            app.conversation.menu_choice,
            Some(crate::state::MenuChoice::PinDuration { msg_id: 4245, chat_id })
        );

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Pin for 7 days").expect("the dialog names the durations");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.conversation.menu_choice, None);
        assert!(app.conversation.conversation[0].pinned, "the picked duration pinned the message");
    }

    /// The delete choice is bound to the chat it opened in:
    /// if the selected chat changes behind the dialog (the
    /// next/previous chat shortcuts stay live), picking a
    /// form closes the dialog and deletes nothing.
    #[test]
    fn delete_choice_does_not_apply_after_the_chat_changes() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation.conversation = vec![Message::mine(4246, "do not lose me", "09:45")];
        app.conversation.bubble_menu = Some(4246);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.conversation.menu_choice.is_some(), "the choice dialog is parked");

        app.chatlist.selected_chat += 999;
        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for me").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.conversation.menu_choice, None, "the dialog closed");
        assert!(
            app.conversation.conversation.iter().any(|m| m.id == 4246),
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
        app.conversation.conversation = vec![Message::mine(4248, "revoke me", "09:47")];
        app.conversation.bubble_menu = Some(4248);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Delete").expect("the Delete row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.conversation.menu_choice.is_some(), "the choice dialog is parked");

        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Delete for everyone").expect("the dialog names the form");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.conversation.menu_choice, None, "the dialog closed");
        assert!(app.conversation.conversation[0].deleted, "the revoke tombstoned the message");
    }

    /// The pin choice means pin, never a blind toggle: if
    /// the message has been pinned while the dialog was
    /// open (another device), picking a duration leaves it
    /// pinned instead of unpinning it.
    #[test]
    fn pin_choice_does_not_unpin_a_message_pinned_meanwhile() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation.conversation =
            vec![Message::theirs(4247, "Alice", "pin me later", "09:46")];
        app.conversation.bubble_menu = Some(4247);

        let _ = run_menu(&mut app, &ctx, Vec::new(), 0.0);
        let painted = run_menu(&mut app, &ctx, Vec::new(), 0.05);
        let at = label_centre(&painted, "Pin message").expect("the Pin row painted");
        click(&mut app, &ctx, run_menu, at, 0.10);
        assert!(app.conversation.menu_choice.is_some(), "the choice dialog is parked");

        app.conversation.conversation[0].pinned = true;
        let _ = run_choice(&mut app, &ctx, Vec::new(), 0.20);
        let dialog = run_choice(&mut app, &ctx, Vec::new(), 0.25);
        let at = label_centre(&dialog, "Pin for 7 days").expect("the dialog names the durations");
        click(&mut app, &ctx, run_choice, at, 0.30);
        assert_eq!(app.conversation.menu_choice, None, "the dialog closed");
        assert!(app.conversation.conversation[0].pinned, "the message stayed pinned");
    }

    /// With an anchor bubble stored by the stream, the menu
    /// hangs from the bubble's top-right corner instead of
    /// the screen centre, and flips above the bubble when
    /// the space below runs out.
    #[test]
    fn menu_hangs_from_the_anchor_bubble_and_flips_at_the_bottom() {
        let ctx = egui::Context::default();
        let mut app = menu_app(&ctx);
        app.conversation.conversation =
            vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.conversation.bubble_menu = Some(4242);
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
        app.conversation.conversation =
            vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.conversation.bubble_menu = Some(4242);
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
        app.conversation.conversation =
            vec![Message::theirs(4242, "Alice", "hello there", "09:41")];
        app.conversation.bubble_menu = Some(4242);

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
        assert_eq!(app.conversation.bubble_menu, Some(4242), "a press on the menu keeps it open");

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
        assert_eq!(app.conversation.bubble_menu, None, "a press outside dismisses the menu");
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
        app.conversation.conversation = vec![msg];
        app.conversation.bubble_menu = Some(4243);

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
        app.chatlist.chats = core::model::demo_chats();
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
        let mut chat = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Mom")
            .expect("the demo set has Mom")
            .clone();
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
                .chatlist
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
        app.chatlist.chats.push(chat.clone());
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
            username: String::new(),
            chat_id: None,
            jid: String::new(),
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
            username: String::new(),
            chat_id: None,
            jid: String::new(),
        };
        assert_eq!(app.new_chat_contact_photo(&ctx, &stranger), None);
        let no_number = crate::state::NewChatContact {
            name: "Mom".to_owned(),
            phone: String::new(),
            username: String::new(),
            chat_id: None,
            jid: String::new(),
        };
        assert_eq!(app.new_chat_contact_photo(&ctx, &no_number), None);
    }

    fn run_new_chat(app: &mut App, ctx: &egui::Context, time: f64) -> egui::FullOutput {
        run_new_chat_events(app, ctx, Vec::new(), time)
    }

    fn run_new_chat_events(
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
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("new_chat_test_root"),
                egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(900.0, 700.0),
                )),
            );
            app.draw_new_chat_panel(&mut root);
        });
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
        app.chatlist.chats.push(extra);
        app.panels.new_chat.open = true;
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

    /// The self entry always renders in the picker: in demo
    /// mode the demo account's seed gives it the native
    /// "@username (You)" title over the message-yourself
    /// line, where the row used to vanish whenever no own
    /// identity had loaded.
    #[test]
    fn picker_always_paints_the_self_entry() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        app.panels.new_chat.open = true;
        let _ = run_new_chat(&mut app, &ctx, 0.0);
        let _ = run_new_chat(&mut app, &ctx, 0.05);
        let painted = run_new_chat(&mut app, &ctx, 0.10);
        assert!(frame_has_text(&painted, "@t3z4 (You)"), "the self row shows the @username form");
        assert!(frame_has_text(&painted, "Message yourself"), "the self row's subtitle paints");
    }

    /// The regression this flow fix exists for: with NO
    /// conversation open, clicking the picker's New group row
    /// used to close the panel and arm a dialog flag that only
    /// the conversation's popup pass ever rendered, so the
    /// click landed on the plain chat list (a dead end, and
    /// the dialog then surfaced uninvited when any chat was
    /// opened later). The row now moves the panel itself to
    /// the participant-picker page.
    #[test]
    fn new_group_row_opens_the_participant_picker_with_no_conversation_open() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        assert!(!app.shell.conversation_open, "the test runs with no conversation open");
        app.panels.new_chat.open = true;
        let _ = run_new_chat(&mut app, &ctx, 0.0);
        let _ = run_new_chat(&mut app, &ctx, 0.05);
        let painted = run_new_chat(&mut app, &ctx, 0.10);
        let at = label_centre(&painted, "New group").expect("the picker paints the New group row");
        let press = vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = run_new_chat_events(&mut app, &ctx, press, 0.15);
        let release = vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let _ = run_new_chat_events(&mut app, &ctx, release, 0.20);
        assert!(app.panels.new_chat.open, "the panel stays open for the group flow");
        assert_eq!(
            app.panels.new_chat.step,
            crate::state::NewChatStep::GroupParticipants,
            "the click lands on the participant picker page"
        );
        let settled = run_new_chat(&mut app, &ctx, 0.25);
        assert!(
            frame_has_text(&settled, "Add participants"),
            "the participant picker page paints its title"
        );
    }

    /// The flow's plumbing end to end in demo mode: enter the
    /// flow, pick a participant (a second tap unpicks), name
    /// the group on the info page, and the create carries the
    /// picked participant and clears the draft.
    #[test]
    fn group_flow_creates_a_group_from_the_picked_participants() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let mom = picker_contact(&app, "Mom");
        crate::rich_ui::group_create::start_new_group(&mut app);
        assert!(app.panels.new_chat.open);
        assert_eq!(app.panels.new_chat.step, crate::state::NewChatStep::GroupParticipants);
        crate::rich_ui::group_create::toggle_participant(&mut app, &mom);
        assert_eq!(app.panels.groups.create_participants.len(), 1);
        crate::rich_ui::group_create::toggle_participant(&mut app, &mom);
        assert!(app.panels.groups.create_participants.is_empty(), "a second tap unpicks");
        crate::rich_ui::group_create::toggle_participant(&mut app, &mom);
        app.panels.new_chat.step = crate::state::NewChatStep::GroupInfo;
        app.panels.groups.create_name = "Family".to_owned();
        assert!(app.do_create_group());
        let created =
            app.chatlist.chats.iter().find(|c| c.title == "Family").expect("the group exists");
        assert_eq!(created.kind, core::model::ChatKind::Group);
        assert!(created.subtitle.contains("Mom"), "the picked participant rides the create");
        assert!(app.panels.groups.create_participants.is_empty(), "the draft clears after create");
    }

    /// The dialpad step paints the native content only: the
    /// homegrown linked-session line is gone from the frame.
    #[test]
    fn dialpad_paints_no_linked_session_line() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        app.panels.new_chat.open = true;
        app.panels.new_chat.step = crate::state::NewChatStep::Dialpad;
        let _ = run_new_chat(&mut app, &ctx, 0.0);
        let _ = run_new_chat(&mut app, &ctx, 0.05);
        let painted = run_new_chat(&mut app, &ctx, 0.10);
        assert!(frame_has_text(&painted, "Enter a phone number to start a chat"));
        assert!(
            !frame_has_text(&painted, "Starting a chat by number needs a linked session."),
            "no homegrown line on the dialpad"
        );
    }
}
