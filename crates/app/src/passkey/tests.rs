use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;

/// A full, valid options document, built programmatically
/// so the byte fixtures cannot drift from the encodings.
fn sample_options() -> String {
    serde_json::json!({
        "challenge": encode_b64url(&[1, 2, 3, 4]),
        "rpId": "web.whatsapp.com",
        "timeout": 45000,
        "userVerification": "required",
        "allowCredentials": [
            {"type": "public-key", "id": encode_b64url(b"credential-one")},
            {"type": "public-key", "id": encode_b64url(b"credential-two")},
        ],
        "hints": ["hybrid"],
    })
    .to_string()
}

/// The parse keeps every field the ceremony needs and
/// the raw JSON verbatim, and tolerates fields it does
/// not model (the server's `hints`).
#[test]
fn parses_the_server_options() {
    let json = sample_options();
    let request = PasskeyRequest::parse(&json).unwrap();
    assert_eq!(request.challenge, vec![1, 2, 3, 4]);
    assert_eq!(request.rp_id.as_deref(), Some("web.whatsapp.com"));
    assert_eq!(
        request.allow_credentials,
        vec![b"credential-one".to_vec(), b"credential-two".to_vec()]
    );
    assert_eq!(request.user_verification, UserVerification::Required);
    assert_eq!(request.timeout, Some(Duration::from_millis(45000)));
    assert_eq!(request.raw_options_json, json);
    assert_eq!(request.origin(), "https://web.whatsapp.com");
    assert_eq!(request.budget(), Duration::from_millis(45000));
}

/// Defaults follow the WebAuthn defaults the protocol
/// library applies: preferred verification, WhatsApp's
/// rpId, the library-scale budget.
#[test]
fn parses_minimal_options_with_defaults() {
    let request = PasskeyRequest::parse(
        &serde_json::json!({ "challenge": encode_b64url(&[9u8; 8]) }).to_string(),
    )
    .unwrap();
    assert_eq!(request.user_verification, UserVerification::Preferred);
    assert_eq!(request.effective_rp_id(), "web.whatsapp.com");
    assert_eq!(request.budget(), DEFAULT_TIMEOUT);
    assert!(request.allow_credentials.is_empty());
}

/// Malformed options fail closed, one case per rule the
/// protocol library enforces.
#[test]
fn malformed_options_are_rejected() {
    let cases = [
        // No challenge at all.
        serde_json::json!({ "rpId": "web.whatsapp.com" }).to_string(),
        // An empty challenge signs nothing.
        serde_json::json!({ "challenge": "" }).to_string(),
        // A challenge that is not base64url.
        serde_json::json!({ "challenge": "!!!" }).to_string(),
        // A non-string rpId must not silently drop the binding.
        serde_json::json!({ "challenge": encode_b64url(&[1]), "rpId": 42 }).to_string(),
        // An unrecognized verification requirement fails closed.
        serde_json::json!({
            "challenge": encode_b64url(&[1]),
            "userVerification": "sometimes",
        })
        .to_string(),
        // allowCredentials that is not an array.
        serde_json::json!({
            "challenge": encode_b64url(&[1]),
            "allowCredentials": "nope",
        })
        .to_string(),
        // An entry without an id must not be dropped (that
        // would weaken the request to discoverable).
        serde_json::json!({
            "challenge": encode_b64url(&[1]),
            "allowCredentials": [{ "type": "public-key" }],
        })
        .to_string(),
        // An empty credential id is never a real one.
        serde_json::json!({
            "challenge": encode_b64url(&[1]),
            "allowCredentials": [{ "type": "public-key", "id": "" }],
        })
        .to_string(),
        // Not JSON at all.
        "challenge".to_owned(),
    ];
    for json in cases {
        assert!(
            matches!(PasskeyRequest::parse(&json), Err(PasskeyFailure::InvalidOptions(_))),
            "options must be rejected: {json}"
        );
    }
}

/// The assembler emits the protocol library's exact JSON
/// shape: the fixture mirrors the library's own
/// `build_webauthn_assertion_json` test components.
#[test]
fn assembles_the_librarys_assertion_shape() {
    let bytes = assemble_assertion_json(b"cid", b"cdj", b"authdata", b"sig", None);
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        "{\"id\":\"Y2lk\",\"rawId\":\"Y2lk\",\"type\":\"public-key\",\"response\":{\
         \"clientDataJSON\":\"Y2Rq\",\"authenticatorData\":\"YXV0aGRhdGE\",\
         \"signature\":\"c2ln\",\"userHandle\":null}}"
    );
    let bytes = assemble_assertion_json(b"cid", b"cdj", b"authdata", b"sig", Some(b"user"));
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(parsed["response"]["userHandle"], "dXNlcg");
    // Every field round-trips to its component bytes.
    assert_eq!(decode_b64url(parsed["id"].as_str().unwrap()).unwrap(), b"cid");
    assert_eq!(decode_b64url(parsed["rawId"].as_str().unwrap()).unwrap(), b"cid");
    assert_eq!(parsed["type"], "public-key");
    assert_eq!(
        decode_b64url(parsed["response"]["clientDataJSON"].as_str().unwrap()).unwrap(),
        b"cdj"
    );
    assert_eq!(
        decode_b64url(parsed["response"]["authenticatorData"].as_str().unwrap()).unwrap(),
        b"authdata"
    );
    assert_eq!(decode_b64url(parsed["response"]["signature"].as_str().unwrap()).unwrap(), b"sig");
}

/// A UI that records what the engine showed it and answers
/// PIN prompts from a script.
struct ScriptedUi {
    events: Mutex<Vec<CeremonyEvent>>,
    pin_answers: Mutex<VecDeque<Option<String>>>,
    pin_prompts: Mutex<Vec<PinPrompt>>,
}

impl ScriptedUi {
    fn new(pin_answers: Vec<Option<String>>) -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            pin_answers: Mutex::new(pin_answers.into()),
            pin_prompts: Mutex::new(Vec::new()),
        }
    }
}

impl CeremonyUi for ScriptedUi {
    fn event(&self, event: CeremonyEvent) {
        self.events.lock().unwrap().push(event);
    }

    fn pin(&self, prompt: PinPrompt) -> Option<String> {
        self.pin_prompts.lock().unwrap().push(prompt);
        self.pin_answers.lock().unwrap().pop_front().unwrap_or(None)
    }
}

/// An engine that walks the seam exactly as the real one
/// does: progress events, one PIN prompt, then an
/// assertion assembled from fixture components.
struct FakeEngine;

impl AssertionEngine for FakeEngine {
    fn get_assertion(
        &mut self,
        request: &PasskeyRequest,
        transport: PasskeyTransport,
        ui: &Arc<dyn CeremonyUi>,
    ) -> Result<ProducedAssertion, PasskeyFailure> {
        assert_eq!(transport, PasskeyTransport::SecurityKey);
        assert_eq!(request.challenge, vec![1, 2, 3, 4]);
        ui.event(CeremonyEvent::Searching);
        ui.event(CeremonyEvent::TouchKey);
        let pin = ui.pin(PinPrompt {
            set_new: false,
            reason: PinReason::RelyingPartyRequest,
            attempts_left: Some(5),
        });
        if pin.as_deref() != Some("1234") {
            return Err(PasskeyFailure::Cancelled);
        }
        Ok(ProducedAssertion {
            assertion_json: assemble_assertion_json(
                b"credential-one",
                b"client-data",
                b"auth-data",
                b"signature",
                Some(b"user-handle"),
            ),
            credential_id: b"credential-one".to_vec(),
        })
    }
}

/// The full producer path over the seam: parse, ceremony,
/// PIN round trip, assembled assertion out.
#[test]
fn the_seam_carries_a_full_ceremony() {
    let request = PasskeyRequest::parse(&sample_options()).unwrap();
    let ui = Arc::new(ScriptedUi::new(vec![Some("1234".to_owned())]));
    let mut engine = FakeEngine;
    let produced = engine
        .get_assertion(
            &request,
            PasskeyTransport::SecurityKey,
            &(ui.clone() as Arc<dyn CeremonyUi>),
        )
        .unwrap();
    assert_eq!(produced.credential_id, b"credential-one");
    let parsed: serde_json::Value = serde_json::from_slice(&produced.assertion_json).unwrap();
    assert_eq!(
        decode_b64url(parsed["response"]["signature"].as_str().unwrap()).unwrap(),
        b"signature"
    );
    assert_eq!(*ui.events.lock().unwrap(), vec![CeremonyEvent::Searching, CeremonyEvent::TouchKey]);
    let prompts = ui.pin_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].attempts_left, Some(5));
    assert!(!prompts[0].set_new);
}

/// A cancelled PIN at the seam settles as a cancellation,
/// not a hang or a generic error.
#[test]
fn a_cancelled_pin_settles_as_cancelled() {
    let request = PasskeyRequest::parse(&sample_options()).unwrap();
    let ui = Arc::new(ScriptedUi::new(vec![None]));
    let mut engine = FakeEngine;
    let failure = engine
        .get_assertion(&request, PasskeyTransport::SecurityKey, &(ui as Arc<dyn CeremonyUi>))
        .unwrap_err();
    assert_eq!(failure, PasskeyFailure::Cancelled);
    assert_eq!(failure.describe(), "the passkey check was cancelled");
}

/// The unsupported-platform engine fails honestly, and
/// compiling this test on every platform keeps the stub
/// itself type-checked.
#[test]
fn the_unsupported_engine_fails_honestly() {
    let request = PasskeyRequest::parse(&sample_options()).unwrap();
    let ui: Arc<dyn CeremonyUi> = Arc::new(ScriptedUi::new(vec![]));
    let mut engine = UnsupportedEngine;
    let failure = engine.get_assertion(&request, PasskeyTransport::Phone, &ui).unwrap_err();
    assert!(matches!(failure, PasskeyFailure::Engine(_)));
}

/// The production bridge forwards events onto the
/// ceremony channel and carries a PIN answer back.
#[test]
fn channel_ui_forwards_events_and_pin_answers() {
    let (tx, rx) = std::sync::mpsc::channel::<CeremonyMessage>();
    let ui = Arc::new(ChannelUi::new(tx, Arc::new(|| {}), Duration::from_secs(5)));
    ui.event(CeremonyEvent::TouchKey);
    assert!(matches!(rx.recv().unwrap(), CeremonyMessage::Event(CeremonyEvent::TouchKey)));

    let ui_on_thread = ui.clone();
    let answer = std::thread::spawn(move || {
        ui_on_thread.pin(PinPrompt {
            set_new: true,
            reason: PinReason::NotSet,
            attempts_left: None,
        })
    });
    match rx.recv().unwrap() {
        CeremonyMessage::PinPrompt { prompt, reply } => {
            assert!(prompt.set_new);
            assert_eq!(prompt.reason, PinReason::NotSet);
            reply.send(Some("9876".to_owned())).unwrap();
        }
        _ => panic!("expected a PIN prompt on the ceremony channel"),
    }
    assert_eq!(answer.join().unwrap(), Some("9876".to_owned()));
}

/// An unanswered PIN prompt ends the wait as a
/// cancellation instead of blocking the ceremony forever.
#[test]
fn channel_ui_pin_wait_is_bounded() {
    let (tx, _rx) = std::sync::mpsc::channel::<CeremonyMessage>();
    let ui = ChannelUi::new(tx, Arc::new(|| {}), Duration::from_millis(50));
    let started = std::time::Instant::now();
    let answer = ui.pin(PinPrompt {
        set_new: false,
        reason: PinReason::AuthenticatorPolicy,
        attempts_left: None,
    });
    assert_eq!(answer, None);
    assert!(started.elapsed() < Duration::from_secs(5));
}
