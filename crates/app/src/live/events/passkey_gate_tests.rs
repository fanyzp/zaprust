use super::burst_drain_tests::{drain_all, live_app};
use super::*;
use backend::{BackendCommand, BackendEvent};

/// The server's passkey gate lands as the assertion stage
/// with the request options verbatim and its own link
/// status, so the connect card swaps to the passkey panel.
#[test]
pub(super) fn passkey_gate_sets_the_assertion_stage() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // The harness session starts linked; a gate can only
    // arrive over a link in progress, so model one (the
    // status arms never clobber a linked status, by the
    // same convention as the QR and pair-code arms).
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    let options = "{\"challenge\":\"AQID\",\"rpId\":\"whatsapp.com\"}".to_owned();
    tx.send(BackendEvent::PasskeyRequired { request_options_json: options.clone() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(matches!(session.status, crate::live::LinkStatus::PasskeyRequired));
    assert!(matches!(
        &session.passkey,
        Some(crate::passkey::PasskeyStage::AwaitingAssertion { request_options_json })
            if request_options_json == &options
    ));
}

/// The verification stage holds the code for the panel,
/// and the panel's confirm action dispatches the
/// confirmation command.
#[test]
pub(super) fn passkey_confirmation_holds_the_code_and_confirm_dispatches() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::PasskeyRequired;
    tx.send(BackendEvent::PasskeyConfirmation {
        code: "1234-5678".to_owned(),
        skip_handoff_ux: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(matches!(session.status, crate::live::LinkStatus::PasskeyConfirm));
        assert!(matches!(
            &session.passkey,
            Some(crate::passkey::PasskeyStage::AwaitingConfirmation { code })
                if code == "1234-5678"
        ));
    }
    assert!(crate::live::confirm_passkey_link(&mut app));
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::ConfirmPasskeyLink)));
}

/// A handoff-skipped confirmation is never shown as a
/// code; the app owes the confirmation command itself
/// because the flow is driven manually.
#[test]
pub(super) fn passkey_skip_handoff_confirms_without_showing_a_code() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::PasskeyRequired { request_options_json: "{}".to_owned() }).unwrap();
    tx.send(BackendEvent::PasskeyConfirmation {
        code: "1234-5678".to_owned(),
        skip_handoff_ux: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(
        matches!(session.passkey, Some(crate::passkey::PasskeyStage::AwaitingAssertion { .. })),
        "no code stage is staged for a skipped handoff"
    );
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::ConfirmPasskeyLink)));
}

/// A passkey failure retires the stage and settles the
/// status as a failure naming the stage that failed.
#[test]
pub(super) fn passkey_failure_clears_the_stage_and_fails_the_status() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PasskeyRequired { request_options_json: "{}".to_owned() }).unwrap();
    tx.send(BackendEvent::PasskeyFailed {
        message: "the assertion was rejected".to_owned(),
        continuation: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.passkey.is_none());
    assert!(matches!(
        &session.status,
        crate::live::LinkStatus::Failed(message)
            if message == "Passkey verification failed: the assertion was rejected"
    ));
}

/// A completed link retires the passkey stage with the
/// rest of the pairing state.
#[test]
pub(super) fn a_completed_link_clears_the_passkey_stage() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::PasskeyRequired { request_options_json: "{}".to_owned() }).unwrap();
    tx.send(BackendEvent::PasskeyConfirmation {
        code: "1234-5678".to_owned(),
        skip_handoff_ux: false,
    })
    .unwrap();
    tx.send(BackendEvent::Connected { account: "Ada".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.passkey.is_none());
    assert!(session.status.is_linked());
}

/// Options the ceremony parser accepts (a real challenge,
/// WhatsApp's rpId): the shape a gated link presents.
fn valid_passkey_options() -> String {
    "{\"challenge\":\"AQIDBA\",\"rpId\":\"web.whatsapp.com\",\"allowCredentials\":[]}".to_owned()
}

/// Stages the assertion gate on a fresh harness app.
fn stage_passkey_gate(
    app: &mut crate::state::App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) {
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PasskeyRequired { request_options_json: valid_passkey_options() })
        .unwrap();
    drain_all(app, ctx);
    assert!(matches!(
        app.session.live.as_ref().unwrap().passkey,
        Some(crate::passkey::PasskeyStage::AwaitingAssertion { .. })
    ));
}

/// Polls the ceremony slot until `done` holds; the
/// ceremony runs on its own thread, so settling is a
/// matter of polls, not of a single drain.
fn poll_ceremony_until(
    app: &mut crate::state::App,
    mut done: impl FnMut(&crate::state::App) -> bool,
) {
    for _ in 0..500 {
        crate::live::poll_passkey_ceremony(app);
        if done(app) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the passkey ceremony did not settle in time");
}

/// An engine that produces an assertion at once, from
/// fixture components, after reporting the touch state.
struct InstantPasskeyEngine;

impl crate::passkey::AssertionEngine for InstantPasskeyEngine {
    fn get_assertion(
        &mut self,
        request: &crate::passkey::PasskeyRequest,
        _transport: crate::passkey::PasskeyTransport,
        ui: &std::sync::Arc<dyn crate::passkey::CeremonyUi>,
    ) -> Result<crate::passkey::ProducedAssertion, crate::passkey::PasskeyFailure> {
        assert_eq!(request.challenge, vec![1, 2, 3, 4]);
        ui.event(crate::passkey::CeremonyEvent::TouchKey);
        Ok(crate::passkey::ProducedAssertion {
            assertion_json: crate::passkey::assemble_assertion_json(
                b"cred", b"cdj", b"auth", b"sig", None,
            ),
            credential_id: b"cred".to_vec(),
        })
    }
}

/// The ceremony's assertion is submitted to the backend
/// verbatim, and the gate stays open at the assertion
/// stage (submitted, waiting for the server's verdict).
#[test]
pub(super) fn passkey_ceremony_submits_the_produced_assertion() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    stage_passkey_gate(&mut app, &tx, &ctx);
    let started = super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(InstantPasskeyEngine),
        std::sync::Arc::new(|| {}),
    );
    assert!(started);
    let mut submitted = None;
    poll_ceremony_until(&mut app, |_| {
        if let Ok(cmd) = cmd_rx.try_recv() {
            submitted = Some(cmd);
            true
        } else {
            false
        }
    });
    match submitted {
        Some(BackendCommand::SubmitPasskeyAssertion { assertion_json, credential_id }) => {
            assert_eq!(credential_id, b"cred");
            let parsed: serde_json::Value = serde_json::from_slice(&assertion_json).unwrap();
            assert_eq!(parsed["id"], "Y3JlZA");
        }
        other => panic!("expected SubmitPasskeyAssertion, got {other:?}"),
    }
    let session = app.session.live.as_ref().unwrap();
    assert!(session.passkey_ceremony.submitted);
    assert!(!session.passkey_ceremony.is_running());
    assert!(matches!(
        session.passkey,
        Some(crate::passkey::PasskeyStage::AwaitingAssertion { .. })
    ));
}

/// A ceremony that ends without an assertion settles the
/// gate exactly as a backend passkey failure does: stage
/// retired, status failed with the honest reason.
#[test]
pub(super) fn passkey_ceremony_failure_settles_the_gate() {
    struct NoCredentialEngine;

    impl crate::passkey::AssertionEngine for NoCredentialEngine {
        fn get_assertion(
            &mut self,
            _request: &crate::passkey::PasskeyRequest,
            _transport: crate::passkey::PasskeyTransport,
            _ui: &std::sync::Arc<dyn crate::passkey::CeremonyUi>,
        ) -> Result<crate::passkey::ProducedAssertion, crate::passkey::PasskeyFailure> {
            Err(crate::passkey::PasskeyFailure::NoCredential)
        }
    }

    let (mut app, tx, ctx, _cmd_rx) = live_app();
    stage_passkey_gate(&mut app, &tx, &ctx);
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::Phone,
        Box::new(NoCredentialEngine),
        std::sync::Arc::new(|| {}),
    ));
    poll_ceremony_until(&mut app, |app| app.session.live.as_ref().unwrap().passkey.is_none());
    let session = app.session.live.as_ref().unwrap();
    assert!(matches!(
        &session.status,
        crate::live::LinkStatus::Failed(message)
            if message == "Passkey verification failed: that authenticator holds no passkey for this WhatsApp account"
    ));
    assert!(!session.passkey_ceremony.is_running());
}

/// An engine that only finishes once the panel answers
/// its PIN prompt with the expected PIN.
struct PinPasskeyEngine;

impl crate::passkey::AssertionEngine for PinPasskeyEngine {
    fn get_assertion(
        &mut self,
        _request: &crate::passkey::PasskeyRequest,
        _transport: crate::passkey::PasskeyTransport,
        ui: &std::sync::Arc<dyn crate::passkey::CeremonyUi>,
    ) -> Result<crate::passkey::ProducedAssertion, crate::passkey::PasskeyFailure> {
        let pin = ui.pin(crate::passkey::PinPrompt {
            set_new: false,
            reason: crate::passkey::PinReason::RelyingPartyRequest,
            attempts_left: Some(4),
        });
        match pin.as_deref() {
            Some("2468") => Ok(crate::passkey::ProducedAssertion {
                assertion_json: crate::passkey::assemble_assertion_json(
                    b"cred", b"cdj", b"auth", b"sig", None,
                ),
                credential_id: b"cred".to_vec(),
            }),
            _ => Err(crate::passkey::PasskeyFailure::Cancelled),
        }
    }
}

/// The PIN round trip: the prompt surfaces on the slot,
/// the panel's answer reaches the engine, the produced
/// assertion is submitted, and the draft is wiped.
#[test]
pub(super) fn passkey_ceremony_pin_round_trip() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    stage_passkey_gate(&mut app, &tx, &ctx);
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(PinPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    poll_ceremony_until(&mut app, |app| {
        app.session.live.as_ref().unwrap().passkey_ceremony.pin_prompt.is_some()
    });
    {
        let session = app.session.live.as_mut().unwrap();
        let pending = session.passkey_ceremony.pin_prompt.as_ref().unwrap();
        assert_eq!(pending.prompt.attempts_left, Some(4));
        assert!(!pending.prompt.set_new);
        session.passkey_ceremony.pin_draft = "2468".to_owned();
    }
    assert!(crate::live::answer_passkey_pin(
        &mut app,
        Some("2468".to_owned())
    ));
    assert!(app.session.live.as_ref().unwrap().passkey_ceremony.pin_draft.is_empty());
    let mut submitted = false;
    poll_ceremony_until(&mut app, |_| {
        if let Ok(BackendCommand::SubmitPasskeyAssertion { .. }) = cmd_rx.try_recv() {
            submitted = true;
        }
        submitted
    });
    assert!(submitted);
}

/// Start guards: no ceremony without an outstanding
/// assertion stage, no second ceremony while one runs,
/// and cancelling the PIN settles the gate as cancelled.
#[test]
pub(super) fn passkey_ceremony_start_guards_and_pin_cancel() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // No gate staged: refused.
    assert!(!super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(PinPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    stage_passkey_gate(&mut app, &tx, &ctx);
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(PinPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    // A second start while the first waits on its PIN: refused.
    assert!(!super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::Phone,
        Box::new(InstantPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    poll_ceremony_until(&mut app, |app| {
        app.session.live.as_ref().unwrap().passkey_ceremony.pin_prompt.is_some()
    });
    assert!(crate::live::answer_passkey_pin(&mut app, None));
    poll_ceremony_until(&mut app, |app| app.session.live.as_ref().unwrap().passkey.is_none());
    let session = app.session.live.as_ref().unwrap();
    assert!(matches!(
        &session.status,
        crate::live::LinkStatus::Failed(message)
            if message == "Passkey verification failed: the passkey check was cancelled"
    ));
}

/// Options the ceremony cannot use settle the gate at
/// once instead of stranding the link on a dead panel.
#[test]
pub(super) fn passkey_ceremony_rejects_unusable_options_at_once() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PasskeyRequired { request_options_json: "{}".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(InstantPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    let session = app.session.live.as_ref().unwrap();
    assert!(session.passkey.is_none());
    assert!(matches!(
        &session.status,
        crate::live::LinkStatus::Failed(message)
            if message.starts_with("Passkey verification failed: WhatsApp sent passkey options this build cannot use")
    ));
}

/// Regression (CodeRabbit, PR #122): a new passkey request
/// stage retires the ceremony the previous stage left
/// running and clears its submitted flag. The ceremony poll
/// keys off the stage variant and `submitted` only, so
/// without the retirement a stale ceremony could answer the
/// new request, and a stale `submitted` would refuse every
/// new ceremony start.
#[test]
pub(super) fn a_new_passkey_request_retires_the_running_ceremony() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    stage_passkey_gate(&mut app, &tx, &ctx);
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(PinPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    poll_ceremony_until(&mut app, |app| {
        app.session.live.as_ref().unwrap().passkey_ceremony.pin_prompt.is_some()
    });
    // The server re-gates the link with fresh options while
    // the first ceremony still waits on its PIN.
    let options2 = "{\"challenge\":\"AQIDBA\",\"rpId\":\"web.whatsapp.com\",\"allowCredentials\":[],\"timeout\":120000}".to_owned();
    tx.send(BackendEvent::PasskeyRequired { request_options_json: options2.clone() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(matches!(
            &session.passkey,
            Some(crate::passkey::PasskeyStage::AwaitingAssertion { request_options_json })
                if request_options_json == &options2
        ));
        assert!(!session.passkey_ceremony.is_running(), "the stale ceremony is retired");
        assert!(session.passkey_ceremony.pin_prompt.is_none());
        assert!(!session.passkey_ceremony.submitted);
    }
    // A fresh ceremony for the new request can start, and
    // its assertion is the one submitted.
    assert!(super::super::session::passkey_link::start_passkey_ceremony_with(
        &mut app,
        crate::passkey::PasskeyTransport::SecurityKey,
        Box::new(InstantPasskeyEngine),
        std::sync::Arc::new(|| {}),
    ));
    let mut submitted = false;
    poll_ceremony_until(&mut app, |_| {
        if let Ok(BackendCommand::SubmitPasskeyAssertion { .. }) = cmd_rx.try_recv() {
            submitted = true;
        }
        submitted
    });
    assert!(submitted);
}
