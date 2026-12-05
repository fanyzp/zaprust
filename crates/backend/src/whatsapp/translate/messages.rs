//! Message translation: library messages and history payloads
//! become `LiveMessage`s, and the classification of every kind.

use whatsapp_rust::prelude::*;

use crate::{
    BackendEvent, EventSink, LiveChat, LiveChatKind, LiveMessage, LiveMessageKind, LiveNoticeKind,
    LivePreview,
};

use super::*;

/// Handles message types that map to dedicated backend events
/// (reactions, edits, revokes) instead of message upserts. Returns
/// true when the message was fully handled.
pub(in super::super) fn translate_special(
    ctx: &MessageContext,
    sink: &EventSink,
    book: &IdentityBook,
    bot_replies: &std::sync::Mutex<BotReplyTracker>,
) -> bool {
    let source = &ctx.info.source;
    let chat_jid = source.chat.to_string();
    let actor = {
        let push = ctx.info.push_name.trim();
        if source.is_from_me {
            "Me".to_owned()
        } else {
            book.sender_label(&source.sender.to_string(), push)
        }
    };
    let msg = &ctx.message;
    {
        // Non-content payloads: sender-key distribution
        // and limit-sharing records are protocol housekeeping,
        // not chat content. When one of them is the message's
        // ONLY payload (no text, media, contact, location, poll
        // or interactive field rides along), consume it here so
        // it can never surface as a fake "Message" bubble, the
        // same treatment protocolMessage's non-content types
        // get below. Reachability through the library's own
        // dispatch is unverified; the arm is harmless if the
        // library consumes them first.
        let base = msg.get_base_message();
        let non_content = base.sender_key_distribution_message.as_option().is_some()
            || base.limit_sharing_message.as_option().is_some();
        let has_content = base.conversation.as_deref().is_some_and(|c| !c.is_empty())
            || base.extended_text_message.as_option().is_some()
            || base.image_message.as_option().is_some()
            || base.video_message.as_option().is_some()
            || base.ptv_message.as_option().is_some()
            || base.audio_message.as_option().is_some()
            || base.document_message.as_option().is_some()
            || base.document_with_caption_message.as_option().is_some()
            || base.sticker_message.as_option().is_some()
            || base.lottie_sticker_message.as_option().is_some()
            || base.contact_message.as_option().is_some()
            || base.contacts_array_message.as_option().is_some()
            || base.location_message.as_option().is_some()
            || base.live_location_message.as_option().is_some()
            || base.poll_creation_message.as_option().is_some()
            || base.interactive_message.as_option().is_some()
            || base.list_message.as_option().is_some()
            || base.event_message.as_option().is_some()
            || base.group_invite_message.as_option().is_some()
            || base.product_message.as_option().is_some()
            || base.order_message.as_option().is_some();
        if non_content && !has_content {
            return true;
        }
    }
    if let Some(pin) = msg.pin_in_chat_message.as_option() {
        // The pin state change is an event, not the message:
        // emit it, then let the message itself translate too,
        // so its classifier arm renders the "Pinned a message"
        // system line in the stream.
        if let Some(target_id) = pin.key.as_option().and_then(|k| k.id.as_deref()) {
            sink.emit(BackendEvent::MessagePinChanged {
                chat_jid: chat_jid.clone(),
                message_id: target_id.to_owned(),
                pinned: !matches!(
                    pin.r#type,
                    Some(
                        whatsapp_rust::prelude::wa::message::pin_in_chat_message::Type::UnpinForAll
                    )
                ),
            });
        }
    }
    if let Some(reaction) = msg.reaction_message.as_option() {
        if let Some(key) = reaction.key.as_option() {
            if let Some(target_id) = key.id.as_deref() {
                sink.emit(BackendEvent::ReactionUpdate {
                    chat_jid,
                    message_id: target_id.to_owned(),
                    actor,
                    emoji: reaction.text.clone().unwrap_or_default(),
                });
                return true;
            }
        }
    }
    if let Some(protocol) = msg.protocol_message.as_option() {
        use whatsapp_rust::prelude::wa::message::protocol_message::Type;
        let target_id =
            protocol.key.as_option().and_then(|k| k.id.as_deref()).map(ToOwned::to_owned);
        // A Meta AI reply is not an edit of a chat message: it
        // is the bot's streamed answer, delivered as a sequence
        // of MESSAGE_EDIT protocol payloads whose edited message
        // carries an AI rich response (the first chunk creates
        // the answer; later chunks replace its text as it
        // grows). It files as an ordinary message upsert under
        // the answer's own ID, so the bubble grows in place and
        // never wears the edited marker a person's edit earns.
        // A chunk carrying no text parts yet files nothing, but
        // is still consumed here: the generic edit arm below
        // would report it as an edit of the prompt with an
        // empty body. Its creation still registers in the
        // filing book, so the text edit that follows it
        // files instead of being refused as an unknown
        // target (see `bot_reply_should_file`).
        if chat_jid.ends_with("@bot") {
            if let Some(edited) = bot_reply_payload(protocol) {
                // The filing book is held across the
                // accept and the upsert: two chunks of
                // one answer filing together must not
                // both pass the newness check against
                // the same newest timestamp.
                let mut replies =
                    bot_replies.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                emit_bot_reply(ctx, sink, book, &chat_jid, structured_text(edited), &mut replies);
                return true;
            }
        }
        match protocol.r#type {
            Some(Type::EPHEMERAL_SETTING) => {
                // A disappearing-messages change in a direct chat
                // (ours from another device, or the contact's):
                // surface it as state, never as a chat message.
                sink.emit(BackendEvent::DisappearingChanged {
                    chat_jid,
                    duration_secs: protocol.ephemeral_expiration.unwrap_or(0),
                });
                return true;
            }
            Some(Type::REVOKE) => {
                if let Some(target_id) = target_id {
                    sink.emit(BackendEvent::MessageRevoked { chat_jid, message_id: target_id });
                    return true;
                }
            }
            Some(Type::MESSAGE_EDIT) => {
                if let (Some(target_id), Some(edited)) =
                    (target_id, protocol.edited_message.as_option())
                {
                    // An edited event carries a fresh event
                    // payload, not text: it reports as an event
                    // edit with the whole new field set (a
                    // cancellation is this same shape with the
                    // canceled flag set).
                    if let Some(event) = edited.event_message.as_option() {
                        sink.emit(event_fields(event).into_edited(chat_jid, target_id));
                        return true;
                    }
                    sink.emit(BackendEvent::MessageEdited {
                        chat_jid,
                        message_id: target_id,
                        new_body: edited.text_content().unwrap_or_default().to_owned(),
                    });
                    return true;
                }
            }
            Some(Type::GROUP_MEMBER_LABEL_CHANGE) => {
                // A member set or cleared their label in this
                // group: state, never a bubble. The
                // label rides the protocol payload; an empty
                // one is a clear.
                let label = protocol
                    .member_label
                    .as_option()
                    .and_then(|member_label| member_label.label.clone())
                    .filter(|label| !label.trim().is_empty());
                sink.emit(BackendEvent::MemberLabelChanged {
                    chat_jid,
                    member_jid: source.sender.to_string(),
                    label,
                });
                return true;
            }
            // Any other protocol message (history sync
            // notifications the library consumes itself, peer
            // data operations, group settings records) is not
            // chat content: it is handled here so it can never
            // surface as a message bubble.
            Some(_) => return true,
            None => {}
        }
    }
    if let Some(keep) = msg.keep_in_chat_message.as_option() {
        // A keep (or un-keep) of a disappearing message, made
        // from any device: it is an add-on about another
        // message, never a bubble of its own. The library
        // dispatches no event for it, so the state crosses here.
        if let Some(target_id) =
            keep.key.as_option().and_then(|k| k.id.as_deref()).map(ToOwned::to_owned)
        {
            sink.emit(BackendEvent::MessageKept {
                chat_jid,
                message_id: target_id,
                kept: keep.keep_type == Some(whatsapp_rust::prelude::wa::KeepType::KeepForAll),
            });
            return true;
        }
    }
    false
}

/// The edited payload of a bot-reply chunk: the message a
/// MESSAGE_EDIT protocol payload carries, when what it
/// carries is an AI rich response. Every other protocol
/// payload yields `None`, so the caller falls through to the
/// generic protocol arms.
pub(super) fn bot_reply_payload(protocol: &wa::message::ProtocolMessage) -> Option<&wa::Message> {
    if protocol.r#type != Some(wa::message::protocol_message::Type::MESSAGE_EDIT) {
        return None;
    }
    let edited = protocol.edited_message.as_option()?;
    edited.get_base_message().rich_response_message.as_option().is_some().then_some(edited)
}

/// The ID a streamed bot-reply chunk files under: the
/// stream's edit target once the chunks name one, the chunk's
/// own stanza ID before that, because the first chunk is the
/// answer's creation, not an edit of anything.
pub(super) fn bot_reply_id<'a>(edit_target_id: Option<&'a str>, chunk_id: &'a str) -> &'a str {
    edit_target_id.unwrap_or(chunk_id)
}

/// Shared bot-reply filing state for one session (see
/// [`BotReplyTracker`]), behind the same mutex discipline
/// as the session's other shared books. Crate-visible: the
/// session owns the book and hands it to the translate
/// pump, which lives in a sibling module.
pub(crate) type BotReplies = std::sync::Arc<std::sync::Mutex<BotReplyTracker>>;

/// A fresh, empty filing book for one session.
pub(crate) fn new_bot_replies() -> BotReplies {
    std::sync::Arc::new(std::sync::Mutex::new(BotReplyTracker::default()))
}

/// The newest bot-reply chunk filed per streamed answer,
/// keyed by the chat and the answer's own ID. A streamed
/// Meta AI reply files every chunk as an upsert under the
/// same ID with the chunk's text as the whole body, so a
/// chunk that arrives after a newer one for the same
/// answer would otherwise overwrite the transcript and
/// the archive with its older body. The map's keys are
/// also the record of which answer IDs this session
/// created as bot replies: a chunk whose edit target
/// names an ID no chunk created here never files under
/// that message's ID. Entries are evicted oldest-first
/// past the cap, so a long session cannot grow the book
/// without bound; a stream whose creation was evicted
/// files nothing more, and its answer keeps the text its
/// last filed chunk left. A backend restart is the same
/// loss all at once: the new run starts with an empty
/// book, so a continuation chunk for an answer filed
/// before the restart is refused as an unknown edit
/// target. That is the accepted tradeoff of keeping the
/// book in memory, not a new invariant: rehydrating it
/// would need the app to seed the backend's book from
/// the transcript on every (re)connect, a channel this
/// session does not have.
#[derive(Default)]
pub(crate) struct BotReplyTracker {
    newest: std::collections::HashMap<(String, String), i64>,
    order: std::collections::VecDeque<(String, String)>,
}

/// Answers this session holds filing state for at once.
const BOT_REPLY_TRACKED_STREAMS: usize = 1000;

impl BotReplyTracker {
    /// Whether this chunk may file, recording it when it
    /// may: a chunk creating an answer always may (its own
    /// stanza ID is the answer's ID); a chunk editing one
    /// may only when this session already filed that
    /// answer as a bot reply, and only when its timestamp
    /// is not older than the newest chunk already filed
    /// for it (an equal timestamp files again: two chunks
    /// in one second are both the stream's current text).
    /// A refused chunk files nothing, so the transcript
    /// keeps the newer body.
    pub(super) fn accept(
        &mut self,
        chat_jid: &str,
        reply_id: &str,
        is_edit: bool,
        timestamp: i64,
    ) -> bool {
        let key = (chat_jid.to_owned(), reply_id.to_owned());
        match self.newest.get(&key) {
            Some(newest) => {
                if timestamp < *newest {
                    return false;
                }
                self.newest.insert(key, timestamp);
                true
            }
            None => {
                if is_edit {
                    return false;
                }
                if self.newest.len() >= BOT_REPLY_TRACKED_STREAMS {
                    if let Some(oldest) = self.order.pop_front() {
                        self.newest.remove(&oldest);
                    }
                }
                self.order.push_back(key.clone());
                self.newest.insert(key, timestamp);
                true
            }
        }
    }
}

/// Whether one bot-reply chunk files, registering it
/// first: a creation registers even when it carries no
/// text yet, so the text edit that follows it files
/// instead of being refused as an unknown target; an edit
/// files only for a stream this session already created,
/// and only when it carries text. Returns true when the
/// caller should file the chunk's text as an upsert.
pub(super) fn bot_reply_should_file(
    tracker: &mut BotReplyTracker,
    chat_jid: &str,
    edit_target: Option<&str>,
    chunk_id: &str,
    timestamp: i64,
    has_text: bool,
) -> bool {
    let reply_id = bot_reply_id(edit_target, chunk_id);
    if !tracker.accept(chat_jid, reply_id, edit_target.is_some(), timestamp) {
        return false;
    }
    has_text
}

/// Files one chunk of a streamed Meta AI reply as a message
/// upsert. The chunk's flattened rich-response text is the
/// answer's whole body as it stands, so every chunk upserts
/// the same message under the same ID with the current text,
/// and the final chunk leaves the complete answer in place.
/// A chunk the filing book refuses (an edit of an answer
/// this session never created, or an older chunk delivered
/// after a newer one) files nothing: the transcript keeps
/// the newer body. A textless chunk registers its creation
/// above and files nothing: no empty bubble appears, and
/// the text edit that follows it still files.
fn emit_bot_reply(
    ctx: &MessageContext,
    sink: &EventSink,
    book: &IdentityBook,
    chat_jid: &str,
    text: Option<String>,
    bot_replies: &mut BotReplyTracker,
) {
    let source = &ctx.info.source;
    let edit_target = ctx
        .info
        .bot_info
        .as_ref()
        .and_then(|info| info.edit_target_id.as_ref().map(ToString::to_string));
    let chunk_id = ctx.info.id.to_string();
    let timestamp = ctx.info.timestamp.as_secs();
    if !bot_reply_should_file(
        bot_replies,
        chat_jid,
        edit_target.as_deref(),
        &chunk_id,
        timestamp,
        text.is_some(),
    ) {
        return;
    }
    let Some(text) = text else { return };
    let reply_id = bot_reply_id(edit_target.as_deref(), &chunk_id).to_owned();
    let push_name = ctx.info.push_name.trim();
    let sender_jid = source.sender.to_string();
    let sender_name = if source.is_from_me {
        None
    } else {
        Some(book.sender_label(&sender_jid, push_name))
    };
    let chat = LiveChat {
        jid: chat_jid.to_owned(),
        title: book.dm_title(chat_jid, sender_name.as_deref()),
        kind: kind_of(chat_jid),
        preview: core::model::flatten_preview(&text),
        preview_sender: None,
        timestamp,
        unread: 0,
        unread_reported: false,
        archived: false,
        locked: false,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    };
    sink.emit(BackendEvent::ChatUpsert(chat));
    let msg = LiveMessage::text(
        reply_id,
        chat_jid.to_owned(),
        sender_name,
        text,
        timestamp,
        source.is_from_me,
    );
    sink.emit(BackendEvent::MessageUpsert(msg));
}

pub(super) fn translate_history_conversation(
    conv: &whatsapp_rust::prelude::wa::Conversation,
    book: &IdentityBook,
    resolved_senders: &mut Vec<(String, String)>,
    retry_marks: &mut RetryMarks,
    sink: &EventSink,
) -> Option<(String, LiveChatKind)> {
    let chat_jid = conv.id.clone();
    if chat_jid.is_empty() {
        return None;
    }
    if chat_jid == STATUS_BROADCAST_JID {
        // The status broadcast "conversation" in a history
        // payload is not a chat: see STATUS_BROADCAST_JID. Its
        // payloads are the statuses the server still holds,
        // redelivered at link time; each one feeds the Updates
        // feed as a received status and nothing becomes a chat
        // or enters the archive.
        for entry in &conv.messages {
            if let Some(info) = entry.message.as_option() {
                if let Some(status) = history_status(info, book) {
                    sink.emit(BackendEvent::StatusReceived { status: Box::new(status) });
                }
            }
        }
        return None;
    }
    if kind_of(&chat_jid) == LiveChatKind::Broadcast {
        // A broadcast list is not a conversation on a linked
        // device (creating and viewing broadcast lists are on
        // the linked-devices unsupported list): the history
        // payload's copy of the list files no chat and none of
        // its messages enter the archive.
        return None;
    }
    let kind = kind_of(&chat_jid);
    let mut messages: Vec<LiveMessage> = Vec::new();
    for entry in &conv.messages {
        if let Some(info) = entry.message.as_option() {
            // An official notice entry (a stub with no message
            // payload) becomes a notice message; every other
            // entry takes the ordinary message path.
            if let Some(msg) = history_notice_message(&chat_jid, info, book) {
                messages.push(msg);
                continue;
            }
            if let Some(msg) = history_message(&chat_jid, info, book, resolved_senders) {
                messages.push(msg);
            }
        }
    }
    // Every history message's media-retry addressing is recorded
    // by the session: history media is exactly the media whose
    // CDN copies expire, and the retry flow needs the author's
    // identity, which only this payload knows.
    for msg in &messages {
        retry_marks.push((
            chat_jid.clone(),
            msg.id.clone(),
            super::util::RetryMark { from_me: msg.from_me, sender_jid: msg.sender_jid.clone() },
        ));
    }
    messages.sort_by_key(|m| m.timestamp);
    let last = messages.last();
    // Title resolution, in order of preference: the
    // conversation's own name (a group subject or a saved contact
    // name), then the payload's saved/push names for this JID in
    // either form, then (for a direct chat) the last sender's
    // already-resolved name. The formatted phone number from the
    // LID-to-phone mapping is only the displayed fallback, never
    // a resolution: a chat titled by its number is reported
    // unresolved, so the heal pass can still bring the saved
    // contact name the payload did not carry. The raw identifier
    // is the last resort.
    // For a direct chat, a payload name in the server-masked
    // phone shape is not a name at all: it is the placeholder
    // the server gives an unsaved contact, and settling on it
    // would freeze the mask as the title (the heal pass only replaces unresolved titles).
    // It is filtered out here so resolution falls through to the book, then the number.
    let payload_name =
        |n: &String| !n.trim().is_empty() && !(kind == LiveChatKind::Dm && is_phone_label(n));
    let named_title = conv
        .name
        .clone()
        .filter(|n| payload_name(n))
        .or_else(|| conv.display_name.clone().filter(|n| payload_name(n)))
        .or_else(|| book.name_for(&chat_jid))
        .or_else(|| match kind {
            LiveChatKind::Dm => last
                .and_then(|m| m.sender.clone())
                .filter(|name| !is_raw_identifier(name) && !is_phone_label(name)),
            _ => None,
        });
    let title_unresolved = named_title.is_none();
    let title = named_title
        .or_else(|| match kind {
            LiveChatKind::Dm => book.phone_for(&chat_jid),
            // A broadcast list has no contact name to heal and
            // its raw id is never a title.
            LiveChatKind::Broadcast => Some("Broadcast list".to_owned()),
            _ => None,
        })
        .unwrap_or_else(|| last_resort_title(&chat_jid, &kind));
    let timestamp = conv
        .last_msg_timestamp
        .map(|t| i64::try_from(t).unwrap_or(0))
        .filter(|t| *t > 0)
        .or_else(|| last.map(|m| m.timestamp))
        .unwrap_or(0);
    let now_secs = now_millis() / 1000;
    let chat = LiveChat {
        jid: chat_jid.clone(),
        title,
        kind,
        preview: last.map(|m| core::model::flatten_preview(&m.body)).unwrap_or_default(),
        preview_sender: if kind == LiveChatKind::Group || kind == LiveChatKind::Broadcast {
            last.and_then(|m| book.preview_sender(m.sender_jid.as_deref(), m.sender.as_deref()))
        } else {
            None
        },
        timestamp,
        unread: conv.unread_count.unwrap_or(0),
        unread_reported: conv.unread_count.is_some(),
        archived: conv.archived.unwrap_or(false),
        locked: false,
        pinned: conv.pinned.is_some_and(|p| p > 0),
        ephemeral_secs: conv.ephemeral_expiration.unwrap_or(0),
        muted: conv.mute_end_time.is_some_and(|end| i64::try_from(end).unwrap_or(0) > now_secs),
        mute_until: conv
            .mute_end_time
            .map(|end| i64::try_from(end).unwrap_or(0))
            .filter(|end| *end > now_secs)
            .unwrap_or(0),
        parent_jid: None,
        is_parent: false,
        from_history: true,
    };
    sink.emit(BackendEvent::ChatUpsert(chat));
    for msg in messages {
        sink.emit(BackendEvent::MessageUpsert(msg));
    }
    // The transfer's end marker is the session boundary the
    // native client renders as the "use your phone to see
    // older messages" pill: the transfer is complete, but the
    // phone still holds older messages this payload did not
    // carry. The exhausted marker (and an absent one) latches
    // nothing.
    {
        use whatsapp_rust::prelude::wa::conversation::EndOfHistoryTransferType as End;
        if matches!(
            conv.end_of_history_transfer_type,
            Some(
                End::CompleteButMoreMessagesRemainOnPrimary
                    | End::CompleteOnDemandSyncButMoreMsgRemainOnPrimary
                    | End::CompleteOnDemandSyncWithMoreMsgOnPrimaryButNoAccess
            )
        ) {
            sink.emit(BackendEvent::HistoryBoundary {
                chat_jid: chat_jid.clone(),
                more_on_phone: true,
            });
        }
    }
    if title_unresolved
        && matches!(kind, LiveChatKind::Dm | LiveChatKind::Group | LiveChatKind::Channel)
    {
        Some((chat_jid, kind))
    } else {
        None
    }
}

/// Translates one history-carried official notice: an entry
/// whose stub type is one of the notice types (see
/// [`notice_for_stub`]). Stub entries carry no message
/// payload, so the ordinary message path drops them; this is
/// the only door they enter through. The notice has no
/// sender: it is the service speaking, not a participant.
pub(super) fn history_notice_message(
    chat_jid: &str,
    info: &whatsapp_rust::prelude::wa::WebMessageInfo,
    book: &IdentityBook,
) -> Option<LiveMessage> {
    if info.ignore == Some(true) {
        return None;
    }
    let stub = info.message_stub_type?;
    // The business's name, for the notices whose text names
    // it: the entry's own certified name first, then the
    // book's name for the chat.
    let biz_name = info
        .verified_biz_name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| book.name_for(chat_jid));
    let (kind, body) = notice_for_stub(stub, biz_name.as_deref())?;
    let key = info.key.as_option()?;
    let id = key.id.clone()?;
    let timestamp = i64::try_from(info.message_timestamp.unwrap_or(0)).unwrap_or(0);
    let mut msg = LiveMessage::text(id, chat_jid.to_owned(), None, body, timestamp, false);
    msg.from_history = true;
    msg.kind = LiveMessageKind::Notice(kind);
    Some(msg)
}

/// The notice a history stub type carries, with its text:
/// the wording is the native client's own for each type
/// (the texts WA Web composes for the same stub subtypes in
/// its notification-template formatters), never a local
/// paraphrase. A stub type outside the table carries no
/// notice this client renders and returns `None`: the
/// business transition matrix beyond the rows below (whose
/// texts branch on the client's displayed-name state) and
/// the business intro's top card stay unrendered rather
/// than approximated. A text that names the business needs
/// the name; without one the notice is skipped, never
/// rendered with a broken template.
pub(super) fn notice_for_stub(
    stub: whatsapp_rust::prelude::wa::web_message_info::StubType,
    biz_name: Option<&str>,
) -> Option<(LiveNoticeKind, String)> {
    use whatsapp_rust::prelude::wa::web_message_info::StubType as Stub;
    let (kind, body) = match stub {
        Stub::E2eEncrypted => (
            LiveNoticeKind::Encryption,
            "Messages and calls are end-to-end encrypted. Only people in this chat can read, \
             listen to, or share them. Click to learn more"
                .to_owned(),
        ),
        Stub::E2eEncryptedNow => (
            LiveNoticeKind::Encryption,
            "Messages and calls are now end-to-end encrypted. Only people in this chat can \
             read, listen to, or share them. Click to learn more"
                .to_owned(),
        ),
        Stub::BizBot1pMessagingEnabled => (
            LiveNoticeKind::MetaAi,
            "AI from Meta receives messages to improve AI quality and generate messages for \
             this business. Click to learn more"
                .to_owned(),
        ),
        Stub::BizBot3pMessagingEnabled => (
            LiveNoticeKind::MetaAi,
            "This AI is from a third-party developer. Meta receives your AI chats to improve \
             its AI quality. Tap to learn more"
                .to_owned(),
        ),
        _ => return business_notice_for_stub(stub, biz_name),
    };
    Some((kind, body))
}

/// The business-platform half of the notice table: the
/// privacy-mode, intro and verified-account stub families,
/// all in the business voice. See [`notice_for_stub`] for
/// the wording rule and the rows deliberately left out.
fn business_notice_for_stub(
    stub: whatsapp_rust::prelude::wa::web_message_info::StubType,
    biz_name: Option<&str>,
) -> Option<(LiveNoticeKind, String)> {
    use whatsapp_rust::prelude::wa::web_message_info::StubType as Stub;
    let named = |template: &str| biz_name.map(|name| template.replace("{name}", name));
    let body = match stub {
        Stub::BizPrivacyModeInitFb => "This business uses a secure service from Meta to \
             manage this chat. Click to learn more."
            .to_owned(),
        Stub::BizPrivacyModeInitBsp => "This business works with other companies to manage \
             this chat. Click to learn more."
            .to_owned(),
        Stub::BizPrivacyModeToFb => "This business is now using a secure service from Meta \
             to manage this chat. Click to learn more."
            .to_owned(),
        Stub::BizPrivacyModeToBsp => "This business is now working with other companies to \
             manage this chat. Click to learn more."
            .to_owned(),
        Stub::BizIntroBottom | Stub::BizTwoTierMigrationBottom => {
            "This chat is with a business account. Click for more info.".to_owned()
        }
        Stub::BizTwoTierMigrationTop => {
            named("This chat is with {name}'s verified account. Click for more info.")?
        }
        Stub::BlueMsgBspFbUnverified => "This chat is with a business account that uses \
             Facebook and other companies to manage its WhatsApp conversations. Click to \
             learn more about privacy in this chat."
            .to_owned(),
        Stub::BlueMsgBspPremiseUnverified => "This chat is with a business account that uses \
             other companies to manage its WhatsApp conversations. Click to learn more \
             about privacy in this chat."
            .to_owned(),
        Stub::BlueMsgSelfFbUnverified => "This chat is with a business account that uses \
             Facebook to manage its WhatsApp conversations. Click to learn more about \
             privacy in this chat."
            .to_owned(),
        Stub::BlueMsgSelfPremiseUnverified => {
            "This chat is with a business account. Click to learn more.".to_owned()
        }
        Stub::BlueMsgToBspFb => named(
            "{name} now uses Facebook and other companies to manage its WhatsApp \
             conversations. Click to learn how this changes privacy in this chat.",
        )?,
        Stub::BlueMsgToSelfFb => named(
            "{name} now uses Facebook to manage its WhatsApp conversations. Click to learn \
             how this changes privacy in this chat.",
        )?,
        Stub::BlueMsgToConsumer => named("{name} is no longer registered as a business account.")?,
        _ => return None,
    };
    Some((LiveNoticeKind::Business, body))
}

/// Translates one history-carried message. Stub entries and
/// messages the phone marked to ignore carry no displayable
/// payload and are skipped (the notice stubs among them are
/// taken earlier, by [`history_notice_message`]). Sender names resolve through the
/// payload's identity book (saved contact name, then push name,
/// then the formatted phone number from the LID-to-phone
/// mapping); a name resolved from the book is reported back in
/// `resolved_senders`, because it is valid for that sender in
/// every chat, not only this one.
pub(super) fn history_message(
    chat_jid: &str,
    info: &whatsapp_rust::prelude::wa::WebMessageInfo,
    book: &IdentityBook,
    resolved_senders: &mut Vec<(String, String)>,
) -> Option<LiveMessage> {
    if info.ignore == Some(true) {
        return None;
    }
    let proto = info.message.as_option()?;
    let key = info.key.as_option()?;
    let id = key.id.clone()?;
    let from_me = key.from_me.unwrap_or(false);
    let timestamp = i64::try_from(info.message_timestamp.unwrap_or(0)).unwrap_or(0);
    let text = proto.text_content().map(ToOwned::to_owned).or_else(|| structured_text(proto));
    let (mut kind, view_once) = classify_message(proto);
    if matches!(kind, LiveMessageKind::Text) && text.is_none() {
        kind = LiveMessageKind::Unsupported(unhandled_label(proto));
    }
    let body = body_for(&kind, view_once, text.as_deref());
    let sender_jid = key.participant.clone().or_else(|| info.participant.clone()).or_else(|| {
        // A 1:1 payload names no participant: the author of an
        // incoming direct message is the conversation's other
        // party, named by the key's remote JID. Without this the
        // author collapses to None, which the app's model reads
        // as "mine", so the message would render as the owner's
        // own outgoing message.
        (!from_me && kind_of(chat_jid) == LiveChatKind::Dm)
            .then(|| key.remote_jid.clone().unwrap_or_else(|| chat_jid.to_owned()))
    });
    let sender_name = if from_me {
        None
    } else {
        // The book first (it prefers the saved contact name
        // over any push name), then this payload's push name,
        // then the formatted phone number: a saved name must
        // never be downgraded by a push name the same payload
        // happens to carry.
        let own_push_name =
            info.push_name.clone().filter(|n| !n.trim().is_empty() && !is_masked_phone_title(n));
        // Only a name-grade resolution is recorded as a
        // resolved sender: the formatted-number fallback is a
        // label, not a name, and recording it would crowd out
        // a real name a later message in the same sync carries
        // (the caller deduplicates by JID, first entry wins).
        let name_grade = sender_jid.as_deref().and_then(|jid| book.name_for(jid)).or(own_push_name);
        let resolved = name_grade
            .clone()
            .or_else(|| sender_jid.as_deref().and_then(|jid| book.phone_for(jid)));
        if let (Some(jid), Some(name)) = (&sender_jid, &name_grade) {
            if !is_raw_identifier(name) {
                resolved_senders.push((jid.clone(), name.clone()));
            }
        }
        resolved.or_else(|| sender_jid.as_deref().map(masked_user_part))
    };
    let mut msg = LiveMessage::text(id, chat_jid.to_owned(), sender_name, body, timestamp, from_me);
    // This message arrived inside the history payload: its
    // unread state is already counted by the seed its chat
    // upsert carried (see the chat emission in
    // translate_history_conversation).
    msg.from_history = true;
    // The history payload carries the account's star state for
    // this message (WebMessageInfo.starred): a message the phone
    // had starred before linking arrives already starred, so the
    // archive and the Starred panel tell the truth after a fresh
    // link without depending on the app-state sync's timing. The
    // app-state path (StarUpdate) remains the authoritative one
    // for later changes; the two agree by construction, and the
    // app's flag resolution never lets an uninformed upsert clear
    // a star either path set.
    msg.starred = info.starred.unwrap_or(false);
    // The wire's authoritative per-message status restores the
    // delivery ticks a fresh link would otherwise lose: history
    // translation reads WebMessageInfo.status for outgoing rows.
    if from_me {
        use whatsapp_rust::prelude::wa::web_message_info::Status as WireStatus;
        msg.delivery = match info.status {
            Some(WireStatus::Read) | Some(WireStatus::Played) => Some(crate::DeliveryState::Read),
            Some(WireStatus::DeliveryAck) => Some(crate::DeliveryState::Delivered),
            Some(WireStatus::ServerAck) | Some(WireStatus::Pending) => {
                Some(crate::DeliveryState::Sent)
            }
            _ => None,
        };
    }
    msg.kind = kind;
    msg.view_once = view_once;
    msg.photo_ref = super::util::photo_ref_of(proto);
    msg.voice_ref = super::util::voice_ref_of(proto);
    msg.video_ref = super::util::video_ref_of(proto);
    msg.video_thumbnail = super::util::video_thumbnail_of(proto);
    msg.poster_ref = super::util::poster_ref_of(proto);
    if let Some((width, height)) = super::util::video_dimensions_of(proto) {
        msg.video_width = Some(width);
        msg.video_height = Some(height);
    }
    msg.voice_waveform = super::util::voice_waveform_of(proto);
    msg.photo_thumbnail = super::util::photo_thumbnail_of(proto);
    msg.sticker_ref = super::util::sticker_ref_of(proto);
    carry_media_extras(&mut msg, proto);
    msg.mentions = super::util::mentioned_jids_of(proto);
    // The payload states the sender's certified business name
    // on the message itself when the sender holds one. The
    // name is a display source only; the verification tier
    // the app badges from rides live envelopes, whose message
    // shape is the one that carries it.
    msg.sender_verified_name = info.verified_biz_name.clone().filter(|n| !n.trim().is_empty());
    msg.sender_jid = sender_jid;
    if matches!(msg.kind, LiveMessageKind::Poll { .. }) {
        if let Some((secret, _names)) = super::util::received_poll_secret(proto) {
            msg.poll_secret = Some(secret);
            msg.poll_creator = msg.sender_jid.clone();
        }
    }
    if matches!(msg.kind, LiveMessageKind::Event { .. }) {
        if let Some(secret) = super::util::received_event_secret(proto) {
            msg.event_secret = Some(secret);
            msg.event_creator = msg.sender_jid.clone();
        }
    }
    let (forwarded, score) = super::util::forwarding_of(proto);
    msg.forwarded = forwarded || score > 0;
    msg.forwarding_score = score;
    // A comment in a history payload names its parent post in
    // its wrapper's target key (see comment_parent_id_of); an
    // encrypted comment's linkage never enters a history
    // payload, so history comments that arrived encrypted keep
    // no parent here.
    msg.comment_parent_id = super::super::comments::comment_parent_id_of(proto);
    seal_view_once_content(&mut msg);
    Some(msg)
}

/// Removes every content carrier from a view-once message: the re-download
/// references, the embedded thumbnails and the media caption of its photo, video, voice, sticker and document payloads. A
/// linked device is not meant to receive view-once content
/// (the reference libraries surface only an unavailable
/// placeholder for it), so the translation keeps the message's
/// kind, body label and view-once flag, which are what the
/// placeholder renders from, and drops everything that could
/// fetch or paint the sealed media: no reference for the app
/// to archive or fetch by, and no wire thumbnail for its row
/// to paint. Non-view-once messages pass through untouched.
fn seal_view_once_content(msg: &mut LiveMessage) {
    if !msg.view_once {
        return;
    }
    msg.photo_ref = None;
    msg.voice_ref = None;
    msg.video_ref = None;
    msg.poster_ref = None;
    msg.sticker_ref = None;
    msg.document_ref = None;
    msg.photo_thumbnail = None;
    msg.video_thumbnail = None;
    msg.sticker_thumbnail = None;
    msg.document_thumbnail = None;
    let crate::LiveMessageKind::Media { caption, .. } = &mut msg.kind else { return };
    caption.clear();
}

/// The upsert a poll creation is answered with: the
/// message the server accepted, under the protocol ID
/// the send went out with, carrying the creation
/// secret and creator so the app archives them and
/// the poll stays votable after a restart. A creation
/// is reported only through its send result, so
/// without this emission a sent poll never reaches
/// the mirror or the archive.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn poll_creation_upsert(
    chat_jid: &str,
    question: &str,
    options: &[String],
    multiple: bool,
    correct: Option<usize>,
    message_id: &str,
    secret: &[u8],
    creator: &str,
    now: i64,
) -> LiveMessage {
    let mut msg = LiveMessage::text(message_id, chat_jid, None, question, now, true);
    msg.kind = super::super::poll_quiz::created_poll_kind(question, options, multiple, correct);
    msg.poll_secret = Some(secret.to_vec());
    msg.poll_creator = Some(creator.to_owned());
    msg.delivery = Some(crate::DeliveryState::Sent);
    msg
}

/// The upsert an event creation is answered with, the
/// poll creation's twin: the accepted message under
/// its protocol ID, with the creation secret and
/// creator the app archives so the event stays
/// answerable after a restart.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn event_creation_upsert(
    chat_jid: &str,
    name: &str,
    description: &str,
    start_time: i64,
    end_time: i64,
    location: &str,
    join_link: &str,
    scheduled_call: bool,
    extra_guests: bool,
    message_id: &str,
    secret: &[u8],
    creator: &str,
    now: i64,
) -> LiveMessage {
    let mut msg = LiveMessage::text(message_id, chat_jid, None, name, now, true);
    msg.kind = LiveMessageKind::Event {
        name: name.to_owned(),
        description: description.to_owned(),
        start_time,
        end_time,
        location: location.to_owned(),
        join_link: join_link.to_owned(),
        scheduled_call,
        extra_guests,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    msg.event_secret = Some(secret.to_vec());
    msg.event_creator = Some(creator.to_owned());
    msg.delivery = Some(crate::DeliveryState::Sent);
    msg
}

/// The upsert a forward is answered with: the copy
/// the server accepted in the target chat, translated
/// from the exact proto the send pipeline encoded
/// (the forward preparation already ran on it), under
/// the send's protocol ID. The translation is the
/// history path's, fed a synthetic envelope for the
/// send: a forward is reported only through its send
/// result, so without this emission the forwarded
/// copy never reaches the mirror or the archive.
pub(in super::super) fn forward_upsert(
    to_chat_jid: &str,
    message_id: &str,
    message: &wa::Message,
    book: &IdentityBook,
    own_jid: &str,
    now: i64,
) -> Option<LiveMessage> {
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(to_chat_jid.to_owned());
    key.from_me = Some(true);
    key.id = Some(message_id.to_owned());
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(message.clone());
    info.message_timestamp = Some(now.max(0) as u64);
    info.status = Some(wa::web_message_info::Status::SERVER_ACK);
    let mut resolved = Vec::new();
    let mut msg = history_message(to_chat_jid, &info, book, &mut resolved)?;
    // The envelope above is a send report, not a
    // history payload: the row is a live own message,
    // and it is a forward whatever the proto's context
    // survived as.
    msg.from_history = false;
    msg.forwarded = true;
    // A forwarded poll or event is a NEW creation owned
    // by the forwarder: the history path derives the
    // creator from the envelope's sender, which a
    // synthetic from_me envelope never names, so name
    // the account itself. The creation secret
    // is the send pipeline's own: it splices a fresh one
    // onto the wire encoding and, by its documented
    // contract, does not report it in the send result,
    // so the secret leg stays the library's limit; the
    // history path above already carries one whenever
    // the proto itself holds it.
    if !own_jid.is_empty() {
        if matches!(msg.kind, LiveMessageKind::Poll { .. }) && msg.poll_creator.is_none() {
            msg.poll_creator = Some(own_jid.to_owned());
        }
        if matches!(msg.kind, LiveMessageKind::Event { .. }) && msg.event_creator.is_none() {
            msg.event_creator = Some(own_jid.to_owned());
        }
    }
    Some(msg)
}

/// Carries the media extras both translation paths (history and
/// live) attach to a message: the GIF flag, the sticker's
/// animation flags and static frame, the document's download
/// reference, name, page count and thumbnail, and the location's
/// map snapshot. Each extractor yields nothing for payloads of
/// other kinds, so this runs unconditionally.
fn carry_media_extras(msg: &mut LiveMessage, proto: &whatsapp_rust::prelude::wa::Message) {
    msg.gif_playback = super::util::gif_playback_of(proto);
    let (animated, lottie) = super::util::sticker_flags_of(proto);
    msg.sticker_animated = animated;
    msg.sticker_lottie = lottie;
    msg.sticker_thumbnail = super::util::sticker_thumbnail_of(proto);
    msg.document_ref = super::util::document_ref_of(proto);
    msg.document_name = super::util::document_name_of(proto);
    msg.document_page_count = super::util::document_page_count_of(proto);
    msg.document_thumbnail = super::util::document_thumbnail_of(proto);
    msg.location_thumbnail = super::util::location_thumbnail_of(proto);
    // A document without a caption keeps its file name as its
    // body (search and previews name the file, not the bare
    // kind label); a captioned document's body is its caption
    // already, through body_for.
    if msg.body == "Document" {
        if let Some(name) = &msg.document_name {
            msg.body = name.clone();
        }
    }
}

/// The display body for one translated message: its own text when
/// it has any, otherwise a typed summary from its kind (a photo
/// reads "Photo", a document its caption or the bare label,
/// a poll its question). A view-once caption stays sealed: it is
/// part of the protected payload and is never promoted to the
/// body, where previews, notifications and the archive would pick
/// it up as ordinary text. No bracketed placeholder is ever
/// produced: the old "[non-text message]" literal rendered as a
/// fake text bubble for every unwrapped media payload.
pub(in super::super) fn body_for(
    kind: &LiveMessageKind,
    view_once: bool,
    text: Option<&str>,
) -> String {
    if let Some(text) = text {
        if !text.is_empty() {
            return text.to_owned();
        }
    }
    match kind {
        LiveMessageKind::Media { media, caption, .. } => {
            if !view_once && !caption.is_empty() {
                caption.clone()
            } else {
                match media {
                    crate::MediaKind::Photo => "Photo",
                    crate::MediaKind::Video => "Video",
                    crate::MediaKind::Voice => "Voice message",
                    crate::MediaKind::Audio => "Audio",
                    crate::MediaKind::Document => "Document",
                    crate::MediaKind::Sticker => "Sticker",
                }
                .to_owned()
            }
        }
        LiveMessageKind::Poll { question, .. } => {
            if question.is_empty() {
                "Poll".to_owned()
            } else {
                question.clone()
            }
        }
        LiveMessageKind::Event { name, canceled, .. } => {
            if *canceled {
                "Event canceled".to_owned()
            } else if name.is_empty() {
                "Event".to_owned()
            } else {
                name.clone()
            }
        }
        LiveMessageKind::Location { name, .. } => name.clone(),
        LiveMessageKind::Order { .. } => "Order".to_owned(),
        LiveMessageKind::Contact { name, .. } => name.clone(),
        LiveMessageKind::Carousel { body, .. } => body.clone(),
        LiveMessageKind::Buttons { .. } => "Buttons".to_owned(),
        LiveMessageKind::ListMsg { description, .. } => {
            if description.is_empty() {
                "List".to_owned()
            } else {
                description.clone()
            }
        }
        LiveMessageKind::Other(label) => label.clone(),
        LiveMessageKind::Unsupported(label) => label.clone(),
        // The placeholder carries no body: every surface
        // derives the standard sentence from the kind.
        LiveMessageKind::Unavailable => String::new(),
        // The passcode notice's body is the one sentence the
        // native client derives from the placeholder type,
        // with the learn-more span it appends; the stub
        // notices compose their bodies at translation time
        // and ride the message itself, so the generic
        // fallback is never reached for one.
        LiveMessageKind::Notice(LiveNoticeKind::OneTimeCode) => {
            "You received a one-time passcode. For added security, you can only see it \
             on your primary device for WhatsApp. Learn more"
                .to_owned()
        }
        LiveMessageKind::Notice(_) => "Notice".to_owned(),
        LiveMessageKind::Text => "Message".to_owned(),
    }
}

/// The body text a structured payload carries in its own
/// fields: template, product, order, and non-carousel
/// interactive messages carry their words outside the two
/// slots `text_content` reads, and so do buttons and list
/// messages, whose typed kinds take their body from here.
/// Recovering them here means previews, bubbles, search, and
/// exports show the sender's words instead of a placeholder. A template whose hydrated text
/// still carries an unsubstituted parameter marker is not
/// recovered: showing raw markers would be worse than the
/// typed label the fallthrough gives it.
pub(in super::super) fn structured_text(
    msg: &whatsapp_rust::prelude::wa::Message,
) -> Option<String> {
    let base = msg.get_base_message();
    let clean = |s: Option<String>| s.filter(|t| !t.trim().is_empty());
    // A channel comment's words live in its inner message
    // recover them from there, the same descent the
    // classifier makes.
    if let Some(inner) = base.comment_message.as_option().and_then(|c| c.message.as_option()) {
        if let Some(text) = clean(inner.text_content().map(ToOwned::to_owned)) {
            return Some(text);
        }
        if let Some(text) = structured_text(inner) {
            return Some(text);
        }
    }
    if let Some(template) = base.template_message.as_option() {
        if let Some(hydrated) = template.hydrated_template.as_option() {
            if let Some(text) = clean(hydrated.hydrated_content_text.clone()) {
                if !text.contains("{{") {
                    return Some(text);
                }
            }
            // The hydrated title is final text resolved the
            // same way as the content: when the content is
            // empty or still a parameter skeleton, the title
            // is the body. The same placeholder rule applies.
            use whatsapp_rust::prelude::wa::message::template_message::hydrated_four_row_template::Title;
            if let Some(Title::HydratedTitleText(title)) = &hydrated.title {
                if let Some(text) = clean(Some(title.clone())) {
                    if !text.contains("{{") {
                        return Some(text);
                    }
                }
            }
        }
    }
    // An AI rich response carries its words in its
    // submessages' text parts: joined, they are the
    // response's body. A response with no text parts
    // keeps its typed label in the fallthrough.
    if let Some(rich) = base.rich_response_message.as_option() {
        let joined = rich
            .submessages
            .iter()
            .filter_map(|s| s.message_text.clone())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(text) = clean(Some(joined)) {
            return Some(text);
        }
    }
    if let Some(buttons) = base.buttons_message.as_option() {
        if let Some(text) = clean(buttons.content_text.clone()) {
            return Some(text);
        }
    }
    if let Some(list) = base.list_message.as_option() {
        if let Some(text) = clean(list.title.clone()).or_else(|| clean(list.description.clone())) {
            return Some(text);
        }
    }
    if let Some(product) = base.product_message.as_option() {
        let snapshot = product.product.as_option();
        if let Some(text) = clean(product.body.clone())
            .or_else(|| clean(snapshot.and_then(|p| p.title.clone())))
            .or_else(|| clean(snapshot.and_then(|p| p.description.clone())))
        {
            return Some(text);
        }
    }
    if let Some(order) = base.order_message.as_option() {
        if let Some(text) =
            clean(order.message.clone()).or_else(|| clean(order.order_title.clone()))
        {
            return Some(text);
        }
    }
    if let Some(interactive) = base.interactive_message.as_option() {
        if let Some(text) = clean(interactive.body.as_option().and_then(|b| b.text.clone())) {
            return Some(text);
        }
    }
    // Replies to structured messages carry the words the
    // sender picked: the tapped button's label, the chosen
    // list row, the answer text. Those words are the message;
    // without this recovery they fell through to a generic
    // label, and a conversation lost what was actually said.
    if let Some(reply) = base.template_button_reply_message.as_option() {
        if let Some(text) = clean(reply.selected_display_text.clone()) {
            return Some(text);
        }
    }
    if let Some(reply) = base.buttons_response_message.as_option() {
        if let Some(
            whatsapp_rust::prelude::wa::message::buttons_response_message::Response::SelectedDisplayText(
                text,
            ),
        ) = &reply.response
        {
            if let Some(text) = clean(Some(text.clone())) {
                return Some(text);
            }
        }
    }
    if let Some(reply) = base.list_response_message.as_option() {
        if let Some(text) = clean(reply.title.clone()).or_else(|| clean(reply.description.clone()))
        {
            return Some(text);
        }
    }
    if let Some(reply) = base.interactive_response_message.as_option() {
        if let Some(text) = clean(reply.body.as_option().and_then(|b| b.text.clone())) {
            return Some(text);
        }
    }
    if let Some(reply) = base.question_response_message.as_option() {
        if let Some(text) = clean(reply.text.clone()) {
            return Some(text);
        }
    }
    // A poll result snapshot carries the whole result in the
    // clear: the poll's name and every option's vote count.
    // The summary is the message; nothing about it needs a
    // label-only rendering.
    if let Some(snapshot) = base
        .poll_result_snapshot_message
        .as_option()
        .or_else(|| base.poll_result_snapshot_message_v3.as_option())
    {
        let mut parts: Vec<String> = Vec::new();
        if let Some(name) = clean(snapshot.name.clone()) {
            parts.push(name);
        }
        for vote in &snapshot.poll_votes {
            if let (Some(name), Some(count)) =
                (clean(vote.option_name.clone()), vote.option_vote_count)
            {
                parts.push(format!("{name}: {count}"));
            }
        }
        if !parts.is_empty() {
            return Some(parts.join("\n"));
        }
    }
    // An added poll option names itself.
    if let Some(added) = base.poll_add_option_message.as_option() {
        if let Some(option) = added.add_option.as_option() {
            if let Some(text) = clean(option.option_name.clone()) {
                return Some(text);
            }
        }
    }
    // A scheduled call carries its title.
    if let Some(call) = base.scheduled_call_creation_message.as_option() {
        if let Some(text) = clean(call.title.clone()) {
            return Some(text);
        }
    }
    // A sticker pack carries its name (and publisher).
    if let Some(pack) = base.sticker_pack_message.as_option() {
        if let Some(name) = clean(pack.name.clone()) {
            return Some(match clean(pack.publisher.clone()) {
                Some(publisher) => format!("{name} · {publisher}"),
                None => name,
            });
        }
    }
    // A music share carries the song's title and author.
    if let Some(music) = base.music_message.as_option() {
        if let Some(embedded) = music.embedded_music.as_option() {
            if let Some(title) = clean(embedded.title.clone()) {
                return Some(match clean(embedded.author.clone()) {
                    Some(author) => format!("{title} · {author}"),
                    None => title,
                });
            }
        }
    }
    None
}

/// The typed label for the readable-but-not-media kinds whose
/// carried text [`structured_text`] recovers (a poll result
/// snapshot, an added poll option, a scheduled call, a sticker
/// pack, a music share): they classify as typed summaries with
/// the recovered text as the body, on both the live and the
/// history path.
pub(in super::super) fn typed_summary_label(
    msg: &whatsapp_rust::prelude::wa::Message,
) -> Option<&'static str> {
    let base = msg.get_base_message();
    if base.poll_result_snapshot_message.as_option().is_some()
        || base.poll_result_snapshot_message_v3.as_option().is_some()
    {
        Some("Poll results")
    } else if base.poll_add_option_message.as_option().is_some() {
        Some("Poll option added")
    } else if base.scheduled_call_creation_message.as_option().is_some() {
        Some("Scheduled call")
    } else if base.sticker_pack_message.as_option().is_some() {
        Some("Sticker pack")
    } else if base.music_message.as_option().is_some() {
        Some("Music")
    } else {
        None
    }
}

/// The truthful label for a payload no classifier arm claims:
/// each remaining kind names itself, so an untranslated message
/// is summarized as what it is and never impersonates a text
/// message with the single word "Message". Only a payload with
/// nothing recognizable at all keeps the neutral word.
pub(in super::super) fn unhandled_label(msg: &whatsapp_rust::prelude::wa::Message) -> String {
    let base = msg.get_base_message();
    let label = if base.comment_message.as_option().is_some()
        || base.enc_comment_message.as_option().is_some()
    {
        "Channel comment"
    } else if base.newsletter_follower_invite_message_v2.as_option().is_some() {
        "Channel invite"
    } else if base.newsletter_admin_profile_message.as_option().is_some()
        || base.newsletter_admin_profile_status_message.as_option().is_some()
    {
        "Channel update"
    } else if base.sticker_pack_message.as_option().is_some() {
        "Sticker pack"
    } else if base.poll_result_snapshot_message.as_option().is_some()
        || base.poll_result_snapshot_message_v3.as_option().is_some()
    {
        "Poll results"
    } else if base.secret_encrypted_message.as_option().is_some() {
        "Encrypted message"
    } else if base.enc_reaction_message.as_option().is_some() {
        "Encrypted reaction"
    } else if base.enc_event_response_message.as_option().is_some() {
        "Encrypted response"
    } else if base.placeholder_message.as_option().is_some() {
        "Unavailable message"
    } else if base.poll_add_option_message.as_option().is_some() {
        "Poll option added"
    } else if base.template_button_reply_message.as_option().is_some()
        || base.buttons_response_message.as_option().is_some()
        || base.list_response_message.as_option().is_some()
        || base.interactive_response_message.as_option().is_some()
        || base.question_response_message.as_option().is_some()
    {
        "Reply"
    } else if base.template_message.as_option().is_some() {
        "Template message"
    } else if base.scheduled_call_creation_message.as_option().is_some() {
        "Scheduled call"
    } else if base.request_phone_number_message.as_option().is_some() {
        "Phone number request"
    } else if base.request_location_message.as_option().is_some() {
        "Location request"
    } else if base.split_payment_message.as_option().is_some()
        || base.send_payment_message.as_option().is_some()
    {
        // The payment family is parity-excluded by design; an
        // honest typed placeholder is its end state.
        "Payment"
    } else if base.request_payment_message.as_option().is_some() {
        "Payment request"
    } else if base.cancel_payment_request_message.as_option().is_some() {
        "Payment request cancelled"
    } else if base.decline_payment_request_message.as_option().is_some() {
        "Payment request declined"
    } else if base.payment_invite_message.as_option().is_some() {
        "Payment invite"
    } else if base.payment_reminder_message.as_option().is_some() {
        "Payment reminder"
    } else if base.invoice_message.as_option().is_some() {
        "Invoice"
    } else if base.conditional_reveal_message.as_option().is_some() {
        // Rare and status-surface kinds get their own typed
        // labels instead of the generic fallthrough.
        "Conditionally revealed message"
    } else if base.status_mention_message.as_option().is_some()
        || base.group_status_mention_message.as_option().is_some()
    {
        "Status mention"
    } else if base.group_status_message.as_option().is_some() {
        "Group status"
    } else if base.question_message.as_option().is_some() {
        "Question"
    } else if base.question_reply_message.as_option().is_some() {
        "Question answer"
    } else if base.scheduled_call_edit_message.as_option().is_some() {
        "Scheduled call edited"
    } else if base.music_message.as_option().is_some() {
        "Music"
    } else if base.message_history_bundle.as_option().is_some()
        || base.message_history_notice.as_option().is_some()
    {
        "Shared chat history"
    } else if base.rich_response_message.as_option().is_some() {
        "AI response"
    } else if base.bcall_message.as_option().is_some() {
        "Call"
    } else {
        "Message"
    };
    label.to_owned()
}

/// Translates one incoming message context into a chat + message
/// upsert, in WhatsHeaven terms. Sender labels, the quoted author and
/// the direct-chat title resolve through the session identity
/// book, in the documented order (saved contact name, push name,
/// formatted phone number), so live traffic shows the same names
/// the history path resolved; the raw identifier is the last
/// resort only.
/// The phone number inside a vCard: the value after
/// the LAST colon of the first TEL line, with a `tel:` URI
/// scheme stripped. Param-heavy lines
/// (`TEL;VALUE=uri:tel:+62...`, `TEL;waid=123:+62...`) would
/// otherwise yield the literal word "tel" or the parameter
/// text as the phone; the final segment reads every common shape.
fn vcard_phone(card: &str) -> Option<String> {
    card.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("TEL")?;
        let value = rest.rsplit(':').next()?.trim();
        let value = value.strip_prefix("tel:").unwrap_or(value).trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// The display name inside a vCard's FN line, for cards whose
/// message carries no display name of its own.
fn vcard_fn_name(card: &str) -> Option<String> {
    card.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("FN")?;
        let value = rest.split(':').nth(1)?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

pub(in super::super) fn translate_message(
    ctx: &MessageContext,
    book: &IdentityBook,
) -> Option<(LiveChat, LiveMessage)> {
    let source = &ctx.info.source;
    let chat_jid = source.chat.to_string();
    if chat_jid == STATUS_BROADCAST_JID {
        // A status post, not a message in a conversation: see
        // STATUS_BROADCAST_JID. No chat, no message.
        return None;
    }
    if kind_of(&chat_jid) == LiveChatKind::Broadcast {
        // Broadcast lists are not supported on linked devices
        // (the linked-devices help page lists creating and
        // viewing them as unsupported, and the reference
        // libraries refuse to send to them): a message addressed
        // to a broadcast list materializes neither the list nor
        // the message here.
        return None;
    }
    let kind = kind_of(&chat_jid);
    let text =
        ctx.message.text_content().map(ToOwned::to_owned).or_else(|| structured_text(&ctx.message));
    let (mut msg_kind, view_once) = classify_kind(ctx);
    if matches!(msg_kind, LiveMessageKind::Text) && text.is_none() {
        // A payload with no text and no classifier arm: it is
        // not a text message and must not wear a text body. It
        // files as an unsupported message carrying the label
        // that names the kind it actually is, so the app can
        // present it as the message it is.
        msg_kind = LiveMessageKind::Unsupported(unhandled_label(&ctx.message));
    }
    let body = body_for(&msg_kind, view_once, text.as_deref());
    let push_name = ctx.info.push_name.trim();
    let sender_jid = source.sender.to_string();
    let sender_name = if source.is_from_me {
        None
    } else {
        // The book prefers the saved contact name over any push
        // name, this message's included: a saved name is never
        // downgraded by a push name arriving later.
        Some(book.sender_label(&sender_jid, push_name))
    };
    let title = match kind {
        LiveChatKind::Dm => book.dm_title(&chat_jid, sender_name.as_deref()),
        LiveChatKind::Broadcast => "Broadcast list".to_owned(),
        _ => last_resort_title(&chat_jid, &kind),
    };
    let timestamp = ctx.info.timestamp.as_secs();
    let chat = LiveChat {
        jid: chat_jid.clone(),
        title,
        kind,
        preview: core::model::flatten_preview(&body),
        preview_sender: if kind == LiveChatKind::Group || kind == LiveChatKind::Broadcast {
            book.preview_sender(Some(&sender_jid), sender_name.as_deref())
        } else {
            None
        },
        timestamp,
        unread: 0,
        unread_reported: false,
        archived: false,
        locked: false,
        pinned: false,
        // A message arrival does not carry the chat's timer;
        // the app keeps the value it already has (see the field
        // docs on LiveChat).
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    };
    let mut msg = LiveMessage::text(
        ctx.info.id.to_string(),
        chat_jid,
        sender_name,
        body,
        timestamp,
        source.is_from_me,
    );
    // The wire's per-message expiration becomes an absolute
    // expiry second, the only form the archive and the app's
    // expiry pass need.
    if let Some(expiration) = ctx.ephemeral_expiration {
        if expiration > 0 {
            msg.expires_at = timestamp + i64::from(expiration);
        }
    }
    msg.kind = msg_kind;
    msg.view_once = view_once;
    // A photo's re-download reference travels with the message so
    // the app can archive it: the photo's bytes stay fetchable
    // after this session's protocol cache is gone. Non-photos and
    // incomplete payloads yield no reference.
    msg.photo_ref = super::util::photo_ref_of(&ctx.message);
    // A voice message's reference travels the same way, so the
    // note stays fetchable for playback in later sessions.
    msg.voice_ref = super::util::voice_ref_of(&ctx.message);
    // A video's reference and its embedded thumbnail travel the
    // same way: the reference keeps the video fetchable for
    // playback in later sessions, and the thumbnail (a real
    // frame of the video, made by the sender's client) is the
    // video's visual identity until its bytes are played.
    msg.video_ref = super::util::video_ref_of(&ctx.message);
    msg.video_thumbnail = super::util::video_thumbnail_of(&ctx.message);
    msg.poster_ref = super::util::poster_ref_of(&ctx.message);
    if let Some((width, height)) = super::util::video_dimensions_of(&ctx.message) {
        msg.video_width = Some(width);
        msg.video_height = Some(height);
    }
    // A photo's embedded thumbnail and a sticker's reference
    // travel the same way, and so do the message's mentions: the
    // app resolves each mentioned JID to a display name at
    // render time.
    msg.photo_thumbnail = super::util::photo_thumbnail_of(&ctx.message);
    msg.sticker_ref = super::util::sticker_ref_of(&ctx.message);
    carry_media_extras(&mut msg, &ctx.message);
    msg.mentions = super::util::mentioned_jids_of(&ctx.message);
    // The envelope's server-asserted verification tier for the
    // sender, when it asserts one: the app badges from this,
    // and only at its top level. The history payload's message
    // shape carries no tier, so this live path is the tier's
    // only source.
    msg.sender_verified_level = ctx.info.verified_level.clone().filter(|l| !l.trim().is_empty());
    // Quote context, when the message carries one. The quoted
    // author resolves through the same book as the sender: the
    // wire carries only the author's JID, and painting its raw
    // user part would head every quote with a bare number.
    if let Some(quoted) = quoted_context(ctx) {
        msg.quoted_sender = quoted.0.map(|author_jid| book.author_label(&author_jid));
        msg.quoted_body = quoted.1;
    }
    // A link preview the sender's client attached travels with
    // the message; surface it as carried, never fetch it here.
    msg.link_preview = embedded_link_preview(&ctx.message);
    // The author JID travels with every message: replies quote it
    // as the context participant, group reactions target it.
    msg.sender_jid = Some(source.sender.to_string());
    // A poll creation's secret travels with the message so the
    // app can archive it with the poll and hand it back in later
    // sessions; without it the poll could neither be voted on nor
    // tallied after a restart. The creator is the message author.
    // A voice note's waveform travels from its wire payload,
    // never from a local guess (see voice_waveform_of).
    msg.voice_waveform = super::util::voice_waveform_of(&ctx.message);
    if matches!(msg.kind, LiveMessageKind::Poll { .. }) {
        if let Some((secret, _names)) = super::util::received_poll_secret(&ctx.message) {
            msg.poll_secret = Some(secret);
            msg.poll_creator = Some(source.sender.to_string());
        }
    }
    // An event creation's secret travels the same way, for the
    // same reason: responses and edits are encrypted under it.
    if matches!(msg.kind, LiveMessageKind::Event { .. }) {
        if let Some(secret) = super::util::received_event_secret(&ctx.message) {
            msg.event_secret = Some(secret);
            msg.event_creator = Some(source.sender.to_string());
        }
    }
    let (forwarded, score) = super::util::forwarding_of(&ctx.message);
    msg.forwarded = forwarded || score > 0;
    msg.forwarding_score = score;
    // A comment's parent linkage: an encrypted comment the
    // library decrypted arrives as its inner body, with the
    // parent post key carried on the context; a plain comment
    // wrapper names its target in the payload itself. Either
    // way the comment files in the post's own chat, threaded
    // under the post it names here.
    msg.comment_parent_id = ctx
        .comment_target
        .as_deref()
        .and_then(|key| key.id.clone())
        .filter(|id| !id.is_empty())
        .or_else(|| super::super::comments::comment_parent_id_of(&ctx.message));
    seal_view_once_content(&mut msg);
    Some((chat, msg))
}

/// Translates one channel history entry (from the library's
/// newsletter history fetch) into a message upsert for the
/// channel's chat. The classifier and body rules are the same
/// ones chat messages use; the envelope differs: the entry
/// carries the server ID channel reactions and votes key on,
/// the server's own reaction counts and poll tallies, and no
/// sender JID (a channel post's author is the channel; an
/// admin profile name rides along when the channel uses one).
/// An entry whose body the server withheld (a revoked update
/// keeps its envelope and loses its payload) renders as a
/// deleted-update placeholder, never as a blank bubble.
pub(in super::super) fn translate_newsletter_message(
    channel_jid: &str,
    entry: &whatsapp_rust::NewsletterMessage,
) -> LiveMessage {
    let (mut kind, view_once, body) = match entry.message.as_ref() {
        Some(proto) => {
            let text =
                proto.text_content().map(ToOwned::to_owned).or_else(|| structured_text(proto));
            let (mut kind, view_once) = classify_message(proto);
            if matches!(kind, LiveMessageKind::Text) && text.is_none() {
                kind = LiveMessageKind::Unsupported(unhandled_label(proto));
            }
            let body = body_for(&kind, view_once, text.as_deref());
            (kind, view_once, body)
        }
        None => {
            let kind = LiveMessageKind::Other("Deleted update".to_owned());
            let body = body_for(&kind, false, None);
            (kind, false, body)
        }
    };
    // The server's poll tallies key on the SHA-256 of the
    // option name; the creation payload the classifier read
    // holds the names, so the counts land on their options.
    if let LiveMessageKind::Poll { options, .. } = &mut kind {
        for (name, count) in options.iter_mut() {
            let hash = whatsapp_rust::wacore::poll::compute_option_hash(name);
            if let Some(vote) = entry.votes.iter().find(|v| v.option_hash == hash) {
                *count = u32::try_from(vote.count).unwrap_or(u32::MAX);
            }
        }
    }
    let id = entry
        .message_id
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("server:{}", entry.server_id));
    let timestamp = i64::try_from(entry.original_timestamp.unwrap_or(entry.timestamp))
        .unwrap_or(entry.timestamp.min(i64::MAX as u64) as i64);
    let mut msg = LiveMessage::text(
        id,
        channel_jid.to_owned(),
        entry.admin_profile.as_ref().map(|profile| profile.name.clone()),
        body,
        timestamp,
        entry.is_sender,
    );
    msg.server_id = Some(entry.server_id);
    msg.kind = kind;
    msg.view_once = view_once;
    msg.edited =
        matches!(entry.edit, whatsapp_rust::wacore::types::message::EditAttribute::AdminEdit);
    msg.forwarded = false;
    // The entry's own forward counter is NOT a forwarding
    // score: it counts how many times viewers forwarded the
    // post out of the channel, while the chat path's
    // forwarding_score is the chain length the message
    // travelled into its chat. A channel post carries no
    // incoming chain, so neither the "Forwarded" label nor
    // "Forwarded many times" can stand on it; the score
    // stays zero.
    msg.forwarding_score = 0;
    msg.reactions = entry
        .reactions
        .iter()
        .map(|r| (r.code.clone(), u32::try_from(r.count).unwrap_or(u32::MAX)))
        .collect();
    if let Some(proto) = entry.message.as_ref() {
        msg.photo_ref = super::util::photo_ref_of(proto);
        msg.voice_ref = super::util::voice_ref_of(proto);
        msg.video_ref = super::util::video_ref_of(proto);
        msg.video_thumbnail = super::util::video_thumbnail_of(proto);
        msg.poster_ref = super::util::poster_ref_of(proto);
        if let Some((width, height)) = super::util::video_dimensions_of(proto) {
            msg.video_width = Some(width);
            msg.video_height = Some(height);
        }
        msg.photo_thumbnail = super::util::photo_thumbnail_of(proto);
        msg.sticker_ref = super::util::sticker_ref_of(proto);
        msg.voice_waveform = super::util::voice_waveform_of(proto);
        carry_media_extras(&mut msg, proto);
        msg.link_preview = embedded_link_preview(proto);
    }
    seal_view_once_content(&mut msg);
    msg
}

/// Translates one live message addressed to `status@broadcast`
/// into a [`crate::LiveStatus`]. The classifier and body rules
/// are the same ones chat messages use, so a status reads
/// exactly like the same payload would in a conversation; only
/// the envelope differs (no chat, no archive, the author is the
/// identity). Returns `None` for payloads that carry no post at
/// all (sender-key distribution and other bookkeeping, the same
/// payloads [`translate_message`] drops).
pub(in super::super) fn translate_status(
    ctx: &MessageContext,
    book: &IdentityBook,
) -> Option<crate::LiveStatus> {
    let source = &ctx.info.source;
    let (kind, view_once) = classify_kind(ctx);
    if matches!(kind, LiveMessageKind::Other(_)) && ctx.message.text_content().is_none() {
        // Bookkeeping payloads (sender-key distribution arrives
        // as an unclassified protocol payload) are not posts.
        return None;
    }
    let text =
        ctx.message.text_content().map(ToOwned::to_owned).or_else(|| structured_text(&ctx.message));
    let mut kind = kind;
    if matches!(kind, LiveMessageKind::Text) && text.is_none() {
        kind = LiveMessageKind::Other(unhandled_label(&ctx.message));
    }
    let body = body_for(&kind, view_once, text.as_deref());
    let author_jid = source.sender.to_string();
    let author_name = if source.is_from_me {
        None
    } else {
        Some(book.sender_label(&author_jid, ctx.info.push_name.trim()))
    };
    Some(status_from_parts(
        ctx.info.id.to_string(),
        author_jid,
        author_name,
        body,
        ctx.info.timestamp.as_secs(),
        source.is_from_me,
        kind,
        &ctx.message,
    ))
}

/// Translates one history-sync payload from the status
/// conversation into a [`crate::LiveStatus`]: the server
/// redelivers the statuses it still holds at link time, which
/// is how the feed repopulates each session. Same drop rules
/// as the live path.
fn history_status(
    info: &whatsapp_rust::prelude::wa::WebMessageInfo,
    book: &IdentityBook,
) -> Option<crate::LiveStatus> {
    if info.ignore == Some(true) {
        return None;
    }
    let proto = info.message.as_option()?;
    let key = info.key.as_option()?;
    let id = key.id.clone()?;
    let from_me = key.from_me.unwrap_or(false);
    let (kind, view_once) = classify_message(proto);
    if matches!(kind, LiveMessageKind::Other(_)) && proto.text_content().is_none() {
        return None;
    }
    let text = proto.text_content().map(ToOwned::to_owned).or_else(|| structured_text(proto));
    let mut kind = kind;
    if matches!(kind, LiveMessageKind::Text) && text.is_none() {
        kind = LiveMessageKind::Other(unhandled_label(proto));
    }
    let body = body_for(&kind, view_once, text.as_deref());
    let author_jid = key
        .participant
        .clone()
        .or_else(|| info.participant.clone())
        .or_else(|| key.remote_jid.clone())?;
    let author_name = if from_me {
        None
    } else {
        let own_push_name =
            info.push_name.clone().filter(|n| !n.trim().is_empty() && !is_masked_phone_title(n));
        Some(
            book.name_for(&author_jid)
                .or(own_push_name)
                .or_else(|| book.phone_for(&author_jid))
                .unwrap_or_else(|| masked_user_part(&author_jid)),
        )
    };
    let timestamp = i64::try_from(info.message_timestamp.unwrap_or(0)).unwrap_or(0);
    Some(status_from_parts(id, author_jid, author_name, body, timestamp, from_me, kind, proto))
}

/// Assembles a [`crate::LiveStatus`] from translated parts and
/// the wire payload: the shared tail of the live and history
/// status translators (media references, the text background,
/// the video's stated duration).
#[allow(clippy::too_many_arguments)]
fn status_from_parts(
    id: String,
    author_jid: String,
    author_name: Option<String>,
    body: String,
    timestamp: i64,
    from_me: bool,
    kind: LiveMessageKind,
    proto: &whatsapp_rust::prelude::wa::Message,
) -> crate::LiveStatus {
    let (video_width, video_height) = super::util::video_dimensions_of(proto)
        .map(|(w, h)| (Some(w), Some(h)))
        .unwrap_or((None, None));
    crate::LiveStatus {
        id,
        author_jid,
        author_name,
        body,
        timestamp,
        from_me,
        kind,
        background_argb: proto
            .extended_text_message
            .as_option()
            .and_then(|ext| ext.background_argb),
        reactions: Vec::new(),
        my_reaction: None,
        photo_ref: super::util::photo_ref_of(proto),
        photo_thumbnail: super::util::photo_thumbnail_of(proto),
        video_ref: super::util::video_ref_of(proto),
        video_thumbnail: super::util::video_thumbnail_of(proto),
        poster_ref: super::util::poster_ref_of(proto),
        video_width,
        video_height,
    }
}

/// Classifies a message's rich kind from its protocol payload.
/// The fields of one event payload, in the backend's own
/// shape. Three consumers share this extraction: the
/// classifier (a received event becomes
/// [`LiveMessageKind::Event`]), the edit path (an edited event
/// becomes [`BackendEvent::EventEdited`]), and the session's
/// encrypted-edit decryption. The location is a label: the
/// place name when the payload states one, else its address,
/// else the formatted coordinates when that is all it states.
pub(in super::super) struct EventFields {
    /// Event name.
    pub name: String,
    /// Free-text details (may be empty).
    pub description: String,
    /// Start, unix seconds (0 when the payload stated none).
    pub start_time: i64,
    /// End, unix seconds (0 when the event has no end).
    pub end_time: i64,
    /// Place label (may be empty).
    pub location: String,
    /// Join/call link (may be empty).
    pub join_link: String,
    /// The event is a scheduled call.
    pub scheduled_call: bool,
    /// Extra guests are allowed.
    pub extra_guests: bool,
    /// The organizer cancelled the event.
    pub canceled: bool,
}

impl EventFields {
    /// The fields as a fresh message kind: no responses yet,
    /// no answer of mine.
    pub(in super::super) fn into_kind(self) -> LiveMessageKind {
        LiveMessageKind::Event {
            name: self.name,
            description: self.description,
            start_time: self.start_time,
            end_time: self.end_time,
            location: self.location,
            join_link: self.join_link,
            scheduled_call: self.scheduled_call,
            extra_guests: self.extra_guests,
            canceled: self.canceled,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        }
    }

    /// The fields as an edit report for one message.
    pub(in super::super) fn into_edited(
        self,
        chat_jid: String,
        message_id: String,
    ) -> BackendEvent {
        BackendEvent::EventEdited {
            chat_jid,
            message_id,
            name: self.name,
            description: self.description,
            start_time: self.start_time,
            end_time: self.end_time,
            location: self.location,
            join_link: self.join_link,
            scheduled_call: self.scheduled_call,
            extra_guests: self.extra_guests,
            canceled: self.canceled,
        }
    }
}

/// Extracts the backend's event fields from a wire event
/// payload. An absent name stays empty here; the card renders
/// the neutral fallback, the data never invents one.
pub(in super::super) fn event_fields(
    event: &whatsapp_rust::prelude::wa::message::EventMessage,
) -> EventFields {
    let location = event
        .location
        .as_option()
        .map(|loc| {
            let name = loc.name.clone().filter(|n| !n.trim().is_empty());
            let address = loc.address.clone().filter(|a| !a.trim().is_empty());
            match (name, address, loc.degrees_latitude, loc.degrees_longitude) {
                (Some(name), _, _, _) => name,
                (None, Some(address), _, _) => address,
                (None, None, Some(lat), Some(lng)) => format!("{lat:.5}, {lng:.5}"),
                _ => String::new(),
            }
        })
        .unwrap_or_default();
    EventFields {
        name: event.name.clone().unwrap_or_default(),
        description: event.description.clone().unwrap_or_default(),
        start_time: event.start_time.unwrap_or(0),
        end_time: event.end_time.unwrap_or(0),
        location,
        join_link: event.join_link.clone().unwrap_or_default(),
        scheduled_call: event.is_schedule_call.unwrap_or(false),
        extra_guests: event.extra_guests_allowed.unwrap_or(false),
        canceled: event.is_canceled.unwrap_or(false),
    }
}

/// Poll *votes* arrive encrypted as separate protocol messages;
/// they never reach this classifier (the session decrypts them
/// and reports them as `BackendEvent::PollVote`), so only poll
/// creations map here.
pub(in super::super) fn classify_kind(ctx: &MessageContext) -> (LiveMessageKind, bool) {
    classify_message(&ctx.message)
}

/// Classifies one protocol message; the second return value is the
/// view-once flag (set when the message arrived view-once wrapped).
pub(in super::super) fn classify_message(
    msg: &whatsapp_rust::prelude::wa::Message,
) -> (LiveMessageKind, bool) {
    // Wrapper layers are peeled before classifying: a photo sent
    // from the phone arrives inside a device-sent wrapper, media
    // in a disappearing chat inside an ephemeral wrapper, and
    // classifying the wrapper instead of the base made every such
    // message fall through to the Text fallback. The library's
    // base-message walk peels those layers; the view-once flag is
    // read off the wrapper walk separately, because the base walk
    // steps over that layer without exposing it.
    let view_once = super::util::proto_is_view_once(msg);
    let (kind, _) = classify_unwrapped(msg.get_base_message());
    (kind, view_once)
}

/// Classifies one already-unwrapped protocol message.
fn classify_unwrapped(msg: &whatsapp_rust::prelude::wa::Message) -> (LiveMessageKind, bool) {
    classify_unwrapped_deep(msg, 0)
}

/// The carousel kind of an interactive message, when the
/// message is a carousel: the cards with their titles, bodies
/// and button labels, under the message's own body text.
/// Shared by the interactive arm and the template arm, because
/// a template can wrap an interactive message of exactly this
/// shape.
fn carousel_kind(
    interactive: &whatsapp_rust::prelude::wa::message::InteractiveMessage,
) -> Option<LiveMessageKind> {
    use whatsapp_rust::prelude::wa::message::interactive_message::InteractiveMessage as InteractiveOneof;
    let Some(InteractiveOneof::CarouselMessage(carousel)) = &interactive.interactive_message else {
        return None;
    };
    let cards = carousel
        .cards
        .iter()
        .map(|card| {
            let body = card.body.as_option().and_then(|b| b.text.clone()).unwrap_or_default();
            let title = card
                .header
                .as_option()
                .and_then(|h| h.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| body.lines().next().unwrap_or_default().to_owned());
            let buttons = match &card.interactive_message {
                Some(InteractiveOneof::NativeFlowMessage(flow)) => {
                    flow.buttons.iter().filter_map(|b| b.name.clone()).collect()
                }
                _ => Vec::new(),
            };
            crate::LiveCard { title, body, image: None, buttons }
        })
        .collect();
    let body = interactive.body.as_option().and_then(|b| b.text.clone()).unwrap_or_default();
    Some(LiveMessageKind::Carousel { body, cards })
}

/// The kind of an interactive message: a carousel when it
/// carries one, otherwise the Buttons kind of its native-flow
/// button set. The body text is recovered by
/// `structured_text`, which reads the same field. A flow
/// button whose name this build does not know (a flow opener,
/// a payment or catalog action) carries no answer or local
/// action it can offer honestly, so it is skipped, the same
/// rule the hydrated-template arm applies to unknown button
/// kinds; when no button survives, the message still renders
/// its body under the Buttons kind rather than losing the
/// words. Shop and collection payloads return None and keep
/// the caller's fallthrough.
fn interactive_kind(
    interactive: &whatsapp_rust::prelude::wa::message::InteractiveMessage,
) -> Option<LiveMessageKind> {
    use whatsapp_rust::prelude::wa::message::interactive_message::InteractiveMessage as InteractiveOneof;
    if let Some(kind) = carousel_kind(interactive) {
        return Some(kind);
    }
    let Some(InteractiveOneof::NativeFlowMessage(flow)) = &interactive.interactive_message else {
        return None;
    };
    let buttons = flow
        .buttons
        .iter()
        .enumerate()
        .filter_map(|(index, button)| {
            native_flow_button(
                u32::try_from(index).unwrap_or(u32::MAX),
                button.name.as_deref()?,
                button.button_params_json.as_deref()?,
            )
        })
        .collect();
    Some(LiveMessageKind::Buttons {
        footer: interactive.footer.as_option().and_then(|f| f.text.clone()).unwrap_or_default(),
        buttons,
        flavor: crate::LiveButtonsFlavor::Interactive,
    })
}

/// One native-flow button, from its name and its parameter
/// JSON: a quick reply (answered by id), a URL button (opens
/// the link), a call button, or a copy-code button. The
/// parameter shapes are the ones the business platform
/// emits: `display_text` on all four, then `id`, `url`,
/// `phone_number`, or `copy_code`. Anything else (an
/// unparseable payload, a button without a label, a name
/// this build does not know) yields None.
fn native_flow_button(index: u32, name: &str, params_json: &str) -> Option<crate::LiveButton> {
    let params: serde_json::Value = serde_json::from_str(params_json).ok()?;
    let text = params.get("display_text")?.as_str().filter(|t| !t.trim().is_empty())?.to_owned();
    let field = |key: &str| {
        params.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned()
    };
    let (id, action) = match name {
        "quick_reply" => (field("id"), None),
        "cta_url" => (String::new(), Some(crate::LiveButtonAction::Url(field("url")))),
        "cta_call" => (String::new(), Some(crate::LiveButtonAction::Call(field("phone_number")))),
        "cta_copy" => (String::new(), Some(crate::LiveButtonAction::CopyCode(field("copy_code")))),
        _ => return None,
    };
    Some(crate::LiveButton { id, text, action, index })
}

/// The kind of a template message, when its words can be
/// recovered truthfully. The hydrated form (the dedicated
/// field, or the format oneof's hydrated variant) carries the
/// final text and the buttons with their actions, so it maps
/// to the Buttons kind; a wrapped interactive message maps to
/// its own kind. Everything else returns None and lets the
/// caller's fallthrough file the message as unsupported: the
/// legacy four-row form's text is a parameter skeleton (its
/// HighlyStructuredMessage parts carry a namespace, an element
/// name and parameter values, never the sentence), and a
/// hydrated text still holding "{{" placeholders has no
/// substitution values anywhere in its payload, so neither
/// can be painted without inventing words.
fn template_kind(
    template: &whatsapp_rust::prelude::wa::message::TemplateMessage,
) -> Option<LiveMessageKind> {
    use whatsapp_rust::prelude::wa::message::template_message::Format;
    if let Some(hydrated) = template.hydrated_template.as_option() {
        return Some(hydrated_template_kind(hydrated));
    }
    match &template.format {
        Some(Format::HydratedFourRowTemplate(hydrated)) => Some(hydrated_template_kind(hydrated)),
        Some(Format::InteractiveMessageTemplate(interactive)) => carousel_kind(interactive),
        Some(Format::FourRowTemplate(_)) => {
            Some(LiveMessageKind::Unsupported("Template message".to_owned()))
        }
        // The oneof is non-exhaustive in the pinned library: a
        // format this build does not know cannot be recovered
        // truthfully, so it takes the caller's unsupported
        // fallthrough like the legacy form does.
        Some(_) => None,
        None => None,
    }
}

/// The Buttons kind of one hydrated template: content text as
/// the body (recovered by `structured_text`, which reads the
/// same field), footer as the footer, and each button with
/// the action its payload declares. A content text still
/// holding parameter placeholders cannot be completed from
/// anything in the payload; when the hydrated title cannot
/// serve as the body either, the whole message files as
/// unsupported rather than painting the skeleton.
fn hydrated_template_kind(
    hydrated: &whatsapp_rust::prelude::wa::message::template_message::HydratedFourRowTemplate,
) -> LiveMessageKind {
    let content = hydrated.hydrated_content_text.clone().unwrap_or_default();
    // The one text that can still serve as the body when the
    // content cannot: the hydrated title, under the same
    // recovery rule `structured_text` applies.
    use whatsapp_rust::prelude::wa::message::template_message::hydrated_four_row_template::Title;
    let title_serves = matches!(&hydrated.title, Some(Title::HydratedTitleText(title))
        if !title.trim().is_empty() && !title.contains("{{"));
    if content.contains("{{") && !title_serves {
        return LiveMessageKind::Unsupported("Template message".to_owned());
    }
    let buttons = hydrated
        .hydrated_buttons
        .iter()
        .enumerate()
        .filter_map(|(index, button)| {
            use whatsapp_rust::prelude::wa::hydrated_template_button::HydratedButton;
            let (id, text, action) = match &button.hydrated_button {
                Some(HydratedButton::QuickReplyButton(reply)) => {
                    (reply.id.clone().unwrap_or_default(), reply.display_text.clone()?, None)
                }
                Some(HydratedButton::UrlButton(url_button)) => (
                    String::new(),
                    url_button.display_text.clone()?,
                    Some(crate::LiveButtonAction::Url(url_button.url.clone().unwrap_or_default())),
                ),
                Some(HydratedButton::CallButton(call_button)) => (
                    String::new(),
                    call_button.display_text.clone()?,
                    Some(crate::LiveButtonAction::Call(
                        call_button.phone_number.clone().unwrap_or_default(),
                    )),
                ),
                // The oneof is non-exhaustive in the pinned
                // library: a button kind this build does not
                // know carries no action it can offer honestly,
                // so the button is skipped.
                Some(_) => return None,
                None => return None,
            };
            // A button without a label carries nothing to pick
            // or press, the same rule the buttons-message arm
            // applies.
            if text.trim().is_empty() {
                return None;
            }
            // The index is the wire position, counted before
            // this filter dropped anything: a template answer
            // names the picked button by it.
            Some(crate::LiveButton {
                id,
                text,
                action,
                index: u32::try_from(index).unwrap_or(u32::MAX),
            })
        })
        .collect();
    LiveMessageKind::Buttons {
        footer: hydrated.hydrated_footer_text.clone().unwrap_or_default(),
        buttons,
        flavor: crate::LiveButtonsFlavor::Template,
    }
}

/// The recursive worker for [`classify_unwrapped`]: payloads
/// wrapped in a future-proof envelope (bot invocations, lottie
/// stickers, album children, questions, the v4 poll creation,
/// mention and spoiler wrappers) carry the real message inside
/// the envelope, so the classifier descends and classifies what
/// is actually there instead of labeling the envelope. The
/// depth bound keeps a pathological envelope-within-envelope
/// payload from recursing without limit.
fn classify_unwrapped_deep(
    msg: &whatsapp_rust::prelude::wa::Message,
    depth: u32,
) -> (LiveMessageKind, bool) {
    // A business content placeholder: the service withheld
    // the message's own content from linked devices. The
    // one type the wire defines masks a one-time passcode,
    // and WA Web classifies it as its own message kind (the
    // passcode notice), never as text: classify it here,
    // from the type the message carries, before any other
    // arm can claim the empty body.
    if let Some(placeholder) = msg.placeholder_message.as_option() {
        use whatsapp_rust::prelude::wa::message::placeholder_message::PlaceholderType;
        if placeholder.r#type == Some(PlaceholderType::MaskLinkedDevices) {
            return (LiveMessageKind::Notice(LiveNoticeKind::OneTimeCode), false);
        }
    }
    if depth < 4 {
        // A channel comment wraps the comment's own body in
        // its `message` field (the library's comments feature
        // builds exactly this shape): classify the body, not
        // the envelope, so a comment renders as the text or
        // media it actually is instead of a kind label.
        if let Some(inner) = msg.comment_message.as_option().and_then(|c| c.message.as_option()) {
            return classify_unwrapped_deep(inner.get_base_message(), depth + 1);
        }
        // An encrypted comment that reaches the classifier
        // still sealed has no readable body on this device:
        // the library decrypts the comments it can upstream
        // and delivers those as plain comments. It keeps its
        // truthful label here instead of falling through to
        // the Text fallback.
        if msg.enc_comment_message.as_option().is_some() {
            return (LiveMessageKind::Other("Channel comment".to_owned()), false);
        }
        let envelope = msg
            .bot_invoke_message
            .as_option()
            .or_else(|| msg.bot_task_message.as_option())
            .or_else(|| msg.bot_forwarded_message.as_option())
            .or_else(|| msg.lottie_sticker_message.as_option())
            .or_else(|| msg.associated_child_message.as_option())
            .or_else(|| msg.question_message.as_option())
            .or_else(|| msg.question_reply_message.as_option())
            .or_else(|| msg.poll_creation_message_v4.as_option())
            .or_else(|| msg.group_mentioned_message.as_option())
            .or_else(|| msg.status_mention_message.as_option())
            .or_else(|| msg.group_status_mention_message.as_option())
            .or_else(|| msg.spoiler_message.as_option())
            .or_else(|| msg.limit_sharing_message.as_option())
            .or_else(|| msg.audio_sticker_message.as_option())
            .or_else(|| msg.event_cover_image.as_option())
            .or_else(|| msg.poll_creation_option_image_message.as_option())
            .or_else(|| msg.status_add_yours.as_option())
            .or_else(|| msg.newsletter_scheduled_message.as_option());
        if let Some(inner) = envelope.and_then(|e| e.message.as_option()) {
            return classify_unwrapped_deep(inner.get_base_message(), depth + 1);
        }
    }
    if let Some(poll) = msg
        .poll_creation_message
        .as_option()
        .or_else(|| msg.poll_creation_message_v3.as_option())
        .or_else(|| msg.poll_creation_message_v2.as_option())
        .or_else(|| msg.poll_creation_message_v5.as_option())
        .or_else(|| msg.poll_creation_message_v6.as_option())
    {
        let options =
            poll.options.iter().map(|o| (o.option_name.clone().unwrap_or_default(), 0)).collect();
        let selectable = poll.selectable_options_count.unwrap_or(1);
        return (
            LiveMessageKind::Poll {
                question: poll.name.clone().unwrap_or_default(),
                options,
                multiple: selectable != 1,
                my_votes: Vec::new(),
                correct: super::super::poll_quiz::quiz_correct_index(poll),
            },
            false,
        );
    }
    if let Some(location) = msg.location_message.as_option() {
        let name = location
            .name
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| location.address.clone())
            .unwrap_or_else(|| "Shared location".to_owned());
        return (
            LiveMessageKind::Location {
                name,
                latitude: location.degrees_latitude.unwrap_or(0.0),
                longitude: location.degrees_longitude.unwrap_or(0.0),
            },
            false,
        );
    }
    if let Some(contact) = msg.contact_message.as_option() {
        // The phone lives inside the vCard text (a TEL line); parse
        // it when present, keep the neutral label otherwise.
        let phone = contact
            .vcard
            .as_deref()
            .and_then(vcard_phone)
            .unwrap_or_else(|| "Contact card".to_owned());
        let name = contact
            .display_name
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| contact.vcard.as_deref().and_then(vcard_fn_name))
            .unwrap_or_default();
        return (LiveMessageKind::Contact { name, phone }, false);
    }
    if let Some(buttons_message) = msg.buttons_message.as_option() {
        // A buttons message is its own kind, not text wearing
        // structure: the bubble renders the buttons,
        // and an answer names the picked button's wire id.
        // Buttons without a label carry nothing to pick and
        // are dropped, like the carousel's nameless flow
        // buttons below.
        let buttons = buttons_message
            .buttons
            .iter()
            .enumerate()
            .filter_map(|(index, button)| {
                let text = button
                    .button_text
                    .as_option()
                    .and_then(|t| t.display_text.clone())
                    .filter(|t| !t.trim().is_empty())?;
                Some(crate::LiveButton {
                    id: button.button_id.clone().unwrap_or_default(),
                    text,
                    action: None,
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                })
            })
            .collect();
        return (
            LiveMessageKind::Buttons {
                footer: buttons_message.footer_text.clone().unwrap_or_default(),
                buttons,
                flavor: crate::LiveButtonsFlavor::Buttons,
            },
            false,
        );
    }
    if let Some(list_message) = msg.list_message.as_option() {
        // A list message is its own kind: title in
        // the body, sections of pickable rows below it.
        let sections = list_message
            .sections
            .iter()
            .map(|section| crate::LiveListSection {
                title: section.title.clone().unwrap_or_default(),
                rows: section
                    .rows
                    .iter()
                    .map(|row| crate::LiveListRow {
                        id: row.row_id.clone().unwrap_or_default(),
                        title: row.title.clone().unwrap_or_default(),
                        description: row.description.clone().unwrap_or_default(),
                    })
                    .collect(),
            })
            .collect();
        return (
            LiveMessageKind::ListMsg {
                description: list_message.description.clone().unwrap_or_default(),
                button_label: list_message.button_text.clone().unwrap_or_default(),
                footer: list_message.footer_text.clone().unwrap_or_default(),
                sections,
            },
            false,
        );
    }
    if let Some(interactive) = msg.interactive_message.as_option() {
        if let Some(kind) = interactive_kind(interactive) {
            return (kind, false);
        }
    }
    if let Some(template) = msg.template_message.as_option() {
        // A template message is a business message with its
        // text and buttons resolved at send time: the hydrated
        // form carries the final words, so it renders as the
        // Buttons kind with the buttons' own actions. Forms
        // whose words cannot be recovered (the legacy
        // four-row form carries parameter placeholders, never
        // the substituted text) file as unsupported instead of
        // painting placeholder skeletons.
        if let Some(kind) = template_kind(template) {
            return (kind, false);
        }
    }
    if let Some(image) =
        msg.image_message.as_option().or_else(|| msg.instant_image_message.as_option())
    {
        // An instant image is an ImageMessage in its own slot
        // (field 135): same struct, same presentation, same
        // fetch rails as a regular photo.
        return (
            LiveMessageKind::Media {
                media: crate::MediaKind::Photo,
                caption: image.caption.clone().unwrap_or_default(),
                seconds: 0,
                size_bytes: image.file_length.unwrap_or(0),
            },
            false,
        );
    }
    if let Some(video) = msg.video_message.as_option().or_else(|| msg.ptv_message.as_option()) {
        // A PTV (a round video note) is a VideoMessage in its
        // own slot: same struct, same presentation, same fetch
        // rails.
        return (
            LiveMessageKind::Media {
                media: crate::MediaKind::Video,
                caption: video.caption.clone().unwrap_or_default(),
                seconds: video.seconds.unwrap_or(0),
                size_bytes: video.file_length.unwrap_or(0),
            },
            false,
        );
    }
    if msg.live_location_message.as_option().is_some() {
        // Viewing a live location is on the linked-devices
        // unsupported list, so on this device the message files
        // as an unsupported placeholder instead of a position
        // card: neither its coordinates nor its map snapshot
        // (see location_thumbnail_of) are carried any further.
        // A static location pin is a different payload and
        // keeps its card (the Location arm above).
        return (LiveMessageKind::Unsupported("Live location".to_owned()), false);
    }
    if let Some(array) = msg.contacts_array_message.as_option() {
        // A multi-contact share: the card shows the array's own
        // display name and the first contact's phone; the count
        // stands in the phone slot when the array carries
        // several contacts, so the card never pretends to be a
        // single person it is not.
        let first = array.contacts.first();
        let name = array
            .display_name
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| first.and_then(|c| c.display_name.clone()))
            .unwrap_or_default();
        let phone = if array.contacts.len() > 1 {
            format!("{} contacts", array.contacts.len())
        } else {
            first
                .and_then(|c| c.vcard.as_deref())
                .and_then(vcard_phone)
                .unwrap_or_else(|| "Contact card".to_owned())
        };
        return (LiveMessageKind::Contact { name, phone }, false);
    }
    if msg.album_message.as_option().is_some() {
        // An album header: its photos and videos arrive as
        // their own associated messages and group in the
        // stream; the header itself is a typed summary, never
        // a fake text.
        return (LiveMessageKind::Other("Album".to_owned()), false);
    }
    if let Some(label) = typed_summary_label(msg) {
        // Readable summary kinds (poll results, an added poll
        // option, a scheduled call, a sticker pack, a music
        // share): typed, with the text they carry as the body.
        return (LiveMessageKind::Other(label.to_owned()), false);
    }
    if let Some(event) = msg.event_message.as_option() {
        // An event renders as its own card kind, with the
        // payload's fields carried whole: a generic summary
        // line carrying only its name would lose the rest of
        // the payload's fields.
        return (event_fields(event).into_kind(), false);
    }
    if let Some(invite) = msg.group_invite_message.as_option() {
        let label = invite
            .group_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Group invite".to_owned());
        return (LiveMessageKind::Other(label), false);
    }
    if let Some(pin) = msg.pin_in_chat_message.as_option() {
        // A pin/unpin notice: the state change itself travels
        // as a MessagePinChanged event (see translate_special);
        // the message renders as the neutral system line that
        // names the act, like WhatsApp's own in-stream notice.
        let unpin = matches!(
            pin.r#type,
            Some(whatsapp_rust::prelude::wa::message::pin_in_chat_message::Type::UnpinForAll)
        );
        return (
            LiveMessageKind::Other(if unpin {
                "Unpinned a message".to_owned()
            } else {
                "Pinned a message".to_owned()
            }),
            false,
        );
    }
    if let Some(invite) = msg.newsletter_admin_invite_message.as_option() {
        let label = invite
            .newsletter_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Channel invite".to_owned());
        return (LiveMessageKind::Other(label), false);
    }
    if let Some(audio) = msg.audio_message.as_option() {
        // The ptt flag is the whole difference between a voice
        // note and an audio file: a payload with ptt set is a
        // voice note (waveform bubble, voice-note rails); a
        // payload without it is a file the sender attached (a
        // song, a recording), and it renders as a file card
        // with a duration, never as a voice note it is not.
        if audio.ptt.unwrap_or(false) {
            return (
                LiveMessageKind::Media {
                    media: crate::MediaKind::Voice,
                    caption: String::new(),
                    seconds: audio.seconds.unwrap_or(0),
                    size_bytes: audio.file_length.unwrap_or(0),
                },
                false,
            );
        }
        return (
            LiveMessageKind::Media {
                media: crate::MediaKind::Audio,
                caption: audio_format_label(audio.mimetype.as_deref()),
                seconds: audio.seconds.unwrap_or(0),
                size_bytes: audio.file_length.unwrap_or(0),
            },
            false,
        );
    }
    if let Some(document) = msg.document_message.as_option() {
        // The caption slot holds the sender's caption only;
        // the file's name, page count and thumbnail travel in
        // the message's own document fields (see
        // carry_media_extras).
        return (
            LiveMessageKind::Media {
                media: crate::MediaKind::Document,
                caption: document.caption.clone().unwrap_or_default(),
                seconds: 0,
                size_bytes: document.file_length.unwrap_or(0),
            },
            false,
        );
    }
    if let Some(sticker) = msg.sticker_message.as_option() {
        return (
            LiveMessageKind::Media {
                media: crate::MediaKind::Sticker,
                caption: String::new(),
                seconds: 0,
                size_bytes: sticker.file_length.unwrap_or(0),
            },
            false,
        );
    }
    if let Some(order) = msg.order_message.as_option() {
        // An order keeps its capability (id + token) on the
        // kind: without them the order-details fetch has
        // nothing to authorize with, and the message would
        // be only its recovered words. The body still comes
        // from the text recovery (the order's own message or
        // title), so previews and search keep the words.
        use whatsapp_rust::prelude::wa::message::order_message::OrderStatus;
        let status = match order.status {
            Some(OrderStatus::Inquiry) => "INQUIRY",
            Some(OrderStatus::Accepted) => "ACCEPTED",
            Some(OrderStatus::Declined) => "DECLINED",
            _ => "",
        };
        let order_token_value = order.token.clone().unwrap_or_default();
        return (
            LiveMessageKind::Order {
                order_id: order.order_id.clone().unwrap_or_default(),
                token: order_token_value,
                item_count: u32::try_from(order.item_count.unwrap_or(0)).unwrap_or(0),
                total_amount_1000: order.total_amount1000.unwrap_or(0),
                currency: order.total_currency_code.clone().unwrap_or_default(),
                status: status.to_owned(),
            },
            false,
        );
    }
    (LiveMessageKind::Text, false)
}

/// Extracts the link preview a sender's client attached to an
/// extended-text message: the page title and description it
/// generated, plus the URL it matched. This is the only source of
/// link previews: the receiving side never fetches a URL itself,
/// so a sender cannot learn the recipient's address or timing
/// from a planted link. A message whose extended text carries no
/// preview fields (an ordinary text or reply) yields `None`.
pub(in super::super) fn embedded_link_preview(
    msg: &whatsapp_rust::prelude::wa::Message,
) -> Option<LivePreview> {
    let extended = msg.get_base_message().extended_text_message.as_option()?;
    let title = extended.title.clone().unwrap_or_default();
    let description = extended.description.clone().unwrap_or_default();
    if title.is_empty() && description.is_empty() {
        return None;
    }
    Some(LivePreview {
        title,
        description,
        url: extended.matched_text.clone().unwrap_or_default(),
        thumbnail: super::util::preview_thumbnail_of(msg),
    })
}

/// The display label of an audio file, from the payload's MIME
/// type: an audio payload carries no file name, so the honest
/// label is its format. An absent or unrecognized type is just
/// an audio file.
fn audio_format_label(mimetype: Option<&str>) -> String {
    let subtype = mimetype
        .and_then(|m| m.split('/').nth(1))
        .map(|s| s.split(';').next().unwrap_or(s).trim().to_ascii_lowercase());
    let format = match subtype.as_deref() {
        Some("mpeg") => Some("MP3"),
        Some("mp4") | Some("m4a") | Some("x-m4a") => Some("M4A"),
        Some("ogg") | Some("opus") => Some("OGG"),
        Some("wav") | Some("x-wav") => Some("WAV"),
        Some("flac") => Some("FLAC"),
        Some("aac") => Some("AAC"),
        Some("webm") => Some("WebM"),
        _ => None,
    };
    match format {
        Some(format) => format!("{format} audio file"),
        None => "Audio file".to_owned(),
    }
}

/// Extracts (author JID, excerpt) when a message quotes another
/// one: the context info of an extended-text message carries the
/// stanza id + participant + quoted payload. The author crosses
/// as its JID; the caller resolves it to a display name through
/// the identity book, like any sender.
pub(in super::super) fn quoted_context(
    ctx: &MessageContext,
) -> Option<(Option<String>, Option<String>)> {
    let extended = ctx.message.get_base_message().extended_text_message.as_option()?;
    let context = extended.context_info.as_option()?;
    context.stanza_id.as_ref()?;
    let excerpt =
        context.quoted_message.as_option().and_then(|q| q.text_content().map(ToOwned::to_owned));
    let sender = context.participant.clone();
    Some((sender, excerpt))
}

/// The effective mute state of a sync `MuteAction` at
/// `now_ms`. The action's flag alone is not the whole story: a
/// timed mute carries a positive end timestamp and stops being
/// a mute once it passes. The indefinite spelling is `-1` (what
/// the library's own `mute_chat` sends); a missing end is read
/// the same way.
pub(in super::super) fn mute_action_state(
    action: &whatsapp_rust::prelude::wa::sync_action_value::MuteAction,
    now_ms: i64,
) -> bool {
    if action.muted != Some(true) {
        return false;
    }
    match action.mute_end_timestamp {
        Some(end) if end > 0 => end > now_ms,
        _ => true,
    }
}

/// The end of a sync `MuteAction` as unix seconds, for the app
/// to show and to lift the mute locally when it passes. `0`
/// when the action is not a timed mute: unmuted, indefinite
/// (the `-1` spelling), or an end already in the past (the
/// state helper reports those unmuted, so no end survives).
pub(in super::super) fn mute_action_until(
    action: &whatsapp_rust::prelude::wa::sync_action_value::MuteAction,
) -> i64 {
    if action.muted != Some(true) {
        return 0;
    }
    match action.mute_end_timestamp {
        Some(end) if end > 0 => end / 1000,
        _ => 0,
    }
}

/// The pin state of a sync `PinAction`. The flag is the whole
/// story: only an explicit `true` pins; `false` and an absent
/// flag both report unpinned.
pub(in super::super) fn pin_action_state(
    action: &whatsapp_rust::prelude::wa::sync_action_value::PinAction,
) -> bool {
    action.pinned == Some(true)
}

/// The archive state of a sync `ArchiveChatAction`. As with
/// pin, only an explicit `true` archives; `false` and an absent
/// flag both report unarchived. The action's message range is
/// deliberately not read: it spans which messages the archive
/// covers, not whether the chat is archived.
pub(in super::super) fn archive_action_state(
    action: &whatsapp_rust::prelude::wa::sync_action_value::ArchiveChatAction,
) -> bool {
    action.archived == Some(true)
}

/// The star state of a sync `StarAction`. As with pin, only
/// an explicit `true` stars; `false` and an absent flag both
/// report unstarred.
pub(in super::super) fn star_action_state(
    action: &whatsapp_rust::prelude::wa::sync_action_value::StarAction,
) -> bool {
    action.starred == Some(true)
}

/// The read state of a sync `MarkChatAsReadAction`, as
/// `(read, unread_count)`. Only an explicit `read: true` marks
/// the chat read, and then the count is 0. Anything else is the
/// mark-as-unread form, whose count is the number of messages
/// the action's message range lists as unread (0 when the
/// range is absent or lists none); how a zero count renders as
/// a badge is the app's decision, not the wire's.
pub(in super::super) fn mark_read_action_state(
    action: &whatsapp_rust::prelude::wa::sync_action_value::MarkChatAsReadAction,
) -> (bool, u32) {
    if action.read == Some(true) {
        return (true, 0);
    }
    let listed = action
        .message_range
        .as_option()
        .map_or(0, |range| u32::try_from(range.messages.len()).unwrap_or(u32::MAX));
    (false, listed)
}

/// The bound of a sync `ClearChatAction`: the message
/// range's last-message timestamp (Unix seconds, the unit
/// message timestamps use). Messages stamped after it are
/// not the clear's to remove. `None` when the action carries
/// no range, or the range carries no bound; the clear then
/// covers the whole chat.
pub(in super::super) fn clear_chat_bound(
    action: &whatsapp_rust::prelude::wa::sync_action_value::ClearChatAction,
) -> Option<i64> {
    action.message_range.as_option().and_then(|range| range.last_message_timestamp)
}

/// Wall-clock milliseconds since the Unix epoch (0 if the
/// system clock is set before it).
pub(super) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
