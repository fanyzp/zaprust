#[cfg(test)]
mod presence_translate_tests {
    use super::translate_event;
    use crate::{BackendEvent, EventSink};
    use whatsapp_rust::wacore::chrono::DateTime;
    use whatsapp_rust::wacore::types::events::{Event, PresenceUpdate};
    use whatsapp_rust::wacore::types::presence::PresenceStatus;
    use whatsapp_rust::wacore_binary::Jid;

    fn contact() -> Jid {
        "6281234567890@s.whatsapp.net".parse().expect("valid jid")
    }

    /// A subscribed contact's availability report crosses
    /// the boundary with its online flag and last-seen
    /// instant intact, so the header has real data to show.
    #[test]
    fn presence_available_maps_to_online_without_last_seen() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let event = Event::Presence(
            PresenceUpdate::builder().from(contact()).status(PresenceStatus::Available).build(),
        );
        translate_event(&event, &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::PresenceReceived { ref chat_jid, online: true, last_seen: None })
                if chat_jid == "6281234567890@s.whatsapp.net"
        ));
    }

    #[test]
    fn presence_unavailable_carries_the_last_seen_instant() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let at = DateTime::from_timestamp(1_700_000_000, 0).expect("valid timestamp");
        let event = Event::Presence(
            PresenceUpdate::builder()
                .from(contact())
                .status(PresenceStatus::Unavailable)
                .last_seen(at)
                .build(),
        );
        translate_event(&event, &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::PresenceReceived {
                online: false,
                last_seen: Some(1_700_000_000),
                ..
            })
        ));
    }
}
