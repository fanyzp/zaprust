#[cfg(test)]
mod qr_expiry_translate_tests {
    use super::translate_event;
    use crate::{BackendEvent, EventSink};
    use whatsapp_rust::wacore::types::events::{Event, PairingQrCodesExhausted};

    /// The library's rotation budget ending must not
    /// fall into the catch-all arm and vanish, leaving the last
    /// expired code on screen forever. It must surface as
    /// `BackendEvent::QrExpired` so the app can retire the code.
    #[test]
    fn qr_codes_exhausted_maps_to_qr_expired() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let event = Event::PairingQrCodesExhausted(
            PairingQrCodesExhausted::builder().disconnected(true).build(),
        );
        translate_event(&event, &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(rx.try_recv(), Ok(BackendEvent::QrExpired)));
    }
}
