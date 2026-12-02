#[cfg(test)]
mod receipt_translate_tests {
    use super::translate_event;
    use crate::{BackendEvent, EventSink, ReceiptKind};
    use whatsapp_rust::wacore::types::events::{Event, Receipt};
    use whatsapp_rust::wacore::types::message::MessageSource;
    use whatsapp_rust::wacore::types::presence::ReceiptType;
    use whatsapp_rust::wacore_binary::Jid;

    fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
    }

    fn receipt(kind: ReceiptType, from_me: bool) -> Event {
        let chat: Jid = "6281234567890@s.whatsapp.net".parse().expect("valid jid");
        let own: Jid = "10000000000@s.whatsapp.net".parse().expect("valid jid");
        let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .expect("valid timestamp");
        Event::Receipt(
            Receipt::builder()
                .source(MessageSource {
                    chat: chat.clone(),
                    sender: if from_me { own } else { chat },
                    is_from_me: from_me,
                    ..Default::default()
                })
                .message_ids(vec!["m1".into()])
                .timestamp(at)
                .r#type(kind)
                .offline(false)
                .build(),
        )
    }

    /// The library classifies a read the account holder made
    /// on another device as ReadSelf; the boundary must keep
    /// that kind distinct, because it is the only signal an
    /// ordinary cross-device read sends, and the app adopts
    /// the named messages' unread state from it alone.
    #[test]
    fn read_self_receipt_keeps_its_kind_across_the_boundary() {
        let (sink, rx) = sink();
        translate_event(
            &receipt(ReceiptType::ReadSelf, true),
            &sink,
            &[],
            &mut super::IdentityBook::default(),
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::Receipt { kind: ReceiptKind::ReadSelf, .. })
        ));
    }

    /// A partner's read receipt stays a plain Read: the two
    /// directions must never merge, or a partner reading my
    /// messages would clear my unread badges.
    #[test]
    fn partner_read_receipt_stays_a_plain_read() {
        let (sink, rx) = sink();
        translate_event(
            &receipt(ReceiptType::Read, false),
            &sink,
            &[],
            &mut super::IdentityBook::default(),
        );
        assert!(matches!(rx.try_recv(), Ok(BackendEvent::Receipt { kind: ReceiptKind::Read, .. })));
    }

    /// The played pair splits the same way as the read pair.
    #[test]
    fn played_self_receipt_keeps_its_kind_across_the_boundary() {
        let (sink, rx) = sink();
        translate_event(
            &receipt(ReceiptType::PlayedSelf, true),
            &sink,
            &[],
            &mut super::IdentityBook::default(),
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::Receipt { kind: ReceiptKind::PlayedSelf, .. })
        ));
    }
}
