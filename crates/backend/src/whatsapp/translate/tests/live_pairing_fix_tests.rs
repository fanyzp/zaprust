use super::{
    body_for, call_record_of, classify_message, pairing_error_message, structured_text,
    translate_history_sync, unhandled_label,
};
use crate::{BackendEvent, EventSink, LiveChatKind, LiveMessageKind, MediaKind};
use whatsapp_rust::prelude::wa;
use whatsapp_rust::prelude::{MessageBuilderExt, MessageField};

fn image_proto(caption: Option<&str>) -> wa::Message {
    let mut image = wa::message::ImageMessage::default();
    image.caption = caption.map(ToOwned::to_owned);
    let mut msg = wa::Message::default();
    msg.image_message = MessageField::some(image);
    msg
}

fn wrap_device_sent(inner: wa::Message) -> wa::Message {
    let mut dsm = wa::message::DeviceSentMessage::default();
    dsm.message = MessageField::some(inner);
    let mut msg = wa::Message::default();
    msg.device_sent_message = MessageField::some(dsm);
    msg
}

/// Messages sent from the phone arrive device-sent
/// wrapped: the classifier must inspect the base message,
/// not the wrapper, or they render as literal placeholder
/// text bubbles.
#[test]
fn device_sent_photo_classifies_as_media() {
    let (kind, view_once) = classify_message(&wrap_device_sent(image_proto(None)));
    assert!(!view_once);
    assert!(matches!(kind, LiveMessageKind::Media { media: MediaKind::Photo, .. }));
    assert_eq!(body_for(&kind, view_once, None), "Photo");
}

#[test]
fn device_sent_photo_caption_becomes_the_body() {
    let (kind, view_once) = classify_message(&wrap_device_sent(image_proto(Some("beach day"))));
    assert_eq!(body_for(&kind, view_once, None), "beach day");
}

#[test]
fn view_once_caption_stays_sealed() {
    let mut wrapper = wa::message::FutureProofMessage::default();
    wrapper.message = MessageField::some(image_proto(Some("secret")));
    let mut msg = wa::Message::default();
    msg.view_once_message = MessageField::some(wrapper);
    let (kind, view_once) = classify_message(&msg);
    assert!(view_once);
    assert_eq!(body_for(&kind, view_once, None), "Photo");
}

fn history_info(id: &str, from_me: bool, ts: u64, message: wa::Message) -> wa::WebMessageInfo {
    let mut key = wa::MessageKey::default();
    key.id = Some(id.to_owned());
    key.from_me = Some(from_me);
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(message);
    info.message_timestamp = Some(ts);
    info
}

/// The roster path that was missing entirely: a history sync
/// payload must become a titled, unread-carrying chat upsert
/// plus typed message upserts, with no placeholder body
/// anywhere.
#[test]
fn history_sync_conversation_becomes_roster() {
    let mut text = wa::Message::default();
    text.conversation = Some("hello there".to_owned());
    let mut conv = wa::Conversation::default();
    conv.id = "12345@g.us".to_owned();
    conv.name = Some("Weekend Hikers".to_owned());
    conv.unread_count = Some(3);
    conv.archived = Some(true);
    conv.messages = vec![
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(history_info("m1", false, 100, text));
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(history_info(
                "m2",
                true,
                200,
                wrap_device_sent(image_proto(None)),
            ));
            e
        },
    ];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];

    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();

    let chat = events.iter().find_map(|e| match e {
        BackendEvent::ChatUpsert(c) => Some(c),
        _ => None,
    });
    let chat = chat.expect("a chat upsert is emitted");
    assert_eq!(chat.title, "Weekend Hikers");
    assert_eq!(chat.unread, 3);
    assert!(chat.archived);
    assert_eq!(chat.preview, "Photo");

    let bodies: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m.body.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(bodies, vec!["hello there", "Photo"]);
    assert!(bodies.iter().all(|b| *b != "[non-text message]"));
}

/// The link-time star import's second path: a history
/// message whose payload carries the account's star
/// (WebMessageInfo.starred) arrives starred, so a message
/// the phone had starred before linking is starred in the
/// archive whichever sync lands first; a message without
/// the flag arrives unstarred.
/// History translation also reads the wire's
/// per-message status for outgoing messages, so a fresh
/// link restores the ticks the peer already earned.
#[test]
fn history_sync_message_carries_its_delivery_status() {
    let mut text = wa::Message::default();
    text.conversation = Some("hello".to_owned());
    let mut read_info = history_info("r1", true, 100, text.clone());
    read_info.status = Some(wa::web_message_info::Status::Read);
    let mut sent_info = history_info("r2", true, 200, text);
    sent_info.status = Some(wa::web_message_info::Status::ServerAck);
    let mut conv = wa::Conversation::default();
    conv.id = "12345@s.whatsapp.net".to_owned();
    conv.messages = vec![
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(read_info);
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(sent_info);
            e
        },
    ];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    let deliveries: Vec<(&str, Option<crate::DeliveryState>)> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some((m.id.as_str(), m.delivery)),
            _ => None,
        })
        .collect();
    assert_eq!(
        deliveries,
        vec![("r1", Some(crate::DeliveryState::Read)), ("r2", Some(crate::DeliveryState::Sent)),]
    );
}

#[test]
fn history_sync_message_carries_its_star() {
    let mut text = wa::Message::default();
    text.conversation = Some("keep this one".to_owned());
    let mut starred_info = history_info("s1", false, 100, text.clone());
    starred_info.starred = Some(true);
    let plain_info = history_info("s2", false, 200, text);
    let mut conv = wa::Conversation::default();
    conv.id = "12345@s.whatsapp.net".to_owned();
    conv.messages = vec![
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(starred_info);
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(plain_info);
            e
        },
    ];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];

    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();

    let stars: Vec<(&str, bool)> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some((m.id.as_str(), m.starred)),
            _ => None,
        })
        .collect();
    assert_eq!(stars, vec![("s1", true), ("s2", false)]);
}

fn history_events(conv_id: &str, infos: Vec<wa::WebMessageInfo>) -> Vec<BackendEvent> {
    let mut conv = wa::Conversation::default();
    conv.id = conv_id.to_owned();
    conv.messages = infos
        .into_iter()
        .map(|info| {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(info);
            e
        })
        .collect();
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    rx.try_iter().collect()
}

fn upserts(events: &[BackendEvent]) -> Vec<&crate::LiveMessage> {
    events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m),
            _ => None,
        })
        .collect()
}

fn media_image() -> wa::Message {
    let mut image = wa::message::ImageMessage::default();
    image.direct_path = Some("/v/t62.7119-24/abc".to_owned());
    image.media_key = Some(vec![7u8; 32]);
    image.file_sha256 = Some(vec![8u8; 32]);
    image.file_enc_sha256 = Some(vec![9u8; 32]);
    image.file_length = Some(4321);
    image.jpeg_thumbnail = Some(vec![0xFF, 0xD8, 0xFF]);
    let mut msg = wa::Message::default();
    msg.image_message = MessageField::some(image);
    msg
}

/// A view-once photo's media reference and wire thumbnail
/// are sealed at translation: a linked device never holds
/// a fetch path or a preview for sealed content. The plain
/// photo beside it keeps both, so the seal is what the
/// assertions measure.
#[test]
fn history_view_once_photo_is_sealed() {
    let mut wrapper = wa::message::FutureProofMessage::default();
    wrapper.message = MessageField::some(media_image());
    let mut sealed = wa::Message::default();
    sealed.view_once_message = MessageField::some(wrapper);
    let events = history_events(
        "12345@s.whatsapp.net",
        vec![
            history_info("plain", false, 100, media_image()),
            history_info("once", false, 200, sealed),
        ],
    );
    let msgs = upserts(&events);
    assert_eq!(msgs.len(), 2);
    let plain = msgs.iter().find(|m| m.id == "plain").expect("plain upsert");
    assert!(!plain.view_once);
    assert!(plain.photo_ref.is_some(), "a plain photo keeps its reference");
    assert!(plain.photo_thumbnail.is_some(), "a plain photo keeps its thumbnail");
    let once = msgs.iter().find(|m| m.id == "once").expect("view-once upsert");
    assert!(once.view_once);
    assert!(once.photo_ref.is_none(), "a view-once photo carries no fetch reference");
    assert!(once.photo_thumbnail.is_none(), "a view-once photo carries no thumbnail");
}

/// A view-once photo's caption is sealed with its reference
/// and thumbnail: the Media kind must not carry the caption
/// into the archive or any glanceable surface.
#[test]
fn history_view_once_photo_caption_is_sealed() {
    let mut image = wa::message::ImageMessage::default();
    image.direct_path = Some("/v/t62.7119-24/abc".to_owned());
    image.media_key = Some(vec![7u8; 32]);
    image.file_sha256 = Some(vec![8u8; 32]);
    image.file_enc_sha256 = Some(vec![9u8; 32]);
    image.caption = Some("a caption that must not survive".to_owned());
    let mut inner = wa::Message::default();
    inner.image_message = MessageField::some(image);
    let mut wrapper = wa::message::FutureProofMessage::default();
    wrapper.message = MessageField::some(inner);
    let mut sealed = wa::Message::default();
    sealed.view_once_message = MessageField::some(wrapper);
    let events =
        history_events("12345@s.whatsapp.net", vec![history_info("once", false, 200, sealed)]);
    let msgs = upserts(&events);
    let once = msgs.iter().find(|m| m.id == "once").expect("view-once upsert");
    assert!(once.view_once);
    match &once.kind {
        crate::LiveMessageKind::Media { caption, .. } => {
            assert!(caption.is_empty(), "the view-once caption is cleared, got {caption:?}");
        }
        other => panic!("expected a media kind, got {other:?}"),
    }
    assert_eq!(once.body, "Photo", "the body stays the kind label, never the caption");
}

/// The forwarding chain count rides the wire context into
/// the translated message, beside the forwarded flag.
#[test]
fn history_forwarded_message_carries_its_score() {
    let mut context = wa::ContextInfo::default();
    context.is_forwarded = Some(true);
    context.forwarding_score = Some(7);
    let forwarded = wa::Message::text_with_context("passed along", context);
    let mut plain = wa::Message::default();
    plain.conversation = Some("first hand".to_owned());
    let events = history_events(
        "12345@s.whatsapp.net",
        vec![history_info("fwd", false, 100, forwarded), history_info("plain", false, 200, plain)],
    );
    let msgs = upserts(&events);
    let fwd = msgs.iter().find(|m| m.id == "fwd").expect("forwarded upsert");
    assert!(fwd.forwarded);
    assert_eq!(fwd.forwarding_score, 7);
    let plain = msgs.iter().find(|m| m.id == "plain").expect("plain upsert");
    assert!(!plain.forwarded);
    assert_eq!(plain.forwarding_score, 0);
}

/// A broadcast list in a history payload files no chat and
/// none of its messages: broadcast lists are not
/// conversations on a linked device.
#[test]
fn history_broadcast_list_is_dropped() {
    let mut text = wa::Message::default();
    text.conversation = Some("one to many".to_owned());
    let events = history_events("12345@broadcast", vec![history_info("b1", false, 100, text)]);
    assert!(
        events.iter().all(|e| !matches!(e, BackendEvent::ChatUpsert(_))),
        "no chat upsert for a broadcast list: {events:?}"
    );
    assert!(upserts(&events).is_empty(), "no message upserts for a broadcast list");
}

/// Identity resolution across every source a payload carries:
/// a group sender keyed by LID resolves through the mapping
/// to the saved contact name (which beats the push name), a
/// LID direct chat with only a mapping gets the formatted
/// phone number, a push name filed under the phone-number form
/// names the LID chat, and a group with no subject anywhere is
/// reported unresolved so the session can heal it.
#[test]
fn history_sync_resolves_identities_from_every_payload_source() {
    let mut text = wa::Message::default();
    text.conversation = Some("halo semua".to_owned());
    let mut key = wa::MessageKey::default();
    key.id = Some("g1".to_owned());
    key.from_me = Some(false);
    key.participant = Some("57243458396358@lid".to_owned());
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(text);
    info.message_timestamp = Some(300);

    let mut group = wa::Conversation::default();
    group.id = "120363430176830545@g.us".to_owned();
    group.messages = vec![{
        let mut e = wa::HistorySyncMsg::default();
        e.message = MessageField::some(info);
        e
    }];

    let mut lid_dm = wa::Conversation::default();
    lid_dm.id = "128815045062660@lid".to_owned();

    let mut push_dm = wa::Conversation::default();
    push_dm.id = "21750217740322@lid".to_owned();

    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![group, lid_dm, push_dm];
    sync.pushnames = vec![
        {
            let mut p = wa::Pushname::default();
            p.id = Some("6281234567890@s.whatsapp.net".to_owned());
            p.pushname = Some("Bima".to_owned());
            p
        },
        {
            let mut p = wa::Pushname::default();
            p.id = Some("628111222333@s.whatsapp.net".to_owned());
            p.pushname = Some("Sari".to_owned());
            p
        },
    ];
    sync.phone_number_to_lid_mappings = vec![
        {
            let mut m = wa::PhoneNumberToLIDMapping::default();
            m.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
            m.lid_jid = Some("57243458396358@lid".to_owned());
            m
        },
        {
            let mut m = wa::PhoneNumberToLIDMapping::default();
            m.pn_jid = Some("6289876543210@s.whatsapp.net".to_owned());
            m.lid_jid = Some("128815045062660@lid".to_owned());
            m
        },
        {
            let mut m = wa::PhoneNumberToLIDMapping::default();
            m.pn_jid = Some("628111222333@s.whatsapp.net".to_owned());
            m.lid_jid = Some("21750217740322@lid".to_owned());
            m
        },
    ];
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];

    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let (unresolved, _retry_marks) =
        translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();

    let title_of = |jid: &str| {
        events.iter().find_map(|e| match e {
            BackendEvent::ChatUpsert(c) if c.jid == jid => Some(c.title.clone()),
            _ => None,
        })
    };
    assert_eq!(title_of("128815045062660@lid").as_deref(), Some("+6289876543210"));
    assert_eq!(title_of("21750217740322@lid").as_deref(), Some("Sari"));
    assert_eq!(title_of("120363430176830545@g.us").as_deref(), Some("120363430176830545"));

    let sender = events.iter().find_map(|e| match e {
        BackendEvent::MessageUpsert(m) => m.sender.clone(),
        _ => None,
    });
    assert_eq!(sender.as_deref(), Some("Bima Prasetyo"), "saved name beats push name");

    let named: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::SenderNamed { sender_jid, name } => {
                Some((sender_jid.as_str(), name.as_str()))
            }
            _ => None,
        })
        .collect();
    assert!(named.contains(&("57243458396358@lid", "Bima Prasetyo")));

    assert_eq!(
        unresolved,
        vec![
            ("120363430176830545@g.us".to_owned(), LiveChatKind::Group),
            ("128815045062660@lid".to_owned(), LiveChatKind::Dm),
        ],
        "the subjectless group and the number-titled DM stay unresolved: \
         a formatted number is a displayed fallback, not a resolution"
    );
}

/// A 1:1 history payload names no participant: the author
/// of an incoming message is the conversation's other party
/// (the key's remote JID), resolved through the book like
/// any other sender.
#[test]
fn history_dm_messages_name_the_peer_as_author() {
    let dm_info = |id: &str, from_me: bool, ts: u64, body: &str| {
        let mut text = wa::Message::default();
        text.conversation = Some(body.to_owned());
        let mut key = wa::MessageKey::default();
        key.id = Some(id.to_owned());
        key.from_me = Some(from_me);
        key.remote_jid = Some("62812345@s.whatsapp.net".to_owned());
        let mut info = wa::WebMessageInfo::default();
        info.key = MessageField::some(key);
        info.message = MessageField::some(text);
        info.message_timestamp = Some(ts);
        info
    };
    let mut conv = wa::Conversation::default();
    conv.id = "62812345@s.whatsapp.net".to_owned();
    conv.messages = vec![
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(dm_info("d1", false, 100, "from them"));
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(dm_info("d2", true, 200, "from me"));
            e
        },
    ];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];
    sync.pushnames = vec![{
        let mut p = wa::Pushname::default();
        p.id = Some("62812345@s.whatsapp.net".to_owned());
        p.pushname = Some("Peer Name".to_owned());
        p
    }];

    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    let msgs: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m),
            _ => None,
        })
        .collect();
    assert_eq!(msgs.len(), 2);
    let incoming = msgs.iter().find(|m| m.id == "d1").expect("the incoming message");
    assert!(!incoming.from_me);
    assert_eq!(incoming.sender_jid.as_deref(), Some("62812345@s.whatsapp.net"));
    assert_eq!(incoming.sender.as_deref(), Some("Peer Name"));
    let outgoing = msgs.iter().find(|m| m.id == "d2").expect("the outgoing message");
    assert!(outgoing.from_me);
    assert_eq!(outgoing.sender, None);
}

/// The same author fallback without any name source: the
/// sender label is the formatted phone number, never None
/// (None would render the message as the owner's own).
#[test]
fn history_dm_author_falls_back_to_the_formatted_number() {
    let mut text = wa::Message::default();
    text.conversation = Some("hello".to_owned());
    let mut key = wa::MessageKey::default();
    key.id = Some("d1".to_owned());
    key.from_me = Some(false);
    key.remote_jid = Some("62812345@s.whatsapp.net".to_owned());
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(text);
    info.message_timestamp = Some(100);
    let mut conv = wa::Conversation::default();
    conv.id = "62812345@s.whatsapp.net".to_owned();
    conv.messages = vec![{
        let mut e = wa::HistorySyncMsg::default();
        e.message = MessageField::some(info);
        e
    }];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];

    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    let msg = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m),
            _ => None,
        })
        .expect("the message is emitted");
    assert_eq!(msg.sender.as_deref(), Some("+62812345"));
}

/// A direct chat whose only identity is its number keeps
/// the formatted number as its displayed title but is
/// reported unresolved, so the heal pass can still bring a
/// saved name learned later; a chat with a name-grade title
/// is settled.
#[test]
fn history_number_titled_dm_stays_unresolved() {
    let mut number_only = wa::Conversation::default();
    number_only.id = "62812345@s.whatsapp.net".to_owned();
    let mut named = wa::Conversation::default();
    named.id = "62899999@s.whatsapp.net".to_owned();
    named.name = Some("Named Friend".to_owned());
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![number_only, named];

    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let (unresolved, _marks) =
        translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    let title_of = |jid: &str| {
        events.iter().find_map(|e| match e {
            BackendEvent::ChatUpsert(c) if c.jid == jid => Some(c.title.clone()),
            _ => None,
        })
    };
    assert_eq!(title_of("62812345@s.whatsapp.net").as_deref(), Some("+62812345"));
    assert_eq!(title_of("62899999@s.whatsapp.net").as_deref(), Some("Named Friend"));
    assert!(unresolved.contains(&("62812345@s.whatsapp.net".to_owned(), LiveChatKind::Dm)));
    assert!(!unresolved.contains(&("62899999@s.whatsapp.net".to_owned(), LiveChatKind::Dm)));
}

/// A direct chat whose last sender resolved only to the
/// formatted phone number (the book's number fallback, not
/// a name): the displayed title is that number, but the
/// chat is still reported unresolved so the heal pass can
/// bring a saved name learned later. Before the fix the
/// sender fallback accepted the formatted number as a
/// name-grade title and the chat was never healed.
#[test]
fn history_dm_titled_by_a_formatted_number_sender_stays_unresolved() {
    let mut text = wa::Message::default();
    text.conversation = Some("hello".to_owned());
    let mut key = wa::MessageKey::default();
    key.id = Some("d1".to_owned());
    key.from_me = Some(false);
    key.remote_jid = Some("6281234567849@s.whatsapp.net".to_owned());
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(text);
    info.message_timestamp = Some(100);
    let mut conv = wa::Conversation::default();
    conv.id = "6281234567849@s.whatsapp.net".to_owned();
    conv.messages = vec![{
        let mut e = wa::HistorySyncMsg::default();
        e.message = MessageField::some(info);
        e
    }];
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let (unresolved, _marks) =
        translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    let title = events.iter().find_map(|e| match e {
        BackendEvent::ChatUpsert(c) => Some(c.title.clone()),
        _ => None,
    });
    assert_eq!(title.as_deref(), Some("+6281234567849"));
    assert!(
        unresolved.contains(&("6281234567849@s.whatsapp.net".to_owned(), LiveChatKind::Dm)),
        "a formatted-number title is a label, not a resolution"
    );
    assert!(super::is_formatted_phone_title("+6281234567849"));
    assert!(!super::is_formatted_phone_title("Named Friend"));
    assert!(!super::is_formatted_phone_title("+62 8123 4567 849"));
}

/// The server-masked phone form the owner saw as a chat
/// title: `+62`, every middle digit replaced by one mask
/// glyph, the last two digits visible. In both mask-glyph
/// spellings (bullet operator and bullet) the payload name
/// is a placeholder, not a name: the history title falls
/// back to the full formatted number and the chat is
/// reported unresolved, so the heal pass can still bring
/// the saved contact name.
#[test]
fn history_server_masked_dm_title_is_not_a_name() {
    for masked in [
        "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49",
        "+62\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}49",
    ] {
        assert!(super::is_masked_phone_title(masked), "the shape is recognised: {masked}");
        let mut conv = wa::Conversation::default();
        conv.id = "6281234567849@s.whatsapp.net".to_owned();
        conv.name = Some(masked.to_owned());
        let mut sync = wa::HistorySync::default();
        sync.conversations = vec![conv];
        let (tx, rx) = std::sync::mpsc::sync_channel(16);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let (unresolved, _marks) =
            translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
        let events: Vec<BackendEvent> = rx.try_iter().collect();
        let title = events.iter().find_map(|e| match e {
            BackendEvent::ChatUpsert(c) => Some(c.title.clone()),
            _ => None,
        });
        assert_eq!(
            title.as_deref(),
            Some("+6281234567849"),
            "the masked payload name never becomes the title: {masked}"
        );
        assert!(
            unresolved.contains(&("6281234567849@s.whatsapp.net".to_owned(), LiveChatKind::Dm)),
            "a server-masked title stays healable"
        );
        assert!(
            super::title_is_unresolved(masked, "6281234567849@s.whatsapp.net"),
            "the heal check recognises the server mask"
        );
    }
    // A real name that merely contains digits and a plus is
    // not the masked shape and is never eaten.
    assert!(!super::is_masked_phone_title("Maulana - IF'26"));
    assert!(!super::is_masked_phone_title("+6281234567849"));
    assert!(!super::title_is_unresolved("Named Friend", "62899999@s.whatsapp.net"));
}

fn call_log_record() -> whatsapp_rust::prelude::wa::CallLogRecord {
    use whatsapp_rust::prelude::wa::call_log_record::CallResult;
    let mut record = whatsapp_rust::prelude::wa::CallLogRecord::default();
    record.call_id = Some("call-1".to_owned());
    record.call_creator_jid = Some("628111@s.whatsapp.net".to_owned());
    record.call_result = Some(CallResult::Connected);
    record.is_video = Some(true);
    record.duration = Some(125);
    record.start_time = Some(1_700_000_000);
    record
}

/// A synced call record files under the other party for an
/// incoming call, under the first non-creator participant for
/// an outgoing one, and under the group for a group call.
/// Direction comes from the event's own from_me, never from
/// the record's unreliable is_incoming flag.
#[test]
fn call_record_files_under_the_right_chat() {
    let record = call_log_record();
    let incoming = call_record_of(&record, None, Some(false), None, None).unwrap();
    assert_eq!(incoming.chat_jid, "628111@s.whatsapp.net");
    assert!(!incoming.outgoing && !incoming.missed);
    assert!(incoming.video);
    assert_eq!(incoming.duration_secs, 125);
    assert_eq!(incoming.started_at, 1_700_000_000);

    let mut outgoing_record = call_log_record();
    let mut participant = whatsapp_rust::prelude::wa::call_log_record::ParticipantInfo::default();
    participant.user_jid = Some("628222@s.whatsapp.net".to_owned());
    outgoing_record.participants = vec![participant];
    let outgoing = call_record_of(&outgoing_record, None, Some(true), None, None).unwrap();
    assert_eq!(outgoing.chat_jid, "628222@s.whatsapp.net");
    assert!(outgoing.outgoing && !outgoing.missed);

    let mut group_record = call_log_record();
    group_record.group_jid = Some("120363@g.us".to_owned());
    let group = call_record_of(&group_record, None, Some(false), None, None).unwrap();
    assert_eq!(group.chat_jid, "120363@g.us");
}

/// Missed is an incoming-only outcome, and a record with no
/// call id anywhere is dropped rather than filed under a
/// guess.
#[test]
fn call_record_missed_and_identity_rules() {
    use whatsapp_rust::prelude::wa::call_log_record::CallResult;
    let mut record = call_log_record();
    record.call_result = Some(CallResult::Missed);
    let missed = call_record_of(&record, None, Some(false), None, None).unwrap();
    assert!(missed.missed);
    let outgoing = call_record_of(&record, None, Some(true), None, None).unwrap();
    assert!(!outgoing.missed, "an outgoing call is never missed");

    let mut anonymous = call_log_record();
    anonymous.call_id = None;
    assert!(call_record_of(&anonymous, None, Some(false), None, None).is_none());
    let rescued =
        call_record_of(&anonymous, Some("sync-id".to_owned()), Some(false), None, None).unwrap();
    assert_eq!(rescued.call_id, "sync-id");
}

/// A PTV (round video note) is a VideoMessage in its own
/// slot; classified any other way it would fall through
/// to the fake text "Message".
#[test]
fn ptv_classifies_as_video() {
    let mut video = wa::message::VideoMessage::default();
    video.caption = Some("round note".to_owned());
    video.seconds = Some(9);
    let mut msg = wa::Message::default();
    msg.ptv_message = MessageField::some(video);
    let (kind, _) = classify_message(&msg);
    assert!(matches!(kind, LiveMessageKind::Media { media: MediaKind::Video, seconds: 9, .. }));
    assert_eq!(body_for(&kind, false, None), "round note");
}

/// An order message classifies as the Order kind with
/// its capability (id and token) retained, which the
/// order-details fetch needs to authorize with; a Text
/// classification would lose it.
#[test]
fn order_message_classifies_with_its_capability() {
    let mut order = wa::message::OrderMessage::default();
    order.order_id = Some("ORDER-9".to_owned());
    order.token = Some("tok-9".to_owned());
    order.item_count = Some(3);
    order.total_amount1000 = Some(45_500);
    order.total_currency_code = Some("USD".to_owned());
    order.status = Some(wa::message::order_message::OrderStatus::Accepted);
    order.order_title = Some("Order #9".to_owned());
    let mut msg = wa::Message::default();
    msg.order_message = MessageField::some(order);
    let (kind, _) = classify_message(&msg);
    match kind {
        LiveMessageKind::Order {
            order_id,
            token,
            item_count,
            total_amount_1000,
            currency,
            status,
        } => {
            assert_eq!(order_id, "ORDER-9");
            assert_eq!(token, "tok-9");
            assert_eq!(item_count, 3);
            assert_eq!(total_amount_1000, 45_500);
            assert_eq!(currency, "USD");
            assert_eq!(status, "ACCEPTED");
        }
        other => panic!("expected the Order kind, got {other:?}"),
    }
    assert_eq!(structured_text(&msg).as_deref(), Some("Order #9"));
}

/// The ptt flag is the whole difference between a voice
/// note and an audio file: set, the payload is a voice
/// note; unset, it is an audio file with a format label,
/// never a voice note.
#[test]
fn audio_ptt_flag_decides_voice_note_vs_audio_file() {
    let build = |ptt: Option<bool>| {
        let mut audio = wa::message::AudioMessage::default();
        audio.ptt = ptt;
        audio.seconds = Some(83);
        audio.mimetype = Some("audio/mpeg".to_owned());
        let mut msg = wa::Message::default();
        msg.audio_message = MessageField::some(audio);
        msg
    };
    let (kind, _) = classify_message(&build(Some(true)));
    assert!(matches!(
        kind,
        LiveMessageKind::Media { media: crate::MediaKind::Voice, seconds: 83, .. }
    ));
    for ptt in [Some(false), None] {
        let (kind, _) = classify_message(&build(ptt));
        match kind {
            LiveMessageKind::Media { media: crate::MediaKind::Audio, caption, seconds, .. } => {
                assert_eq!(caption, "MP3 audio file");
                assert_eq!(seconds, 83);
            }
            other => panic!("an audio file must not classify as {other:?}"),
        }
    }
}

/// Pairing failures reach the user as human categories,
/// never as a Debug dump: no rejection (a local or timeout
/// failure) reads as a connection problem, the
/// feature-not-available rejection points at the QR code,
/// and a throttle says to wait.
#[test]
fn pairing_errors_map_to_human_categories() {
    use whatsapp_rust::wacore::pair_code::PairCodeRejection;
    use whatsapp_rust::wacore::types::events::PairingCodeError;
    let local = PairingCodeError::builder().error("boom".to_owned()).build();
    let text = pairing_error_message(&local);
    assert!(text.contains("did not complete"), "{text}");
    assert!(!text.contains("boom"), "the raw error never reaches the user: {text}");
    let unavailable = PairingCodeError::builder()
        .error("boom".to_owned())
        .rejection(PairCodeRejection::FeatureNotAvailable)
        .build();
    assert!(pairing_error_message(&unavailable).contains("QR code"));
    let throttled = PairingCodeError::builder()
        .error("boom".to_owned())
        .rejection(PairCodeRejection::RateOverlimit)
        .build();
    assert!(pairing_error_message(&throttled).contains("limiting pairing attempts"));
}

/// A document's caption slot holds only the sender's
/// caption; its file name is not stuffed into it (the name
/// travels in the message's document fields).
#[test]
fn document_caption_is_the_caption_not_the_file_name() {
    let mut document = wa::message::DocumentMessage::default();
    document.file_name = Some("report.pdf".to_owned());
    document.caption = Some("the quarterly report".to_owned());
    document.file_length = Some(54_321);
    let mut msg = wa::Message::default();
    msg.document_message = MessageField::some(document);
    let (kind, _) = classify_message(&msg);
    match kind {
        LiveMessageKind::Media {
            media: crate::MediaKind::Document, caption, size_bytes, ..
        } => {
            assert_eq!(caption, "the quarterly report");
            assert_eq!(size_bytes, 54_321);
        }
        other => panic!("expected a document, got {other:?}"),
    }
}

/// A poll result snapshot classifies as a typed summary
/// whose body is the result itself (name plus every
/// option's count), and an added poll option names itself:
/// readable payloads are consumed, not merely labeled.
#[test]
fn poll_snapshot_and_added_option_are_consumed() {
    let mut snapshot = wa::message::PollResultSnapshotMessage::default();
    snapshot.name = Some("Lunch?".to_owned());
    let mut vote_a = wa::message::poll_result_snapshot_message::PollVote::default();
    vote_a.option_name = Some("Nasi Padang".to_owned());
    vote_a.option_vote_count = Some(3);
    let mut vote_b = wa::message::poll_result_snapshot_message::PollVote::default();
    vote_b.option_name = Some("Soto".to_owned());
    vote_b.option_vote_count = Some(1);
    snapshot.poll_votes = vec![vote_a, vote_b];
    let mut msg = wa::Message::default();
    msg.poll_result_snapshot_message = MessageField::some(snapshot);
    let (kind, _) = classify_message(&msg);
    assert!(matches!(&kind, LiveMessageKind::Other(label) if label == "Poll results"));
    assert_eq!(structured_text(&msg).as_deref(), Some("Lunch?\nNasi Padang: 3\nSoto: 1"));

    let mut added = wa::message::PollAddOptionMessage::default();
    let mut option = wa::message::poll_creation_message::Option::default();
    option.option_name = Some("Bakso".to_owned());
    added.add_option = MessageField::some(option);
    let mut msg = wa::Message::default();
    msg.poll_add_option_message = MessageField::some(added);
    let (kind, _) = classify_message(&msg);
    assert!(matches!(&kind, LiveMessageKind::Other(label) if label == "Poll option added"));
    assert_eq!(structured_text(&msg).as_deref(), Some("Bakso"));
}

/// The newer poll creation versions are the same struct in
/// later slots (and v4 inside a future-proof envelope):
/// all of them classify as polls.
#[test]
fn poll_versions_classify_as_polls() {
    let build = || {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Lunch?".to_owned());
        let mut option = wa::message::poll_creation_message::Option::default();
        option.option_name = Some("Pizza".to_owned());
        poll.options = vec![option];
        poll
    };
    let mut v2 = wa::Message::default();
    v2.poll_creation_message_v2 = MessageField::some(build());
    let mut v5 = wa::Message::default();
    v5.poll_creation_message_v5 = MessageField::some(build());
    let mut inner = wa::Message::default();
    inner.poll_creation_message = MessageField::some(build());
    let mut envelope = wa::message::FutureProofMessage::default();
    envelope.message = MessageField::some(inner);
    let mut v4 = wa::Message::default();
    v4.poll_creation_message_v4 = MessageField::some(envelope);
    for msg in [v2, v5, v4] {
        let (kind, _) = classify_message(&msg);
        assert!(
            matches!(kind, LiveMessageKind::Poll { ref question, .. } if question == "Lunch?"),
            "{kind:?}"
        );
    }
}

/// The creation-secret extractor covers every
/// poll version the classifier accepts, so a v2, v5 or
/// v6 poll can be voted on and its votes decrypted.
#[test]
fn received_poll_secret_covers_every_classified_poll_version() {
    let build = || {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Lunch?".to_owned());
        let mut option = wa::message::poll_creation_message::Option::default();
        option.option_name = Some("Pizza".to_owned());
        poll.options = vec![option];
        poll
    };
    let with_secret = |mut msg: wa::Message| {
        let mut ctx = wa::MessageContextInfo::default();
        ctx.message_secret = Some(vec![7u8; 32]);
        msg.message_context_info = MessageField::some(ctx);
        msg
    };
    let mut v2 = wa::Message::default();
    v2.poll_creation_message_v2 = MessageField::some(build());
    let mut v5 = wa::Message::default();
    v5.poll_creation_message_v5 = MessageField::some(build());
    let mut v6 = wa::Message::default();
    v6.poll_creation_message_v6 = MessageField::some(build());
    for msg in [with_secret(v2), with_secret(v5), with_secret(v6)] {
        let (kind, _) = classify_message(&msg);
        assert!(matches!(kind, LiveMessageKind::Poll { .. }), "control: {kind:?}");
        let (secret, names) = super::super::util::received_poll_secret(&msg)
            .expect("the secret is extracted for every classified poll version");
        assert_eq!(secret, vec![7u8; 32]);
        assert_eq!(names, vec!["Pizza".to_owned()]);
    }
}

/// Wrapped poll and event creations keep their creation
/// secrets. The classifier unwraps before classifying,
/// so a poll or event inside an ephemeral, device-sent
/// or future-proof wrapper renders as a poll or event;
/// the secret extractors must see the same shapes, with
/// the secret on the outer message's context info (the
/// library's history-sync placement) or on the inner
/// one (the device-sent placement).
#[test]
fn wrapped_poll_and_event_creations_keep_their_secrets() {
    let build_poll = || {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Lunch?".to_owned());
        let mut option = wa::message::poll_creation_message::Option::default();
        option.option_name = Some("Pizza".to_owned());
        poll.options = vec![option];
        poll
    };
    let secret_ctx = || {
        let mut ctx = wa::MessageContextInfo::default();
        ctx.message_secret = Some(vec![7u8; 32]);
        ctx
    };
    let wrap_ephemeral = |inner: wa::Message| {
        let mut envelope = wa::message::FutureProofMessage::default();
        envelope.message = MessageField::some(inner);
        let mut msg = wa::Message::default();
        msg.ephemeral_message = MessageField::some(envelope);
        msg
    };
    let expected = Some((vec![7u8; 32], vec!["Pizza".to_owned()]));

    // (a) Ephemeral-wrapped poll v3, secret on the OUTER
    // message's context info.
    let mut inner_a = wa::Message::default();
    inner_a.poll_creation_message_v3 = MessageField::some(build_poll());
    let mut outer_a = wrap_ephemeral(inner_a);
    outer_a.message_context_info = MessageField::some(secret_ctx());
    let (kind, _) = classify_message(&outer_a);
    assert!(matches!(kind, LiveMessageKind::Poll { .. }), "control: {kind:?}");
    assert_eq!(super::super::util::received_poll_secret(&outer_a), expected);

    // (b) Same inner poll, secret on the INNER message's
    // context info instead of the outer one.
    let mut inner_b = wa::Message::default();
    inner_b.poll_creation_message_v3 = MessageField::some(build_poll());
    inner_b.message_context_info = MessageField::some(secret_ctx());
    let outer_b = wrap_ephemeral(inner_b);
    assert_eq!(super::super::util::received_poll_secret(&outer_b), expected);

    // (c) Poll carried in the v4 future-proof envelope,
    // secret on the outer message's context info.
    let mut inner_c = wa::Message::default();
    inner_c.poll_creation_message = MessageField::some(build_poll());
    let mut envelope_c = wa::message::FutureProofMessage::default();
    envelope_c.message = MessageField::some(inner_c);
    let mut outer_c = wa::Message::default();
    outer_c.poll_creation_message_v4 = MessageField::some(envelope_c);
    outer_c.message_context_info = MessageField::some(secret_ctx());
    assert_eq!(super::super::util::received_poll_secret(&outer_c), expected);

    // (d) Device-sent-wrapped event, secret on the outer
    // message's context info.
    let mut event_proto = wa::message::EventMessage::default();
    event_proto.name = Some("Launch dinner".to_owned());
    let mut inner_d = wa::Message::default();
    inner_d.event_message = MessageField::some(event_proto);
    let mut dsm = wa::message::DeviceSentMessage::default();
    dsm.message = MessageField::some(inner_d);
    let mut outer_d = wa::Message::default();
    outer_d.device_sent_message = MessageField::some(dsm);
    outer_d.message_context_info = MessageField::some(secret_ctx());
    let (kind, _) = classify_message(&outer_d);
    assert!(matches!(kind, LiveMessageKind::Event { .. }), "control: {kind:?}");
    assert_eq!(super::super::util::received_event_secret(&outer_d), Some(vec![7u8; 32]));

    // (e) Translation leg: construction (a) through the
    // history path, in a group chat with a participant
    // sender, lands its secret and its creator.
    let chat = "120363000000000000@g.us";
    let sender = "222@s.whatsapp.net";
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(chat.to_owned());
    key.participant = Some(sender.to_owned());
    key.from_me = Some(false);
    key.id = Some("hist1".to_owned());
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(outer_a);
    info.message_timestamp = Some(100);
    let book = super::IdentityBook::default();
    let mut resolved = Vec::new();
    let msg = super::history_message(chat, &info, &book, &mut resolved)
        .expect("the wrapped poll translates through the history path");
    assert_eq!(msg.poll_secret.as_deref(), Some(&[7u8; 32][..]));
    assert_eq!(msg.poll_creator.as_deref(), Some(sender));
}

/// A creation secret carried on the middle layer of a
/// device-sent over ephemeral stack is extracted. The
/// classifier peels both standard wrappers in one base
/// walk, so the poll and the event classify; the secret
/// walk must visit the middle layer too, not jump from
/// the outer message straight to the base.
#[test]
fn a_creation_secret_on_the_middle_standard_wrapper_layer_is_extracted() {
    let secret_ctx = || {
        let mut ctx = wa::MessageContextInfo::default();
        ctx.message_secret = Some(vec![7u8; 32]);
        ctx
    };
    let build_poll_inner = || {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Lunch?".to_owned());
        let mut option = wa::message::poll_creation_message::Option::default();
        option.option_name = Some("Pizza".to_owned());
        poll.options = vec![option];
        let mut inner = wa::Message::default();
        inner.poll_creation_message_v3 = MessageField::some(poll);
        inner
    };
    // B wraps C in ephemeral_message; A wraps B in
    // device_sent_message. The secret rides on B when
    // `middle_secret` is set, on neither wrapper otherwise.
    let build_stack = |inner: wa::Message, middle_secret: bool| {
        let mut envelope = wa::message::FutureProofMessage::default();
        envelope.message = MessageField::some(inner);
        let mut middle = wa::Message::default();
        middle.ephemeral_message = MessageField::some(envelope);
        if middle_secret {
            middle.message_context_info = MessageField::some(secret_ctx());
        }
        let mut dsm = wa::message::DeviceSentMessage::default();
        dsm.message = MessageField::some(middle);
        let mut outer = wa::Message::default();
        outer.device_sent_message = MessageField::some(dsm);
        outer
    };
    let expected = Some((vec![7u8; 32], vec!["Pizza".to_owned()]));

    // Controls: the stacked shape classifies as a poll,
    // and the same stack with the secret on the outer
    // layer extracts today, proving the extractor reaches
    // this stack shape and only the middle layer is lost.
    let outer_poll = build_stack(build_poll_inner(), true);
    let (kind, _) = classify_message(&outer_poll);
    assert!(matches!(kind, LiveMessageKind::Poll { .. }), "control: {kind:?}");
    let mut outer_secret_stack = build_stack(build_poll_inner(), false);
    outer_secret_stack.message_context_info = MessageField::some(secret_ctx());
    assert_eq!(
        super::super::util::received_poll_secret(&outer_secret_stack),
        expected,
        "control: a secret on the outer layer of the same stack extracts"
    );

    // Event twin control: the same stack around a bare
    // event message classifies as an event.
    let mut event_proto = wa::message::EventMessage::default();
    event_proto.name = Some("Launch dinner".to_owned());
    let mut inner_event = wa::Message::default();
    inner_event.event_message = MessageField::some(event_proto);
    let outer_event = build_stack(inner_event, true);
    let (kind, _) = classify_message(&outer_event);
    assert!(matches!(kind, LiveMessageKind::Event { .. }), "control: {kind:?}");

    assert_eq!(super::super::util::received_poll_secret(&outer_poll), expected);
    assert_eq!(super::super::util::received_event_secret(&outer_event), Some(vec![7u8; 32]));
}

/// The classifier also descends into the question and
/// group-mention future-proof envelopes and into a
/// channel comment, so creations carried there must keep
/// their secrets too.
#[test]
fn envelope_wrapped_poll_and_event_creations_keep_their_secrets() {
    let build_poll = || {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Lunch?".to_owned());
        let mut option = wa::message::poll_creation_message::Option::default();
        option.option_name = Some("Pizza".to_owned());
        poll.options = vec![option];
        poll
    };
    let secret_ctx = || {
        let mut ctx = wa::MessageContextInfo::default();
        ctx.message_secret = Some(vec![7u8; 32]);
        ctx
    };
    let expected = Some((vec![7u8; 32], vec!["Pizza".to_owned()]));

    // (a) Poll v3 inside a question_message envelope,
    // secret on the outer message's context info.
    let mut inner_a = wa::Message::default();
    inner_a.poll_creation_message_v3 = MessageField::some(build_poll());
    let mut envelope_a = wa::message::FutureProofMessage::default();
    envelope_a.message = MessageField::some(inner_a);
    let mut outer_a = wa::Message::default();
    outer_a.question_message = MessageField::some(envelope_a);
    outer_a.message_context_info = MessageField::some(secret_ctx());
    let (kind, _) = classify_message(&outer_a);
    assert!(matches!(kind, LiveMessageKind::Poll { .. }), "control: {kind:?}");
    assert_eq!(super::super::util::received_poll_secret(&outer_a), expected);

    // (b) Event inside a group_mentioned_message envelope,
    // secret on the outer message's context info.
    let mut event_proto = wa::message::EventMessage::default();
    event_proto.name = Some("Launch dinner".to_owned());
    let mut inner_b = wa::Message::default();
    inner_b.event_message = MessageField::some(event_proto);
    let mut envelope_b = wa::message::FutureProofMessage::default();
    envelope_b.message = MessageField::some(inner_b);
    let mut outer_b = wa::Message::default();
    outer_b.group_mentioned_message = MessageField::some(envelope_b);
    outer_b.message_context_info = MessageField::some(secret_ctx());
    let (kind, _) = classify_message(&outer_b);
    assert!(matches!(kind, LiveMessageKind::Event { .. }), "control: {kind:?}");
    assert_eq!(super::super::util::received_event_secret(&outer_b), Some(vec![7u8; 32]));

    // (c) A channel comment wrapping the poll from (a).
    let mut comment = wa::message::CommentMessage::default();
    comment.message = MessageField::some(outer_a);
    let mut outer_c = wa::Message::default();
    outer_c.comment_message = MessageField::some(comment);
    let (kind, _) = classify_message(&outer_c);
    assert!(matches!(kind, LiveMessageKind::Poll { .. }), "control: {kind:?}");
    assert_eq!(super::super::util::received_poll_secret(&outer_c), expected);
}

/// A future-proof envelope is classified by what it
/// carries: a bot invocation wrapping a photo is a photo,
/// a lottie envelope wrapping a sticker is a sticker.
#[test]
fn future_proof_envelopes_classify_their_contents() {
    let wrap = |field: fn(&mut wa::Message, wa::message::FutureProofMessage),
                inner: wa::Message| {
        let mut envelope = wa::message::FutureProofMessage::default();
        envelope.message = MessageField::some(inner);
        let mut msg = wa::Message::default();
        field(&mut msg, envelope);
        msg
    };
    let photo = wrap(|m, e| m.bot_invoke_message = MessageField::some(e), image_proto(None));
    let (kind, _) = classify_message(&photo);
    assert!(matches!(kind, LiveMessageKind::Media { media: MediaKind::Photo, .. }));
    let mut sticker = wa::message::StickerMessage::default();
    sticker.file_length = Some(10);
    let mut inner = wa::Message::default();
    inner.sticker_message = MessageField::some(sticker);
    let lottie = wrap(|m, e| m.lottie_sticker_message = MessageField::some(e), inner);
    let (kind, _) = classify_message(&lottie);
    assert!(matches!(kind, LiveMessageKind::Media { media: MediaKind::Sticker, .. }));
}

/// An event message classifies as the typed event kind
/// with every display field carried, and its text summary
/// names the event.
#[test]
fn event_message_classifies_with_fields() {
    let mut event_proto = wa::message::EventMessage::default();
    event_proto.name = Some("Launch dinner".to_owned());
    event_proto.description = Some("Bring a jacket".to_owned());
    event_proto.start_time = Some(1_700_086_400);
    event_proto.end_time = Some(1_700_097_200);
    event_proto.join_link = Some("https://meet.example.com/launch".to_owned());
    event_proto.extra_guests_allowed = Some(true);
    let mut location_proto = wa::message::LocationMessage::default();
    location_proto.name = Some("Rooftop".to_owned());
    event_proto.location = MessageField::some(location_proto);
    let mut event = wa::Message::default();
    event.event_message = MessageField::some(event_proto);
    let (kind, _) = classify_message(&event);
    let LiveMessageKind::Event {
        name,
        description,
        start_time,
        end_time,
        location,
        join_link,
        extra_guests,
        canceled,
        ..
    } = &kind
    else {
        panic!("the event classifies as an event kind: {kind:?}");
    };
    assert_eq!(name, "Launch dinner");
    assert_eq!(description, "Bring a jacket");
    assert_eq!((*start_time, *end_time), (1_700_086_400, 1_700_097_200));
    assert_eq!(location, "Rooftop");
    assert_eq!(join_link, "https://meet.example.com/launch");
    assert!(*extra_guests);
    assert!(!*canceled);
    assert_eq!(body_for(&kind, false, None), "Launch dinner");
    // A cancellation wears its marker in the summary.
    let mut canceled_proto = wa::message::EventMessage::default();
    canceled_proto.name = Some("Launch dinner".to_owned());
    canceled_proto.is_canceled = Some(true);
    let mut canceled_msg = wa::Message::default();
    canceled_msg.event_message = MessageField::some(canceled_proto);
    let (kind, _) = classify_message(&canceled_msg);
    assert_eq!(body_for(&kind, false, None), "Event canceled");
}

/// Typed summaries: an album header, a group invite, and a
/// channel invite each name themselves instead of wearing
/// the fake text "Message".
#[test]
fn unrepresented_kinds_get_typed_summaries() {
    let mut album = wa::Message::default();
    album.album_message = MessageField::some(wa::message::AlbumMessage::default());
    let (kind, _) = classify_message(&album);
    assert_eq!(body_for(&kind, false, None), "Album");

    let mut invite_proto = wa::message::GroupInviteMessage::default();
    invite_proto.group_name = Some("Weekend Hikers".to_owned());
    let mut invite = wa::Message::default();
    invite.group_invite_message = MessageField::some(invite_proto);
    let (kind, _) = classify_message(&invite);
    assert_eq!(body_for(&kind, false, None), "Weekend Hikers");

    let mut channel_proto = wa::message::NewsletterAdminInviteMessage::default();
    channel_proto.newsletter_name = Some("City News".to_owned());
    let mut channel = wa::Message::default();
    channel.newsletter_admin_invite_message = MessageField::some(channel_proto);
    let (kind, _) = classify_message(&channel);
    assert_eq!(body_for(&kind, false, None), "City News");
}

/// A contacts array becomes one contact card: the array's
/// name, and the count standing in the phone slot when the
/// array carries several people.
#[test]
fn contacts_array_becomes_a_contact_card() {
    let contact = |name: &str| {
        let mut c = wa::message::ContactMessage::default();
        c.display_name = Some(name.to_owned());
        c.vcard = Some("BEGIN:VCARD\nTEL:+62001\nEND:VCARD".to_owned());
        c
    };
    let mut array = wa::message::ContactsArrayMessage::default();
    array.display_name = Some("Ana and Budi".to_owned());
    array.contacts = vec![contact("Ana"), contact("Budi")];
    let mut msg = wa::Message::default();
    msg.contacts_array_message = MessageField::some(array);
    let (kind, _) = classify_message(&msg);
    match kind {
        LiveMessageKind::Contact { name, phone } => {
            assert_eq!(name, "Ana and Budi");
            assert_eq!(phone, "2 contacts");
        }
        other => panic!("expected a contact card, got {other:?}"),
    }
}

/// A live location share files as the unsupported
/// placeholder on a linked device (WhatsApp keeps live
/// location on the phone); a static pin still classifies
/// as a location.
#[test]
fn live_location_files_as_unsupported() {
    let mut location = wa::message::LiveLocationMessage::default();
    location.degrees_latitude = Some(-0.5);
    location.degrees_longitude = Some(117.1);
    location.caption = Some("on my way".to_owned());
    let mut msg = wa::Message::default();
    msg.live_location_message = MessageField::some(location);
    let (kind, _) = classify_message(&msg);
    assert!(matches!(
        kind,
        LiveMessageKind::Unsupported(ref label) if label == "Live location"
    ));

    let mut pin = wa::message::LocationMessage::default();
    pin.degrees_latitude = Some(-0.5);
    pin.degrees_longitude = Some(117.1);
    pin.name = Some("Somewhere".to_owned());
    let mut msg = wa::Message::default();
    msg.location_message = MessageField::some(pin);
    let (kind, _) = classify_message(&msg);
    assert!(matches!(kind, LiveMessageKind::Location { .. }), "got {kind:?}");
}

/// Structured kinds carry their words in their own fields:
/// the recovery reads them, and the composed outcome (a
/// Text classification plus the recovered body) is the
/// sender's text, searchable and exportable.
#[test]
fn structured_text_recovers_the_senders_words() {
    let mut buttons = wa::message::ButtonsMessage::default();
    buttons.content_text = Some("Pick a slot".to_owned());
    let mut msg = wa::Message::default();
    msg.buttons_message = MessageField::some(buttons);
    assert_eq!(structured_text(&msg).as_deref(), Some("Pick a slot"));
    let (kind, _) = classify_message(&msg);
    assert!(matches!(kind, LiveMessageKind::Buttons { .. }), "got {kind:?}");
    assert_eq!(body_for(&kind, false, structured_text(&msg).as_deref()), "Pick a slot");

    let mut template_inner = wa::message::template_message::HydratedFourRowTemplate::default();
    template_inner.hydrated_content_text = Some("Your code is 1234".to_owned());
    let mut template = wa::message::TemplateMessage::default();
    template.hydrated_template = MessageField::some(template_inner);
    let mut msg = wa::Message::default();
    msg.template_message = MessageField::some(template);
    assert_eq!(structured_text(&msg).as_deref(), Some("Your code is 1234"));

    let mut list = wa::message::ListMessage::default();
    list.title = Some("Menu".to_owned());
    let mut msg = wa::Message::default();
    msg.list_message = MessageField::some(list);
    assert_eq!(structured_text(&msg).as_deref(), Some("Menu"));

    let mut order = wa::message::OrderMessage::default();
    order.order_title = Some("Order #42".to_owned());
    let mut msg = wa::Message::default();
    msg.order_message = MessageField::some(order);
    assert_eq!(structured_text(&msg).as_deref(), Some("Order #42"));

    let mut body = wa::message::interactive_message::Body::default();
    body.text = Some("Track your package".to_owned());
    let mut interactive = wa::message::InteractiveMessage::default();
    interactive.body = MessageField::some(body);
    let mut msg = wa::Message::default();
    msg.interactive_message = MessageField::some(interactive);
    assert_eq!(structured_text(&msg).as_deref(), Some("Track your package"));
}

/// A hydrated template renders as the Buttons kind: its
/// content text is the body, its footer the footer, and
/// each button carries the action its payload declares
/// (a quick reply by id, a link, a call), because the
/// hydrated form is the message with its words already
/// resolved.
#[test]
fn hydrated_template_becomes_buttons_with_button_actions() {
    use whatsapp_rust::prelude::wa::__buffa::oneof::hydrated_template_button::HydratedButton;
    let mut reply = wa::hydrated_template_button::HydratedQuickReplyButton::default();
    reply.display_text = Some("Track again".to_owned());
    reply.id = Some("track".to_owned());
    let mut reply_button = wa::HydratedTemplateButton::default();
    reply_button.hydrated_button = Some(HydratedButton::QuickReplyButton(Box::new(reply)));
    let mut url = wa::hydrated_template_button::HydratedURLButton::default();
    url.display_text = Some("Open the store".to_owned());
    url.url = Some("https://example.com/order/7".to_owned());
    let mut url_button = wa::HydratedTemplateButton::default();
    url_button.hydrated_button = Some(HydratedButton::UrlButton(Box::new(url)));
    let mut call = wa::hydrated_template_button::HydratedCallButton::default();
    call.display_text = Some("Call the courier".to_owned());
    call.phone_number = Some("+6281234567890".to_owned());
    let mut call_button = wa::HydratedTemplateButton::default();
    call_button.hydrated_button = Some(HydratedButton::CallButton(Box::new(call)));

    let mut inner = wa::message::template_message::HydratedFourRowTemplate::default();
    inner.hydrated_content_text = Some("Your parcel is out for delivery".to_owned());
    inner.hydrated_footer_text = Some("Arrives today".to_owned());
    inner.hydrated_buttons = vec![reply_button, url_button, call_button];
    let mut template = wa::message::TemplateMessage::default();
    template.hydrated_template = MessageField::some(inner);
    let mut msg = wa::Message::default();
    msg.template_message = MessageField::some(template);

    let (kind, _) = classify_message(&msg);
    let LiveMessageKind::Buttons { footer, buttons, flavor } = &kind else {
        panic!("a hydrated template is a buttons message, got {kind:?}");
    };
    assert_eq!(*flavor, crate::LiveButtonsFlavor::Template);
    assert_eq!(footer, "Arrives today");
    assert_eq!(buttons.len(), 3);
    assert_eq!(buttons[0].id, "track");
    assert_eq!(buttons[0].text, "Track again");
    assert_eq!(buttons[0].action, None, "a quick reply is answered by id");
    assert_eq!(
        buttons[1].action,
        Some(crate::LiveButtonAction::Url("https://example.com/order/7".to_owned()))
    );
    assert_eq!(buttons[2].action, Some(crate::LiveButtonAction::Call("+6281234567890".to_owned())));
    assert_eq!(
        body_for(&kind, false, structured_text(&msg).as_deref()),
        "Your parcel is out for delivery"
    );
}

/// A native-flow interactive message classifies as a
/// Buttons message of the interactive flavor: its quick
/// reply keeps its wire id, its link and call buttons carry
/// their actions, and a button kind this build does not
/// know (a flow opener) is skipped rather than offered
/// dead. Before this arm existed the payload's buttons were
/// dropped in translation and only the body survived.
#[test]
fn native_flow_interactive_keeps_its_buttons() {
    use whatsapp_rust::prelude::wa::__buffa::oneof::message::interactive_message::InteractiveMessage as InteractiveOneof;
    let flow_button = |name: &str, params: serde_json::Value| {
        let mut button =
            wa::message::interactive_message::native_flow_message::NativeFlowButton::default();
        button.name = Some(name.to_owned());
        button.button_params_json = Some(params.to_string());
        button
    };
    let mut flow = wa::message::interactive_message::NativeFlowMessage::default();
    flow.buttons = vec![
        flow_button(
            "quick_reply",
            serde_json::json!({"display_text": "Lihat Status Paket", "id": "0"}),
        ),
        flow_button(
            "cta_url",
            serde_json::json!({"display_text": "Lihat di situs IM3", "url": "https://www.im3.id"}),
        ),
        flow_button(
            "cta_call",
            serde_json::json!({"display_text": "Hubungi kami", "phone_number": "+6281234567890"}),
        ),
        flow_button("complete", serde_json::json!({"display_text": "Buka formulir"})),
    ];
    let mut interactive = wa::message::InteractiveMessage::default();
    let mut body = wa::message::interactive_message::Body::default();
    body.text = Some("Informasi penggunaan paket kamu".to_owned());
    interactive.body = MessageField::some(body);
    let mut footer = wa::message::interactive_message::Footer::default();
    footer.text = Some("IM3 Official".to_owned());
    interactive.footer = MessageField::some(footer);
    interactive.interactive_message = Some(InteractiveOneof::NativeFlowMessage(Box::new(flow)));
    let mut msg = wa::Message::default();
    msg.interactive_message = MessageField::some(interactive);

    let (kind, _) = classify_message(&msg);
    let LiveMessageKind::Buttons { footer, buttons, flavor } = &kind else {
        panic!("a native-flow message is a buttons message, got {kind:?}");
    };
    assert_eq!(*flavor, crate::LiveButtonsFlavor::Interactive);
    assert_eq!(footer, "IM3 Official");
    assert_eq!(buttons.len(), 3, "the flow opener is skipped: {buttons:?}");
    assert_eq!(buttons[0].id, "0");
    assert_eq!(buttons[0].text, "Lihat Status Paket");
    assert_eq!(buttons[0].action, None, "a quick reply is answered by id");
    assert_eq!(
        buttons[1].action,
        Some(crate::LiveButtonAction::Url("https://www.im3.id".to_owned()))
    );
    assert_eq!(buttons[2].action, Some(crate::LiveButtonAction::Call("+6281234567890".to_owned())));
    assert_eq!(
        body_for(&kind, false, structured_text(&msg).as_deref()),
        "Informasi penggunaan paket kamu"
    );
}

/// A hydrated template whose content still holds
/// parameter placeholders, with no title that can serve,
/// files as unsupported: nothing in the payload carries
/// the values the placeholders name, so painting the
/// skeleton would put words in the sender's mouth.
#[test]
fn skeleton_template_files_as_unsupported() {
    let mut inner = wa::message::template_message::HydratedFourRowTemplate::default();
    inner.hydrated_content_text = Some("Hello {{1}}, your code is {{2}}".to_owned());
    let mut template = wa::message::TemplateMessage::default();
    template.hydrated_template = MessageField::some(inner);
    let mut msg = wa::Message::default();
    msg.template_message = MessageField::some(template);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(&kind, LiveMessageKind::Unsupported(label) if label == "Template message"),
        "got {kind:?}"
    );
    assert_eq!(structured_text(&msg), None);
}

/// The legacy four-row template files as unsupported even
/// though it carries text-shaped parts: its content is a
/// HighlyStructuredMessage (a namespace, an element name
/// and parameter values), which never contains the
/// sentence those parameters belong to.
#[test]
fn legacy_four_row_template_files_as_unsupported() {
    use whatsapp_rust::prelude::wa::__buffa::oneof::message::template_message::Format;
    let mut template = wa::message::TemplateMessage::default();
    template.format = Some(Format::FourRowTemplate(Box::default()));
    let mut msg = wa::Message::default();
    msg.template_message = MessageField::some(template);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(&kind, LiveMessageKind::Unsupported(label) if label == "Template message"),
        "got {kind:?}"
    );
}

/// A template wrapping a carousel interactive message
/// renders as the carousel kind, through the same
/// extraction the bare interactive arm uses.
#[test]
fn template_carousel_becomes_the_carousel_kind() {
    use whatsapp_rust::prelude::wa::__buffa::oneof::message::interactive_message::InteractiveMessage as InteractiveOneof;
    use whatsapp_rust::prelude::wa::__buffa::oneof::message::template_message::Format;
    let mut card_body = wa::message::interactive_message::Body::default();
    card_body.text = Some("Red, size 42".to_owned());
    let mut card = wa::message::interactive_message::CarouselMessage::default();
    let mut one_card = wa::message::InteractiveMessage::default();
    one_card.body = MessageField::some(card_body);
    card.cards = vec![one_card];
    let mut body = wa::message::interactive_message::Body::default();
    body.text = Some("Picks for you".to_owned());
    let mut interactive = wa::message::InteractiveMessage::default();
    interactive.body = MessageField::some(body);
    interactive.interactive_message = Some(InteractiveOneof::CarouselMessage(Box::new(card)));
    let mut template = wa::message::TemplateMessage::default();
    template.format = Some(Format::InteractiveMessageTemplate(Box::new(interactive)));
    let mut msg = wa::Message::default();
    msg.template_message = MessageField::some(template);
    let (kind, _) = classify_message(&msg);
    let LiveMessageKind::Carousel { body, cards } = &kind else {
        panic!("a template carousel is a carousel, got {kind:?}");
    };
    assert_eq!(body, "Picks for you");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].body, "Red, size 42");
}

/// A table of payloads no arm claims, each asserted to
/// carry its own truthful label.
/// Only a payload with nothing recognizable at all keeps
/// the neutral word.
#[test]
fn unhandled_kinds_name_themselves() {
    let mut comment = wa::Message::default();
    comment.comment_message = MessageField::some(wa::message::CommentMessage::default());
    assert_eq!(unhandled_label(&comment), "Channel comment");
    let mut enc_comment = wa::Message::default();
    enc_comment.enc_comment_message = MessageField::some(wa::message::EncCommentMessage::default());
    assert_eq!(unhandled_label(&enc_comment), "Channel comment");
    let mut pack = wa::Message::default();
    pack.sticker_pack_message = MessageField::some(wa::message::StickerPackMessage::default());
    assert_eq!(unhandled_label(&pack), "Sticker pack");
    let mut secret = wa::Message::default();
    secret.secret_encrypted_message =
        MessageField::some(wa::message::SecretEncryptedMessage::default());
    assert_eq!(unhandled_label(&secret), "Encrypted message");
    let mut snapshot = wa::Message::default();
    snapshot.poll_result_snapshot_message =
        MessageField::some(wa::message::PollResultSnapshotMessage::default());
    assert_eq!(unhandled_label(&snapshot), "Poll results");
    let mut bare_template = wa::Message::default();
    bare_template.template_message = MessageField::some(wa::message::TemplateMessage::default());
    assert_eq!(structured_text(&bare_template), None);
    assert_eq!(unhandled_label(&bare_template), "Template message");
    assert_eq!(unhandled_label(&wa::Message::default()), "Message");
}

/// A channel comment's body lives in its inner
/// message. The classifier and the text recovery both
/// descend into it, so a comment on a channel post
/// renders as its own words instead of the plain
/// placeholder every channel kind once collapsed to.
#[test]
fn channel_comment_descends_to_its_inner_message() {
    let mut comment = wa::message::CommentMessage::default();
    comment.message = MessageField::some(wa::Message::text("First comment on the post"));
    let mut msg = wa::Message::default();
    msg.comment_message = MessageField::some(comment);
    let (kind, view_once) = classify_message(&msg);
    assert!(!view_once);
    assert!(matches!(kind, LiveMessageKind::Text), "got {kind:?}");
    assert_eq!(structured_text(&msg).as_deref(), Some("First comment on the post"));
    assert_eq!(
        body_for(&kind, view_once, structured_text(&msg).as_deref()),
        "First comment on the post"
    );
}

/// A comment's parent linkage rides on the message the
/// translation produces: a plain comment wrapper names
/// its target post in its own target key, and a history
/// payload carrying such a comment files it threaded
/// under that post, in the post's own chat.
#[test]
fn channel_comment_carries_its_parent_post_linkage() {
    let mut target = wa::MessageKey::default();
    target.remote_jid = Some("12345@g.us".to_owned());
    target.id = Some("post-9".to_owned());
    let mut comment = wa::message::CommentMessage::default();
    comment.message = MessageField::some(wa::Message::text("Threaded under the post"));
    comment.target_message_key = MessageField::some(target);
    let mut msg = wa::Message::default();
    msg.comment_message = MessageField::some(comment);
    assert_eq!(
        super::super::comments::comment_parent_id_of(&msg).as_deref(),
        Some("post-9")
    );
    assert_eq!(
        super::super::comments::comment_parent_id_of(&wa::Message::text("plain")),
        None
    );

    let events = history_events("12345@g.us", vec![history_info("c1", false, 300, msg)]);
    let upsert = events.iter().find_map(|e| match e {
        BackendEvent::MessageUpsert(m) => Some(m),
        _ => None,
    });
    let upsert = upsert.expect("the comment becomes a message upsert");
    assert_eq!(upsert.body, "Threaded under the post");
    assert_eq!(upsert.comment_parent_id.as_deref(), Some("post-9"));
}

/// A comment that arrives wrapped (a device-sent layer from
/// the phone, or a future-proof envelope) keeps its parent
/// linkage: the extraction descends the same wrappers the
/// classifier does instead of reading only the top layer
/// (CodeRabbit #127: wrapped comments lose their parent
/// linkage).
#[test]
fn wrapped_channel_comment_keeps_its_parent_post_linkage() {
    let mut target = wa::MessageKey::default();
    target.remote_jid = Some("12345@g.us".to_owned());
    target.id = Some("post-9".to_owned());
    let mut comment = wa::message::CommentMessage::default();
    comment.message = MessageField::some(wa::Message::text("Threaded under the post"));
    comment.target_message_key = MessageField::some(target);
    let mut inner = wa::Message::default();
    inner.comment_message = MessageField::some(comment);

    let device_sent = wrap_device_sent(inner.clone());
    assert_eq!(
        super::super::comments::comment_parent_id_of(&device_sent).as_deref(),
        Some("post-9"),
        "a device-sent wrapped comment keeps its parent"
    );

    let mut envelope = wa::message::FutureProofMessage::default();
    envelope.message = MessageField::some(inner);
    let mut enveloped = wa::Message::default();
    enveloped.group_mentioned_message = MessageField::some(envelope);
    assert_eq!(
        super::super::comments::comment_parent_id_of(&enveloped).as_deref(),
        Some("post-9"),
        "an enveloped comment keeps its parent"
    );

    // The history path reads the same extraction, so a wrapped
    // comment in a history payload files threaded too.
    let events = history_events("12345@g.us", vec![history_info("c2", false, 300, device_sent)]);
    let upsert = events.iter().find_map(|e| match e {
        BackendEvent::MessageUpsert(m) => Some(m),
        _ => None,
    });
    let upsert = upsert.expect("the wrapped comment becomes a message upsert");
    assert_eq!(upsert.comment_parent_id.as_deref(), Some("post-9"));
}

/// A comment wrapping media classifies as the media it
/// wraps, with the media's own caption.
#[test]
fn channel_comment_around_a_photo_classifies_as_media() {
    let mut comment = wa::message::CommentMessage::default();
    comment.message = MessageField::some(image_proto(Some("the photo comment")));
    let mut msg = wa::Message::default();
    msg.comment_message = MessageField::some(comment);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(
            kind,
            LiveMessageKind::Media {
                media: MediaKind::Photo,
                ref caption,
                ..
            } if caption == "the photo comment"
        ),
        "got {kind:?}"
    );
}

/// An AI rich response carries its words in its
/// submessages' text parts; recovered and joined, they
/// are the message's body. A response with no text
/// parts recovers nothing and keeps its typed label.
#[test]
fn rich_response_recovers_its_submessage_text() {
    let mut first = wa::AIRichResponseSubMessage::default();
    first.message_text = Some("The market opens".to_owned());
    let mut second = wa::AIRichResponseSubMessage::default();
    second.message_text = Some("at nine.".to_owned());
    let mut rich = wa::AIRichResponseMessage::default();
    rich.submessages = vec![first, second];
    let mut msg = wa::Message::default();
    msg.rich_response_message = MessageField::some(rich);
    assert_eq!(structured_text(&msg).as_deref(), Some("The market opens\nat nine."));
    let (kind, _) = classify_message(&msg);
    assert!(matches!(kind, LiveMessageKind::Text), "got {kind:?}");
    let mut bare = wa::Message::default();
    bare.rich_response_message = MessageField::some(wa::AIRichResponseMessage::default());
    assert_eq!(structured_text(&bare), None);
    assert_eq!(unhandled_label(&bare), "AI response");
}

/// An encrypted comment whose body this client cannot
/// read keeps its truthful label: the library decrypts
/// the comments it can before translation, so what
/// reaches the classifier in this envelope has no
/// readable body by construction.
#[test]
fn unreadable_encrypted_comment_keeps_its_label() {
    let mut msg = wa::Message::default();
    msg.enc_comment_message = MessageField::some(wa::message::EncCommentMessage::default());
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(kind, LiveMessageKind::Other(ref label) if label == "Channel comment"),
        "got {kind:?}"
    );
}

/// An instant image is an ImageMessage in its own slot:
/// it classifies as a photo with its caption, and its
/// thumbnail and download reference extract like a
/// photo's.
#[test]
fn instant_image_is_a_photo() {
    let mut image = wa::message::ImageMessage::default();
    image.caption = Some("made for you".to_owned());
    image.file_length = Some(1234);
    image.jpeg_thumbnail = Some(vec![0xFF, 0xD8, 0xFF]);
    let mut msg = wa::Message::default();
    msg.instant_image_message = MessageField::some(image);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(
            kind,
            LiveMessageKind::Media {
                media: crate::MediaKind::Photo,
                ref caption,
                size_bytes: 1234,
                ..
            } if caption == "made for you"
        ),
        "got {kind:?}"
    );
    assert_eq!(
        super::super::util::photo_thumbnail_of(&msg),
        Some(vec![0xFF, 0xD8, 0xFF]),
        "the thumbnail extracts from the instant slot too"
    );
}

/// A pin-in-chat notice names the act as a system line;
/// an unpin names its own.
#[test]
fn pin_in_chat_names_the_act() {
    use wa::message::pin_in_chat_message::Type;
    let mut pin = wa::message::PinInChatMessage::default();
    pin.r#type = Some(Type::PinForAll);
    let mut key = wa::MessageKey::default();
    key.id = Some("target-1".to_owned());
    pin.key = MessageField::some(key);
    let mut msg = wa::Message::default();
    msg.pin_in_chat_message = MessageField::some(pin);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(kind, LiveMessageKind::Other(ref label) if label == "Pinned a message"),
        "got {kind:?}"
    );
    let mut unpin = wa::message::PinInChatMessage::default();
    unpin.r#type = Some(Type::UnpinForAll);
    let mut msg = wa::Message::default();
    msg.pin_in_chat_message = MessageField::some(unpin);
    let (kind, _) = classify_message(&msg);
    assert!(
        matches!(kind, LiveMessageKind::Other(ref label) if label == "Unpinned a message"),
        "got {kind:?}"
    );
}

/// Replies to structured messages recover the words the
/// sender picked, in each reply shape.
#[test]
fn reply_kinds_recover_the_picked_words() {
    let mut reply = wa::message::TemplateButtonReplyMessage::default();
    reply.selected_display_text = Some("Tomorrow at 9".to_owned());
    let mut msg = wa::Message::default();
    msg.template_button_reply_message = MessageField::some(reply);
    assert_eq!(structured_text(&msg).as_deref(), Some("Tomorrow at 9"));

    let mut reply = wa::message::ListResponseMessage::default();
    reply.title = Some("The sushi place".to_owned());
    let mut msg = wa::Message::default();
    msg.list_response_message = MessageField::some(reply);
    assert_eq!(structured_text(&msg).as_deref(), Some("The sushi place"));

    let mut reply = wa::message::QuestionResponseMessage::default();
    reply.text = Some("Blue, please".to_owned());
    let mut msg = wa::Message::default();
    msg.question_response_message = MessageField::some(reply);
    assert_eq!(structured_text(&msg).as_deref(), Some("Blue, please"));

    let mut body = wa::message::interactive_response_message::Body::default();
    body.text = Some("Confirmed".to_owned());
    let mut reply = wa::message::InteractiveResponseMessage::default();
    reply.body = MessageField::some(body);
    let mut msg = wa::Message::default();
    msg.interactive_response_message = MessageField::some(reply);
    assert_eq!(structured_text(&msg).as_deref(), Some("Confirmed"));
}

/// A voice note's waveform comes from its payload
/// (AudioMessage field 19); a payload without one yields
/// None, so the app renders the neutral form.
#[test]
fn voice_waveform_comes_from_the_payload() {
    let mut audio = wa::message::AudioMessage::default();
    audio.waveform = Some(vec![10, 200, 90]);
    let mut msg = wa::Message::default();
    msg.audio_message = MessageField::some(audio);
    assert_eq!(super::super::util::voice_waveform_of(&msg), Some(vec![10, 200, 90]));
    let mut bare = wa::Message::default();
    bare.audio_message = MessageField::some(wa::message::AudioMessage::default());
    assert_eq!(super::super::util::voice_waveform_of(&bare), None);
}

/// History sender resolution prefers the saved contact
/// name over the payload's push name: a push name must
/// never downgrade a saved name.
#[test]
fn history_sender_prefers_the_saved_name() {
    let mut book = super::IdentityBook {
        saved: std::collections::HashMap::new(),
        push: std::collections::HashMap::new(),
        lid_to_pn: std::collections::HashMap::new(),
        pn_to_lid: std::collections::HashMap::new(),
        saved_revision: 0,
        saved_reported: 0,
    };
    book.saved.insert("6281234567890@s.whatsapp.net".to_owned(), "Saved Sarah".to_owned());
    let mut info = wa::WebMessageInfo::default();
    let mut key = wa::MessageKey::default();
    key.id = Some("h1".to_owned());
    key.from_me = Some(false);
    key.participant = Some("6281234567890@s.whatsapp.net".to_owned());
    info.key = MessageField::some(key);
    info.push_name = Some("Push Sarah".to_owned());
    info.message_timestamp = Some(1_700_000_000);
    let mut inner = wa::Message::default();
    inner.conversation = Some("hello".to_owned());
    info.message = MessageField::some(inner);
    let mut resolved = Vec::new();
    let msg = super::history_message("6281234567890@s.whatsapp.net", &info, &book, &mut resolved)
        .expect("the message translates");
    assert_eq!(msg.sender.as_deref(), Some("Saved Sarah"));
}

/// A history payload whose push name is the server-masked
/// phone form carries no name at all: the sender label
/// falls back like an empty push name, and the mask is
/// never recorded as a resolved sender name (which would
/// rename the sender to the mask across the archive).
#[test]
fn history_sender_skips_a_server_masked_push_name() {
    let book = super::IdentityBook::default();
    let mut info = wa::WebMessageInfo::default();
    let mut key = wa::MessageKey::default();
    key.id = Some("h2".to_owned());
    key.from_me = Some(false);
    key.participant = Some("6281234567890@s.whatsapp.net".to_owned());
    info.key = MessageField::some(key);
    info.push_name = Some(
        "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}90".to_owned(),
    );
    info.message_timestamp = Some(1_700_000_000);
    let mut inner = wa::Message::default();
    inner.conversation = Some("hello".to_owned());
    info.message = MessageField::some(inner);
    let mut resolved = Vec::new();
    let msg = super::history_message("6281234567890@s.whatsapp.net", &info, &book, &mut resolved)
        .expect("the message translates");
    assert_eq!(
        msg.sender.as_deref(),
        Some("+6281234567890"),
        "the label is the formatted number, never the server mask"
    );
    assert!(
        resolved.is_empty(),
        "the number fallback is a label, not a resolved sender name: {resolved:?}"
    );
}

/// A payload no classifier arm claims and no text
/// recovery reads files as an unsupported message carrying
/// its truthful label, on the history path: the kind is
/// Unsupported (never a text message wearing the label as
/// its body by accident), and the body is the label, which
/// is what previews and search read.
#[test]
fn unhandled_history_payload_files_as_unsupported() {
    let book = super::IdentityBook::default();
    let mut info = wa::WebMessageInfo::default();
    let mut key = wa::MessageKey::default();
    key.id = Some("h-unsupported".to_owned());
    key.from_me = Some(false);
    key.participant = Some("6281234567890@s.whatsapp.net".to_owned());
    info.key = MessageField::some(key);
    info.message_timestamp = Some(1_700_000_000);
    let mut inner = wa::Message::default();
    inner.template_message = MessageField::some(wa::message::TemplateMessage::default());
    info.message = MessageField::some(inner);
    let mut resolved = Vec::new();
    let msg = super::history_message("6281234567890@s.whatsapp.net", &info, &book, &mut resolved)
        .expect("the message translates");
    assert!(
        matches!(&msg.kind, LiveMessageKind::Unsupported(label) if label == "Template message"),
        "got {:?}",
        msg.kind
    );
    assert_eq!(msg.body, "Template message");
}

/// A push name in the server-masked phone shape is not a
/// name: the sender label falls through to the formatted
/// phone number, exactly like an empty push name.
#[test]
fn live_labels_skip_a_server_masked_push_name() {
    let book = super::IdentityBook::default();
    let pn = "6281234567849@s.whatsapp.net";
    let masked = "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49";
    assert_eq!(book.sender_label(pn, masked), "+6281234567849");
    assert_eq!(book.dm_title(pn, Some(masked)), "+6281234567849");
}

/// A server-masked value never enters the identity book,
/// so it can never replace a name the book already holds:
/// not as a noted push name, not as a noted saved name, and
/// not through an absorbed payload book.
#[test]
fn masked_names_never_enter_or_replace_in_the_book() {
    let pn = "6281234567849@s.whatsapp.net";
    let masked = "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49";
    let mut book = super::IdentityBook::default();
    book.note_push(pn, "Alice");
    book.note_push(pn, masked);
    assert_eq!(book.name_for(pn).as_deref(), Some("Alice"), "a mask does not replace a push name");
    book.note_saved(pn, masked);
    assert!(book.saved_contacts().is_empty(), "a mask is not a saved name");
    let mut payload = super::IdentityBook::default();
    payload.push.insert(pn.to_owned(), masked.to_owned());
    book.absorb(payload);
    assert_eq!(
        book.name_for(pn).as_deref(),
        Some("Alice"),
        "an absorbed mask does not replace either"
    );
}

/// The live path resolves through the session book in the
/// documented order: a saved name beats the message's own
/// push name, a push name recorded earlier beats the raw
/// number, a LID sender resolves through the mapping to the
/// formatted phone, and a quoted author resolves like a
/// sender.
#[test]
fn live_labels_resolve_through_the_session_book() {
    let mut book = super::IdentityBook::default();
    let pn = "6281234567890@s.whatsapp.net";
    let lid = "123456789012345@lid";
    book.note_saved(pn, "Saved Sarah");
    // A first learning reports the pair; the same pair
    // again reports nothing.
    assert_eq!(
        book.note_mapping(lid, pn),
        Some((lid.to_owned(), pn.to_owned())),
        "a newly learned mapping reports its pair"
    );
    assert_eq!(book.note_mapping(lid, pn), None, "a known mapping reports nothing");
    // Saved name wins over this message's push name, under
    // either JID form.
    assert_eq!(book.sender_label(pn, "Push Sarah"), "Saved Sarah");
    assert_eq!(book.sender_label(lid, "Push Sarah"), "Saved Sarah");
    assert_eq!(book.author_label(lid), "Saved Sarah");
    // The DM title prefers the saved name for the chat, in
    // either form, over the sender label a push name made.
    assert_eq!(book.dm_title(lid, Some("Push Sarah")), "Saved Sarah");
    assert_eq!(book.dm_title(pn, Some("Push Sarah")), "Saved Sarah");

    let mut book = super::IdentityBook::default();
    book.note_push(pn, "Push Sarah");
    let _ = book.note_mapping(lid, pn);
    assert_eq!(book.sender_label(lid, ""), "Push Sarah");
    // No name anywhere: the formatted phone, never the raw
    // LID digits.
    let mut book = super::IdentityBook::default();
    let _ = book.note_mapping(lid, pn);
    assert_eq!(book.sender_label(lid, ""), "+6281234567890");
    assert_eq!(book.author_label(lid), "+6281234567890");
    assert_eq!(book.dm_title(lid, None), "+6281234567890");
    // Nothing known at all: the masked identifier is the
    // last resort; the raw digits are never a display name
    let book = super::IdentityBook::default();
    assert_eq!(book.sender_label(lid, ""), "123 ••• 2345");
    assert_eq!(book.author_label(lid), "123 ••• 2345");
    assert_eq!(book.dm_title(lid, None), "123 ••• 2345");
}

/// A JID carrying a device
/// suffix (user:device@server) resolves exactly like
/// the bare JID: the name learned for the bare form,
/// else the formatted bare phone, never the suffixed
/// string heading a quote.
#[test]
fn device_suffixed_jids_resolve_like_the_bare_jid() {
    let pn = "6281234567890@s.whatsapp.net";
    let suffixed = "6281234567890:21@s.whatsapp.net";
    let mut book = super::IdentityBook::default();
    book.note_push(pn, "Push Sarah");
    assert_eq!(book.author_label(suffixed), "Push Sarah");
    assert_eq!(book.sender_label(suffixed, ""), "Push Sarah");
    let book = super::IdentityBook::default();
    assert_eq!(book.author_label(suffixed), "+6281234567890");
    assert_eq!(book.sender_label(suffixed, ""), "+6281234567890");
}

/// Identities a history payload carries under
/// device-suffixed JIDs are stored bare, so they resolve
/// under the bare JID and the saved report carries the
/// bare form, never the suffixed key.
#[test]
fn device_suffixed_history_identities_resolve_like_the_bare_jid() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890:21@s.whatsapp.net".to_owned());
        c.full_name = Some("Saved Sarah".to_owned());
        c
    }];
    sync.pushnames = vec![{
        let mut p = wa::Pushname::default();
        p.id = Some("6289998887777:4@s.whatsapp.net".to_owned());
        p.pushname = Some("Push Pete".to_owned());
        p
    }];
    let book = super::IdentityBook::from_sync(&sync);
    assert_eq!(book.author_label("6281234567890@s.whatsapp.net"), "Saved Sarah");
    assert_eq!(book.author_label("6289998887777@s.whatsapp.net"), "Push Pete");
    let saved = book.saved_contacts();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].jid, "6281234567890@s.whatsapp.net");
    assert_eq!(saved[0].name, "Saved Sarah");
}

/// A contact record whose full name is the server-masked
/// phone form has not provided that name: candidate
/// selection falls through to the next real candidate, and
/// a record with no real candidate seeds no saved name at
/// all (so the mask never reaches the saved report).
#[test]
fn masked_full_name_falls_through_to_the_next_candidate() {
    let masked = "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49";
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![
        {
            let mut c = wa::InlineContact::default();
            c.pn_jid = Some("6281234567849@s.whatsapp.net".to_owned());
            c.full_name = Some(masked.to_owned());
            c.first_name = Some("Maulana".to_owned());
            c
        },
        {
            let mut c = wa::InlineContact::default();
            c.pn_jid = Some("6285550001112@s.whatsapp.net".to_owned());
            c.full_name = Some(
                "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}12"
                    .to_owned(),
            );
            c
        },
    ];
    let book = super::IdentityBook::from_sync(&sync);
    assert_eq!(book.author_label("6281234567849@s.whatsapp.net"), "Maulana");
    assert_eq!(book.author_label("6285550001112@s.whatsapp.net"), "+6285550001112");
    let saved = book.saved_contacts();
    assert_eq!(saved.len(), 1, "only the real name is reported: {saved:?}");
    assert_eq!(saved[0].name, "Maulana");
}

/// Absorbing a payload book keeps the resolution order: a
/// push name absorbed later never shadows a saved name, and
/// mappings arrive in both directions.
#[test]
fn absorbed_books_keep_the_resolution_order() {
    let mut session = super::IdentityBook::default();
    session.note_saved("6281234567890@s.whatsapp.net", "Saved Sarah");
    let mut payload = super::IdentityBook::default();
    payload.note_push("6281234567890@s.whatsapp.net", "Push Sarah");
    let _ = payload.note_mapping("123456789012345@lid", "6281234567890@s.whatsapp.net");
    session.absorb(payload);
    assert_eq!(session.sender_label("6281234567890@s.whatsapp.net", ""), "Saved Sarah");
    assert_eq!(session.author_label("123456789012345@lid"), "Saved Sarah");
}
