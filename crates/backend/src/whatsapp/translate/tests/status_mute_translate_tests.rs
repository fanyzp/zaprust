#[cfg(test)]
mod status_mute_translate_tests {
    use super::translate_event;
    use crate::{BackendEvent, EventSink};
    use whatsapp_rust::wacore::types::events::{Event, UserStatusMuteUpdate};
    use whatsapp_rust::wacore_binary::Jid;

    fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
    }

    fn mute_event(muted: bool) -> Event {
        let jid: Jid = "6281234567890@s.whatsapp.net".parse().expect("valid jid");
        let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .expect("valid timestamp");
        Event::UserStatusMuteUpdate(
            UserStatusMuteUpdate::builder()
                .jid(jid)
                .muted(muted)
                .timestamp(at)
                .action(Box::new(
                    whatsapp_rust::prelude::wa::sync_action_value::UserStatusMuteAction::default(),
                ))
                .from_full_sync(false)
                .build(),
        )
    }

    /// A status mute made on another device crosses the
    /// boundary as a typed backend event carrying the author
    /// and the direction, so the app can file the author's
    /// statuses under Muted.
    #[test]
    fn user_status_mute_crosses_the_boundary() {
        let (sink, rx) = sink();
        translate_event(&mute_event(true), &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::StatusMuteChanged { ref author_jid, muted: true })
                if author_jid == "6281234567890@s.whatsapp.net"
        ));
    }

    #[test]
    fn user_status_unmute_crosses_the_boundary() {
        let (sink, rx) = sink();
        translate_event(&mute_event(false), &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::StatusMuteChanged { ref author_jid, muted: false })
                if author_jid == "6281234567890@s.whatsapp.net"
        ));
    }
}
