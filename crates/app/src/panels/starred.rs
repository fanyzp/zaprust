//! Starred messages panel: every starred message in one flat
//! chronological list (newest first), shown in the LEFT panel
//! while the conversation stays on the right (the WhatsApp /
//! Telegram pattern for secondary lists). The collection and
//! ordering logic is the pure `core::filter::starred_messages`;
//! this module only builds a starred-only view of the chats
//! (the open chat's working copy replaces its stored messages),
//! draws the panel, and opens a chat when a row is clicked,
//! asking the stream to scroll to and highlight that message.

use crate::state::{App, Screen};
use crate::theme::{rgb, SP_2};
use core::filter::ChatFilter;
use core::model::{Chat, Message, MessageKind, PreviewMedia};
use eframe::egui::{self, CornerRadius, FontId, Margin, Pos2, Sense, Vec2};

/// The text in a starred row's second line for messages that do
/// not get a kind chip: the body text (an image caption counts
/// as the text), with the deleted placeholder the bubble also
/// substitutes, and the name for the kinds whose text lives
/// outside the body. A view-once message shows only its
/// placeholder: starring one must not pin its caption into
/// this list, where it would outlive the sealed payload.
/// Shared with the info dock's starred page, so both starred
/// surfaces redact by the same rule.
pub(crate) fn snippet(msg: &Message) -> String {
    if msg.deleted && !msg.deleted_by_sender {
        return "This message was deleted".to_owned();
    }
    if msg.is_view_once() {
        return core::model::VIEW_ONCE_PREVIEW.to_owned();
    }
    if let MessageKind::Image { caption, .. } = &msg.kind {
        if !caption.is_empty() {
            return caption.clone();
        }
    }
    if !msg.body.is_empty() {
        return msg.body.clone();
    }
    match &msg.kind {
        MessageKind::Location { name, .. } | MessageKind::Contact { name, .. } => name.clone(),
        _ => msg.body.clone(),
    }
}

/// The kind chip's label for a starred row, or `None` when the
/// row shows the text snippet instead. Media kinds get a chip
/// carrying the shared `PreviewMedia` wording; the voice label
/// drops its duration so the chip stays compact ("Photo 6:03
/// PM", not "Voice message · 0:42 6:03 PM").
fn chip_label(msg: &Message) -> Option<&'static str> {
    match PreviewMedia::of(&msg.kind) {
        Some(PreviewMedia::Photo) => Some("Photo"),
        Some(PreviewMedia::Video) => Some("Video"),
        Some(PreviewMedia::Voice(_)) => Some("Voice message"),
        Some(PreviewMedia::Audio(_)) => Some("Audio"),
        Some(PreviewMedia::Document) => Some("Document"),
        Some(PreviewMedia::Poll) => Some("Poll"),
        Some(PreviewMedia::Event) => Some("Event"),
        Some(PreviewMedia::Sticker) => Some("Sticker"),
        None => None,
    }
}

/// Parses a "14 November 2026" day label into (year, month,
/// day), with the full English month names the day formatter
/// writes.
fn parse_full_date(label: &str) -> Option<(i64, u32, u32)> {
    let mut parts = label.split_whitespace();
    let d: u32 = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let m = crate::live::MONTH_NAMES.iter().position(|name| *name == month)? as u32 + 1;
    let y: i64 = parts.next()?.parse().ok()?;
    Some((y, m, d))
}

/// An "HH:MM" display clock in 12-hour form ("17:35" becomes
/// "5:35 PM"). Clocks that do not parse (a live echo still
/// showing its placeholder) pass through unchanged.
fn twelve_hour(time: &str) -> String {
    let parsed = time.split_once(':').and_then(|(h, m)| {
        let h: u32 = h.parse().ok()?;
        let m: u32 = m.parse().ok()?;
        (h <= 23 && m <= 59).then_some((h, m))
    });
    match parsed {
        Some((h, m)) => {
            let (h12, suffix) = match h {
                0 => (12, "AM"),
                1..=11 => (h, "AM"),
                12 => (12, "PM"),
                _ => (h - 12, "PM"),
            };
            format!("{h12}:{m:02} {suffix}")
        }
        None => time.to_owned(),
    }
}

/// The row's compact date, in the chat list's date language:
/// today's messages carry just their clock (the way a chat row
/// stamps its latest message), yesterday's carry the word, and
/// older ones a short calendar date ("22 Nov 2026"), never a
/// full sentence with the clock spelled out. A day label that
/// does not parse is shown as-is.
pub(crate) fn compact_date(msg: &Message) -> String {
    match msg.day_label() {
        "Today" => msg.time.clone(),
        "Yesterday" => crate::i18n::t("time.yesterday"),
        label => match parse_full_date(label) {
            Some((y, m, d)) => {
                let month: String = crate::i18n::month_name(m).chars().take(3).collect();
                format!("{d} {month} {y}")
            }
            None => label.to_owned(),
        },
    }
}

/// The Starred panel's memo key: the mode,
/// the open chat (whose working copy feeds the view), the
/// search query, and a fold of everything the built view
/// reads: the session's roster generation, its archive
/// starred generation (the counter the apply paths
/// bump when the archive's starred set changes for a message
/// the session flag map holds no entry for), and the flag
/// words of its starred and deleted rows in live mode, every
/// chat's title, the working copy's starred flags and
/// bodies, and, in demo mode, every chat's own starred flags
/// and bodies. While the key stands, the built view is still
/// the answer and no archive query runs.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct StarredKey {
    live_mode: bool,
    selected_chat: u64,
    query: String,
    fold: u64,
}

/// The Starred panel's memoized view: the
/// starred-only chat view, the flat entries as owned data,
/// the query-filtered row indices into them, and an
/// id-to-view-position map that replaces a per-row scan of
/// the whole roster.
#[derive(Clone, Default)]
pub(crate) struct StarredMemo {
    key: StarredKey,
    pub(crate) view: Vec<Chat>,
    pub(crate) entries: Vec<(u64, String, Message)>,
    pub(crate) visible: Vec<usize>,
    pub(crate) chats_by_id: std::collections::HashMap<u64, usize>,
    pub(crate) none_starred: bool,
}

fn fold_mix(fold: &mut u64, value: u64) {
    *fold ^= value;
    *fold = fold.wrapping_mul(0x0100_0000_01b3);
}

fn fold_bytes(fold: &mut u64, bytes: &[u8]) {
    for b in bytes {
        fold_mix(fold, u64::from(*b));
    }
}

impl App {
    /// The current [`StarredKey`] (see its doc for what the
    /// fold covers and why).
    pub(crate) fn starred_key(&self) -> StarredKey {
        let mut fold: u64 = 0xcbf2_9ce4_8422_2325;
        if let Some(session) = &self.session.live {
            fold_mix(&mut fold, session.roster_generation);
            fold_mix(&mut fold, session.archive_starred_generation);
            // The flag WORD of every starred or deleted row
            // rides the key, not just the starred set's
            // membership: a revoke adds FLAG_DELETED to a
            // starred row's word without changing the set, and
            // the rebuilt entry renders the deletion from that
            // bit, so a key that mixed only the set kept
            // serving the pre-revoke body. The
            // DELETED bit is folded even on a row whose word
            // carries no STARRED: a revoke of a starred message
            // the mirror no longer retains starts its session
            // entry from the map's empty base and lands as a
            // DELETED-only entry, while the panel's row comes
            // from the archive's fuller word.
            let mut flagged: Vec<(u64, i64)> = session
                .flags
                .iter()
                .filter(|(_, flags)| **flags & (store::FLAG_STARRED | store::FLAG_DELETED) != 0)
                .map(|(id, flags)| (*id, *flags))
                .collect();
            flagged.sort_unstable();
            for (id, flags) in flagged {
                fold_mix(&mut fold, id);
                fold_mix(&mut fold, flags as u64);
            }
        }
        for chat in &self.chatlist.chats {
            fold_mix(&mut fold, chat.id);
            fold_bytes(&mut fold, chat.title.as_bytes());
            if !self.session.live_mode {
                for m in &chat.messages {
                    fold_mix(&mut fold, m.id);
                    fold_mix(&mut fold, u64::from(m.starred));
                    fold_bytes(&mut fold, m.body.as_bytes());
                }
            }
        }
        if let Some(detached) = &self.conversation.detached_chat {
            fold_mix(&mut fold, detached.id);
            if !self.session.live_mode {
                for m in &detached.messages {
                    fold_mix(&mut fold, m.id);
                    fold_mix(&mut fold, u64::from(m.starred));
                }
            }
        }
        for m in &self.conversation.conversation {
            fold_mix(&mut fold, m.id);
            fold_mix(&mut fold, u64::from(m.starred));
            fold_bytes(&mut fold, m.body.as_bytes());
        }
        StarredKey {
            live_mode: self.session.live_mode,
            selected_chat: self.chatlist.selected_chat,
            query: self.panels.starred_search.clone(),
            fold,
        }
    }

    /// The memoized starred view, rebuilt only when its key
    /// moves.
    pub(crate) fn starred_view(&self) -> std::cell::Ref<'_, StarredMemo> {
        let key = self.starred_key();
        if self.panels.starred_memo.borrow().as_ref().is_some_and(|memo| memo.key == key) {
            return std::cell::Ref::map(self.panels.starred_memo.borrow(), |memo| {
                memo.as_ref().expect("the memo was just checked")
            });
        }
        let memo = self.build_starred_memo(key);
        *self.panels.starred_memo.borrow_mut() = Some(memo);
        std::cell::Ref::map(self.panels.starred_memo.borrow(), |memo| {
            memo.as_ref().expect("the memo was just stored")
        })
    }

    /// Builds the starred view once: the archive query in
    /// live mode, the per-chat conversions, the flat ordering
    /// and the search filter with its lowercase folds all run
    /// here, never per frame.
    fn build_starred_memo(&self, key: StarredKey) -> StarredMemo {
        // Starred-only view of the chats: each chat contributes
        // a clone carrying just its starred messages (the open
        // chat's from the working copy, the detached
        // announcement chat appended when present), so the flat
        // core helper can take one slice. The stored chats are
        // never mutated.
        let mut view: Vec<Chat> = Vec::with_capacity(self.chatlist.chats.len() + 1);
        if self.session.live_mode {
            // Live mode's data source is the archive, not
            // chat.messages: live conversion builds every chat
            // with an empty message list, so reading it here
            // showed only the open chat's stars and reported
            // "none" on real accounts. The
            // persisted FLAG_STARRED rows across all chats are
            // the truth; the open conversation's fresher working
            // copy then replaces its own chat's rows.
            let archived: Vec<(backend::LiveMessage, i64)> = self
                .session
                .live
                .as_ref()
                .and_then(|session| session.store.as_ref())
                .and_then(|store| store.starred_messages().ok())
                .unwrap_or_default();
            let mut by_chat: std::collections::HashMap<u64, Vec<Message>> =
                std::collections::HashMap::new();
            for (live_msg, flags) in &archived {
                let cid = crate::live::jid_id(&live_msg.chat_jid);
                by_chat
                    .entry(cid)
                    .or_default()
                    .push(crate::live::to_message_with_flags(live_msg, *flags));
            }
            for chat in &self.chatlist.chats {
                let mut entry = chat.clone();
                entry.messages = by_chat.remove(&chat.id).unwrap_or_default();
                view.push(entry);
            }
            // Archived stars in a chat the roster no longer
            // lists still belong in the panel.
            for (cid, messages) in by_chat {
                if let Some(mut entry) = view.first().cloned() {
                    entry.id = cid;
                    entry.title = archived
                        .iter()
                        .find(|(m, _)| crate::live::jid_id(&m.chat_jid) == cid)
                        .map(|(m, _)| m.chat_jid.clone())
                        .unwrap_or_default();
                    entry.messages = messages;
                    view.push(entry);
                }
            }
            for entry in &mut view {
                if entry.id == self.chatlist.selected_chat {
                    let mut fresh: Vec<Message> = self
                        .conversation
                        .conversation
                        .iter()
                        .filter(|m| m.starred)
                        .cloned()
                        .collect();
                    let fresh_ids: std::collections::HashSet<u64> =
                        fresh.iter().map(|m| m.id).collect();
                    entry.messages.retain(|m| !fresh_ids.contains(&m.id));
                    entry.messages.append(&mut fresh);
                }
            }
        } else {
            for chat in &self.chatlist.chats {
                let mut entry = chat.clone();
                if chat.id == self.chatlist.selected_chat {
                    entry.messages = self.conversation.conversation.clone();
                }
                entry.messages.retain(|m| m.starred);
                view.push(entry);
            }
        }
        if let Some(detached) = &self.conversation.detached_chat {
            let mut entry = detached.clone();
            if detached.id == self.chatlist.selected_chat {
                entry.messages = self.conversation.conversation.clone();
            }
            entry.messages.retain(|m| m.starred);
            view.push(entry);
        }
        let entries: Vec<(u64, String, Message)> = core::filter::starred_messages(&view)
            .into_iter()
            .map(|(id, title, msg)| (id, title.to_owned(), msg.clone()))
            .collect();
        let query = key.query.trim().to_lowercase();
        let visible: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, (_, title, msg))| {
                query.is_empty()
                    || title.to_lowercase().contains(&query)
                    || snippet(msg).to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        let chats_by_id: std::collections::HashMap<u64, usize> =
            view.iter().enumerate().map(|(index, chat)| (chat.id, index)).collect();
        let none_starred = entries.is_empty();
        StarredMemo { key, view, entries, visible, chats_by_id, none_starred }
    }

    /// The profile photos for the chats the Starred panel's
    /// visible rows belong to, keyed by chat id and resolved
    /// through the same funnel the chat list paints from
    /// ([`App::chat_avatar_photo`]): a chat that wears its
    /// photo in the list wears it here too, and a chat with
    /// no photo resolves to no entry, so its row keeps the
    /// painted fallback. The resolution runs up front, before
    /// the panel paints, because painting holds the memo
    /// borrowed while the resolver needs the app mutably (its
    /// ensure pass starts fetches and decodes into the shared
    /// texture caches).
    pub(crate) fn starred_photos(
        &mut self,
        ctx: &egui::Context,
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let chats: Vec<Chat> = {
            let memo = self.starred_view();
            let mut seen = std::collections::HashSet::new();
            let mut chats = Vec::new();
            for &index in &memo.visible {
                let (chat_id, _, _) = &memo.entries[index];
                if seen.insert(*chat_id) {
                    if let Some(chat) = memo.chats_by_id.get(chat_id).map(|&i| &memo.view[i]) {
                        chats.push(chat.clone());
                    }
                }
            }
            chats
        };
        let mut photos = std::collections::HashMap::new();
        for chat in &chats {
            if let Some(tex) = self.chat_avatar_photo(ctx, chat) {
                photos.insert(chat.id, tex);
            }
        }
        photos
    }

    /// Draws the Starred panel in place of the chat list and
    /// applies row clicks. The panel never touches the open
    /// conversation except when a row is clicked, which opens
    /// that row's chat in the right pane and locates the
    /// message in its stream.
    pub(crate) fn draw_starred_panel(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let photos = self.starred_photos(root.ctx());
        let memo = self.starred_view();
        let none_starred = memo.none_starred;
        // The search pill edits a local copy, written back
        // after the panel: the memoized view above stays
        // borrowed for the whole paint, so the panel closure
        // cannot also hold the app mutably (the same
        // clone-and-drop discipline the chat list's filter
        // memo uses). A query edit lands in the key, and so
        // in the rebuilt view, on the next frame.
        let mut search_local = self.panels.starred_search.clone();
        let mut open: Option<(u64, u64)> = None;
        let mut unstar: Option<(u64, u64)> = None;
        let mut back = false;
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                // Header: the shared panel treatment, the
                // destination title at semibold 22 and the
                // panel kebab. The back chevron stays: Starred
                // is a sub-page off the chat list (in portrait
                // it is a full-screen page with no bottom bar),
                // so its return door is real, and the kebab
                // carries that same door, the duplication the
                // other panels' kebabs use for their primary
                // action.
                ui.horizontal(|ui| {
                    if crate::widgets::icon_button(
                        ui,
                        t,
                        crate::icons::Icon::ChevronLeft,
                        28.0,
                        &crate::i18n::t("common.back"),
                        None,
                    )
                    .clicked()
                    {
                        back = true;
                    }
                    crate::widgets::panel_title(ui, t, &crate::i18n::t("nav.starred"));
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
                                    Some(crate::icons::Icon::ChevronLeft),
                                    &crate::i18n::t("common.back"),
                                    None,
                                )
                                .clicked()
                                {
                                    back = true;
                                    ui.close();
                                }
                            });
                        crate::anim::stock_popup_enter(
                            ui.ctx(),
                            egui::Popup::default_response_id(&kebab),
                            kebab.rect.center(),
                        );
                    });
                });
                ui.add_space(SP_2);
                // Search pill, the shared list-panel component.
                crate::widgets::search_pill(
                    ui,
                    t,
                    egui::Id::unique("starred_search"),
                    &crate::i18n::t("chats.search_hint"),
                    &mut search_local,
                );
                ui.add_space(SP_2);
                if none_starred {
                    crate::widgets::empty_state(ui, t, &crate::i18n::t("starred.empty"));
                    return;
                }
                if memo.visible.is_empty() {
                    crate::widgets::empty_state(ui, t, &crate::i18n::t("chats.no_match"));
                    return;
                }
                // Virtualized rows: only the
                // painted range is laid out, at the chat list's
                // shared row height, instead of every row on
                // every frame.
                crate::widgets::show_scroll_rows_at_panel_edge(
                    ui,
                    "starred_list",
                    egui::ScrollArea::vertical().auto_shrink([false, false]),
                    64.0,
                    memo.visible.len(),
                    |ui, range| {
                        // Rows are built on the shared chat row's
                        // geometry and anatomy (chat_list.rs owns the
                        // metrics): avatar, title line with the date at
                        // the right inset, snippet line, and a star
                        // marker where the chat row keeps its badges.
                        // Rows separate by spacing and hover fill
                        // alone, like every other flat list.
                        for &entry_index in &memo.visible[range] {
                            let (chat_id, title, msg) = &memo.entries[entry_index];
                            // A starred row is a shared list row:
                            // same slots and opaque step wash as
                            // every other panel row.
                            let row = crate::widgets::list_row_std(
                                ui,
                                t,
                                ("starred_row", msg.id),
                                false,
                                Sense::click(),
                            );
                            let rect = row.rect;
                            let painter = ui.painter();
                            if let Some(chat) =
                                memo.chats_by_id.get(chat_id).map(|&index| &memo.view[index])
                            {
                                let center = row.avatar_center();
                                crate::widgets::paint_chat_avatar_photo(
                                    painter,
                                    center,
                                    crate::chat_list::AVATAR_R,
                                    chat,
                                    photos.get(chat_id).copied(),
                                );
                            }
                            let text_left = rect.left() + crate::chat_list::TEXT_X;
                            // First line: the source chat's name (the
                            // row's context) and the compact date,
                            // right-aligned at the chat row's inset.
                            let date = compact_date(msg);
                            let date_font = FontId::proportional(12.0);
                            let date_w = ui.ctx().fonts_mut(|f| {
                                f.layout_no_wrap(date.clone(), date_font.clone(), rgb(t.text_faint))
                                    .size()
                                    .x
                            });
                            painter.text(
                                Pos2::new(
                                    rect.right() - 6.0,
                                    rect.top() + crate::chat_list::TITLE_DY,
                                ),
                                egui::Align2::RIGHT_CENTER,
                                date,
                                date_font,
                                rgb(t.text_faint),
                            );
                            let title_budget = (rect.right() - 14.0 - date_w - text_left).max(0.0);
                            let title_text = core::bidi::display(&crate::widgets::ellipsize(
                                ui,
                                title,
                                crate::theme::medium(15.0),
                                title_budget,
                            ));
                            painter.text(
                                Pos2::new(text_left, rect.top() + crate::chat_list::TITLE_DY),
                                egui::Align2::LEFT_CENTER,
                                title_text,
                                crate::theme::medium(15.0),
                                rgb(t.text_primary),
                            );
                            // Second line: a kind chip for media, the
                            // text snippet for plain text, and the star
                            // marker at the right inset.
                            let line2_y = rect.top() + crate::chat_list::SNIPPET_DY;
                            let budget = (rect.right() - 28.0 - text_left).max(0.0);
                            if let Some(kind) = chip_label(msg) {
                                let chip_text = format!("{kind} {}", twelve_hour(&msg.time));
                                let chip_font = FontId::proportional(12.0);
                                let chip_w = ui.ctx().fonts_mut(|f| {
                                    f.layout_no_wrap(
                                        chip_text.clone(),
                                        chip_font.clone(),
                                        rgb(t.text_secondary),
                                    )
                                    .size()
                                    .x
                                }) + 16.0;
                                let chip_rect = egui::Rect::from_min_size(
                                    Pos2::new(text_left, line2_y - 9.0),
                                    Vec2::new(chip_w.min(budget), 19.0),
                                );
                                painter.rect_filled(
                                    chip_rect,
                                    CornerRadius::same((chip_rect.height() / 2.0).round() as u8),
                                    rgb(t.bg_panel_alt),
                                );
                                painter.text(
                                    chip_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    chip_text,
                                    chip_font,
                                    rgb(t.text_secondary),
                                );
                            } else {
                                let line = core::bidi::display(&crate::widgets::ellipsize(
                                    ui,
                                    &snippet(msg),
                                    FontId::proportional(12.0),
                                    budget,
                                ));
                                painter.text(
                                    Pos2::new(text_left, line2_y),
                                    egui::Align2::LEFT_CENTER,
                                    line,
                                    FontId::proportional(12.0),
                                    rgb(t.text_secondary),
                                );
                            }
                            crate::icons::draw(
                                painter,
                                crate::icons::Icon::Star,
                                Pos2::new(rect.right() - 15.0, line2_y),
                                crate::icons::SIZE_ROW,
                                rgb(t.accent),
                                rgb(t.bg_panel),
                            );

                            // The row's own menu: unstar, the
                            // one management action this panel
                            // owes its rows (the message menu
                            // and the media hub already carry
                            // it). Without it a star could be
                            // removed only by hunting the
                            // message down in its conversation.
                            row.response.context_menu(|ui| {
                                ui.set_min_width(180.0);
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Star),
                                    &crate::i18n::t("menu.unstar"),
                                    None,
                                )
                                .clicked()
                                {
                                    unstar = Some((*chat_id, msg.id));
                                    ui.close();
                                }
                            });
                            if row
                                .response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                open = Some((*chat_id, msg.id));
                            }
                        }
                    },
                );
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        drop(memo);
        if search_local != self.panels.starred_search {
            self.panels.starred_search = search_local;
        }
        if back {
            self.shell.screen = Screen::Chats;
            self.chatlist.filter = ChatFilter::All;
        }
        if let Some((chat_id, msg_id)) = unstar {
            self.media_hub_toggle_star(chat_id, msg_id);
        }
        if let Some((id, msg_id)) = open {
            // Switching chats: write the working copy back first
            // (the demo rule the chat-list click path follows),
            // then select. Clicking a row of the already-open
            // chat only locates the message. The panel itself
            // stays: the back chevron is the way back to the
            // chat list.
            if id != self.chatlist.selected_chat {
                if !self.session.live_mode {
                    let previous = self.chatlist.selected_chat;
                    self.write_back_conversation(previous);
                }
                self.panels.open_community = None;
                self.panels.community_home_from_overview = false;
                self.panels.community_origin = None;
                self.select_chat_now(id);
            } else {
                // Already the open chat: selecting its row
                // still presents the conversation in
                // single-pane mode.
                self.shell.conversation_open = true;
            }
            // Locate the starred message in the stream: scroll it
            // into view and flash the highlight over its bubble.
            self.conversation.scroll_to_message = Some(msg_id);
            self.conversation.highlight_message = Some(msg_id);
            self.conversation.highlight_started = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compact_date, parse_full_date, snippet, twelve_hour};
    use core::model::{Message, MessageKind};

    /// The demo dataset with its presentation seeds (the
    /// starred messages among them), in the state a `--demo`
    /// launch builds: `App::new` under a plain launch starts
    /// live and discards the dataset, so the test installs it
    /// the same way the demo branch of `App::new` does.
    fn demo_app(ctx: &egui::Context) -> crate::state::App {
        let mut app = crate::state::App::new(crate::state::Args::parse(), ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.notice = None;
        let mut chats = core::model::demo_chats();
        for chat in &mut chats {
            chat.messages = core::model::demo_messages_for(chat.id);
            chat.sync_preview_from_last();
            for msg in &mut chat.messages {
                if matches!(msg.id, 102 | 2003 | 3003) {
                    msg.starred = true;
                }
            }
        }
        app.conversation.conversation =
            chats.iter().find(|c| c.id == 1).map(|c| c.messages.clone()).unwrap_or_default();
        app.chatlist.chats = chats;
        app
    }

    #[test]
    fn starred_rows_resolve_the_chat_list_photo() {
        // The demo seed stars message 2003 in Sarah Miller's
        // one-to-one chat, and her bundled portrait is the
        // photo the chat list paints for that chat. The
        // Starred panel must resolve the same texture for her
        // rows instead of painting the fallback disc.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let sarah = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Sarah Miller")
            .expect("the demo set has Sarah Miller")
            .clone();
        let list_photo = app.chat_avatar_photo(&ctx, &sarah);
        assert!(list_photo.is_some(), "the chat list paints Sarah's portrait");
        let photos = app.starred_photos(&ctx);
        assert_eq!(
            photos.get(&sarah.id),
            list_photo.as_ref(),
            "the starred row resolves the same photo as the chat list"
        );
    }

    #[test]
    fn starred_photos_invent_nothing_the_list_lacks() {
        // The demo seed also stars a message in the showcase
        // group, which carries no photo in demo mode: the
        // chat list paints its glyph, and the panel must
        // resolve no photo for it either.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let group = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Lake House Christmas")
            .expect("the demo set has the showcase group")
            .clone();
        assert!(app.chat_avatar_photo(&ctx, &group).is_none());
        let photos = app.starred_photos(&ctx);
        assert!(!photos.contains_key(&group.id));
    }

    #[test]
    fn view_once_snippet_is_only_the_placeholder() {
        // Starring a view-once message must
        // not pin its caption into this list.
        let mut vo = Message::theirs(1, "Sarah", "a secret caption", "10:00");
        vo.kind = MessageKind::Image { caption: "a secret caption".to_owned(), view_once: true };
        assert_eq!(snippet(&vo), "View once");
        // A normal photo's caption still serves as its snippet.
        let mut photo = Message::theirs(2, "Sarah", "a normal caption", "10:01");
        photo.kind =
            MessageKind::Image { caption: "a normal caption".to_owned(), view_once: false };
        assert_eq!(snippet(&photo), "a normal caption");
    }

    #[test]
    fn clocks_convert_to_12_hour() {
        assert_eq!(twelve_hour("17:35"), "5:35 PM");
        assert_eq!(twelve_hour("09:05"), "9:05 AM");
        assert_eq!(twelve_hour("00:00"), "12:00 AM");
        assert_eq!(twelve_hour("12:00"), "12:00 PM");
        assert_eq!(twelve_hour("23:59"), "11:59 PM");
        // Unparseable clocks pass through untouched.
        assert_eq!(twelve_hour("…"), "…");
        assert_eq!(twelve_hour("25:00"), "25:00");
    }

    #[test]
    fn compact_dates_use_the_chat_list_language() {
        // No day label resolves to Today: just the clock, the
        // way a chat row stamps its latest message.
        let mut msg = Message::theirs(1, "Sarah", "hi", "17:48");
        assert_eq!(compact_date(&msg), "17:48");
        msg.day = "Yesterday".to_owned();
        assert_eq!(compact_date(&msg), "Yesterday");
        // Older days collapse to a short calendar date with no
        // clock and no "at".
        msg.day = "22 November 2026".to_owned();
        assert_eq!(compact_date(&msg), "22 Nov 2026");
        // A label that does not parse is shown as-is.
        msg.day = "Someday".to_owned();
        assert_eq!(compact_date(&msg), "Someday");
    }

    #[test]
    fn compact_dates_render_the_stored_label() {
        // The stored label stays canonical; the compact form
        // paints it with the short English month.
        let mut msg = Message::theirs(1, "Sarah", "hi", "17:48");
        msg.day = "Yesterday".to_owned();
        let yesterday = compact_date(&msg);
        msg.day = "22 August 2026".to_owned();
        let older = compact_date(&msg);
        assert_eq!(yesterday, "Yesterday");
        assert_eq!(older, "22 Aug 2026", "the short month is the English one (August)");
    }

    #[test]
    fn full_dates_parse_back() {
        assert_eq!(parse_full_date("14 November 2026"), Some((2026, 11, 14)));
        assert_eq!(parse_full_date("1 January 2027"), Some((2027, 1, 1)));
        assert_eq!(parse_full_date("Today"), None);
        assert_eq!(parse_full_date("14 Nov 2026"), None);
    }

    /// One headless frame of the starred panel at a fixed
    /// screen size.
    fn run_panel(
        app: &mut crate::state::App,
        ctx: &egui::Context,
        frame: &mut u32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        *frame += 1;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(500.0, 800.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(*frame) * 0.05),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("starred_panel_test_root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_starred_panel(&mut root);
        });
        out.textures_delta.clear();
        out
    }

    fn painted_rect(out: &egui::FullOutput, needle: &str) -> Option<egui::Rect> {
        out.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.job.text.contains(needle) => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
    }

    fn press(
        app: &mut crate::state::App,
        ctx: &egui::Context,
        frame: &mut u32,
        pos: egui::Pos2,
        button: egui::PointerButton,
    ) {
        run_panel(app, ctx, frame, vec![egui::Event::PointerMoved(pos)]);
        let event = |pressed: bool| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run_panel(app, ctx, frame, vec![event(true)]);
        run_panel(app, ctx, frame, vec![event(false)]);
    }

    /// The row menu's Unstar removes the star for real: the
    /// regression test for the panel that could only open
    /// its rows, never manage them, so a star could be
    /// removed only by hunting the message down in its
    /// conversation.
    #[test]
    fn row_menu_unstar_removes_the_star() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = demo_app(&ctx);
        assert_eq!(app.starred_view().entries.len(), 3, "the demo seed stars three messages");
        let mut frame = 0;
        let mut out = run_panel(&mut app, &ctx, &mut frame, Vec::new());
        for _ in 0..3 {
            out = run_panel(&mut app, &ctx, &mut frame, Vec::new());
        }
        let row = painted_rect(&out, "Sarah Miller").expect("Sarah's starred row paints");
        press(&mut app, &ctx, &mut frame, row.center(), egui::PointerButton::Secondary);
        let mut out = run_panel(&mut app, &ctx, &mut frame, Vec::new());
        out = run_panel(&mut app, &ctx, &mut frame, Vec::new());
        let unstar = painted_rect(&out, "Unstar").expect("the row menu offers Unstar");
        press(&mut app, &ctx, &mut frame, unstar.center(), egui::PointerButton::Primary);
        run_panel(&mut app, &ctx, &mut frame, Vec::new());
        let view = app.starred_view();
        assert_eq!(view.entries.len(), 2, "the unstarred row leaves the panel");
        assert!(
            view.entries.iter().all(|(_, _, msg)| msg.id != 2003),
            "Sarah's message is the one that left"
        );
        drop(view);
        let sarah = app.chatlist.chats.iter().find(|c| c.title == "Sarah Miller").unwrap();
        assert!(
            !sarah.messages.iter().find(|m| m.id == 2003).unwrap().starred,
            "the star flag itself is cleared in the chat store"
        );
    }
}
