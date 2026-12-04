//! The passkey gate's session plumbing: confirming the
//! verification code, settling a failed gate, and driving
//! the in-app ceremony (`crate::passkey`) on its own thread.
//! Free functions over the app state, per the module fences:
//! the ceremony is a link-flow concern, not a new App impl.

use super::*;

/// Confirms the passkey verification code the user checked
/// against the primary device. Reports whether the command
/// actually left, matching `request_pair_code`'s contract.
pub(crate) fn confirm_passkey_link(app: &mut crate::state::App) -> bool {
    app.send_backend_outcome(BackendCommand::ConfirmPasskeyLink)
}

/// Settles the passkey gate as failed: the stage and any
/// running ceremony retire, and the link status carries
/// the failure with the stage wording both failure paths
/// share (the backend's failure event, and a ceremony that
/// failed locally before an assertion could be submitted).
pub(crate) fn settle_passkey_failure(
    app: &mut crate::state::App,
    message: &str,
    continuation: bool,
) {
    if let Some(session) = &mut app.session.live {
        session.passkey = None;
        session.passkey_ceremony.retire();
        session.passkey_ceremony.submitted = false;
        if !session.status.is_linked() {
            let stage = if continuation {
                "Passkey confirmation failed"
            } else {
                "Passkey verification failed"
            };
            session.status = LinkStatus::Failed(format!("{stage}: {message}"));
        }
    }
}

/// Starts the passkey ceremony for the outstanding gate
/// with the platform engine. The wake repaints on this
/// frame's context so ceremony progress lands promptly.
pub(crate) fn start_passkey_ceremony(
    app: &mut crate::state::App,
    transport: crate::passkey::PasskeyTransport,
    ctx: &egui::Context,
) -> bool {
    let repaint_ctx = ctx.clone();
    let wake: std::sync::Arc<dyn Fn() + Send + Sync> =
        std::sync::Arc::new(move || repaint_ctx.request_repaint());
    start_passkey_ceremony_with(app, transport, crate::passkey::platform_engine(), wake)
}

/// Starts the passkey ceremony for the outstanding gate
/// on its own thread, with the given engine (the seam the
/// tests drive a fake engine through). Reports whether a
/// ceremony is now running (or the gate settled at once
/// because the server's options were unusable); a start
/// while no assertion is outstanding, or while a ceremony
/// already runs or was submitted, is refused.
pub(crate) fn start_passkey_ceremony_with(
    app: &mut crate::state::App,
    transport: crate::passkey::PasskeyTransport,
    engine: Box<dyn crate::passkey::AssertionEngine>,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
) -> bool {
    let request_options_json = {
        let Some(session) = &app.session.live else { return false };
        let Some(crate::passkey::PasskeyStage::AwaitingAssertion { request_options_json }) =
            &session.passkey
        else {
            return false;
        };
        if session.passkey_ceremony.is_running() || session.passkey_ceremony.submitted {
            return false;
        }
        request_options_json.clone()
    };
    let request = match crate::passkey::PasskeyRequest::parse(&request_options_json) {
        Ok(request) => request,
        Err(failure) => {
            // Options this build cannot use fail the gate
            // at once, in the same words a ceremony failure
            // would use; waiting would strand the link.
            let message = failure.describe();
            settle_passkey_failure(app, &message, false);
            return true;
        }
    };
    // A PIN may wait for the whole request budget plus
    // reading time; the ceremony's own overall timeout
    // still bounds the total.
    let pin_wait = request.budget() + std::time::Duration::from_secs(60);
    let (tx, rx) = std::sync::mpsc::channel::<crate::passkey::CeremonyMessage>();
    let done_tx = tx.clone();
    let ui: std::sync::Arc<dyn crate::passkey::CeremonyUi> =
        std::sync::Arc::new(crate::passkey::ChannelUi::new(tx, wake.clone(), pin_wait));
    if let Some(session) = &mut app.session.live {
        session.passkey_ceremony.inbox = Some(rx);
        session.passkey_ceremony.phase = Some(crate::passkey::CeremonyPhase::Starting);
    }
    let spawned =
        std::thread::Builder::new().name("passkey-ceremony".to_owned()).spawn(move || {
            let mut engine = engine;
            let result = engine.get_assertion(&request, transport, &ui);
            let _ = done_tx.send(crate::passkey::CeremonyMessage::Finished(result));
            wake();
        });
    if spawned.is_err() {
        // The thread could not start: retire the slot so
        // the panel is not left waiting on a ceremony that
        // does not exist, and fail the gate honestly.
        if let Some(session) = &mut app.session.live {
            session.passkey_ceremony.retire();
        }
        settle_passkey_failure(app, "the passkey check could not be started", false);
    }
    true
}

/// Drains the running ceremony's messages into the slot
/// and settles its outcome: a produced assertion is
/// submitted to the backend, a failure settles the gate
/// exactly as a backend passkey failure does. Called every
/// frame from `poll_backend`; a no-op without a ceremony.
pub(crate) fn poll_passkey_ceremony(app: &mut crate::state::App) {
    let (produced, failure) = match &mut app.session.live {
        Some(session) => drain_ceremony_inbox(&mut session.passkey_ceremony),
        None => (None, None),
    };
    if let Some(assertion) = produced {
        // The ceremony's outcome only counts while the
        // gate it served is still the outstanding one.
        let outstanding = matches!(
            app.session.live.as_ref().and_then(|session| session.passkey.as_ref()),
            Some(crate::passkey::PasskeyStage::AwaitingAssertion { .. })
        );
        if outstanding {
            if let Some(session) = &mut app.session.live {
                session.passkey_ceremony.retire();
                session.passkey_ceremony.submitted = true;
            }
            app.send_backend(BackendCommand::SubmitPasskeyAssertion {
                assertion_json: assertion.assertion_json,
                credential_id: assertion.credential_id,
            });
        } else if let Some(session) = &mut app.session.live {
            session.passkey_ceremony.retire();
        }
    } else if let Some(failure) = failure {
        let outstanding = matches!(
            app.session.live.as_ref().and_then(|session| session.passkey.as_ref()),
            Some(crate::passkey::PasskeyStage::AwaitingAssertion { .. })
        );
        if outstanding {
            let message = failure.describe();
            settle_passkey_failure(app, &message, false);
        } else if let Some(session) = &mut app.session.live {
            session.passkey_ceremony.retire();
        }
    }
}

/// Answers the ceremony's outstanding PIN prompt (or
/// cancels it with `None`) and wipes the draft either way.
/// Reports whether a prompt was pending.
pub(crate) fn answer_passkey_pin(app: &mut crate::state::App, answer: Option<String>) -> bool {
    let Some(session) = &mut app.session.live else { return false };
    let Some(pending) = session.passkey_ceremony.pin_prompt.take() else {
        return false;
    };
    session.passkey_ceremony.pin_draft.clear();
    let _ = pending.reply.send(answer);
    true
}

/// Drains the running ceremony's inbox into the slot and
/// reports its outcome: a produced assertion, a failure, or
/// neither (still running). The inbox goes back unless the
/// ceremony finished (or its thread ended), in which case it
/// stays out and dropped.
fn drain_ceremony_inbox(
    slot: &mut crate::passkey::CeremonySlot,
) -> (Option<crate::passkey::ProducedAssertion>, Option<crate::passkey::PasskeyFailure>) {
    let mut produced: Option<crate::passkey::ProducedAssertion> = None;
    let mut failure: Option<crate::passkey::PasskeyFailure> = None;
    // The inbox is taken out for the drain so the
    // messages can write back into the slot; it goes
    // back unless the ceremony finished (or its thread
    // ended), in which case it stays out and dropped.
    if let Some(inbox) = slot.inbox.take() {
        let mut finished = false;
        loop {
            match inbox.try_recv() {
                Ok(crate::passkey::CeremonyMessage::Event(event)) => match event {
                    crate::passkey::CeremonyEvent::Searching => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::SearchingKey);
                    }
                    crate::passkey::CeremonyEvent::TouchKey => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::TouchKey);
                    }
                    crate::passkey::CeremonyEvent::PhoneQr(payload) => {
                        if let Ok(matrix) = backend::qr_matrix(&payload) {
                            slot.hybrid_qr = Some(matrix);
                        }
                        slot.phase = Some(crate::passkey::CeremonyPhase::PhoneQr);
                    }
                    crate::passkey::CeremonyEvent::PhoneConnecting => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::PhoneConnecting);
                    }
                    crate::passkey::CeremonyEvent::PhoneConnected => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::PhoneConnected);
                    }
                    crate::passkey::CeremonyEvent::PhoneAuthenticating => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::PhoneAuthenticating);
                    }
                    crate::passkey::CeremonyEvent::UvRetry { attempts_left } => {
                        slot.phase = Some(crate::passkey::CeremonyPhase::UvRetry { attempts_left });
                    }
                },
                Ok(crate::passkey::CeremonyMessage::PinPrompt { prompt, reply }) => {
                    slot.pin_prompt = Some(crate::passkey::PendingPin { prompt, reply });
                }
                Ok(crate::passkey::CeremonyMessage::Finished(result)) => {
                    match result {
                        Ok(assertion) => produced = Some(assertion),
                        Err(error) => failure = Some(error),
                    }
                    finished = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    // The thread ended without a final
                    // message (a panic in the engine):
                    // settle rather than wait forever.
                    if produced.is_none() && failure.is_none() {
                        failure = Some(crate::passkey::PasskeyFailure::Engine(
                            "the passkey check stopped unexpectedly".to_owned(),
                        ));
                    }
                    finished = true;
                    break;
                }
            }
        }
        if !finished {
            slot.inbox = Some(inbox);
        }
    }
    (produced, failure)
}
