//! The passkey assertion producer: the half of the
//! SHORTCAKE_PASSKEY link gate that runs the WebAuthn ceremony
//! against a real authenticator.
//!
//! The protocol library deliberately stops at the ceremony
//! boundary: it hands the app the server's
//! `PublicKeyCredentialRequestOptions` JSON (see
//! [`crate::passkey::PasskeyStage::AwaitingAssertion`]) and accepts
//! a finished assertion through
//! `BackendCommand::SubmitPasskeyAssertion`. Producing that
//! assertion is this module's job.
//!
//! ## Shape of the flow
//!
//! [`AssertionEngine`] is the seam. The production engine
//! (Linux, `libwebauthn`) drives a FIDO2 authenticator over USB
//! HID, Bluetooth LE, or the hybrid (caBLE) phone transport and
//! assembles the result into the exact JSON shape the protocol
//! library's `build_webauthn_assertion_json` produces from the
//! same raw components. Tests substitute a scripted engine, so
//! the whole path (options parsing, ceremony driving, assertion
//! assembly, error mapping) is provable without hardware.
//!
//! The ceremony runs on its own thread (see
//! `App::start_passkey_ceremony_with`); it talks to the UI
//! through the [`CeremonyUi`] bridge: progress events flow out,
//! PIN answers flow back. A PIN is held only by the connect
//! panel's draft field and the reply channel, only until it is
//! answered, and is never written anywhere.
//!
//! ## Platform scope
//!
//! The real engine is Linux-only: `libwebauthn` is a Linux
//! FIDO2 platform library, and this app ships Linux and Windows
//! builds. On other platforms [`platform_engine`] returns an
//! engine that fails the gate honestly ("not supported on this
//! platform yet") instead of pretending to wait forever. NFC
//! security keys are not enabled even on Linux: the library's
//! NFC support needs a PC/SC or libnfc system stack this app
//! does not ship; USB, BLE and phone transports cover the
//! authenticators WhatsApp passkeys live on.

use std::sync::Arc;
use std::time::Duration;

/// The default ceremony budget when the server's options carry
/// no timeout of their own. The protocol library's authenticator
/// layer uses five minutes; the gate mirrors it.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

/// The relying party WhatsApp passkeys are registered to, used
/// when the server's options omit `rpId` (the WebAuthn default
/// is the origin's domain, and the origin here is WhatsApp's).
const DEFAULT_RP_ID: &str = "web.whatsapp.com";

/// Which authenticator transport the user picked for one
/// ceremony.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasskeyTransport {
    /// A FIDO2 security key, over USB HID first and Bluetooth
    /// LE second.
    SecurityKey,
    /// The user's phone as the authenticator, over the hybrid
    /// (caBLE) transport: the app shows a QR code, the phone
    /// scans it and approves with its own passkey.
    Phone,
}

/// WebAuthn user-verification requirement, mirrored from the
/// server's request options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserVerification {
    Required,
    Preferred,
    Discouraged,
}

/// The server's WebAuthn request options, parsed and validated
/// once, up front. The verbatim JSON is kept: the authenticator
/// engine parses it again itself, and reformatting it could
/// change what gets signed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PasskeyRequest {
    /// Server challenge, base64url-decoded.
    pub(crate) challenge: Vec<u8>,
    /// Relying-party id the authenticator must sign for.
    pub(crate) rp_id: Option<String>,
    /// Allowed credential ids, base64url-decoded; empty means
    /// the credential is discoverable on the authenticator.
    pub(crate) allow_credentials: Vec<Vec<u8>>,
    /// The server's user-verification requirement.
    pub(crate) user_verification: UserVerification,
    /// Ceremony timeout from the server, when it set one.
    pub(crate) timeout: Option<Duration>,
    /// The server's options JSON, verbatim.
    pub(crate) raw_options_json: String,
}

impl PasskeyRequest {
    /// Parses the server's `PublicKeyCredentialRequestOptions`
    /// JSON with the same fail-closed discipline the protocol
    /// library applies: a malformed field is an error, never a
    /// silently weakened request (a dropped allow-list entry
    /// would turn a named credential into a discoverable one).
    pub(crate) fn parse(json: &str) -> Result<Self, PasskeyFailure> {
        let invalid = |why: &str| PasskeyFailure::InvalidOptions(why.to_owned());
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|e| invalid(&e.to_string()))?;

        let challenge_b64 = value
            .get("challenge")
            .and_then(|c| c.as_str())
            .ok_or_else(|| invalid("missing challenge"))?;
        let challenge =
            decode_b64url(challenge_b64).map_err(|_| invalid("challenge is not base64url"))?;
        if challenge.is_empty() {
            return Err(invalid("empty challenge"));
        }

        // Absent rpId is fine (the authenticator defaults it);
        // a present-but-non-string value is malformed and must
        // fail closed, not silently drop the RP binding.
        let rp_id = match value.get("rpId") {
            None => None,
            Some(r) => Some(r.as_str().ok_or_else(|| invalid("rpId must be a string"))?.to_owned()),
        };

        let mut allow_credentials = Vec::new();
        if let Some(list) = value.get("allowCredentials") {
            let entries =
                list.as_array().ok_or_else(|| invalid("allowCredentials must be an array"))?;
            for entry in entries {
                let id = entry
                    .get("id")
                    .and_then(|i| i.as_str())
                    .ok_or_else(|| invalid("allowCredentials[].id must be a string"))?;
                let bytes =
                    decode_b64url(id).map_err(|_| invalid("credential id is not base64url"))?;
                if bytes.is_empty() {
                    return Err(invalid("allowCredentials[].id is empty"));
                }
                allow_credentials.push(bytes);
            }
        }

        let user_verification = match value.get("userVerification") {
            None => UserVerification::Preferred,
            Some(u) => match u.as_str() {
                Some("required") => UserVerification::Required,
                Some("preferred") => UserVerification::Preferred,
                Some("discouraged") => UserVerification::Discouraged,
                _ => return Err(invalid("unsupported userVerification")),
            },
        };

        let timeout = value.get("timeout").and_then(|t| t.as_u64()).map(Duration::from_millis);

        Ok(Self {
            challenge,
            rp_id,
            allow_credentials,
            user_verification,
            timeout,
            raw_options_json: json.to_owned(),
        })
    }

    /// The relying-party id the ceremony signs for: the
    /// server's, or WhatsApp's when the server left the WebAuthn
    /// default in place.
    pub(crate) fn effective_rp_id(&self) -> &str {
        self.rp_id.as_deref().unwrap_or(DEFAULT_RP_ID)
    }

    /// The origin the client data is built for. The server
    /// issued both the challenge and the rpId inside its own
    /// pairing flow, so the origin is derived from that rpId,
    /// never from caller or user input.
    pub(crate) fn origin(&self) -> String {
        format!("https://{}", self.effective_rp_id())
    }

    /// The ceremony budget: the server's timeout when it set
    /// one, the library-scale default otherwise.
    pub(crate) fn budget(&self) -> Duration {
        self.timeout.unwrap_or(DEFAULT_TIMEOUT)
    }
}

/// Decodes base64url, tolerating the padding the server may or
/// may not send, exactly as the protocol library does.
fn decode_b64url(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(text.trim_end_matches('='))
}

/// Encodes base64url without padding: the wire encoding of
/// every binary field in the assertion JSON.
fn encode_b64url(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Assembles the assertion JSON in the exact shape the protocol
/// library's `build_webauthn_assertion_json` produces from the
/// same components (and that WhatsApp Web sends): the credential
/// id under both `id` and `rawId`, and the response components
/// base64url-encoded, `userHandle` null when the authenticator
/// reported none. The string is built directly, not through a
/// JSON map, so the field order is the library's by
/// construction; every interpolated value is base64url or a
/// fixed literal, so no escaping question arises.
pub(crate) fn assemble_assertion_json(
    credential_id: &[u8],
    client_data_json: &[u8],
    authenticator_data: &[u8],
    signature: &[u8],
    user_handle: Option<&[u8]>,
) -> Vec<u8> {
    let id = encode_b64url(credential_id);
    let user_handle = match user_handle {
        Some(handle) => format!("\"{}\"", encode_b64url(handle)),
        None => "null".to_owned(),
    };
    format!(
        "{{\"id\":\"{id}\",\"rawId\":\"{id}\",\"type\":\"public-key\",\"response\":{{\"clientDataJSON\":\"{}\",\"authenticatorData\":\"{}\",\"signature\":\"{}\",\"userHandle\":{user_handle}}}}}",
        encode_b64url(client_data_json),
        encode_b64url(authenticator_data),
        encode_b64url(signature),
    )
    .into_bytes()
}

/// A finished assertion, ready for
/// `BackendCommand::SubmitPasskeyAssertion`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProducedAssertion {
    /// The WhatsApp-shaped assertion JSON.
    pub(crate) assertion_json: Vec<u8>,
    /// The raw credential id bytes.
    pub(crate) credential_id: Vec<u8>,
}

/// Why a ceremony ended without an assertion. Each variant
/// carries the honest, user-facing wording the gate settles
/// with; the connect panel never has to invent a reason.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PasskeyFailure {
    /// The user cancelled (at the PIN prompt, or the
    /// authenticator reported the cancellation).
    Cancelled,
    /// No usable authenticator was found for the chosen
    /// transport.
    NoAuthenticator,
    /// The authenticator answered, but holds no passkey for
    /// this account.
    NoCredential,
    /// The ceremony ran past its budget.
    Timeout,
    /// The authenticator locked after too many PIN or
    /// biometric attempts.
    PinBlocked,
    /// The server's request options were malformed or asked
    /// for something unsupported.
    InvalidOptions(String),
    /// Any other engine or transport failure, described.
    Engine(String),
}

impl PasskeyFailure {
    /// The sentence the link status settles with, after the
    /// "Passkey verification failed: " prefix the gate already
    /// uses for server-side failures.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Cancelled => "the passkey check was cancelled".to_owned(),
            Self::NoAuthenticator => {
                "no security key was found; plug the key in or use your phone instead".to_owned()
            }
            Self::NoCredential => {
                "that authenticator holds no passkey for this WhatsApp account".to_owned()
            }
            Self::Timeout => "the passkey check timed out".to_owned(),
            Self::PinBlocked => {
                "the authenticator locked after too many attempts; try again later".to_owned()
            }
            Self::InvalidOptions(why) => {
                format!("WhatsApp sent passkey options this build cannot use ({why})")
            }
            Self::Engine(why) => why.clone(),
        }
    }
}

/// Why the authenticator is asking for a PIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinReason {
    /// The relying party (WhatsApp) required a PIN.
    RelyingPartyRequest,
    /// The authenticator's own policy requires one.
    AuthenticatorPolicy,
    /// Built-in verification (fingerprint) failed or is
    /// blocked, so the ceremony fell back to the PIN.
    FallbackFromVerification,
    /// The key has no PIN yet and one must be set first.
    NotSet,
    /// A previous set-PIN attempt was rejected by the key's
    /// PIN policy; the user is being asked again.
    SetRejected,
    /// The key requires a PIN change before it can be used.
    ChangeRequired,
}

/// A PIN the user owes the authenticator. The answer is a
/// string the panel collects; it travels back over a one-shot
/// channel and is dropped with the ceremony.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinPrompt {
    /// True when the key has no PIN and this answer SETS one,
    /// false when it enters the existing PIN.
    pub(crate) set_new: bool,
    /// Why the PIN is being asked for.
    pub(crate) reason: PinReason,
    /// PIN attempts left in total, when the authenticator
    /// reported them.
    pub(crate) attempts_left: Option<u32>,
}

/// Progress the ceremony reports while it runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CeremonyEvent {
    /// Looking for an authenticator on the chosen transport.
    Searching,
    /// The authenticator is waiting for a touch (or a
    /// biometric touch) from the user.
    TouchKey,
    /// The phone transport is ready: show this payload as a
    /// QR code for the phone to scan.
    PhoneQr(String),
    /// The phone has seen the code and is connecting.
    PhoneConnecting,
    /// The tunnel to the phone is established.
    PhoneConnected,
    /// The phone is running the approval on its side.
    PhoneAuthenticating,
    /// A verification attempt was not accepted; the ceremony
    /// is retrying.
    UvRetry {
        /// Attempts left in total, when reported.
        attempts_left: Option<u32>,
    },
}

/// The UI side of a ceremony, as the engine sees it. The
/// production implementation bridges to the connect panel over
/// channels; tests script it.
pub(crate) trait CeremonyUi: Send + Sync {
    /// Reports a progress event. Never blocks.
    fn event(&self, event: CeremonyEvent);
    /// Asks for a PIN and waits for the answer. `None` means
    /// the user cancelled (or nobody answered in time), which
    /// cancels the ceremony at the authenticator.
    fn pin(&self, prompt: PinPrompt) -> Option<String>;
}

/// The assertion engine seam: one ceremony per call.
pub(crate) trait AssertionEngine: Send {
    /// Runs the ceremony for `request` over `transport`,
    /// reporting progress and collecting PINs through `ui`.
    fn get_assertion(
        &mut self,
        request: &PasskeyRequest,
        transport: PasskeyTransport,
        ui: &Arc<dyn CeremonyUi>,
    ) -> Result<ProducedAssertion, PasskeyFailure>;
}

/// The engine for platforms without one: fails the gate
/// honestly instead of leaving it waiting on a ceremony that
/// can never run. Also exercised by tests on every platform,
/// so the stub itself is always type-checked.
#[cfg(any(not(target_os = "linux"), test))]
pub(crate) struct UnsupportedEngine;

#[cfg(any(not(target_os = "linux"), test))]
impl AssertionEngine for UnsupportedEngine {
    fn get_assertion(
        &mut self,
        _request: &PasskeyRequest,
        _transport: PasskeyTransport,
        _ui: &Arc<dyn CeremonyUi>,
    ) -> Result<ProducedAssertion, PasskeyFailure> {
        Err(PasskeyFailure::Engine(
            "passkey checks are not supported on this platform yet; \
             link from a device that offers one, or use the pairing code"
                .to_owned(),
        ))
    }
}

/// The production engine for this platform.
pub(crate) fn platform_engine() -> Box<dyn AssertionEngine> {
    #[cfg(target_os = "linux")]
    {
        Box::new(engine::LibWebAuthnEngine)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Box::new(UnsupportedEngine)
    }
}

/// The outstanding stage of a passkey-gated link
/// (SHORTCAKE_PASSKEY), when the server has demanded one. The
/// gate can arrive over either pairing path (QR or pair code);
/// the stage lives beside the link status so the connect screen
/// can swap its card content without disturbing the QR/code
/// state underneath.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PasskeyStage {
    /// The server presented WebAuthn request options; an
    /// assertion from the authenticator holding the account's
    /// passkey is still outstanding. The options JSON is kept
    /// verbatim: it is what the in-app ceremony signs against,
    /// and reformatting it would break the ceremony.
    AwaitingAssertion {
        /// The server's request options, verbatim JSON.
        request_options_json: String,
    },
    /// The assertion was accepted; the user must confirm this
    /// verification code matches the primary device before the
    /// link completes.
    AwaitingConfirmation {
        /// The 8-character (dashed) verification code.
        code: String,
    },
}

/// One message from a running ceremony to the session that
/// owns it.
pub(crate) enum CeremonyMessage {
    /// A progress event.
    Event(CeremonyEvent),
    /// A PIN answer is owed. The reply sender is answered
    /// exactly once, by the panel's submit or cancel.
    PinPrompt {
        /// What is being asked, and why.
        prompt: PinPrompt,
        /// Where the answer goes.
        reply: std::sync::mpsc::SyncSender<Option<String>>,
    },
    /// The ceremony ended. Always the last message.
    Finished(Result<ProducedAssertion, PasskeyFailure>),
}

/// A PIN prompt the panel has not answered yet.
pub(crate) struct PendingPin {
    /// What is being asked, and why.
    pub(crate) prompt: PinPrompt,
    /// Where the answer goes; dropping it cancels the PIN at
    /// the engine, which is how a retired prompt unwinds.
    pub(crate) reply: std::sync::mpsc::SyncSender<Option<String>>,
}

/// The panel-visible phase of a running ceremony.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CeremonyPhase {
    /// The ceremony thread has started; nothing reported yet.
    Starting,
    /// Looking for a security key.
    SearchingKey,
    /// The key is waiting for a touch.
    TouchKey,
    /// The phone QR code is on screen, unscanned.
    PhoneQr,
    /// The phone is connecting.
    PhoneConnecting,
    /// The phone is connected.
    PhoneConnected,
    /// The phone is running its approval.
    PhoneAuthenticating,
    /// A verification attempt was refused; retrying.
    UvRetry {
        /// Attempts left in total, when reported.
        attempts_left: Option<u32>,
    },
}

/// The session's ceremony slot: everything the connect panel
/// renders about an in-flight (or just-submitted) ceremony,
/// plus the inbox the ceremony thread reports through. Lives
/// beside the passkey stage on the live session; `Default` is
/// the idle state every session literal starts from.
#[derive(Default)]
pub(crate) struct CeremonySlot {
    /// The current phase, when a ceremony is running.
    pub(crate) phase: Option<CeremonyPhase>,
    /// The PIN prompt awaiting an answer, when one is.
    pub(crate) pin_prompt: Option<PendingPin>,
    /// The phone transport's QR matrix, once reported.
    pub(crate) hybrid_qr: Option<backend::QrMatrix>,
    /// The panel's PIN field draft. Cleared when the prompt is
    /// answered and whenever the ceremony ends; never stored
    /// anywhere else.
    pub(crate) pin_draft: String,
    /// The ceremony's message inbox, while it runs.
    pub(crate) inbox: Option<std::sync::mpsc::Receiver<CeremonyMessage>>,
    /// An assertion was produced and submitted; the gate is
    /// waiting for the server's verdict. Blocks a second
    /// ceremony start under the same gate.
    pub(crate) submitted: bool,
}

impl CeremonySlot {
    /// Whether a ceremony is running (started, not finished).
    pub(crate) fn is_running(&self) -> bool {
        self.inbox.is_some()
    }

    /// Retires the ceremony half of the slot: the inbox drops
    /// (the thread's later sends fail silently), a pending PIN
    /// prompt drops (cancelling the PIN at the engine), and the
    /// draft is wiped. `submitted` is the caller's to manage.
    pub(crate) fn retire(&mut self) {
        self.phase = None;
        self.pin_prompt = None;
        self.hybrid_qr = None;
        self.pin_draft.clear();
        self.inbox = None;
    }
}

/// The production [`CeremonyUi`]: forwards events and PIN
/// prompts to the session over a channel and wakes the UI so
/// they are drained promptly. PIN answers block the calling
/// (ceremony) thread until the panel answers or the wait
/// budget runs out.
pub(crate) struct ChannelUi {
    tx: std::sync::mpsc::Sender<CeremonyMessage>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pin_wait: Duration,
}

impl ChannelUi {
    /// Builds the bridge over the ceremony's message channel.
    /// `pin_wait` bounds how long a PIN prompt may go
    /// unanswered before the ceremony cancels itself.
    pub(crate) fn new(
        tx: std::sync::mpsc::Sender<CeremonyMessage>,
        wake: Arc<dyn Fn() + Send + Sync>,
        pin_wait: Duration,
    ) -> Self {
        Self { tx, wake, pin_wait }
    }
}

impl CeremonyUi for ChannelUi {
    fn event(&self, event: CeremonyEvent) {
        let _ = self.tx.send(CeremonyMessage::Event(event));
        (self.wake)();
    }

    fn pin(&self, prompt: PinPrompt) -> Option<String> {
        let (reply, answer) = std::sync::mpsc::sync_channel::<Option<String>>(1);
        if self.tx.send(CeremonyMessage::PinPrompt { prompt, reply }).is_err() {
            return None;
        }
        (self.wake)();
        // A dropped answer channel means the session retired
        // the prompt (gate settled, session replaced): that is
        // a cancellation, exactly like the user cancelling.
        answer.recv_timeout(self.pin_wait).ok().flatten()
    }
}

#[cfg(target_os = "linux")]
mod engine;

#[cfg(test)]
mod tests;
