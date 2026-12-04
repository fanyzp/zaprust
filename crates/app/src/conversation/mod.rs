//! Conversation screen: the header and the panel shell live
//! here; the message stream is in `stream`, the composer in
//! `composer`.

pub(crate) mod anchor;
mod composer;
mod dock_overlay;
pub(crate) mod selection;
mod stream;

/// The stream's centered system pill, shared with the bubble
/// renderer (its system-message fallback draws the same pill).
pub(crate) use stream::{notice_card, otp_notice_bubble, system_pill, SystemPillKind};

/// The floating composer's lift off the bottom edge of the
/// conversation panel: the composer stack, the stream's bottom
/// clearance and the scroll-to-bottom button all derive their
/// positions from this one measure, so the stream can never
/// slide under the composer and the button can never overlap
/// the stream.
pub(crate) const COMPOSER_LIFT: f32 = 12.0;

/// The breathing room between the last bubble and the top of
/// the floating composer stack, reserved as the stream's
/// bottom inset on top of the composer's own height and lift.
pub(crate) const STREAM_COMPOSER_GAP: f32 = 8.0;

/// The gap between the scroll-to-bottom button and the top of
/// the floating composer stack: the button parks above the
/// composer, never over the messages.
pub(crate) const SCROLL_BUTTON_GAP: f32 = 8.0;

/// The stream's bottom inset for a composer stack of height
/// `stack_h`: the stack itself, its lift off the bottom edge,
/// and the gap above it. The last bubble always rests at
/// least this far above the panel's bottom edge, fully clear
/// of the composer.
pub(crate) fn composer_clearance(stack_h: f32) -> f32 {
    stack_h + COMPOSER_LIFT + STREAM_COMPOSER_GAP
}

/// The top edge of the scroll-to-bottom button for a stream
/// panel ending at `full_bottom` with a composer stack of
/// height `stack_h`: the button's bottom sits
/// [`SCROLL_BUTTON_GAP`] above the composer's top edge.
pub(crate) fn scroll_bottom_button_top(full_bottom: f32, stack_h: f32, size: f32) -> f32 {
    full_bottom - COMPOSER_LIFT - stack_h - SCROLL_BUTTON_GAP - size
}

/// The in-chat search cache's content fold: an
/// FNV pass over each message's id, visible text and
/// deleted flag, exactly the fields the text matcher
/// reads, so an in-place change the matcher can see (a
/// body edit, a revoke, a document's name or a media
/// caption carried on the kind) moves the key
/// without moving the conversation's length or edge ids.
/// The stream pre-pass folds bodies into its own memo
/// key for the same blindness.
pub(crate) fn chat_search_fold(conversation: &[core::model::Message]) -> u64 {
    let mut fold: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for b in bytes {
            fold ^= u64::from(*b);
            fold = fold.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for m in conversation {
        mix(&m.id.to_le_bytes());
        mix(core::filter::visible_text(m).as_bytes());
        mix(&[u8::from(m.deleted)]);
    }
    fold
}

use crate::bubble::{message_bubble, BubbleAction, MediaCtx};
use crate::state::{App, Notice};
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_2_5, SP_HALF};
use core::model::{Delivery, Message};
use core::theme::Tokens;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, Pos2, RichText, Sense, Stroke, Vec2,
};

/// The conversation column's side margin: the stream, the
/// composer stack and the scroll-to-bottom button all inset
/// from the panel edges by this one measure. A phone-width
/// pane keeps a small fixed inset instead: the percentage
/// would still leave the composer pill too little width for
/// its input.
pub(super) fn side_margin(panel_w: f32) -> f32 {
    if panel_w < 480.0 {
        10.0
    } else {
        (panel_w * 0.055).clamp(14.0, 72.0)
    }
}

/// Re-seeds an [`egui::Area`]'s stored width from the width the
/// caller is about to dictate to its content. An Area positions
/// itself from the size stored last frame, before its content
/// lays out, and egui clamps that rect into the window: after a
/// window shrink the stored width still belongs to the wider
/// layout, the rect overflows the window on the right, and the
/// clamp shoves the Area left by the overflow until a later
/// frame stores the new size (the composer pill
/// sat ~87 px left for seconds after a shrink). A floating
/// surface whose width is dictated from the current panel rect
/// on every frame must store that width before it is shown, so
/// its position is a pure function of the current panel, never
/// of a stale frame. The stored height is left alone: it is
/// genuinely measured from content, and the vertical anchor
/// comes from the caller's fixed position and pivot.
pub(crate) fn seed_area_width(ctx: &egui::Context, id: egui::Id, order: egui::Order, width: f32) {
    if let Some(mut state) = egui::AreaState::load(ctx, id) {
        if let Some(size) = state.size.as_mut() {
            size.x = width;
            ctx.memory_mut(|mem| {
                mem.areas_mut().set_state(egui::LayerId::new(order, id), state);
            });
        }
    }
}

impl App {
    /// The conversation header overflow menu: chat-level and
    /// feature actions live here, not as standing buttons in the
    /// chat surface.
    pub(crate) fn draw_header_menu(&mut self, ctx: &egui::Context) {
        // Visibility runs through the popup phase machine: the
        // menu keeps drawing while its exit runs, then stops.
        let Some(menu_p) = crate::anim::popup_phase(
            ctx,
            "header_menu",
            self.chatlist.header_menu_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.chatlist.header_menu_open;
        let t = self.tokens();
        let chat = self.selected().clone();
        // A channel's header menu swaps the chat-only rows
        // (timed mutes, clear, delete) for the channel's own:
        // a single mute toggle through the channel contract,
        // and unfollow as the destructive action.
        let is_channel = chat.kind == core::model::ChatKind::Channel;
        let channel_meta = if is_channel { self.channel_meta_for(chat.id) } else { None };
        let mut close = false;
        let mut action: Option<&'static str> = None;

        if !exiting {
            egui::Area::new(egui::Id::unique("header_menu_catcher"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::ZERO)
                .show(ctx, |ui| {
                    let screen = ui.ctx().content_rect();
                    if ui.allocate_rect(screen, Sense::click()).clicked() {
                        close = true;
                    }
                });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        }
        let screen = ctx.content_rect();
        // Fade in while the menu's layer scales from 0.95 around
        // the overflow button that opened it, on the house circ
        // curve; the exit is the same motion, shorter, reversed.
        egui::Area::new(egui::Id::unique("header_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(screen.right() - 252.0, 58.0))
            .show(ctx, |ui| {
                if menu_p < 0.999 {
                    ui.set_opacity(menu_p);
                }
                let _menu_frame = crate::theme::popup_frame(t).show(ui, |ui| {
                    ui.set_width(220.0);
                    // The rows are the shared menu-item
                    // components: one row anatomy
                    // for every menu in the app, instead of
                    // a hand-rolled painter here.
                    let mut row = |ui: &mut egui::Ui,
                                   icon: crate::icons::Icon,
                                   label: &str,
                                   key: &'static str| {
                        if crate::widgets::menu_item_icon(ui, t, Some(icon), label, None).clicked()
                            && !exiting
                        {
                            action = Some(key);
                        }
                    };
                    // Every row in this menu is the neutral
                    // row, Clear and Delete included: the
                    // native menu paints all of its rows in
                    // the primary text colour, so the danger
                    // treatment stays in the info panels,
                    // where native carries it.
                    // Membership and order follow the native
                    // menu (strict re-audit P1-9, the owner's
                    // screenshot): Contact info, Select
                    // messages, Mute notifications,
                    // Disappearing messages, Add to favorites,
                    // Export chat, Clear chat, Delete chat.
                    // Select messages is the one member not
                    // drawn: this client has no message
                    // multi-select mode for it to enter, so
                    // the row is omitted instead of shown dead
                    // (the named gap is recorded in the
                    // re-audit fix report). Search is not a
                    // row: it is the header's own icon. Close
                    // chat, Send call link and New group call
                    // are not members of this menu in the
                    // reference and are gone.
                    row(
                        ui,
                        crate::icons::Icon::Info,
                        &crate::i18n::t("conversation.contact_info"),
                        "profile",
                    );
                    if is_channel {
                        let muted = channel_meta.as_ref().is_some_and(|m| m.muted);
                        if muted {
                            row(
                                ui,
                                crate::icons::Icon::Bell,
                                &crate::i18n::t("channels.unmute"),
                                "channelmute",
                            );
                        } else {
                            row(
                                ui,
                                crate::icons::Icon::BellOff,
                                &crate::i18n::t("channels.mute"),
                                "channelmute",
                            );
                        }
                    } else if chat.muted {
                        row(
                            ui,
                            crate::icons::Icon::Bell,
                            &crate::i18n::t("conversation.unmute_notifications"),
                            "mute",
                        );
                    } else {
                        row(
                            ui,
                            crate::icons::Icon::BellOff,
                            &crate::i18n::t("conversation.mute_notifications"),
                            "mute",
                        );
                    }
                    if !is_channel {
                        row(
                            ui,
                            crate::icons::Icon::Timer,
                            &crate::i18n::t("profile.disappearing"),
                            "disappearing",
                        );
                        let fav_label = if chat.favorite {
                            crate::i18n::t("conversation.remove_from_favorites")
                        } else {
                            crate::i18n::t("conversation.add_to_favorites")
                        };
                        row(ui, crate::icons::Icon::Heart, &fav_label, "favorite");
                        row(
                            ui,
                            crate::icons::Icon::Download,
                            &crate::i18n::t("common.export_chat"),
                            "export",
                        );
                    }
                    // The destructive rows are neutral here
                    // too (see the row note above): Clear
                    // carries the circled-minus glyph, Delete
                    // the trash glyph, and a channel's
                    // unfollow reads like every other row.
                    if is_channel {
                        // A channel's destructive action
                        // is leaving it: unfollow, behind
                        // the confirmation modal. The
                        // owner cannot unfollow their own
                        // channel, and a guest has nothing
                        // to leave.
                        if matches!(
                            channel_meta.as_ref().map(|m| m.role),
                            Some(
                                backend::LiveChannelRole::Follower
                                    | backend::LiveChannelRole::Admin
                            )
                        ) {
                            row(
                                ui,
                                crate::icons::Icon::Delete,
                                &crate::i18n::t("channels.unfollow"),
                                "unfollow",
                            );
                        }
                    } else {
                        row(
                            ui,
                            crate::icons::Icon::RemoveCircleOutline,
                            &crate::i18n::t("chat.clear_title"),
                            "clear",
                        );
                        row(
                            ui,
                            crate::icons::Icon::Delete,
                            &crate::i18n::t("chat.delete_title"),
                            "delete",
                        );
                    }
                });
            });
        crate::anim::menu_transform(
            ctx,
            egui::Id::unique("header_menu"),
            Pos2::new(screen.right() - 24.0, 44.0),
            menu_p,
        );
        match action {
            Some("profile") => {
                if is_channel {
                    self.open_channel_info(chat.id);
                } else {
                    self.panels.profile_open = true;
                }
                close = true;
            }
            Some("channelmute") => {
                let muted = channel_meta.as_ref().is_some_and(|m| m.muted);
                if let Some(jid) = self.live_jid(chat.id) {
                    self.send_backend(backend::BackendCommand::SetChannelMuted {
                        jid,
                        muted: !muted,
                    });
                }
                close = true;
            }
            Some("unfollow") => {
                self.shell.ui_confirm = Some(crate::state::UiConfirm::UnfollowChannel {
                    chat_id: chat.id,
                    name: chat.title.clone(),
                });
                close = true;
            }
            Some("export") => {
                // The native Export chat produces one
                // archive: the ZIP export (transcript plus
                // media) is that action; the Markdown-only
                // export stays in the profile dock.
                self.export_current_chat_zip();
                close = true;
            }
            Some("disappearing") => {
                self.panels.profile_open = true;
                self.shell.disappearing_open = true;
                close = true;
            }
            Some("favorite") => {
                self.apply_favorite(chat.id, !chat.favorite);
                close = true;
            }
            Some("mute") => {
                if chat.muted {
                    // Unmute: through apply_chat_action, like
                    // pin: the flip applies locally at once
                    // and, in live mode, the backend command
                    // follows, so the account's mute state
                    // changes too instead of only this
                    // window's. The detached announcement
                    // chat is covered by the same call's
                    // detached fallback (local-only, as
                    // before).
                    self.apply_chat_action(chat.id, chat.archived, chat.pinned, false);
                } else {
                    // Mute: the row parks the duration choice
                    // (8 hours, 1 week, always) in the shared
                    // menu-choice dialog, the official
                    // client's shape; picking one performs it
                    // through apply_mute_for.
                    self.conversation.menu_choice =
                        Some(crate::state::MenuChoice::MuteDuration { chat_id: chat.id });
                }
                close = true;
            }
            Some("clear") => {
                self.shell.clear_keep_starred = true;
                self.shell.ui_confirm = Some(crate::state::UiConfirm::ClearChat {
                    chat_id: chat.id,
                    name: chat.title.clone(),
                });
                close = true;
            }
            Some("delete") => {
                self.shell.ui_confirm = Some(crate::state::UiConfirm::DeleteChat {
                    chat_id: chat.id,
                    name: chat.title.clone(),
                });
                close = true;
            }
            _ => {}
        }
        if close {
            self.chatlist.header_menu_open = false;
        }
    }

    /// Steps the in-chat search to the next (`dir` 1) or
    /// previous (`dir` -1) match, wrapping at both ends, and
    /// lands the stream on it (section 25).
    pub(crate) fn chat_search_step(&mut self, dir: i32) {
        let count = self.conversation.chat_search.matches.len();
        if count == 0 {
            return;
        }
        let idx = self
            .conversation
            .chat_search
            .current
            .and_then(|c| self.conversation.chat_search.matches.iter().position(|m| *m == c))
            .unwrap_or(0);
        let next = (idx as i32 + dir).rem_euclid(count as i32) as usize;
        self.conversation.chat_search.current = Some(self.conversation.chat_search.matches[next]);
        self.conversation.scroll_to_message = self.conversation.chat_search.current;
    }

    /// Closes the in-chat search session whole: strip, date
    /// popup, current-match wash.
    pub(crate) fn close_chat_search(&mut self) {
        self.conversation.chat_search.open = false;
        self.conversation.chat_search.current = None;
        self.conversation.chat_search.date_open = false;
        self.conversation.chat_search.date_error = false;
    }

    /// The in-chat search strip (section 25): query field,
    /// position readout, previous / next, the date-jump entry,
    /// and close, on one bar under the conversation header.
    /// Matches are computed over the open conversation (the
    /// chat's local archive) with the one visible-text
    /// matcher; the current match wears the steady wash the
    /// stream paints while the strip is open.
    pub(crate) fn draw_chat_search_strip(&mut self, ui: &mut egui::Ui, t: Tokens) {
        // A search belongs to one chat: a different open chat
        // starts a fresh session.
        if self.conversation.chat_search.chat_id != self.chatlist.selected_chat {
            self.conversation.chat_search.chat_id = self.chatlist.selected_chat;
            self.conversation.chat_search.query.clear();
            self.conversation.chat_search.current = None;
            self.conversation.chat_search.matches.clear();
            self.conversation.chat_search.cache_key = (String::new(), 0, 0, 0, 0);
            self.conversation.chat_search.date_open = false;
            self.conversation.chat_search.date_error = false;
        }
        // In-chat search and jump-to-date answer over the
        // chat's whole history: page the archive in before the
        // matches below are computed over the conversation, or
        // they would silently cover only the retained window.
        // After the first page-in the latch makes
        // this a no-op check.
        if self.session.live_mode {
            self.page_chat_fully(self.chatlist.selected_chat);
        }
        // Recompute the matches when the query or the
        // conversation moved since the last computation.
        let key = (
            self.conversation.chat_search.query.clone(),
            self.conversation.conversation.len(),
            self.conversation.conversation.first().map_or(0, |m| m.id),
            self.conversation.conversation.last().map_or(0, |m| m.id),
            chat_search_fold(&self.conversation.conversation),
        );
        if key != self.conversation.chat_search.cache_key {
            let query_changed = key.0 != self.conversation.chat_search.cache_key.0;
            self.conversation.chat_search.cache_key = key;
            self.conversation.chat_search.matches = self
                .conversation
                .conversation
                .iter()
                .filter(|m| {
                    core::filter::message_text_matches(m, &self.conversation.chat_search.query)
                })
                .map(|m| m.id)
                .collect();
            if self.conversation.chat_search.query.trim().is_empty() {
                self.conversation.chat_search.current = None;
            } else if query_changed || self.conversation.chat_search.current.is_none() {
                self.conversation.chat_search.current =
                    self.conversation.chat_search.matches.last().copied();
                if query_changed {
                    self.conversation.scroll_to_message = self.conversation.chat_search.current;
                }
            } else if !self
                .conversation
                .chat_search
                .matches
                .contains(&self.conversation.chat_search.current.unwrap_or(0))
            {
                self.conversation.chat_search.current =
                    self.conversation.chat_search.matches.last().copied();
            }
        }
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let mut close = false;
        let mut step: i32 = 0;
        let mut toggle_date = false;
        let frame = egui::Frame::new()
            .fill(rgb(t.bg_panel))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let resp = crate::widgets::text_field(
                        ui,
                        t,
                        &mut self.conversation.chat_search.query,
                        &crate::i18n::t("search.in_chat_hint"),
                        200.0,
                    );
                    if self.conversation.chat_search.focus_armed {
                        resp.request_focus();
                        self.conversation.chat_search.focus_armed = false;
                    }
                    if resp.has_focus() {
                        let (enter, shift) =
                            ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
                        if enter {
                            step = if shift { -1 } else { 1 };
                        }
                    }
                    ui.add_space(SP_2);
                    if !self.conversation.chat_search.query.trim().is_empty() {
                        if self.conversation.chat_search.matches.is_empty() {
                            ui.label(
                                RichText::new(crate::i18n::t("search.no_results"))
                                    .size(12.0)
                                    .color(rgb(t.text_secondary)),
                            );
                        } else if let Some(current) = self.conversation.chat_search.current {
                            let pos = self
                                .conversation
                                .chat_search
                                .matches
                                .iter()
                                .position(|m| *m == current)
                                .map_or(0, |p| p + 1);
                            let label =
                                crate::i18n::tf("search.position", "current", &pos.to_string())
                                    .replace(
                                        "{total}",
                                        &self.conversation.chat_search.matches.len().to_string(),
                                    );
                            ui.label(RichText::new(label).size(12.0).color(rgb(t.text_secondary)));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::X,
                            26.0,
                            &crate::i18n::t("common.close"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ChevronDown,
                            26.0,
                            &crate::i18n::t("search.next"),
                            None,
                        )
                        .clicked()
                        {
                            step = 1;
                        }
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ChevronUp,
                            26.0,
                            &crate::i18n::t("search.previous"),
                            None,
                        )
                        .clicked()
                        {
                            step = -1;
                        }
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::CalendarMonth,
                            26.0,
                            &crate::i18n::t("search.jump_to_date"),
                            None,
                        )
                        .clicked()
                        {
                            toggle_date = true;
                        }
                    });
                });
            });
        ui.painter().hline(
            frame.response.rect.x_range(),
            frame.response.rect.bottom() - 0.5,
            Stroke::new(1.0_f32, rgb(t.border)),
        );
        if step != 0 {
            self.chat_search_step(step);
        }
        if toggle_date {
            self.conversation.chat_search.date_open = !self.conversation.chat_search.date_open;
            self.conversation.chat_search.date_error = false;
        }
        if self.conversation.chat_search.date_open {
            self.draw_chat_search_date_popup(ui, t, frame.response.rect);
        }
        if escape {
            if self.conversation.chat_search.date_open {
                self.conversation.chat_search.date_open = false;
            } else {
                close = true;
            }
        }
        if close {
            self.close_chat_search();
        }
    }

    /// The date-jump popup (section 25): one date field and a
    /// Go button, anchored under the search strip's right end.
    /// A valid date lands the stream on the first message of
    /// the first day at or after it; an invalid one shows its
    /// error inline and lands nowhere.
    fn draw_chat_search_date_popup(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        strip_rect: egui::Rect,
    ) {
        let mut go = false;
        egui::Area::new(egui::Id::unique("chat_search_date"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(strip_rect.right() - 252.0, strip_rect.bottom() + 6.0))
            .show(ui.ctx(), |ui| {
                crate::theme::popup_frame(t).show(ui, |ui| {
                    ui.set_width(228.0);
                    ui.label(
                        RichText::new(crate::i18n::t("search.jump_to_date"))
                            .font(crate::theme::semibold(12.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.add_space(SP_1_5);
                    ui.horizontal(|ui| {
                        let resp = crate::widgets::text_field(
                            ui,
                            t,
                            &mut self.conversation.chat_search.date_text,
                            "YYYY-MM-DD",
                            130.0,
                        );
                        if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            go = true;
                        }
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("search.go"),
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            go = true;
                        }
                    });
                    if self.conversation.chat_search.date_error {
                        ui.add_space(SP_1_5);
                        ui.label(
                            RichText::new(crate::i18n::t("search.date_invalid"))
                                .size(12.0)
                                .color(rgb(t.danger)),
                        );
                    }
                });
            });
        if go {
            match parse_search_date(&self.conversation.chat_search.date_text) {
                Some((y, m, d)) => {
                    let target = core::filter::civil_day_ordinal(y, m, d);
                    let today = crate::live::local_day(crate::state::now_unix() as i64);
                    if let Some(idx) = core::filter::jump_to_date_index(
                        &self.conversation.conversation,
                        target,
                        today,
                    ) {
                        self.conversation.scroll_to_message =
                            Some(self.conversation.conversation[idx].id);
                        self.conversation.chat_search.current = None;
                    }
                    self.conversation.chat_search.date_open = false;
                    self.conversation.chat_search.date_error = false;
                }
                None => {
                    self.conversation.chat_search.date_error = true;
                }
            }
        }
    }

    pub(crate) fn draw_conversation(&mut self, root: &mut egui::Ui) {
        // The header badges from the same verified book as
        // the chat list.
        self.apply_verified_badges();
        let t = self.tokens();
        // The demo photo texture is built only when this view can
        // actually show it: when the open conversation contains a
        // photo or video message.
        if self.media.photo_texture.is_none()
            && self.conversation.conversation.iter().any(|m| {
                matches!(
                    m.kind,
                    core::model::MessageKind::Image { .. } | core::model::MessageKind::Video { .. }
                )
            })
        {
            self.media.photo_texture = Some(crate::media::demo_photo(root.ctx()));
        }
        let now = root.ctx().input(|i| i.time);
        // Bottom clearance for the floating composer stack: the
        // stack's height as measured the last time it was drawn
        // (accessory lines and the pill
        // itself), plus its lift off the bottom edge and the
        // stream's gap above it (see composer_clearance).
        // Measured, not estimated, so the clearance
        // cannot desync when the stack changes shape; the
        // measurement is stored where the composer is drawn,
        // further down.
        let clearance = composer_clearance(self.conversation.composer.stack_h);
        let mut pending_actions: Vec<BubbleAction> = Vec::new();
        let chat = self.selected().clone();
        // Motion: a short fade covers the switch between chats.
        if self.shell.anim.chat_fade_pending {
            self.shell.anim.chat_fade_pending = false;
            self.shell.anim.chat_fade =
                Some(self.fresh_anim(crate::motion::dur::SWITCH, root.ctx()));
        }
        let switch_p = crate::motion::Anim::drive(&mut self.shell.anim.chat_fade, root.ctx(), now);
        // Read-by-action engagement detected during this draw
        // (scroll to the newest messages, composer use, a sent
        // reply). Flushed after the panel; see live.rs.
        let mut engaged = false;
        // The chat info dock: a right panel beside the
        // conversation column (Telegram-style). Its width
        // glides on the house slide duration; while it closes,
        // the body still renders into the shrinking panel but
        // its intents are discarded. The scalar runs every frame
        // so the width state exists before the first open. At
        // narrow widths the dock overlays the conversation
        // instead of taking layout space (see dock_overlay).
        let zone_rect = root.available_rect_before_wrap();
        let (dock_overlay, dock_target) = dock_overlay::dock_layout(
            zone_rect.width(),
            self.shell.single_pane,
            self.panels.profile_open,
        );
        self.panels.profile_dock_overlay = dock_overlay;
        let dock_secs = (self.settings.motion.duration(crate::motion::dur::SLIDE) / 1000.0) as f32;
        let dock_w = crate::anim::scalar(root, "profile_dock_w", dock_target, dock_secs);
        let dock_exiting = !self.panels.profile_open;
        if dock_w > 0.5 && !dock_overlay {
            let panel = egui::Panel::right("profile_dock")
                .exact_size(dock_w)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel))
                        .inner_margin(Margin::symmetric(16, 12)),
                )
                .show(root, |ui| {
                    self.draw_profile_dock(ui, dock_exiting);
                });
            // The seam separating the dock from the
            // conversation column it narrows, at the standard
            // soft alpha like every panel seam.
            let seam = rgb(t.border);
            root.painter().vline(
                panel.response.rect.left() + 0.5,
                panel.response.rect.y_range(),
                Stroke::new(
                    1.0_f32,
                    egui::Color32::from_rgba_unmultiplied(seam.r(), seam.g(), seam.b(), 100),
                ),
            );
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_chat))).show(
            root,
            |ui| {
                let panel_rect = ui.available_rect_before_wrap();
                // The header bar is flat and solid: the panel
                // color with a 1 px hairline along its bottom,
                // no glass tint and no top highlight. It is the
                // one chrome surface that stays solid while the
                // floating layers wear glass.
                let header_frame = egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Single-pane: the way back to the
                            // list this conversation was opened
                            // from. Only in single-pane mode (the
                            // list is always visible beside the
                            // conversation otherwise), and yielded
                            // to the community back below when the
                            // chat was entered through a community
                            // home: that one leads back to the
                            // home, whose own back reaches the list.
                            if self.shell.single_pane
                                && self.panels.community_origin.is_none()
                                && crate::widgets::icon_button(
                                    ui,
                                    t,
                                    crate::icons::Icon::ChevronLeft,
                                    32.0,
                                    &crate::i18n::t("common.back"),
                                    None,
                                )
                                .clicked()
                            {
                                self.shell.conversation_open = false;
                            }
                            // Entered through a community home:
                            // a way back to it, offered while the
                            // open chat still belongs to that
                            // community (a chat picked from the
                            // list clears the origin instead).
                            if let Some(origin) = self.panels.community_origin {
                                let belongs =
                                    self.communities().iter().find(|c| c.id == origin).is_some_and(
                                        |c| {
                                            c.announcement_chat_id == chat.id
                                                || c.group_chat_ids.contains(&chat.id)
                                                || c.other_group_ids.contains(&chat.id)
                                        },
                                    );
                                if belongs
                                    && crate::widgets::icon_button(
                                        ui,
                                        t,
                                        crate::icons::Icon::ChevronLeft,
                                        32.0,
                                        &crate::i18n::t("community.back"),
                                        None,
                                    )
                                    .clicked()
                                {
                                    self.panels.open_community = Some(origin);
                                    self.panels.community_origin = None;
                                }
                            }
                            let header_photo = self.chat_avatar_photo(ui.ctx(), &chat);
                            if header_avatar(ui, &chat, header_photo, self.is_own_chat(&chat)) {
                                // A channel's identity surface
                                // is its info dialog, not the
                                // contact/group profile dock.
                                if chat.kind == core::model::ChatKind::Channel {
                                    self.open_channel_info(chat.id);
                                } else {
                                    self.panels.profile_open = true;
                                }
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    // The title ellipsizes to the
                                    // width left after the header's
                                    // action buttons (three 28 px
                                    // buttons plus their spacing):
                                    // an untruncated label reserves
                                    // its full single-line width and
                                    // paints straight through the
                                    // buttons, and the reserved
                                    // width widens the whole
                                    // conversation column with it.
                                    let badge_w = if chat.verified { 20.0 } else { 0.0 }
                                        + if chat.meta_ai { 26.0 } else { 0.0 };
                                    let title_budget =
                                        (ui.available_width() - 112.0 - badge_w).max(48.0);
                                    // The header title is the
                                    // shared display title (the
                                    // self chat's "(You)" form);
                                    // the avatar beside it still
                                    // paints from the stored chat.
                                    let title_text = crate::widgets::ellipsize(
                                        ui,
                                        &core::bidi::display(&self.display_chat_title(&chat)),
                                        crate::theme::medium(16.0),
                                        title_budget,
                                    );
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(title_text)
                                                    .font(crate::theme::medium(16.0)),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_text(crate::i18n::t("conversation.view_profile"))
                                        .clicked()
                                    {
                                        if chat.kind == core::model::ChatKind::Channel {
                                            self.open_channel_info(chat.id);
                                        } else {
                                            self.panels.profile_open = true;
                                        }
                                    }
                                    if chat.verified {
                                        let (r, _) = ui
                                            .allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                        if chat.meta_ai {
                                            // The bot's badge is
                                            // WhatsApp's own verified
                                            // glyph (the WDS asset in
                                            // the icon font), drawn in
                                            // the badge color.
                                            crate::icons::draw(
                                                ui.painter(),
                                                crate::icons::Icon::Verified,
                                                r.center(),
                                                15.0,
                                                rgb(t.badge_bg),
                                                rgb(t.bg_panel),
                                            );
                                        } else {
                                            crate::widgets::verified_badge(
                                                ui.painter(),
                                                r.center(),
                                                7.5,
                                                t,
                                            );
                                        }
                                    }
                                    if chat.meta_ai {
                                        let (r, _) = ui.allocate_exact_size(
                                            Vec2::new(22.0, 14.0),
                                            Sense::hover(),
                                        );
                                        crate::widgets::ai_chip(
                                            ui.painter(),
                                            Pos2::new(r.left(), r.center().y),
                                            t,
                                        );
                                    }
                                });
                                let typing_now = self
                                    .session
                                    .live_typing
                                    .get(&chat.id)
                                    .is_some_and(|at| at.elapsed().as_secs() < 6);
                                if typing_now && self.session.live.is_some() {
                                    // Animated typing state: the
                                    // label (without its static
                                    // ellipsis) plus three bouncing
                                    // dots from the anim helpers.
                                    let label = crate::i18n::t("conversation.typing");
                                    let label = label.trim_end_matches(['.', '…']);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(label).size(13.0).color(rgb(t.accent)),
                                        );
                                        crate::anim::typing_dots(ui, rgb(t.accent));
                                    });
                                } else {
                                    // A channel's subtitle is
                                    // its follower count when
                                    // the metadata has landed;
                                    // the generic subtitle is
                                    // the fallback until then.
                                    let subtitle = if chat.kind == core::model::ChatKind::Channel {
                                        self.channel_meta_for(chat.id)
                                            .map(|m| crate::channels::followers_text(m.followers))
                                            .unwrap_or_else(|| self.header_subtitle(&chat))
                                    } else {
                                        self.header_subtitle(&chat)
                                    };
                                    // Same truncation rule as
                                    // the title: the subtitle
                                    // (a long member list, a long
                                    // last-seen line) never runs
                                    // under the action buttons.
                                    let subtitle_text = crate::widgets::ellipsize(
                                        ui,
                                        &subtitle,
                                        FontId::proportional(13.0),
                                        ui.available_width().max(48.0),
                                    );
                                    ui.label(
                                        RichText::new(subtitle_text)
                                            .size(13.0)
                                            .color(rgb(t.text_secondary)),
                                    );
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if crate::widgets::icon_button(
                                    ui,
                                    t,
                                    crate::icons::Icon::MoreVert,
                                    28.0,
                                    &crate::i18n::t("conversation.more_options"),
                                    None,
                                )
                                .clicked()
                                {
                                    self.chatlist.header_menu_open =
                                        !self.chatlist.header_menu_open;
                                }
                                if crate::widgets::icon_button(
                                    ui,
                                    t,
                                    crate::icons::Icon::Search,
                                    28.0,
                                    &crate::i18n::t("shortcuts.search_in_chat"),
                                    None,
                                )
                                .clicked()
                                {
                                    self.conversation.chat_search.open = true;
                                    self.conversation.chat_search.focus_armed = true;
                                }
                                // Channels cannot be called:
                                // the call actions are not
                                // offered on a channel header.
                                if chat.kind != core::model::ChatKind::Channel {
                                    // The hairline native draws
                                    // between the call actions
                                    // and the search and menu
                                    // actions.
                                    let (rule, _) = ui.allocate_exact_size(
                                        egui::vec2(9.0, 24.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().vline(
                                        rule.center().x,
                                        rule.y_range(),
                                        Stroke::new(1.0_f32, rgb(t.border)),
                                    );
                                    if crate::widgets::icon_button(
                                        ui,
                                        t,
                                        crate::icons::Icon::Phone,
                                        28.0,
                                        &crate::i18n::t("conversation.voice_call"),
                                        None,
                                    )
                                    .clicked()
                                    {
                                        self.start_call_from_header();
                                    }
                                    if crate::widgets::icon_button(
                                        ui,
                                        t,
                                        crate::icons::Icon::Video,
                                        28.0,
                                        &crate::i18n::t("conversation.video_call"),
                                        None,
                                    )
                                    .clicked()
                                    {
                                        self.start_video_call_from_header();
                                    }
                                }
                            });
                        });
                    });
                ui.painter().hline(
                    header_frame.response.rect.x_range(),
                    header_frame.response.rect.bottom() - 0.5,
                    Stroke::new(1.0_f32, rgb(t.border)),
                );

                // The in-chat search strip (section 25), under
                // the header while a search session is open.
                if self.conversation.chat_search.open {
                    self.draw_chat_search_strip(ui, t);
                }

                // A blocked direct chat says so under its header,
                // with the way back right there. The conversation
                // stays readable and the history stays put
                // (WhatsApp keeps blocked chats in the list and
                // openable); the strip just stops it presenting
                // as a normal conversation.
                if chat.kind == core::model::ChatKind::Dm
                    && self.session.blocked_chats.contains(&chat.id)
                {
                    let mut unblock = false;
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel_alt))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.with_layout(
                                Layout::left_to_right(Align::Center).with_main_align(Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(crate::i18n::t("conversation.blocked_note"))
                                            .size(12.0)
                                            .color(rgb(t.text_secondary)),
                                    );
                                    ui.add_space(SP_2_5);
                                    if crate::widgets::button(
                                        ui,
                                        t,
                                        &crate::i18n::t("common.unblock"),
                                        crate::widgets::Btn::Secondary,
                                    )
                                    .clicked()
                                    {
                                        unblock = true;
                                    }
                                },
                            );
                        });
                    if unblock {
                        self.toggle_block_contact(chat.id);
                    }
                }

                let (scroll_out, full_rect) = self.draw_stream(
                    ui,
                    &chat,
                    t,
                    now,
                    clearance,
                    &mut pending_actions,
                    &mut engaged,
                );
                // A channel the user cannot post to swaps the
                // composer for the follower bar: channels are
                // one-way, and a composer that cannot send
                // would be a dead control.
                if let Some(role) = self.channel_composer_blocked(&chat) {
                    self.draw_channel_follower_bar(ui, full_rect, &chat, role);
                } else {
                    self.draw_composer(ui, full_rect, t, now, &mut engaged);
                }
                self.draw_scroll_bottom(ui, full_rect, &chat, &scroll_out, t, &mut engaged);
                // Switch fade overlay: bg_chat at fading alpha over
                // the whole panel; gone (and not repainting) once
                // the animation completes.
                if switch_p < 1.0 {
                    let alpha = ((1.0 - switch_p) * 220.0) as u8;
                    ui.painter().rect_filled(
                        panel_rect,
                        0.0,
                        egui::Color32::from_rgba_unmultiplied(
                            t.bg_chat.0,
                            t.bg_chat.1,
                            t.bg_chat.2,
                            alpha,
                        ),
                    );
                }
            },
        );
        // Read-by-action flush: if the user acted during this
        // draw (the newest messages were presented at the
        // bottom of the focused window, the user scrolled to
        // them, used the composer, sent a reply), pending
        // receipts for the open chat go out now and its badge
        // clears. Nothing here runs on passive arrival in an
        // unfocused window or on selection without presentation.
        if engaged && self.session.live_mode && self.note_read_engagement() > 0 {
            // The local-read zero persists through the same
            // store write the server read path uses: a memory
            // only zero resurrects from the archive on restart.
            let chat_id = self.chatlist.selected_chat;
            self.apply_chat_read_changed(chat_id, true, 0);
        }
        // The overlay dock (see dock_overlay): drawn over
        // the central panel the conversation just rendered
        // into, at the zone's right edge.
        if dock_overlay && dock_w > 0.5 {
            dock_overlay::paint_overlay_dock(self, root, t, zone_rect, dock_w, dock_exiting);
        }
        self.draw_conversation_popups(root.ctx());
        self.draw_header_menu(root.ctx());
    }
}

impl App {
    /// The open conversation as an export may carry it: every
    /// view-once message removed. The feature renderers drop
    /// view-once photos and videos by their kind flag, but a
    /// view-once voice note or sticker loses that flag in the
    /// conversion to the core model (their kinds carry no such
    /// field), so the session's view-once id set is the only
    /// surviving record for those kinds. Filtering here, at
    /// the one boundary both export formats read from, keeps
    /// a view-once message out of the transcript, out of the
    /// ZIP gather's attachment plan (so its bytes are never
    /// fetched), and out of the manifest's message count.
    pub(crate) fn exportable_conversation(&self) -> Vec<core::model::Message> {
        let empty = std::collections::HashSet::new();
        let view_once_ids = self.session.live.as_ref().map_or(&empty, |s| &s.view_once_ids);
        exportable_messages(&self.conversation.conversation, view_once_ids)
    }

    /// Export Chat feature action: renders the open conversation to
    /// Markdown (through the feature guard) and hands the write to
    /// a worker thread, which writes it under `<data dir>/exports/`
    /// and reports the outcome back through `poll_workers` as a
    /// notice. The worker writes to a timestamped,
    /// never-before-used name via a temp file plus rename, so a
    /// crash mid-write cannot leave a truncated export behind.
    pub(crate) fn export_current_chat(&mut self) {
        if self.session.export_rx.is_some() {
            self.shell.notice =
                Some(Notice::info(crate::i18n::t("export.already_running").to_owned()));
            return;
        }
        let chat = self.selected().clone();
        // An export is the chat's whole history, not the
        // mirror's retained window: page the archive in first.
        // In demo mode there is no archive and the
        // working copy is already the whole chat.
        if self.session.live_mode {
            self.page_chat_fully(chat.id);
        }
        let conversation = self.exportable_conversation();
        let Some(markdown) = self.guard_feature("export-chat", |app| {
            let _ = app;
            export_chat::export_markdown(&chat, &conversation, &crate::state::today_string())
        }) else {
            return;
        };
        let dir = backend::data_dir().join("exports");
        let base = export_chat::export_filename(&chat);
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned =
            std::thread::Builder::new().name("whatsheaven-export".to_owned()).spawn(move || {
                let result = write_export_file(&dir, &base, &markdown);
                let _ = tx.send(result);
            });
        match spawned {
            Ok(_) => {
                self.session.export_rx = Some(rx);
                // The write runs on its worker; until its result
                // lands in the poll, the export reads as in
                // flight instead of as silence.
                self.shell.notice =
                    Some(Notice::busy(crate::i18n::t("export.exporting").to_owned()));
            }
            Err(e) => self.shell.notice = Some(Notice::error(format!("Export failed: {e}"))),
        }
    }

    /// Exports the open chat as a ZIP with its media
    /// (section 25): the same Markdown transcript, a media
    /// folder, and a manifest that names every attachment the
    /// export could not include and why. The plan is captured
    /// whole here; the attachment collection then runs on the
    /// live fetch rails (see live.rs `zip_gather_advance`), one
    /// fetch at a time, and the writer worker finishes it.
    /// View-once media is excluded entirely, transcript and
    /// attachments alike, exactly as the Markdown export
    /// excludes it.
    pub(crate) fn export_current_chat_zip(&mut self) {
        if self.session.export_rx.is_some()
            || self.session.zip_export_rx.is_some()
            || self.session.zip_gather.is_some()
        {
            self.shell.notice = Some(Notice::info("An export is already in progress.".to_owned()));
            return;
        }
        let chat = self.selected().clone();
        // Same whole-history rule as the Markdown export:
        // the transcript and the manifest's message
        // count describe the archive, not the retained window.
        if self.session.live_mode {
            self.page_chat_fully(chat.id);
        }
        let conversation = self.exportable_conversation();
        let Some(markdown) = self.guard_feature("export-chat", |app| {
            let _ = app;
            export_chat::export_markdown(&chat, &conversation, &crate::state::today_string())
        }) else {
            return;
        };
        let mut items: Vec<crate::live::ZipItem> = Vec::new();
        for msg in &conversation {
            if msg.deleted || msg.is_view_once() {
                continue;
            }
            let (kind, ext, caption) = match &msg.kind {
                core::model::MessageKind::Image { caption, .. } => {
                    (crate::live::ZipKind::Photo, "jpg".to_owned(), caption.clone())
                }
                core::model::MessageKind::Video { caption, .. } => {
                    (crate::live::ZipKind::Video, "mp4".to_owned(), caption.clone())
                }
                core::model::MessageKind::Voice { .. } => {
                    (crate::live::ZipKind::Voice, "ogg".to_owned(), String::new())
                }
                core::model::MessageKind::Document { name, .. } => {
                    let ext = name
                        .rsplit_once('.')
                        .map(|(_, e)| e.to_ascii_lowercase())
                        .filter(|e| !e.is_empty() && e.len() <= 8)
                        .unwrap_or_else(|| "bin".to_owned());
                    (crate::live::ZipKind::Document, ext, name.clone())
                }
                core::model::MessageKind::Sticker => {
                    (crate::live::ZipKind::Sticker, "webp".to_owned(), String::new())
                }
                _ => continue,
            };
            let n = items.len() + 1;
            items.push(crate::live::ZipItem {
                msg_id: msg.id,
                kind,
                file_name: format!("{n:03}-{}.{ext}", kind.word()),
                stamp: format!(
                    "{} · {}",
                    crate::live::day_label_display(msg.day_label()),
                    msg.time
                ),
                sender: msg.sender.clone().unwrap_or_else(|| "You".to_owned()),
                caption,
                state: crate::live::ZipItemState::Pending,
            });
        }
        let mut gather = crate::live::ZipGather {
            chat_id: chat.id,
            chat_title: chat.title.clone(),
            file_base: export_chat::export_filename(&chat),
            transcript: markdown,
            message_count: conversation.len(),
            items,
            waiting: None,
            wait_started: 0.0,
        };
        self.shell.notice = Some(Notice::busy("Exporting chat with media…".to_owned()));
        if self.session.live_mode {
            self.session.zip_gather = Some(gather);
        } else {
            // Demo mode has no backend and no media bytes: the
            // export completes at once with an honest manifest.
            for item in &mut gather.items {
                item.state =
                    crate::live::ZipItemState::Missing("demo data has no media bytes".to_owned());
            }
            self.finish_zip_export(gather);
        }
    }
}

/// The messages of `messages` an export may carry: a message
/// is out when its kind flag marks it view-once (photos and
/// videos) or when its id is in the session's view-once set
/// (the surviving record for the kinds whose core form drops
/// the flag: voice notes, stickers, audio files). Order and
/// all other messages are preserved.
fn exportable_messages(
    messages: &[core::model::Message],
    view_once_ids: &std::collections::HashSet<u64>,
) -> Vec<core::model::Message> {
    messages
        .iter()
        .filter(|m| !m.is_view_once() && !view_once_ids.contains(&m.id))
        .cloned()
        .collect()
}

/// Picks a fresh export path for `base` (e.g.
/// "whatsheaven-chat-foo.md") inside `dir`: the name gains a
/// Unix-timestamp suffix, and if that file already exists (two
/// exports of the same chat within one second) a counter is
/// appended until the name is free. An earlier export is never
/// overwritten.
fn unique_export_path(dir: &std::path::Path, base: &str, now: u64) -> std::path::PathBuf {
    let stem = base.strip_suffix(".md").unwrap_or(base);
    let first = dir.join(format!("{stem}-{now}.md"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let candidate = dir.join(format!("{stem}-{now}-{n}.md"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Writes one export: creates the exports dir, picks a unique
/// timestamped name, writes the Markdown to a temp file in the
/// same directory and renames it into place, so the visible
/// file is never a half-written export.
fn write_export_file(
    dir: &std::path::Path,
    base: &str,
    markdown: &str,
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = unique_export_path(dir, base, crate::state::now_unix());
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{file_name}.tmp"));
    std::fs::write(&tmp, markdown).map_err(|e| e.to_string())?;
    // An export is the full chat in plaintext: owner-only on
    // Unix, asserted on the temp so the renamed file inherits
    // it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(path)
}

/// Picks a fresh ZIP export path for `base` (the Markdown
/// export's base name): the same unique-name discipline as
/// [`unique_export_path`], with the `.zip` extension.
fn unique_zip_path(dir: &std::path::Path, base: &str, now: u64) -> std::path::PathBuf {
    let stem = base.strip_suffix(".md").unwrap_or(base);
    let first = dir.join(format!("{stem}-{now}.zip"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let candidate = dir.join(format!("{stem}-{now}-{n}.zip"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// The ZIP export's manifest: the layout stated plainly, then
/// one line per attachment, included ones by their file name
/// and missing ones with the reason. An export that quietly
/// dropped media would be a violation (section 25); this file
/// is where the export accounts for every attachment.
fn zip_manifest(gather: &crate::live::ZipGather) -> String {
    use std::fmt::Write as _;
    let now = i64::try_from(crate::state::now_unix()).unwrap_or(0);
    let included = gather
        .items
        .iter()
        .filter(|i| matches!(i.state, crate::live::ZipItemState::Included(_)))
        .count();
    let mut out = String::new();
    let _ = writeln!(out, "Chat: {}", gather.chat_title);
    let _ = writeln!(out, "Exported: {} {}", crate::live::fmt_day(now), crate::live::fmt_time(now));
    let _ = writeln!(out, "Messages: {}", gather.message_count);
    let _ = writeln!(out, "Attachments: {included} of {} included", gather.items.len());
    let _ = writeln!(out);
    let _ = writeln!(out, "Layout: chat.md is the transcript; media/ holds the attachments.");
    let _ = writeln!(out);
    let _ = writeln!(out, "Included:");
    for item in &gather.items {
        if matches!(item.state, crate::live::ZipItemState::Included(_)) {
            let caption =
                if item.caption.is_empty() { String::new() } else { format!(": {}", item.caption) };
            let _ = writeln!(
                out,
                "media/{} - {}, {}{}",
                item.file_name, item.stamp, item.sender, caption
            );
        }
    }
    let missing: Vec<&crate::live::ZipItem> = gather
        .items
        .iter()
        .filter(|i| matches!(i.state, crate::live::ZipItemState::Missing(_)))
        .collect();
    if !missing.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Not included:");
        for item in missing {
            if let crate::live::ZipItemState::Missing(reason) = &item.state {
                let _ = writeln!(
                    out,
                    "{}, {}, {}: {}",
                    item.stamp,
                    item.sender,
                    item.kind.word(),
                    reason
                );
            }
        }
    }
    out
}

/// Writes one ZIP export (worker side): the transcript, the
/// gathered attachments under `media/`, and the manifest,
/// into a temp file in the exports dir that is renamed into
/// place owner-only, the Markdown export's discipline.
pub(crate) fn write_zip_export(
    dir: &std::path::Path,
    base: &str,
    gather: &crate::live::ZipGather,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = unique_zip_path(dir, base, crate::state::now_unix());
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // The scratch name carries the process id and a sequence:
    // two exports of the same chat started inside one second
    // compute the same final path, and a shared scratch file
    // would let one writer rename the other's half away.
    static ZIP_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = ZIP_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{file_name}.{}-{seq}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("chat.md", options).map_err(|e| e.to_string())?;
        zip.write_all(gather.transcript.as_bytes()).map_err(|e| e.to_string())?;
        for item in &gather.items {
            let crate::live::ZipItemState::Included(payload) = &item.state else {
                continue;
            };
            zip.start_file(format!("media/{}", item.file_name), options)
                .map_err(|e| e.to_string())?;
            match payload {
                crate::live::ZipPayload::Bytes(bytes) => {
                    zip.write_all(bytes).map_err(|e| e.to_string())?;
                }
                crate::live::ZipPayload::File(source) => {
                    let mut src = std::fs::File::open(source).map_err(|e| e.to_string())?;
                    std::io::copy(&mut src, &mut zip).map_err(|e| e.to_string())?;
                }
            }
        }
        zip.start_file("manifest.txt", options).map_err(|e| e.to_string())?;
        zip.write_all(zip_manifest(gather).as_bytes()).map_err(|e| e.to_string())?;
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(path)
}

/// The conversation header avatar (AI chats get the sparkles
/// avatar). Returns true when clicked (opens the profile panel).
fn header_avatar(
    ui: &mut egui::Ui,
    chat: &core::model::Chat,
    photo: Option<egui::TextureId>,
    own_account: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
    if own_account {
        crate::widgets::paint_chat_avatar_photo_own(ui.painter(), rect.center(), 20.0, chat, photo);
    } else {
        crate::widgets::paint_chat_avatar_photo(ui.painter(), rect.center(), 20.0, chat, photo);
    }
    response.on_hover_text(crate::i18n::t("conversation.view_profile")).clicked()
}

/// The mute-duration choice sheet body (the header menu's
/// Mute notifications follow-up): the three durations,
/// each writing into the caller's pick slot. Hosted here
/// because rich_ui/menus.rs sits at its size fence;
/// draw_menu_choice dispatches to it.
pub(crate) fn mute_sheet(ui: &mut egui::Ui, t: Tokens, pick: &mut Option<crate::live::MuteChoice>) {
    ui.label(RichText::new(crate::i18n::t("conversation.mute_notifications")).size(15.0).strong());
    ui.add_space(SP_2);
    for (label, choice) in [
        (crate::i18n::t("conversation.mute_8_hours"), crate::live::MuteChoice::Hours8),
        (crate::i18n::t("conversation.mute_1_week"), crate::live::MuteChoice::Week),
        (crate::i18n::t("conversation.mute_always"), crate::live::MuteChoice::Always),
    ] {
        if crate::widgets::menu_item_icon(ui, t, Some(crate::icons::Icon::BellOff), &label, None)
            .clicked()
        {
            *pick = Some(choice);
        }
    }
}

/// The pin-duration choice sheet body (the message
/// menu's Pin row follow-up): the three durations, each
/// writing into the caller's pick slot. Hosted here with
/// the mute sheet because rich_ui/menus.rs sits at its
/// size fence; draw_menu_choice dispatches to it.
pub(crate) fn pin_sheet(ui: &mut egui::Ui, t: Tokens, pick: &mut Option<backend::PinDuration>) {
    ui.label(RichText::new(crate::i18n::t("menu.pin_message")).size(15.0).strong());
    ui.add_space(SP_2);
    for (label, duration) in [
        (crate::i18n::t("menu.pin_24h"), backend::PinDuration::Hours24),
        (crate::i18n::t("menu.pin_7d"), backend::PinDuration::Days7),
        (crate::i18n::t("menu.pin_30d"), backend::PinDuration::Days30),
    ] {
        if crate::widgets::menu_item_icon(ui, t, Some(crate::icons::Icon::Pin), &label, None)
            .clicked()
        {
            *pick = Some(duration);
        }
    }
}

/// Applies the mute-duration sheet's outcome: a pick
/// clears the dialog and performs the mute on the chat
/// the dialog names (the roster id travels with the
/// dialog, so it performs on that chat even if the
/// selection moved while the dialog was parked); a
/// cancel just clears it.
pub(crate) fn mute_apply(
    app: &mut App,
    chat_id: u64,
    pick: Option<crate::live::MuteChoice>,
    cancel: bool,
) {
    if let Some(choice) = pick {
        app.conversation.menu_choice = None;
        app.apply_mute_for(chat_id, choice);
    } else if cancel {
        app.conversation.menu_choice = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_search_fold_detects_in_place_edits_and_revokes() {
        // The match cache keyed only on the query,
        // length and edge ids, so an in-place edit or revoke
        // left stale matches. The fold must move for exactly
        // those changes and stay put otherwise.
        let msg = |id: u64, body: &str| {
            let mut m = core::model::Message::mine(id, body.to_owned(), "12:00");
            m.deleted = false;
            m
        };
        let base = vec![msg(1, "alpha"), msg(2, "beta")];
        let settled = chat_search_fold(&base);
        assert_eq!(chat_search_fold(&base), settled, "the fold is stable");
        let edited = vec![msg(1, "alpha"), msg(2, "gamma")];
        assert_ne!(chat_search_fold(&edited), settled, "an in-place edit moves the fold");
        let mut revoked = base.clone();
        revoked[1].deleted = true;
        assert_ne!(chat_search_fold(&revoked), settled, "a revoke moves the fold");
    }

    #[test]
    fn chat_search_fold_detects_a_document_name_change() {
        // The matcher reads a document's name
        // from its kind, not the body, so a name change in
        // place must move the fold even with the body, id
        // and deleted flag identical.
        let doc = |name: &str| {
            let mut m = core::model::Message::mine(7, "quarterly numbers".to_owned(), "12:00");
            m.kind = core::model::MessageKind::Document {
                name: name.to_owned(),
                size_bytes: 1,
                page_count: None,
            };
            m.deleted = false;
            m
        };
        let report = vec![doc("report.pdf")];
        let invoice = vec![doc("invoice.pdf")];
        assert!(core::filter::message_text_matches(&report[0], "report"), "control");
        assert!(!core::filter::message_text_matches(&invoice[0], "report"), "control");
        assert_ne!(
            chat_search_fold(&report),
            chat_search_fold(&invoice),
            "a document name change moves the fold"
        );
    }

    #[test]
    fn stream_clearance_clears_the_floating_composer() {
        // For any stack height, the reserved inset is the stack
        // plus its lift plus the gap: the last bubble can never
        // rest under the composer or flush against it.
        for stack_h in [0.0, 52.0, 84.0, 160.0] {
            assert_eq!(composer_clearance(stack_h), stack_h + COMPOSER_LIFT + STREAM_COMPOSER_GAP);
            assert!(composer_clearance(stack_h) > stack_h + COMPOSER_LIFT);
        }
    }

    #[test]
    fn scroll_button_parks_above_the_composer() {
        // The button's bottom edge sits exactly SCROLL_BUTTON_GAP
        // above the composer stack's top edge, for any stack
        // height: it floats over the gap, never over messages
        // and never over the composer.
        let size = 46.0;
        for stack_h in [52.0, 84.0, 160.0] {
            let top = scroll_bottom_button_top(900.0, stack_h, size);
            let button_bottom = top + size;
            let composer_top = 900.0 - COMPOSER_LIFT - stack_h;
            assert_eq!(composer_top - button_bottom, SCROLL_BUTTON_GAP);
        }
    }

    #[test]
    fn exportable_messages_drop_view_once_by_kind_and_by_id() {
        use core::model::MessageKind;
        // A view-once photo: the kind flag carries it.
        let mut vo_photo = core::model::Message::theirs(1, "Sarah", "cap", "10:00");
        vo_photo.kind = MessageKind::Image { caption: "cap".to_owned(), view_once: true };
        // A view-once voice note and sticker: their core
        // kinds carry no flag, so only the session's id set
        // still knows.
        let mut vo_voice = core::model::Message::theirs(2, "Sarah", "Voice message", "10:01");
        vo_voice.kind = MessageKind::Voice { secs: 9, waveform: Vec::new() };
        let mut vo_sticker = core::model::Message::theirs(3, "Sarah", "Sticker", "10:02");
        vo_sticker.kind = MessageKind::Sticker;
        // Ordinary messages of the same kinds stay.
        let mut voice = core::model::Message::theirs(4, "Sarah", "Voice message", "10:03");
        voice.kind = MessageKind::Voice { secs: 5, waveform: Vec::new() };
        let text = core::model::Message::theirs(5, "Sarah", "see you at eight", "10:04");
        let messages = vec![vo_photo, vo_voice, vo_sticker, voice, text];
        let ids: std::collections::HashSet<u64> = [2, 3].into_iter().collect();
        let kept = exportable_messages(&messages, &ids);
        let kept_ids: Vec<u64> = kept.iter().map(|m| m.id).collect();
        assert_eq!(kept_ids, [4, 5], "only the ordinary voice note and the text survive");
        // And the rendered export of the kept set carries no
        // trace of the view-once messages.
        let chats = core::model::demo_chats();
        let md = export_chat::export_markdown(&chats[0], &kept, "2026-11-14");
        assert!(md.contains("2 messages"), "{md}");
        assert!(!md.contains("10:01") && !md.contains("10:02"), "{md}");
    }

    fn export_test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn export_paths_are_timestamped_and_never_reused() {
        // A second export of the same chat
        // must not overwrite the first.
        let dir = export_test_dir("whatsheaven-export-path-test");
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_export_path(&dir, "whatsheaven-chat-foo.md", 1_700_000_000);
        assert_eq!(
            first.file_name().unwrap().to_string_lossy(),
            "whatsheaven-chat-foo-1700000000.md"
        );
        // The name is only taken once the file exists; a second
        // export within the same second must move on to a
        // counter suffix instead of reusing it.
        std::fs::write(&first, "one").unwrap();
        let second = unique_export_path(&dir, "whatsheaven-chat-foo.md", 1_700_000_000);
        assert_eq!(
            second.file_name().unwrap().to_string_lossy(),
            "whatsheaven-chat-foo-1700000000-2.md"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_export_file_lands_the_full_markdown() {
        let dir = export_test_dir("whatsheaven-export-write-test");
        let path = write_export_file(&dir, "whatsheaven-chat-foo.md", "# Chat\nhello").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Chat\nhello");
        // The temp file was renamed into place, not left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Parses the date-jump field's text as a strict YYYY-MM-DD
/// calendar date. The civil round-trip rejects real-looking
/// impossibilities (February 30, month 13) instead of landing
/// on a neighbouring day.
pub(crate) fn parse_search_date(text: &str) -> Option<(i64, u32, u32)> {
    let mut parts = text.trim().split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some()
        || !(1..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
    {
        return None;
    }
    let ordinal = core::filter::civil_day_ordinal(y, m, d);
    (crate::live::civil_from_days(ordinal) == (y, m, d)).then_some((y, m, d))
}

#[cfg(test)]
mod search_date_tests {
    use super::parse_search_date;

    #[test]
    fn strict_dates_parse_and_impossible_ones_do_not() {
        assert_eq!(parse_search_date("2026-11-22"), Some((2026, 11, 22)));
        assert_eq!(parse_search_date(" 2026-01-05 "), Some((2026, 1, 5)));
        assert_eq!(parse_search_date("2026-02-30"), None, "February has no 30th");
        assert_eq!(parse_search_date("2026-13-01"), None);
        assert_eq!(parse_search_date("22-11-2026"), None);
        assert_eq!(parse_search_date("2026/11/22"), None);
        assert_eq!(parse_search_date(""), None);
    }
}
