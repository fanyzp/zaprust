//! Official notices in history payloads: stub entries become
//! notice messages (never bubbles, never dropped), and the
//! conversation's end-of-history marker becomes the boundary
//! event the app draws its "use your phone" pill from.

use super::{body_for, classify_message, notice_for_stub, translate_history_sync};
use crate::{BackendEvent, EventSink, LiveMessageKind, LiveNoticeKind};
use whatsapp_rust::prelude::wa;
use whatsapp_rust::prelude::MessageField;

type Stub = wa::web_message_info::StubType;

#[test]
fn encryption_stubs_carry_the_native_wording() {
    let (kind, body) = notice_for_stub(Stub::E2eEncrypted, None).expect("e2e stub maps");
    assert_eq!(kind, LiveNoticeKind::Encryption);
    assert_eq!(
        body,
        "Messages and calls are end-to-end encrypted. Only people in this chat can read, \
         listen to, or share them. Click to learn more"
    );
    let (kind, body) = notice_for_stub(Stub::E2eEncryptedNow, None).expect("e2e-now stub maps");
    assert_eq!(kind, LiveNoticeKind::Encryption);
    assert!(body.starts_with("Messages and calls are now end-to-end encrypted."));
}

#[test]
fn bot_stubs_are_meta_ai_notices() {
    let (kind, body) =
        notice_for_stub(Stub::BizBot1pMessagingEnabled, None).expect("1p bot stub maps");
    assert_eq!(kind, LiveNoticeKind::MetaAi);
    assert_eq!(
        body,
        "AI from Meta receives messages to improve AI quality and generate messages for \
         this business. Click to learn more"
    );
    let (kind, _) = notice_for_stub(Stub::BizBot3pMessagingEnabled, None).expect("3p stub maps");
    assert_eq!(kind, LiveNoticeKind::MetaAi);
}

#[test]
fn business_platform_stubs_are_business_notices() {
    let (kind, body) =
        notice_for_stub(Stub::BizPrivacyModeInitFb, None).expect("init-fb stub maps");
    assert_eq!(kind, LiveNoticeKind::Business);
    assert_eq!(
        body,
        "This business uses a secure service from Meta to manage this chat. Click to learn more."
    );
    for stub in [
        Stub::BizPrivacyModeInitBsp,
        Stub::BizPrivacyModeToFb,
        Stub::BizPrivacyModeToBsp,
        Stub::BizIntroBottom,
        Stub::BizTwoTierMigrationBottom,
        Stub::BlueMsgBspFbUnverified,
        Stub::BlueMsgBspPremiseUnverified,
        Stub::BlueMsgSelfFbUnverified,
        Stub::BlueMsgSelfPremiseUnverified,
    ] {
        let (kind, _) = notice_for_stub(stub, None).unwrap_or_else(|| panic!("{stub:?} maps"));
        assert_eq!(kind, LiveNoticeKind::Business, "{stub:?}");
    }
}

#[test]
fn named_business_texts_need_the_name() {
    // Without a business name the notice is skipped, never
    // rendered with a broken template.
    assert_eq!(notice_for_stub(Stub::BlueMsgToBspFb, None), None);
    assert_eq!(notice_for_stub(Stub::BlueMsgToConsumer, None), None);
    assert_eq!(notice_for_stub(Stub::BizTwoTierMigrationTop, None), None);
    let (_, body) =
        notice_for_stub(Stub::BlueMsgToBspFb, Some("Bumi Roast")).expect("named stub maps");
    assert!(body.starts_with("Bumi Roast now uses Facebook and other companies"));
    let (_, body) =
        notice_for_stub(Stub::BizTwoTierMigrationTop, Some("Bumi Roast")).expect("top stub maps");
    assert_eq!(body, "This chat is with Bumi Roast's verified account. Click for more info.");
}

#[test]
fn stubs_outside_the_notice_table_stay_unrendered() {
    // The verified/transition rows of the business matrix
    // (their texts branch on the client's displayed-name
    // state) and the intro's top card are not approximated.
    assert_eq!(notice_for_stub(Stub::BlueMsgBspFbVerified, None), None);
    assert_eq!(notice_for_stub(Stub::BizIntroTop, None), None);
    assert_eq!(notice_for_stub(Stub::GroupInviteLinkGrowthLocked, None), None);
}

/// One stub-only history entry: a WebMessageInfo with a stub
/// type and no message payload, the shape the phone sends
/// for the notices it placed in a conversation.
fn stub_info(id: &str, ts: u64, stub: Stub) -> wa::WebMessageInfo {
    let mut key = wa::MessageKey::default();
    key.id = Some(id.to_owned());
    key.from_me = Some(false);
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message_timestamp = Some(ts);
    info.message_stub_type = Some(stub);
    info
}

fn run_sync(conv: wa::Conversation) -> Vec<BackendEvent> {
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conv];
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    translate_history_sync(&sync, &sink, &mut super::IdentityBook::default());
    rx.try_iter().collect()
}

fn business_conv(end: Option<wa::conversation::EndOfHistoryTransferType>) -> wa::Conversation {
    let mut conv = wa::Conversation::default();
    conv.id = "6281234567890@s.whatsapp.net".to_owned();
    conv.name = Some("Bumi Roast Coffee".to_owned());
    conv.end_of_history_transfer_type = end;
    conv.messages = vec![
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(stub_info("n1", 100, Stub::E2eEncrypted));
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(stub_info("n2", 110, Stub::BizPrivacyModeInitFb));
            e
        },
        {
            let mut e = wa::HistorySyncMsg::default();
            e.message = MessageField::some(stub_info("n3", 120, Stub::BizBot1pMessagingEnabled));
            e
        },
    ];
    conv
}

#[test]
fn history_stub_entries_become_notice_upserts() {
    let events = run_sync(business_conv(None));
    let notices: Vec<(LiveNoticeKind, String)> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => match m.kind {
                LiveMessageKind::Notice(kind) => Some((kind, m.body.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 3, "every stub entry becomes a notice upsert: {events:?}");
    assert_eq!(notices[0].0, LiveNoticeKind::Encryption);
    assert_eq!(notices[1].0, LiveNoticeKind::Business);
    assert_eq!(notices[2].0, LiveNoticeKind::MetaAi);
    // A notice is not a participant message: no sender, and
    // it is marked as history so it never counts as unread.
    for e in &events {
        if let BackendEvent::MessageUpsert(m) = e {
            if matches!(m.kind, LiveMessageKind::Notice(_)) {
                assert!(m.sender.is_none(), "a notice has no sender");
                assert!(m.from_history, "a history notice is history");
            }
        }
    }
}

/// A message carrying the business content placeholder: the
/// shape a masked one-time passcode takes on the wire.
fn placeholder_message(masked: bool) -> wa::Message {
    let mut placeholder = wa::message::PlaceholderMessage::default();
    if masked {
        placeholder.r#type =
            Some(wa::message::placeholder_message::PlaceholderType::MaskLinkedDevices);
    }
    let mut msg = wa::Message::default();
    msg.placeholder_message = MessageField::some(placeholder);
    msg
}

#[test]
fn a_masked_placeholder_is_the_passcode_notice() {
    // The classification comes from the placeholder type the
    // message carries, never from its (absent) text.
    let (kind, view_once) = classify_message(&placeholder_message(true));
    assert_eq!(kind, LiveMessageKind::Notice(LiveNoticeKind::OneTimeCode));
    assert!(!view_once);
    assert_eq!(
        body_for(&kind, false, None),
        "You received a one-time passcode. For added security, you can only see it \
         on your primary device for WhatsApp. Learn more"
    );
    // A placeholder without the masked type is not the
    // passcode notice (WA Web maps no other type).
    let (kind, _) = classify_message(&placeholder_message(false));
    assert_ne!(kind, LiveMessageKind::Notice(LiveNoticeKind::OneTimeCode));
}

#[test]
fn a_history_placeholder_becomes_a_passcode_upsert() {
    let mut conv = wa::Conversation::default();
    conv.id = "6281234567890@s.whatsapp.net".to_owned();
    conv.name = Some("Bumi Roast Coffee".to_owned());
    let mut key = wa::MessageKey::default();
    key.id = Some("otp1".to_owned());
    key.from_me = Some(false);
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message_timestamp = Some(130);
    info.message = MessageField::some(placeholder_message(true));
    let mut entry = wa::HistorySyncMsg::default();
    entry.message = MessageField::some(info);
    conv.messages = vec![entry];
    let events = run_sync(conv);
    let upsert = events.iter().find_map(|e| match e {
        BackendEvent::MessageUpsert(m)
            if m.kind == LiveMessageKind::Notice(LiveNoticeKind::OneTimeCode) =>
        {
            Some(m)
        }
        _ => None,
    });
    let upsert = upsert.expect("the placeholder entry becomes a passcode upsert");
    assert!(upsert.body.starts_with("You received a one-time passcode."));
    // Unlike the stub notices this one is a real message in
    // the stream: it keeps its place in history.
    assert!(upsert.from_history);
}

#[test]
fn history_boundary_fires_only_when_the_phone_holds_more() {
    use wa::conversation::EndOfHistoryTransferType as End;
    let events = run_sync(business_conv(Some(End::CompleteButMoreMessagesRemainOnPrimary)));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::HistoryBoundary { chat_jid, more_on_phone: true }
            if chat_jid == "6281234567890@s.whatsapp.net"
        )),
        "the more-on-primary marker emits the boundary: {events:?}"
    );
    let events = run_sync(business_conv(Some(End::CompleteAndNoMoreMessageRemainOnPrimary)));
    assert!(
        !events.iter().any(|e| matches!(e, BackendEvent::HistoryBoundary { .. })),
        "the exhausted marker emits no boundary: {events:?}"
    );
    let events = run_sync(business_conv(None));
    assert!(
        !events.iter().any(|e| matches!(e, BackendEvent::HistoryBoundary { .. })),
        "an absent marker emits no boundary: {events:?}"
    );
}
