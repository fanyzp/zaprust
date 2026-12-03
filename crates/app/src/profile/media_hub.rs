//! The global media hub: the large centred overlay the
//! rail's gallery entry opens, titled "Media" with the
//! subtitle "Media from all chats". It aggregates the
//! media, documents and links of EVERY chat, where the
//! profile dock's gallery (`profile::gallery`) shows one
//! chat's. The grid, rows and cell treatments are the
//! per-chat gallery's own, reused: this module only builds
//! the cross-chat source, paints the overlay chrome
//! (header tabs, search state, selection state, bottom
//! action bar) and applies the actions.
//!
//! Data path: each chat contributes its stored messages,
//! with the selected chat contributing its open
//! conversation instead (the profile dock's source rule,
//! which is only defined for the open chat). In live mode
//! opening the hub first pages every chat's archived
//! history into the mirror (`App::page_chat_fully`, the
//! latch makes repeats cheap), so the hub describes the
//! archive, not the retained window.
//!
//! Backed actions: search (sender name or caption, over
//! the aggregated items), the tabs, selection, and the
//! selection bar's star, delete-for-me, download and
//! forward, each generalised from the per-chat operation
//! to the item's own chat (the backend plumbing names a
//! chat JID and a protocol id, both recorded per message,
//! never the selected chat). Forward rides the existing
//! single-message target picker, so it is armed only for
//! a single selection. The header's filter/sort control
//! is NOT drawn: no operation backs it (UNVERIFIED).

use crate::icons::Icon;
use crate::state::{App, GallerySection, Notice};
use crate::theme::{rgb, SP_1, SP_3};
use core::model::{Message, MessageKind};
use core::theme::Tokens;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// The empty-state illustration: a raster extracted from
/// the owner's reference screenshot of the native hub
/// (1656x924 capture, the pictorial at its centre, flood
/// filled to alpha, trimmed, stored at 2x its display
/// size). It is never redrawn by hand.
const EMPTY_ILLUSTRATION_BYTES: &[u8] = include_bytes!("../../assets/media-hub-empty.png");

/// One aggregated hub item: a message and the chat it
/// lives in.
#[derive(Debug, Clone)]
pub(crate) struct HubItem {
    /// The owning chat's id.
    pub chat_id: u64,
    /// The message itself.
    pub msg: Message,
}

/// Whether a message matches the hub search query: the
/// sender's name or the caption (an image or video
/// caption, a document's file name, or the body for link
/// carriers), case-insensitively.
fn hub_item_matches(msg: &Message, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let caption = match &msg.kind {
        MessageKind::Image { caption, .. } | MessageKind::Video { caption, .. } => caption.as_str(),
        MessageKind::Document { name, .. } => name.as_str(),
        _ => msg.body.as_str(),
    };
    msg.sender.as_deref().is_some_and(|s| s.to_lowercase().contains(&q))
        || caption.to_lowercase().contains(&q)
        || msg.body.to_lowercase().contains(&q)
}

/// The hub item a (chat, message) pair names: message ids
/// are only unique within a chat, so the pair, never the
/// bare id, decides the match.
fn hub_item_by_key(items: &[HubItem], key: (u64, u64)) -> Option<HubItem> {
    items.iter().find(|i| (i.chat_id, i.msg.id) == key).cloned()
}

impl App {
    /// One chat's hub source: the open conversation for
    /// the selected chat (the profile dock's rule, see
    /// `profile_count_source`), the stored messages for
    /// every other chat.
    fn media_hub_source<'a>(&'a self, chat: &'a core::model::Chat) -> &'a [Message] {
        if chat.id == self.chatlist.selected_chat {
            self.profile_count_source(chat)
        } else {
            &chat.messages
        }
    }

    /// The hub items of one section, filtered by the
    /// search query, newest first (the per-chat gallery's
    /// presentation order, applied to the flattened list).
    pub(crate) fn media_hub_section_items(&self, section: GallerySection) -> Vec<HubItem> {
        // Section membership is decided per message with
        // the per-chat gallery's own derivations, run on
        // the single message: message ids are only unique
        // within a chat in live data, so a flattened
        // id-based join could cross chats.
        let in_section = |msg: &Message| match section {
            GallerySection::Media => {
                !core::model::gallery_media(std::slice::from_ref(msg)).is_empty()
            }
            GallerySection::Docs => {
                !core::model::gallery_docs(std::slice::from_ref(msg)).is_empty()
            }
            GallerySection::Links => {
                !core::model::gallery_links(std::slice::from_ref(msg)).is_empty()
            }
        };
        // Membership and the search match are decided on
        // references first, and only the messages that pass
        // are cloned into items: this runs once per drawn
        // frame, so cloning the whole archive (text-only
        // messages included) to discard most of it made the
        // hub's cost scale with the archive, not the section.
        // The order is the flattened chat order, reversed
        // below, exactly as before.
        let searching = self.panels.media_hub.searching;
        let query = &self.panels.media_hub.query;
        let mut out = Vec::new();
        for chat in &self.chatlist.chats {
            let source = self.media_hub_source(chat);
            for msg in source {
                if in_section(msg) && (!searching || hub_item_matches(msg, query)) {
                    out.push(HubItem { chat_id: chat.id, msg: msg.clone() });
                }
            }
        }
        out.reverse();
        out
    }

    /// Forwards one message from an explicit source chat:
    /// [`App::do_forward`] with the source named, for the
    /// media hub, whose items live in any chat. The source
    /// resolves like the profile dock's source: the open
    /// conversation for the selected chat, else stored.
    pub(crate) fn do_forward_from(&mut self, msg_id: u64, target_chat: u64, source_chat: u64) {
        let msg = if source_chat == self.chatlist.selected_chat {
            self.conversation.conversation.iter().find(|m| m.id == msg_id).cloned()
        } else {
            self.chatlist
                .chats
                .iter()
                .find(|c| c.id == source_chat)
                .and_then(|c| c.messages.iter().find(|m| m.id == msg_id).cloned())
        };
        let Some(msg) = msg else {
            return;
        };
        // View-once media is never relayed, in either mode: the
        // sender marked it to be viewed once, in place. (The menu
        // also hides Forward for these; this is the backstop for
        // every other entry point, and the backend refuses too.)
        if msg.is_view_once() {
            self.shell.notice =
                Some(Notice::info("View-once media cannot be forwarded.".to_owned()));
            return;
        }
        if self.session.live.is_some() {
            let (Some(from_jid), Some(to_jid), Some(pid)) = (
                self.live_jid(source_chat),
                self.live_jid(target_chat),
                self.session.protocol_ids.get(&msg_id).cloned(),
            ) else {
                self.shell.notice = Some(Notice::info(
                    "That message cannot be forwarded in this session.".to_owned(),
                ));
                return;
            };
            let sent = self.send_backend_outcome(backend::BackendCommand::ForwardMessage {
                from_chat_jid: from_jid,
                message_id: pid,
                to_chat_jid: to_jid,
            });
            if !sent {
                // The dispatch itself failed: no
                // upsert or failure event can ever arrive, so
                // the Busy notice would stand forever. The
                // outcome path already set the error notice.
                return;
            }
            // The forward is in flight: its upsert in
            // the target chat (or the failure event) is the
            // outcome; until then the Busy marker stands.
            self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.forwarding")));
            // No optimistic copy: the forwarded message appears when
            // the backend confirms it with its own upsert. A local
            // copy used a synthetic id the real message never
            // matched, so forwards showed twice.
            return;
        }
        // Demo: append a copy to the target chat's stored messages.
        let new_id = self
            .chatlist
            .chats
            .iter()
            .flat_map(|c| c.messages.iter().map(|m| m.id))
            .chain(self.conversation.conversation.iter().map(|m| m.id))
            .max()
            .unwrap_or(0)
            + 1;
        let mut copy = msg.clone();
        copy.id = new_id;
        copy.sender = None;
        copy.forwarded = true;
        // The copy joins the forwarding chain: one more hop,
        // the same count the wire context carries.
        if msg.forwarded {
            copy.forwarding_score = msg.forwarding_score.saturating_add(1);
        }
        copy.delivery = Some(core::model::Delivery::Read);
        copy.reactions = Vec::new();
        if target_chat == source_chat && source_chat == self.chatlist.selected_chat {
            self.conversation.conversation.push(copy);
        } else if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == target_chat) {
            chat.messages.push(copy.clone());
            chat.preview = msg.preview_text();
            if target_chat == self.chatlist.selected_chat {
                self.conversation.conversation.push(copy);
            }
        }
        self.shell.notice = Some(Notice::info("Message forwarded.".to_owned()));
    }

    /// Applies the --media-hub QA hooks (state/mod.rs calls
    /// this from App::new): 1 opens the hub, 2 opens it in
    /// its search state, 3 in selection mode.
    pub(crate) fn apply_media_hub_args(&mut self, media_hub_state: u8) {
        self.panels.media_hub.open = media_hub_state > 0;
        self.panels.media_hub.searching = media_hub_state == 2;
        self.panels.media_hub.selecting = media_hub_state == 3;
    }

    /// The rail's gallery entry: the lower rail set's Media
    /// button, drawn directly above the avatar; it reports
    /// selected while the hub is open. The glyph is the
    /// official Material "image" glyph (U+E3F4).
    pub(crate) fn rail_media_entry(&mut self, ui: &mut egui::Ui, t: Tokens) -> bool {
        let media_label = crate::i18n::t("nav.media");
        crate::widgets::rail_button(
            ui,
            crate::icons::Icon::Image,
            &media_label,
            self.panels.media_hub.open,
            0,
            false,
            t,
        )
    }

    /// Opens the hub: in live mode every chat's archive is
    /// paged into the mirror first (full-history rule).
    pub(crate) fn open_media_hub(&mut self) {
        if self.session.live_mode {
            let ids: Vec<u64> = self.chatlist.chats.iter().map(|c| c.id).collect();
            for id in ids {
                self.page_chat_fully(id);
            }
        }
        self.panels.media_hub.open = true;
    }

    /// Closes the hub and resets its session states.
    pub(crate) fn close_media_hub(&mut self) {
        self.panels.media_hub.open = false;
        self.panels.media_hub.searching = false;
        self.panels.media_hub.query.clear();
        self.panels.media_hub.selecting = false;
        self.panels.media_hub.selected.clear();
    }

    /// Toggles one item's selection membership.
    pub(crate) fn media_hub_toggle_selected(&mut self, chat_id: u64, msg_id: u64) {
        let key = (chat_id, msg_id);
        if let Some(pos) = self.panels.media_hub.selected.iter().position(|k| *k == key) {
            self.panels.media_hub.selected.remove(pos);
        } else {
            self.panels.media_hub.selected.push(key);
        }
    }

    /// The message a hub item names, resolved in its own
    /// chat (open conversation or stored copy).
    fn media_hub_message(&self, chat_id: u64, msg_id: u64) -> Option<Message> {
        let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id)?;
        self.media_hub_source(chat).iter().find(|m| m.id == msg_id).cloned()
    }

    /// Stars or unstars one hub item in its own chat:
    /// `App::toggle_star_message` generalised from the
    /// selected chat to the item's chat. The selection
    /// bar's bulk star is `media_hub_star_selection`,
    /// which decides one target state for the selection
    /// as a whole before toggling any item.
    pub(crate) fn media_hub_toggle_star(&mut self, chat_id: u64, msg_id: u64) {
        let Some(msg) = self.media_hub_message(chat_id, msg_id) else {
            return;
        };
        let on = !msg.starred;
        if self.session.live.is_some() {
            if let (Some(jid), Some(pid)) =
                (self.live_jid(chat_id), self.session.protocol_ids.get(&msg_id).cloned())
            {
                let from_me = msg.sender.is_none();
                let sender_jid = if !from_me && jid.ends_with("@g.us") {
                    self.session.sender_jids.get(&msg_id).cloned()
                } else {
                    None
                };
                if !self.send_backend_outcome(backend::BackendCommand::StarMessage {
                    chat_jid: jid,
                    message_id: pid,
                    sender_jid,
                    from_me,
                    star: on,
                }) {
                    return;
                }
                self.conversation.pending_stars.entry(msg_id).or_insert(msg.starred);
            }
        }
        self.media_hub_set_starred(chat_id, msg_id, on);
        if self.session.live.is_some() {
            self.set_live_flag(chat_id, msg_id, store::FLAG_STARRED, on);
        }
    }

    /// The selection bar's star action: one target state
    /// for the whole selection, decided by majority. A
    /// majority starred unstars all; otherwise (majority
    /// unstarred, or an exact tie) all star, so a mixed
    /// selection always lands uniform, never re-mixed.
    pub(crate) fn media_hub_star_selection(&mut self) {
        let picked = self.panels.media_hub.selected.clone();
        let starred = picked
            .iter()
            .filter(|&&(c, m)| self.media_hub_message(c, m).is_some_and(|x| x.starred))
            .count();
        let on = starred * 2 <= picked.len();
        for (chat_id, msg_id) in picked {
            let is = self.media_hub_message(chat_id, msg_id).is_some_and(|m| m.starred);
            if is != on {
                self.media_hub_toggle_star(chat_id, msg_id);
            }
        }
    }

    /// Writes a star state into every local copy of a
    /// message: open conversation, stored chat copy,
    /// detached chat and live session mirror.
    fn media_hub_set_starred(&mut self, chat_id: u64, msg_id: u64, on: bool) {
        if chat_id == self.chatlist.selected_chat {
            if let Some(m) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            if let Some(m) = chat.messages.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(detached) = self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id)
        {
            if let Some(m) = detached.messages.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(msgs) = self.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in msgs.iter_mut() {
                if m.id == msg_id {
                    m.starred = on;
                }
            }
        }
    }

    /// Deletes one hub item for me, in its own chat:
    /// `App::delete_for_me` generalised from the selected
    /// chat to the item's chat.
    pub(crate) fn media_hub_delete_for_me(&mut self, chat_id: u64, msg_id: u64) {
        let msg = self.media_hub_message(chat_id, msg_id);
        if !self.session.live_mode {
            if chat_id == self.chatlist.selected_chat {
                self.conversation.conversation.retain(|m| m.id != msg_id);
            }
            if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.retain(|m| m.id != msg_id);
            }
            if let Some(detached) =
                self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id)
            {
                detached.messages.retain(|m| m.id != msg_id);
            }
            return;
        }
        let plumbing =
            self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned()).and_then(
                |jid| {
                    let proto = self.session.protocol_ids.get(&msg_id).cloned()?;
                    let from_me = msg.as_ref().is_some_and(|m| m.sender.is_none());
                    let sender_jid = if !from_me && jid.ends_with("@g.us") {
                        self.session.sender_jids.get(&msg_id).cloned()
                    } else {
                        None
                    };
                    let archived = self.session.live.as_ref().and_then(|s| {
                        let store = s.store.as_ref()?;
                        let rows = store.messages(&jid).ok()?;
                        rows.iter().find(|(m, _)| m.id == proto).map(|(m, f)| (m.clone(), *f))
                    });
                    let message_timestamp = archived.as_ref().map(|(m, _)| m.timestamp);
                    Some((jid, proto, sender_jid, from_me, message_timestamp, archived))
                },
            );
        if let Some((jid, proto, sender_jid, from_me, message_timestamp, archived)) = plumbing {
            if !self.send_backend_outcome(backend::BackendCommand::DeleteMessageForMe {
                chat_jid: jid.clone(),
                message_id: proto.clone(),
                sender_jid,
                from_me,
                delete_media: true,
                message_timestamp,
            }) {
                return;
            }
            if let Some((row, flags)) = archived {
                self.conversation
                    .pending_delete_for_me
                    .entry(msg_id)
                    .or_insert((chat_id, row, flags));
            }
            self.apply_message_deleted_for_me(chat_id, &jid, msg_id, &proto);
        }
    }

    /// Downloads one hub item's media, in its own chat:
    /// `App::download_media` with the item's chat naming
    /// the JID. View-once media is refused, as there.
    pub(crate) fn media_hub_download(&mut self, chat_id: u64, msg_id: u64) {
        if self.media_hub_message(chat_id, msg_id).is_some_and(|m| m.is_view_once()) {
            self.shell.notice = Some(Notice::info("View-once media cannot be saved.".to_owned()));
            return;
        }
        // The in-flight guard is keyed by the (chat, message)
        // pair: message ids are only unique within a chat, so
        // a download running for one chat's message must not
        // silently swallow a request for another chat's
        // message that happens to share the id. Entries whose
        // bare id has left the shared download set (the
        // backend answered, or the session ended) are stale
        // and fall away here.
        self.panels
            .media_hub
            .downloads_in_flight
            .retain(|&(_, id)| self.media.downloads.contains(&id));
        if self.panels.media_hub.downloads_in_flight.contains(&(chat_id, msg_id)) {
            return;
        }
        // The protocol id and document ref are resolved for
        // this item's own chat: the JID comes from the pair's
        // chat, and in a live session the message id itself
        // is derived from that chat's JID and the protocol id
        // (see `live::message_id`), so the bare-id lookups
        // below can only resolve to this chat's message.
        if let (Some(jid), Some(pid)) =
            (self.live_jid(chat_id), self.session.protocol_ids.get(&msg_id).cloned())
        {
            if self.send_backend_outcome(backend::BackendCommand::DownloadMedia {
                chat_jid: jid,
                message_id: pid,
                document_ref: self
                    .session
                    .live
                    .as_ref()
                    .and_then(|s| s.document_refs.get(&msg_id).cloned()),
            }) {
                self.media.downloads.insert(msg_id);
                self.panels.media_hub.downloads_in_flight.insert((chat_id, msg_id));
                self.shell.notice = Some(Notice::busy("Downloading…".to_owned()));
            }
        } else {
            self.shell.notice =
                Some(Notice::info("That media is not available in this session.".to_owned()));
        }
    }

    /// Opens a hub item: a photo in the selected chat opens
    /// the photo viewer; anything else opens the item's
    /// chat and locates the message in the stream. A link
    /// opens through the system opener.
    fn media_hub_open_item(&mut self, item: &HubItem) {
        if matches!(item.msg.kind, MessageKind::Image { .. })
            && !item.msg.is_view_once()
            && item.chat_id == self.chatlist.selected_chat
        {
            self.media.viewing_photo = Some(item.msg.id);
            self.close_media_hub();
            return;
        }
        self.close_media_hub();
        if item.chat_id != self.chatlist.selected_chat {
            self.select_chat_now(item.chat_id);
        }
        self.shell.conversation_open = true;
        self.conversation.scroll_to_message = Some(item.msg.id);
        self.conversation.highlight_message = Some(item.msg.id);
        self.conversation.highlight_started = None;
    }
}

/// The empty-state illustration's texture, decoded once
/// and cached in the context's temp data.
fn empty_illustration(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("media_hub_empty_illustration");
    ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let tex = crate::media::decode_photo(ctx, EMPTY_ILLUSTRATION_BYTES);
        if let Some(tex) = &tex {
            ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
        }
        tex
    })
}

/// The search field's rect inside the hub header. On wide
/// panels it keeps its place beside the title block (the
/// fixed 300pt offset); on narrow panels that offset would
/// eat the whole field, so the field instead starts at the
/// title block's own left edge and spans the header (the
/// search state replaces the title block, as in the native
/// hub). The right edge always leaves room for Cancel.
fn search_field_rect(header_rect: Rect, panel_w: f32) -> Rect {
    let left = if panel_w >= 640.0 {
        header_rect.left() + 300.0
    } else {
        header_rect.left() + 20.0
    };
    Rect::from_min_max(
        Pos2::new(left, header_rect.top() + 14.0),
        Pos2::new(header_rect.right() - 84.0, header_rect.bottom() - 14.0),
    )
}

/// The search field's inner rect, where the text edit
/// lives: the horizontal inset is clamped to the field's
/// own width, so the usable text width never goes negative
/// on a narrow field.
fn search_field_inner(field_rect: Rect) -> Rect {
    let inset_x = (field_rect.width() / 2.0).min(38.0).max(0.0);
    field_rect.shrink2(Vec2::new(inset_x, 6.0))
}

/// A plain text button in the hub header ("Cancel" in the
/// search and selection states).
fn header_text_button(ui: &mut egui::Ui, t: Tokens, label: &str) -> bool {
    let resp = ui
        .add(
            egui::Label::new(RichText::new(label).size(14.0).color(rgb(t.text_primary)))
                .sense(Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.clicked()
}

/// The select-mode toggle in the header: a rounded square
/// outline carrying the check glyph, composed from the
/// existing check icon (the bundled font subset carries
/// no check-box glyph; pending the icon audit).
fn select_toggle_button(ui: &mut egui::Ui, t: Tokens, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let painter = ui.painter();
    let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(17.0));
    painter.rect_stroke(
        box_rect,
        CornerRadius::same(4),
        Stroke::new(1.6_f32, rgb(t.text_primary)),
        egui::StrokeKind::Inside,
    );
    crate::icons::draw(
        painter,
        Icon::Check,
        rect.center(),
        13.0,
        rgb(t.text_primary),
        rgb(t.bg_panel),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip).clicked()
}

impl App {
    /// The media hub overlay: dim, the centred panel, its
    /// header, the active section's content, and the
    /// selection action bar when selecting.
    pub(crate) fn draw_media_hub(&mut self, ui: &mut egui::Ui) {
        if !self.panels.media_hub.open {
            return;
        }
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.panels.media_hub.searching {
                self.panels.media_hub.searching = false;
                self.panels.media_hub.query.clear();
            } else if self.panels.media_hub.selecting {
                self.panels.media_hub.selecting = false;
                self.panels.media_hub.selected.clear();
            } else {
                self.close_media_hub();
            }
            return;
        }
        let t = self.tokens();
        let screen = ctx.content_rect();
        // Dim layer: a click outside the panel closes.
        let mut close = false;
        egui::Area::new(egui::Id::unique("media_hub_dim"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(&ctx, |ui| {
                let resp = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, 0.0, crate::theme::modal_dim(1.0));
                if resp.clicked() {
                    close = true;
                }
            });
        if close {
            self.close_media_hub();
            return;
        }
        let panel_w = (screen.width() - 96.0).clamp(320.0, 1180.0);
        let panel_h = (screen.height() - 72.0).clamp(280.0, 760.0);
        let panel_rect = Rect::from_center_size(screen.center(), Vec2::new(panel_w, panel_h));
        let section = self.panels.media_hub.section;
        let searching = self.panels.media_hub.searching;
        let selecting = self.panels.media_hub.selecting;
        let items = self.media_hub_section_items(section);
        let mut actions = crate::profile::gallery::GalleryActions::default();
        let mut toggle_item: Option<(u64, u64)> = None;
        let mut open_item: Option<HubItem> = None;
        let mut bar_action: Option<&'static str> = None;
        let mut enter_search = false;
        let mut exit_search = false;
        let mut enter_select = false;
        let mut exit_select = false;
        let mut pick_section: Option<GallerySection> = None;
        egui::Area::new(egui::Id::unique("media_hub"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.painter().rect_filled(panel_rect, CornerRadius::same(12), rgb(t.bg_panel));
                let mut inner = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(panel_rect.shrink(0.0))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let ui = &mut inner;
                // Header: title block left, tabs centred,
                // actions right; search swaps in the field.
                let header_h = 64.0;
                let (header_rect, _) =
                    ui.allocate_exact_size(Vec2::new(panel_w, header_h), Sense::hover());
                let painter = ui.painter().clone();
                painter.text(
                    Pos2::new(header_rect.left() + 20.0, header_rect.top() + 22.0),
                    egui::Align2::LEFT_CENTER,
                    crate::i18n::t("profile.hub_title"),
                    crate::theme::semibold(15.0),
                    rgb(t.text_primary),
                );
                painter.text(
                    Pos2::new(header_rect.left() + 20.0, header_rect.top() + 44.0),
                    egui::Align2::LEFT_CENTER,
                    crate::i18n::t("profile.hub_subtitle"),
                    egui::FontId::proportional(12.5),
                    rgb(t.text_secondary),
                );
                if searching {
                    // The full-width rounded search field.
                    let field_rect = search_field_rect(header_rect, panel_w);
                    painter.rect_filled(field_rect, CornerRadius::same(18), rgb(t.bg_search));
                    painter.rect_stroke(
                        field_rect,
                        CornerRadius::same(18),
                        Stroke::new(1.0_f32, rgb(t.text_primary)),
                        egui::StrokeKind::Inside,
                    );
                    crate::icons::draw(
                        &painter,
                        Icon::Search,
                        Pos2::new(field_rect.left() + 20.0, field_rect.center().y),
                        crate::icons::SIZE_ROW,
                        rgb(t.text_secondary),
                        rgb(t.bg_search),
                    );
                    {
                        let mut field_ui = ui.new_child(
                            egui::UiBuilder::new().max_rect(search_field_inner(field_rect)),
                        );
                        let edit = egui::TextEdit::singleline(&mut self.panels.media_hub.query)
                            .hint_text(crate::i18n::t("profile.hub_search_hint"))
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY);
                        let resp = field_ui.add(edit);
                        // Entering search arms one focus
                        // request (applied below): the native
                        // hub focuses its field on entry.
                        let focus_id = egui::Id::unique("media_hub_search_focus");
                        if ui.ctx().data(|d| d.get_temp::<bool>(focus_id).unwrap_or(false)) {
                            resp.request_focus();
                            ui.ctx().data_mut(|d| d.remove_temp::<bool>(focus_id));
                        }
                    }
                    let cancel_rect = Rect::from_min_max(
                        Pos2::new(header_rect.right() - 76.0, header_rect.top()),
                        Pos2::new(header_rect.right() - 12.0, header_rect.bottom()),
                    );
                    let mut cancel_ui = ui.new_child(egui::UiBuilder::new().max_rect(cancel_rect));
                    cancel_ui.vertical_centered(|ui| {
                        ui.add_space(22.0);
                        if header_text_button(ui, t, &crate::i18n::t("common.cancel")) {
                            exit_search = true;
                        }
                    });
                } else {
                    // Centred underline tabs.
                    let tabs = [
                        (crate::i18n::t("profile.counts_media"), GallerySection::Media),
                        (crate::i18n::t("profile.counts_docs"), GallerySection::Docs),
                        (crate::i18n::t("profile.counts_links"), GallerySection::Links),
                    ];
                    let tab_w = 120.0;
                    let tabs_w = tab_w * tabs.len() as f32;
                    let tabs_left = header_rect.center().x - tabs_w / 2.0;
                    for (i, (label, sec)) in tabs.iter().enumerate() {
                        let cell = Rect::from_min_max(
                            Pos2::new(tabs_left + tab_w * i as f32, header_rect.top()),
                            Pos2::new(tabs_left + tab_w * (i as f32 + 1.0), header_rect.bottom()),
                        );
                        let resp = ui.interact(
                            cell,
                            ui.scope_id().with(("media_hub_tab", i)),
                            Sense::click(),
                        );
                        let active = section == *sec;
                        painter.text(
                            cell.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(14.5),
                            rgb(if active { t.text_primary } else { t.text_secondary }),
                        );
                        if active {
                            painter.hline(
                                cell.x_range(),
                                header_rect.bottom() - 1.0,
                                Stroke::new(2.0_f32, rgb(t.text_primary)),
                            );
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            pick_section = Some(*sec);
                        }
                    }
                    // Right header actions.
                    let mut actions_ui =
                        ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                            Pos2::new(header_rect.right() - 190.0, header_rect.top()),
                            Pos2::new(header_rect.right() - 12.0, header_rect.bottom()),
                        )));
                    actions_ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if selecting {
                                if header_text_button(ui, t, &crate::i18n::t("common.cancel")) {
                                    exit_select = true;
                                }
                            } else if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::X,
                                32.0,
                                &crate::i18n::t("common.close"),
                                None,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            if !selecting {
                                ui.add_space(SP_1);
                                if select_toggle_button(
                                    ui,
                                    t,
                                    &crate::i18n::t("profile.hub_select"),
                                ) {
                                    enter_select = true;
                                }
                            }
                            ui.add_space(SP_1);
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::Search,
                                32.0,
                                &crate::i18n::t("profile.hub_search_hint"),
                                None,
                            )
                            .clicked()
                            {
                                enter_search = true;
                            }
                        },
                    );
                }
                painter.hline(
                    header_rect.x_range(),
                    header_rect.bottom() - 0.5,
                    Stroke::new(1.0_f32, rgb(t.border)),
                );
                // Body.
                let bar_h = if selecting { 56.0 } else { 0.0 };
                let body_h = panel_h - header_h - bar_h;
                let mut body_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(
                            Pos2::new(panel_rect.left() + 20.0, panel_rect.top() + header_h + 12.0),
                            Vec2::new(panel_w - 40.0, body_h - 24.0),
                        ))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                self.media_hub_body(
                    &mut body_ui,
                    t,
                    section,
                    &items,
                    &mut actions,
                    &mut toggle_item,
                    &mut open_item,
                );
                // Selection action bar.
                if selecting {
                    let bar_rect = Rect::from_min_max(
                        Pos2::new(panel_rect.left(), panel_rect.bottom() - bar_h),
                        panel_rect.max,
                    );
                    painter.rect_filled(
                        bar_rect,
                        CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 },
                        rgb(t.bg_panel_alt),
                    );
                    let count = self.panels.media_hub.selected.len();
                    painter.text(
                        bar_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::tf("profile.hub_selected", "count", &count.to_string()),
                        egui::FontId::proportional(13.0),
                        rgb(if count == 0 { t.text_faint } else { t.text_secondary }),
                    );
                    {
                        let mut left_ui =
                            ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                                Pos2::new(bar_rect.left() + 12.0, bar_rect.top()),
                                Pos2::new(bar_rect.left() + 60.0, bar_rect.bottom()),
                            )));
                        left_ui.vertical_centered(|ui| {
                            ui.add_space(12.0);
                            ui.add_enabled_ui(count > 0, |ui| {
                                if crate::widgets::icon_button(
                                    ui,
                                    t,
                                    Icon::Delete,
                                    32.0,
                                    &crate::i18n::t("menu.delete_for_me"),
                                    None,
                                )
                                .clicked()
                                {
                                    bar_action = Some("delete");
                                }
                            });
                        });
                    }
                    let mut right_ui =
                        ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                            Pos2::new(bar_rect.right() - 160.0, bar_rect.top()),
                            Pos2::new(bar_rect.right() - 12.0, bar_rect.bottom()),
                        )));
                    right_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(count == 1, |ui| {
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::Forward,
                                32.0,
                                &crate::i18n::t("forward.title"),
                                None,
                            )
                            .clicked()
                            {
                                bar_action = Some("forward");
                            }
                        });
                        ui.add_space(SP_1);
                        ui.add_enabled_ui(count > 0, |ui| {
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::Download,
                                32.0,
                                &crate::i18n::t("profile.hub_download"),
                                None,
                            )
                            .clicked()
                            {
                                bar_action = Some("download");
                            }
                        });
                        ui.add_space(SP_1);
                        ui.add_enabled_ui(count > 0, |ui| {
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::Star,
                                32.0,
                                &crate::i18n::t("profile.hub_star"),
                                None,
                            )
                            .clicked()
                            {
                                bar_action = Some("star");
                            }
                        });
                    });
                }
            });
        // Apply the gathered intents after the draw.
        if close {
            self.close_media_hub();
            return;
        }
        if let Some(sec) = pick_section {
            self.panels.media_hub.section = sec;
        }
        if enter_search {
            self.panels.media_hub.searching = true;
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::unique("media_hub_search_focus"), true);
            });
        }
        if exit_search {
            self.panels.media_hub.searching = false;
            self.panels.media_hub.query.clear();
        }
        if enter_select {
            self.panels.media_hub.selecting = true;
        }
        if exit_select {
            self.panels.media_hub.selecting = false;
            self.panels.media_hub.selected.clear();
        }
        for id in actions.fetch_photos {
            self.ensure_photo_fetch(id);
        }
        for id in actions.fetch_stickers {
            self.ensure_sticker_fetch(id);
        }
        if let Some((chat_id, msg_id)) = toggle_item {
            self.media_hub_toggle_selected(chat_id, msg_id);
        }
        if let Some(item) = open_item {
            self.media_hub_open_item(&item);
            return;
        }
        match bar_action {
            Some("delete") => {
                let picked = std::mem::take(&mut self.panels.media_hub.selected);
                for (chat_id, msg_id) in picked {
                    self.media_hub_delete_for_me(chat_id, msg_id);
                }
                self.panels.media_hub.selecting = false;
            }
            Some("star") => self.media_hub_star_selection(),
            Some("download") => {
                let picked = self.panels.media_hub.selected.clone();
                for (chat_id, msg_id) in picked {
                    self.media_hub_download(chat_id, msg_id);
                }
            }
            Some("forward") => {
                if let Some(&(chat_id, msg_id)) = self.panels.media_hub.selected.first() {
                    if self.media_hub_message(chat_id, msg_id).is_some_and(|m| !m.is_view_once()) {
                        self.conversation.forward_from = Some(msg_id);
                        self.conversation.forward_source_chat = Some(chat_id);
                        self.panels.media_hub.selecting = false;
                        self.panels.media_hub.selected.clear();
                        self.close_media_hub();
                    }
                }
            }
            _ => {}
        }
    }

    /// The hub's body for one section: the empty state when
    /// the section has nothing, else the gallery's own rows.
    #[allow(clippy::too_many_arguments)]
    fn media_hub_body(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        section: GallerySection,
        items: &[HubItem],
        actions: &mut crate::profile::gallery::GalleryActions,
        toggle_item: &mut Option<(u64, u64)>,
        open_item: &mut Option<HubItem>,
    ) {
        if items.is_empty() {
            match section {
                GallerySection::Media => {
                    ui.add_space((ui.available_height() * 0.22).max(0.0));
                    ui.vertical_centered(|ui| {
                        if let Some(tex) = empty_illustration(ui.ctx()) {
                            let size = tex.size_vec2();
                            let display_w = 139.0;
                            let display =
                                Vec2::new(display_w, display_w * size.y / size.x.max(1.0));
                            ui.add(egui::Image::new((tex.id(), display)));
                        }
                        ui.add_space(SP_3);
                        ui.label(
                            RichText::new(crate::i18n::t("profile.hub_empty_title"))
                                .size(20.0)
                                .color(rgb(t.text_primary)),
                        );
                        ui.add_space(SP_1);
                        ui.label(
                            RichText::new(crate::i18n::t("profile.hub_empty_body"))
                                .size(13.0)
                                .color(rgb(t.text_secondary)),
                        );
                    });
                }
                GallerySection::Docs => crate::profile::gallery::native_empty_state(
                    ui,
                    t,
                    &crate::i18n::t("profile.hub_docs_empty"),
                    &crate::i18n::t("profile.hub_docs_empty_body"),
                ),
                GallerySection::Links => crate::profile::gallery::native_empty_state(
                    ui,
                    t,
                    &crate::i18n::t("profile.hub_links_empty"),
                    &crate::i18n::t("profile.hub_links_empty_body"),
                ),
            }
            return;
        }
        let selecting = self.panels.media_hub.selecting;
        crate::widgets::show_scroll_area(
            ui,
            "media_hub_body",
            egui::ScrollArea::vertical(),
            |ui| {
                match section {
                    GallerySection::Media => {
                        // The per-chat grid's cells at the
                        // dock's cell size, panel-fit columns.
                        let gap = 4.0;
                        let cell = 118.0;
                        let cols =
                            (((ui.available_width() + gap) / (cell + gap)).floor() as usize).max(1);
                        let ctx = ui.ctx().clone();
                        let demo_allowed = self.demo_fixtures_allowed();
                        for row in items.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for item in row {
                                    let mut cell_actions =
                                        crate::profile::gallery::GalleryActions::default();
                                    let out = ui.allocate_ui(Vec2::splat(cell), |ui| {
                                        crate::profile::gallery::media_cell(
                                            ui,
                                            t,
                                            &mut self.media,
                                            self.session.live.as_ref(),
                                            demo_allowed,
                                            &ctx,
                                            &item.msg,
                                            cell,
                                            &mut cell_actions,
                                        );
                                    });
                                    actions.fetch_photos.extend(cell_actions.fetch_photos);
                                    actions.fetch_stickers.extend(cell_actions.fetch_stickers);
                                    let clicked = cell_actions.view_photo.is_some()
                                        || cell_actions.locate.is_some();
                                    if selecting {
                                        // Selection marker disc at
                                        // the cell's top-left, filled
                                        // with a check when selected.
                                        let rect = out.response.rect;
                                        let centre =
                                            Pos2::new(rect.left() + 14.0, rect.top() + 14.0);
                                        let picked = self
                                            .panels
                                            .media_hub
                                            .selected
                                            .contains(&(item.chat_id, item.msg.id));
                                        if picked {
                                            ui.painter().circle_filled(centre, 10.0, rgb(t.accent));
                                            crate::icons::draw(
                                                ui.painter(),
                                                Icon::Check,
                                                centre,
                                                12.0,
                                                Color32::WHITE,
                                                rgb(t.accent),
                                            );
                                            ui.painter().rect_stroke(
                                                rect,
                                                CornerRadius::same(crate::theme::RADIUS_MICRO),
                                                Stroke::new(2.0_f32, rgb(t.accent)),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else {
                                            ui.painter().circle_filled(
                                                centre,
                                                10.0,
                                                Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                                            );
                                            ui.painter().circle_stroke(
                                                centre,
                                                10.0,
                                                Stroke::new(1.4_f32, Color32::WHITE),
                                            );
                                        }
                                        if clicked {
                                            *toggle_item = Some((item.chat_id, item.msg.id));
                                        }
                                    } else if clicked {
                                        *open_item = Some(item.clone());
                                    }
                                }
                            });
                            ui.add_space(gap);
                        }
                    }
                    GallerySection::Docs => {
                        let source: Vec<(u64, Message)> =
                            items.iter().map(|i| (i.chat_id, i.msg.clone())).collect();
                        let mut sec_actions = crate::profile::gallery::GalleryActions::default();
                        crate::profile::gallery::docs_section_keyed(
                            ui,
                            t,
                            &source,
                            &mut sec_actions,
                        );
                        if let Some(key) = sec_actions.locate_item {
                            if let Some(item) = hub_item_by_key(items, key) {
                                if selecting {
                                    *toggle_item = Some(key);
                                } else {
                                    *open_item = Some(item);
                                }
                            }
                        }
                    }
                    GallerySection::Links => {
                        let source: Vec<(u64, Message)> =
                            items.iter().map(|i| (i.chat_id, i.msg.clone())).collect();
                        let mut sec_actions = crate::profile::gallery::GalleryActions::default();
                        crate::profile::gallery::links_section_keyed(
                            ui,
                            t,
                            &source,
                            &mut sec_actions,
                            selecting,
                        );
                        // In selection mode a link click is a
                        // selection toggle, like the Media and
                        // Docs branches, never a browser open.
                        if selecting {
                            if let Some(key) = sec_actions.locate_item {
                                if hub_item_by_key(items, key).is_some() {
                                    *toggle_item = Some(key);
                                }
                            }
                        }
                    }
                }
            },
        );
    }
}

#[cfg(test)]
#[path = "media_hub_tests.rs"]
mod tests;

impl App {
    /// Applies the gallery clicks gathered during the dock
    /// draw (section 25): section switches, photo viewing,
    /// message location, display fetches, hub opening.
    pub(crate) fn apply_gallery_actions(
        &mut self,
        gallery_actions: super::gallery::GalleryActions,
    ) {
        if gallery_actions.open_media_hub {
            // The full open path, not just the flag: in live
            // mode it pages every chat's archive into the
            // mirror first, so the hub describes the archive
            // even when the gallery is the first entry point.
            self.open_media_hub();
        }
        if gallery_actions.back {
            self.panels.gallery_section = None;
        }
        if let Some(section) = gallery_actions.section {
            self.panels.gallery_section = Some(section);
        }
        if let Some(id) = gallery_actions.view_photo {
            self.media.viewing_photo = Some(id);
        }
        if let Some(id) = gallery_actions.locate {
            self.conversation.scroll_to_message = Some(id);
            self.conversation.highlight_message = Some(id);
            self.conversation.highlight_started = None;
        }
        for id in gallery_actions.fetch_photos {
            self.ensure_photo_fetch(id);
        }
        for id in gallery_actions.fetch_stickers {
            self.ensure_sticker_fetch(id);
        }
    }
}
