use super::translate_event;
use crate::{BackendEvent, EventSink};
use whatsapp_rust::wacore::types::events::{
    Event, PairPasskeyConfirmation, PairPasskeyError, PairPasskeyRequest,
};

fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
}

/// The server's passkey gate must cross the boundary with
/// the request options verbatim: the authenticator signs
/// exactly what the server sent, so nothing may be
/// reformatted in translation.
#[test]
fn passkey_request_maps_to_passkey_required_verbatim() {
    let (sink, rx) = sink();
    let options = "{\"challenge\":\"AQID\",\"rpId\":\"whatsapp.com\"}".to_owned();
    let event = Event::PairPasskeyRequest(
        PairPasskeyRequest::builder().request_options_json(options.clone()).build(),
    );
    translate_event(&event, &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendEvent::PasskeyRequired { request_options_json }) if request_options_json == options
    ));
}

/// The verification stage crosses with its code and the
/// handoff flag, so the app can show the code (or skip
/// showing it) exactly as the library prescribes.
#[test]
fn passkey_confirmation_maps_with_code_and_skip_flag() {
    let (sink, rx) = sink();
    let event = Event::PairPasskeyConfirmation(
        PairPasskeyConfirmation::builder()
            .code("1234-5678".to_owned())
            .skip_handoff_ux(true)
            .build(),
    );
    translate_event(&event, &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendEvent::PasskeyConfirmation { code, skip_handoff_ux })
            if code == "1234-5678" && skip_handoff_ux
    ));
}

/// A passkey failure crosses as a typed failure (not the
/// generic error), with the stage flag intact, so the app
/// can retire the passkey step instead of narrating it as
/// an unrelated pairing error.
#[test]
fn passkey_error_maps_to_passkey_failed_with_stage() {
    let (sink, rx) = sink();
    let event = Event::PairPasskeyError(
        PairPasskeyError::builder().error("no credential".to_owned()).continuation(true).build(),
    );
    translate_event(&event, &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendEvent::PasskeyFailed { message, continuation })
            if message == "no credential" && continuation
    ));
}
