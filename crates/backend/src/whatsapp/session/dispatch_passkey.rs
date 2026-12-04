//! The passkey link commands: forwarding the app's assertion
//! and confirmation to the protocol library.

use crate::{BackendCommand, BackendEvent};

use super::super::util::error_words;
use super::SessionCtx;

/// Handles the two passkey commands. The manually driven
/// flow: the app obtained the assertion from the account's
/// authenticator and hands it over verbatim; the library
/// sends it as the passkey prologue and opens the handshake.
/// The confirmation is only valid at the verification stage;
/// the library refuses a premature one without consuming the
/// attempt, and that refusal surfaces as a typed failure.
pub(super) async fn handle_passkey(ctx: &mut SessionCtx<'_>, cmd: BackendCommand) {
    match cmd {
        BackendCommand::SubmitPasskeyAssertion { assertion_json, credential_id } => {
            let assertion = whatsapp_rust::passkey::Assertion::new(assertion_json, credential_id);
            if let Err(e) = ctx.client.send_passkey_response(assertion).await {
                ctx.events.emit(BackendEvent::PasskeyFailed {
                    message: error_words(&e).to_owned(),
                    continuation: false,
                });
            }
        }
        BackendCommand::ConfirmPasskeyLink => {
            if let Err(e) = ctx.client.send_passkey_confirmation().await {
                ctx.events.emit(BackendEvent::PasskeyFailed {
                    message: error_words(&e).to_owned(),
                    continuation: true,
                });
            }
        }
        _ => unreachable!("handle_passkey only receives passkey commands"),
    }
}
