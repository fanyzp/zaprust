#[cfg(test)]
mod creation_upsert_tests {
    use super::{event_creation_upsert, forward_upsert, poll_creation_upsert, IdentityBook};
    use crate::{DeliveryState, LiveMessageKind};
    use whatsapp_rust::prelude::wa;
    use whatsapp_rust::prelude::MessageField;

    const NOW: i64 = 1_700_000_000;
    const CHAT: &str = "120363000000000000@g.us";

    #[test]
    fn poll_creation_upsert_carries_the_contract_fields() {
        let msg = poll_creation_upsert(
            CHAT,
            "Lunch?",
            &["Rice".to_owned(), "Noodles".to_owned()],
            false,
            "POLL1",
            &[9u8; 32],
            "me@s.whatsapp.net",
            NOW,
        );
        assert_eq!((msg.id.as_str(), msg.chat_jid.as_str()), ("POLL1", CHAT));
        assert!(msg.from_me && !msg.from_history);
        assert_eq!(msg.timestamp, NOW);
        assert_eq!(msg.delivery, Some(DeliveryState::Sent));
        let LiveMessageKind::Poll { question, options, multiple, my_votes, correct } = &msg.kind
        else {
            panic!("a poll kind: {:?}", msg.kind);
        };
        assert_eq!(question, "Lunch?");
        assert_eq!(msg.body, "Lunch?");
        assert_eq!(options, &vec![("Rice".to_owned(), 0), ("Noodles".to_owned(), 0)]);
        assert!(!multiple && my_votes.is_empty() && correct.is_none());
        assert_eq!(msg.poll_secret.as_deref(), Some(&[9u8; 32][..]));
        assert_eq!(msg.poll_creator.as_deref(), Some("me@s.whatsapp.net"));
    }

    #[test]
    fn event_creation_upsert_carries_the_contract_fields() {
        let msg = event_creation_upsert(
            CHAT,
            "Launch dinner",
            "Bring a jacket",
            1_700_086_400,
            1_700_097_200,
            "Rooftop",
            "https://meet.example.com/launch",
            false,
            true,
            "EVENT1",
            &[4u8; 32],
            "me@s.whatsapp.net",
            NOW,
        );
        assert_eq!((msg.id.as_str(), msg.chat_jid.as_str()), ("EVENT1", CHAT));
        assert!(msg.from_me && !msg.from_history);
        assert_eq!(msg.delivery, Some(DeliveryState::Sent));
        let LiveMessageKind::Event {
            name,
            start_time,
            end_time,
            location,
            join_link,
            extra_guests,
            canceled,
            my_rsvp,
            going,
            ..
        } = &msg.kind
        else {
            panic!("an event kind: {:?}", msg.kind);
        };
        assert_eq!(msg.body, "Launch dinner");
        assert_eq!(name, "Launch dinner");
        assert_eq!((*start_time, *end_time), (1_700_086_400, 1_700_097_200));
        assert_eq!(location, "Rooftop");
        assert_eq!(join_link, "https://meet.example.com/launch");
        assert!(*extra_guests && !*canceled && my_rsvp.is_none() && *going == 0);
        assert_eq!(msg.event_secret.as_deref(), Some(&[4u8; 32][..]));
        assert_eq!(msg.event_creator.as_deref(), Some("me@s.whatsapp.net"));
    }

    #[test]
    fn forward_upsert_translates_the_sent_proto() {
        let mut proto = wa::Message::default();
        proto.conversation = Some("copied words".to_owned());
        let book = IdentityBook::default();
        let msg = forward_upsert("6789@s.whatsapp.net", "FWD1", &proto, &book, "", NOW)
            .expect("a text forward translates");
        assert_eq!((msg.id.as_str(), msg.chat_jid.as_str()), ("FWD1", "6789@s.whatsapp.net"));
        assert!(msg.from_me && msg.forwarded && !msg.from_history);
        assert_eq!(msg.body, "copied words");
        assert_eq!(msg.timestamp, NOW);
        assert_eq!(msg.delivery, Some(DeliveryState::Sent));
    }

    #[test]
    fn a_forwarded_poll_upsert_carries_its_secret_and_creator() {
        // A forwarded poll is a new creation
        // owned by the forwarder. When the proto carries
        // its secret, the upsert carries it; the creator
        // is the account itself, named by the caller,
        // because the synthetic from_me envelope names no
        // sender for the history path to derive it from.
        let mut proto = wa::Message::default();
        proto.poll_creation_message = MessageField::some({
            let mut poll = wa::message::PollCreationMessage::default();
            poll.name = Some("Lunch?".to_owned());
            poll.options = vec![
                {
                    let mut o = wa::message::poll_creation_message::Option::default();
                    o.option_name = Some("Nasi".to_owned());
                    o
                },
                {
                    let mut o = wa::message::poll_creation_message::Option::default();
                    o.option_name = Some("Mie".to_owned());
                    o
                },
            ];
            poll
        });
        proto.message_context_info = MessageField::some({
            let mut ctx = wa::MessageContextInfo::default();
            ctx.message_secret = Some(vec![7u8; 32]);
            ctx
        });
        let book = IdentityBook::default();
        let msg =
            forward_upsert("6789@s.whatsapp.net", "FWD1", &proto, &book, "me@s.whatsapp.net", NOW)
                .expect("a poll forward translates");
        assert_eq!(msg.poll_secret.as_deref(), Some(&[7u8; 32][..]));
        assert_eq!(msg.poll_creator.as_deref(), Some("me@s.whatsapp.net"));
    }
}
