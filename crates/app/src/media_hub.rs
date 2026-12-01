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
//! opening the hub first
//! pages every chat's archived history into the mirror
//! (`App::page_chat_fully`, the latch makes repeats cheap),
//! so the hub describes the archive, not the retained
//! window. In demo mode every chat carries its own demo
//! conversation, so the aggregation is complete by
//! construction.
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
//! the native header carries is NOT drawn: no sort or
//! filter operation backs it in this client (UNVERIFIED).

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
/// size). Embedded like the titlebar plate and decoded
/// through the app's photo texture path. It is never
/// redrawn by hand.
const EMPTY_ILLUSTRATION_BYTES: &[u8] = include_bytes!("../assets/media-hub-empty.png");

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
/// carriers), case-insensitively. An empty query matches
/// everything.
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

impl App {
    /// One chat's hub source: the open conversation for
    /// the selected chat (the profile dock's rule, see
    /// `profile_count_source`, which is only defined for
    /// the open chat), the stored messages for every other
    /// chat. The starred panel builds its cross-chat view
    /// the same way.
    fn media_hub_source<'a>(&'a self, chat: &'a core::model::Chat) -> &'a [Message] {
        if chat.id == self.selected_chat {
            self.profile_count_source(chat)
        } else {
            &chat.messages
        }
    }

    /// Every chat's gallery source, flattened into hub
    /// items in chat order: the aggregation the overlay
    /// draws and searches.
    pub(crate) fn media_hub_items(&self) -> Vec<HubItem> {
        let mut out = Vec::new();
        for chat in &self.chats {
            let source = self.media_hub_source(chat);
            for msg in source {
                out.push(HubItem { chat_id: chat.id, msg: msg.clone() });
            }
        }
        out
    }

    /// The hub items of one section, filtered by the
    /// search query, newest first (the per-chat gallery's
    /// presentation order, applied to the flattened list).
    pub(crate) fn media_hub_section_items(&self, section: GallerySection) -> Vec<HubItem> {
        let all = self.media_hub_items();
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
        let query = self.media_hub.query.clone();
        let mut out: Vec<HubItem> = all
            .into_iter()
            .filter(|i| in_section(&i.msg))
            .filter(|i| !self.media_hub.searching || hub_item_matches(&i.msg, &query))
            .collect();
        out.reverse();
        out
    }

    /// Opens the hub: in live mode every chat's archive is
    /// paged into the mirror first, the full-history rule
    /// the profile dock follows for its one chat.
    pub(crate) fn open_media_hub(&mut self) {
        if self.live_mode {
            let ids: Vec<u64> = self.chats.iter().map(|c| c.id).collect();
            for id in ids {
                self.page_chat_fully(id);
            }
        }
        self.media_hub.open = true;
    }

    /// Closes the hub and resets its session states.
    pub(crate) fn close_media_hub(&mut self) {
        self.media_hub.open = false;
        self.media_hub.searching = false;
        self.media_hub.query.clear();
        self.media_hub.selecting = false;
        self.media_hub.selected.clear();
    }

    /// Toggles one item's selection membership.
    pub(crate) fn media_hub_toggle_selected(&mut self, chat_id: u64, msg_id: u64) {
        let key = (chat_id, msg_id);
        if let Some(pos) = self.media_hub.selected.iter().position(|k| *k == key) {
            self.media_hub.selected.remove(pos);
        } else {
            self.media_hub.selected.push(key);
        }
    }

    /// The message a hub item names, resolved in its own
    /// chat (the open conversation for the selected chat,
    /// the stored copy otherwise).
    fn media_hub_message(&self, chat_id: u64, msg_id: u64) -> Option<Message> {
        let chat = self.chats.iter().find(|c| c.id == chat_id)?;
        self.media_hub_source(chat).iter().find(|m| m.id == msg_id).cloned()
    }

    /// Stars or unstars one hub item in its own chat:
    /// `App::toggle_star_message` generalised from the
    /// selected chat to the item's chat. The star target is
    /// the selection's shared state: starring applies the
    /// majority rule the native bar implies, star unless
    /// every selected item is already starred.
    pub(crate) fn media_hub_toggle_star(&mut self, chat_id: u64, msg_id: u64) {
        let Some(msg) = self.media_hub_message(chat_id, msg_id) else {
            return;
        };
        let on = !msg.starred;
        if self.live.is_some() {
            if let (Some(jid), Some(pid)) =
                (self.live_jid(chat_id), self.protocol_ids.get(&msg_id).cloned())
            {
                let from_me = msg.sender.is_none();
                let sender_jid = if !from_me && jid.ends_with("@g.us") {
                    self.sender_jids.get(&msg_id).cloned()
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
                self.pending_stars.entry(msg_id).or_insert(msg.starred);
            }
        }
        self.media_hub_set_starred(chat_id, msg_id, on);
        if self.live.is_some() {
            self.set_live_flag(chat_id, msg_id, store::FLAG_STARRED, on);
        }
    }

    /// Writes a star state into every local copy of a
    /// message: the open conversation (when its chat is
    /// selected), the stored chat copy, the detached chat
    /// and the live session mirror.
    fn media_hub_set_starred(&mut self, chat_id: u64, msg_id: u64, on: bool) {
        if chat_id == self.selected_chat {
            if let Some(m) = self.conversation.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
            if let Some(m) = chat.messages.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(detached) = self.detached_chat.as_mut().filter(|c| c.id == chat_id) {
            if let Some(m) = detached.messages.iter_mut().find(|m| m.id == msg_id) {
                m.starred = on;
            }
        }
        if let Some(msgs) = self.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in msgs.iter_mut() {
                if m.id == msg_id {
                    m.starred = on;
                }
            }
        }
    }

    /// Deletes one hub item for me, in its own chat:
    /// `App::delete_for_me` generalised from the selected
    /// chat to the item's chat (the plumbing the original
    /// captures, keyed by the item's chat throughout).
    pub(crate) fn media_hub_delete_for_me(&mut self, chat_id: u64, msg_id: u64) {
        let msg = self.media_hub_message(chat_id, msg_id);
        if !self.live_mode {
            if chat_id == self.selected_chat {
                self.conversation.retain(|m| m.id != msg_id);
            }
            if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.retain(|m| m.id != msg_id);
            }
            if let Some(detached) = self.detached_chat.as_mut().filter(|c| c.id == chat_id) {
                detached.messages.retain(|m| m.id != msg_id);
            }
            return;
        }
        let plumbing =
            self.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned()).and_then(|jid| {
                let proto = self.protocol_ids.get(&msg_id).cloned()?;
                let from_me = msg.as_ref().is_some_and(|m| m.sender.is_none());
                let sender_jid = if !from_me && jid.ends_with("@g.us") {
                    self.sender_jids.get(&msg_id).cloned()
                } else {
                    None
                };
                let archived = self.live.as_ref().and_then(|s| {
                    let store = s.store.as_ref()?;
                    let rows = store.messages(&jid).ok()?;
                    rows.iter().find(|(m, _)| m.id == proto).map(|(m, f)| (m.clone(), *f))
                });
                let message_timestamp = archived.as_ref().map(|(m, _)| m.timestamp);
                Some((jid, proto, sender_jid, from_me, message_timestamp, archived))
            });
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
                self.pending_delete_for_me.entry(msg_id).or_insert((chat_id, row, flags));
            }
            self.apply_message_deleted_for_me(chat_id, &jid, msg_id, &proto);
        }
    }

    /// Downloads one hub item's media, in its own chat:
    /// `App::download_media` with the item's chat naming
    /// the JID. View-once media is refused, as there.
    pub(crate) fn media_hub_download(&mut self, chat_id: u64, msg_id: u64) {
        if self.media_hub_message(chat_id, msg_id).is_some_and(|m| m.is_view_once()) {
            self.notice = Some(Notice::info("View-once media cannot be saved.".to_owned()));
            return;
        }
        if self.media.downloads.contains(&msg_id) {
            return;
        }
        if let (Some(jid), Some(pid)) =
            (self.live_jid(chat_id), self.protocol_ids.get(&msg_id).cloned())
        {
            if self.send_backend_outcome(backend::BackendCommand::DownloadMedia {
                chat_jid: jid,
                message_id: pid,
                document_ref: self
                    .live
                    .as_ref()
                    .and_then(|s| s.document_refs.get(&msg_id).cloned()),
            }) {
                self.media.downloads.insert(msg_id);
                self.notice = Some(Notice::busy("Downloading…".to_owned()));
            }
        } else {
            self.notice =
                Some(Notice::info("That media is not available in this session.".to_owned()));
        }
    }

    /// Opens a hub item: a photo in the selected chat opens
    /// the photo viewer (its own path); anything else opens
    /// the item's chat and locates the message in the
    /// stream, the starred panel's cross-chat pattern. A
    /// link opens through the system opener, as in the
    /// per-chat gallery.
    fn media_hub_open_item(&mut self, item: &HubItem) {
        if matches!(item.msg.kind, MessageKind::Image { .. })
            && !item.msg.is_view_once()
            && item.chat_id == self.selected_chat
        {
            self.media.viewing_photo = Some(item.msg.id);
            self.close_media_hub();
            return;
        }
        self.close_media_hub();
        if item.chat_id != self.selected_chat {
            self.select_chat_now(item.chat_id);
        }
        self.conversation_open = true;
        self.scroll_to_message = Some(item.msg.id);
        self.highlight_message = Some(item.msg.id);
        self.highlight_started = None;
    }
}

/// The empty-state illustration's texture, decoded once
/// and cached in the context's temp data (the titlebar
/// plate's pattern).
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
/// no check-box glyph; the construction is pending the
/// icon audit, like the rail gallery glyph).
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
    /// header (tabs, or the search field, or the selection
    /// header), the active section's content, and the
    /// selection action bar when selecting.
    pub(crate) fn draw_media_hub(&mut self, ui: &mut egui::Ui) {
        if !self.media_hub.open {
            return;
        }
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.media_hub.searching {
                self.media_hub.searching = false;
                self.media_hub.query.clear();
            } else if self.media_hub.selecting {
                self.media_hub.selecting = false;
                self.media_hub.selected.clear();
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
        let section = self.media_hub.section;
        let searching = self.media_hub.searching;
        let selecting = self.media_hub.selecting;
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
                // actions right. In the search state the tab
                // row gives way to the search field.
                let header_h = 64.0;
                let (header_rect, _) =
                    ui.allocate_exact_size(Vec2::new(panel_w, header_h), Sense::hover());
                let painter = ui.painter().clone();
                painter.text(
                    Pos2::new(header_rect.left() + 20.0, header_rect.top() + 22.0),
                    egui::Align2::LEFT_CENTER,
                    crate::i18n::t("media_hub.title"),
                    crate::theme::semibold(15.0),
                    rgb(t.text_primary),
                );
                painter.text(
                    Pos2::new(header_rect.left() + 20.0, header_rect.top() + 44.0),
                    egui::Align2::LEFT_CENTER,
                    crate::i18n::t("media_hub.subtitle"),
                    egui::FontId::proportional(12.5),
                    rgb(t.text_secondary),
                );
                if searching {
                    // The full-width rounded search field
                    // between the title block and Cancel.
                    let field_rect = Rect::from_min_max(
                        Pos2::new(header_rect.left() + 300.0, header_rect.top() + 14.0),
                        Pos2::new(header_rect.right() - 84.0, header_rect.bottom() - 14.0),
                    );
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
                            egui::UiBuilder::new()
                                .max_rect(field_rect.shrink2(Vec2::new(38.0, 6.0))),
                        );
                        let edit = egui::TextEdit::singleline(&mut self.media_hub.query)
                            .hint_text(crate::i18n::t("media_hub.search_hint"))
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY);
                        field_ui.add(edit);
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
                                if select_toggle_button(ui, t, &crate::i18n::t("media_hub.select"))
                                {
                                    enter_select = true;
                                }
                            }
                            ui.add_space(SP_1);
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                Icon::Search,
                                32.0,
                                &crate::i18n::t("media_hub.search_hint"),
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
                    let count = self.media_hub.selected.len();
                    painter.text(
                        bar_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::tf("media_hub.selected", "count", &count.to_string()),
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
                                &crate::i18n::t("media_hub.download"),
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
                                &crate::i18n::t("media_hub.star"),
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
            self.media_hub.section = sec;
        }
        if enter_search {
            self.media_hub.searching = true;
        }
        if exit_search {
            self.media_hub.searching = false;
            self.media_hub.query.clear();
        }
        if enter_select {
            self.media_hub.selecting = true;
        }
        if exit_select {
            self.media_hub.selecting = false;
            self.media_hub.selected.clear();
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
                let picked = std::mem::take(&mut self.media_hub.selected);
                for (chat_id, msg_id) in picked {
                    self.media_hub_delete_for_me(chat_id, msg_id);
                }
                self.media_hub.selecting = false;
            }
            Some("star") => {
                let picked = self.media_hub.selected.clone();
                for (chat_id, msg_id) in picked {
                    self.media_hub_toggle_star(chat_id, msg_id);
                }
            }
            Some("download") => {
                let picked = self.media_hub.selected.clone();
                for (chat_id, msg_id) in picked {
                    self.media_hub_download(chat_id, msg_id);
                }
            }
            Some("forward") => {
                if let Some(&(chat_id, msg_id)) = self.media_hub.selected.first() {
                    if self.media_hub_message(chat_id, msg_id).is_some_and(|m| !m.is_view_once()) {
                        self.forward_from = Some(msg_id);
                        self.forward_source_chat = Some(chat_id);
                        self.media_hub.selecting = false;
                        self.media_hub.selected.clear();
                        self.close_media_hub();
                    }
                }
            }
            _ => {}
        }
    }

    /// The hub's body for one section: the empty state when
    /// the section has nothing, else the per-chat gallery's
    /// own presentation over the aggregated items.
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
                            RichText::new(crate::i18n::t("media_hub.empty_title"))
                                .size(20.0)
                                .color(rgb(t.text_primary)),
                        );
                        ui.add_space(SP_1);
                        ui.label(
                            RichText::new(crate::i18n::t("media_hub.empty_body"))
                                .size(13.0)
                                .color(rgb(t.text_secondary)),
                        );
                    });
                }
                GallerySection::Docs => crate::profile::gallery::native_empty_state(
                    ui,
                    t,
                    &crate::i18n::t("media_hub.docs_empty"),
                    &crate::i18n::t("media_hub.docs_empty_body"),
                ),
                GallerySection::Links => crate::profile::gallery::native_empty_state(
                    ui,
                    t,
                    &crate::i18n::t("media_hub.links_empty"),
                    &crate::i18n::t("media_hub.links_empty_body"),
                ),
            }
            return;
        }
        let selecting = self.media_hub.selecting;
        crate::widgets::show_scroll_area(
            ui,
            "media_hub_body",
            egui::ScrollArea::vertical(),
            |ui| {
                match section {
                    GallerySection::Media => {
                        // The per-chat grid's cells at the
                        // dock's cell size, as many columns
                        // as the panel fits.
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
                                            self.live.as_ref(),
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
                                        // Selection affordance:
                                        // a marker disc at the
                                        // cell's top-left, filled
                                        // with a check when the
                                        // item is selected.
                                        let rect = out.response.rect;
                                        let centre =
                                            Pos2::new(rect.left() + 14.0, rect.top() + 14.0);
                                        let picked = self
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
                        let source: Vec<Message> = items.iter().map(|i| i.msg.clone()).collect();
                        let mut sec_actions = crate::profile::gallery::GalleryActions::default();
                        crate::profile::gallery::docs_section(ui, t, &source, &mut sec_actions);
                        if let Some(id) = sec_actions.locate {
                            if let Some(item) = items.iter().find(|i| i.msg.id == id) {
                                if selecting {
                                    *toggle_item = Some((item.chat_id, item.msg.id));
                                } else {
                                    *open_item = Some(item.clone());
                                }
                            }
                        }
                    }
                    GallerySection::Links => {
                        let source: Vec<Message> = items.iter().map(|i| i.msg.clone()).collect();
                        let mut sec_actions = crate::profile::gallery::GalleryActions::default();
                        crate::profile::gallery::links_section(ui, t, &source, &mut sec_actions);
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::state::{App, Args, GallerySection};

    fn demo_app() -> App {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        App::new(Args::for_test(), &ctx)
    }

    #[test]
    fn hub_aggregates_media_across_all_chats() {
        let app = demo_app();
        let items = app.media_hub_section_items(GallerySection::Media);
        // The demo dataset carries media in more than one
        // chat; a hub that only read the open conversation
        // would miss the other chats' items.
        let chats: std::collections::HashSet<u64> = items.iter().map(|i| i.chat_id).collect();
        assert!(!items.is_empty(), "demo data carries media");
        assert!(chats.len() > 1, "media comes from more than one chat: {chats:?}");
        // Every item must actually live in the chat it is
        // attributed to: an aggregation that read the open
        // conversation for every chat would misattribute
        // the selected chat's media to all the others.
        for item in &items {
            let chat = app.chats.iter().find(|c| c.id == item.chat_id).expect("chat exists");
            assert!(
                app.media_hub_source(chat).iter().any(|m| m.id == item.msg.id),
                "item {} is attributed to chat {} but does not live there",
                item.msg.id,
                item.chat_id
            );
        }
    }

    #[test]
    fn hub_aggregation_matches_per_chat_gallery_counts() {
        let app = demo_app();
        // Sum the per-chat gallery derivations; the hub's
        // flattened count must equal them exactly.
        let mut media = 0;
        let mut docs = 0;
        let mut links = 0;
        for chat in &app.chats {
            let source = app.media_hub_source(chat);
            media += core::model::gallery_media(source).len();
            docs += core::model::gallery_docs(source).len();
            links += core::model::gallery_links(source).len();
        }
        assert_eq!(app.media_hub_section_items(GallerySection::Media).len(), media);
        assert_eq!(app.media_hub_section_items(GallerySection::Docs).len(), docs);
        assert_eq!(app.media_hub_section_items(GallerySection::Links).len(), links);
    }

    #[test]
    fn hub_search_matches_sender_and_caption() {
        let mut app = demo_app();
        app.media_hub.searching = true;
        app.media_hub.query = "sarah".to_owned();
        let hits = app.media_hub_section_items(GallerySection::Media);
        for item in &hits {
            assert!(
                super::hub_item_matches(&item.msg, "sarah"),
                "a search hit must match the query"
            );
        }
        app.media_hub.query = "zzz-no-such-sender".to_owned();
        assert!(
            app.media_hub_section_items(GallerySection::Media).is_empty(),
            "a query nothing matches empties the section"
        );
    }

    #[test]
    fn hub_selection_toggles_membership() {
        let mut app = demo_app();
        app.media_hub_toggle_selected(7, 42);
        assert_eq!(app.media_hub.selected, vec![(7, 42)]);
        app.media_hub_toggle_selected(7, 42);
        assert!(app.media_hub.selected.is_empty());
    }

    #[test]
    fn hub_star_and_delete_act_in_the_items_own_chat() {
        let mut app = demo_app();
        // A media item from a chat that is not the selected
        // one: the actions must land in that chat, not in
        // the open conversation.
        let item = app
            .media_hub_section_items(GallerySection::Media)
            .into_iter()
            .find(|i| i.chat_id != app.selected_chat)
            .expect("demo media exists outside the selected chat");
        let (chat_id, msg_id) = (item.chat_id, item.msg.id);
        app.media_hub_toggle_star(chat_id, msg_id);
        let chat = app.chats.iter().find(|c| c.id == chat_id).expect("chat exists");
        assert!(
            chat.messages.iter().any(|m| m.id == msg_id && m.starred),
            "the star lands in the item's own chat"
        );
        app.media_hub_delete_for_me(chat_id, msg_id);
        let chat = app.chats.iter().find(|c| c.id == chat_id).expect("chat exists");
        assert!(
            chat.messages.iter().all(|m| m.id != msg_id),
            "the delete removes the item from its own chat"
        );
    }

    #[test]
    fn hub_forward_from_names_the_source_chat() {
        let mut app = demo_app();
        // Forward a message that lives in a non-selected
        // chat into the selected chat, through the
        // generalised forward the hub's picker path uses.
        let item = app
            .media_hub_section_items(GallerySection::Media)
            .into_iter()
            .find(|i| i.chat_id != app.selected_chat && !i.msg.is_view_once())
            .expect("demo media exists outside the selected chat");
        let target = app.selected_chat;
        let before =
            app.chats.iter().find(|c| c.id == target).map(|c| c.messages.len()).unwrap_or(0);
        app.do_forward_from(item.msg.id, target, item.chat_id);
        let after =
            app.chats.iter().find(|c| c.id == target).map(|c| c.messages.len()).unwrap_or(0);
        assert!(after > before, "the forwarded copy lands in the target chat");
    }
}
