//! The production engine: `libwebauthn` driving a FIDO2
//! authenticator over USB HID, Bluetooth LE, or the hybrid
//! phone transport, on a small Tokio runtime the ceremony
//! thread owns.
//!
//! Device order for the security-key transport is HID
//! first, then BLE; every device found is tried in turn
//! until one produces an assertion, because the passkey may
//! live on any of them. A cancellation or a locked
//! authenticator aborts the whole ceremony at once: retrying
//! either on another device would fight the user.

use super::*;
use libwebauthn::ops::webauthn::GetAssertionRequest;
use libwebauthn::transport::{Channel as _, ChannelSettings, Device as _};
use libwebauthn::webauthn::{CtapError, PlatformError, WebAuthn, WebAuthnError};
use libwebauthn::UvUpdate;

/// Ceremony attempts per device for retryable user errors
/// (a mistyped PIN, a refused fingerprint, a touch that
/// timed out): the library re-prompts inside each attempt,
/// so three attempts is generous without being a lockout
/// risk of our own making.
const MAX_ATTEMPTS: u32 = 3;

/// The `libwebauthn`-backed assertion engine.
pub(crate) struct LibWebAuthnEngine;

impl AssertionEngine for LibWebAuthnEngine {
    fn get_assertion(
        &mut self,
        request: &PasskeyRequest,
        transport: PasskeyTransport,
        ui: &Arc<dyn CeremonyUi>,
    ) -> Result<ProducedAssertion, PasskeyFailure> {
        // The forwarder that answers PIN prompts blocks
        // while the user types, so the runtime needs a
        // second worker to keep the ceremony itself moving.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| {
                PasskeyFailure::Engine(format!("could not start the passkey worker: {e}"))
            })?;
        runtime.block_on(run(request, transport, ui))
    }
}

/// Prepares the library request from the server's verbatim
/// options. The origin is derived from the server's own
/// rpId (see [`PasskeyRequest::origin`]), so the
/// origin-to-RP binding the library's validation modes
/// guard is established by construction and `Trust` is the
/// honest setting: there is no caller-supplied origin in
/// this app that could be tricked into pointing elsewhere.
async fn prepare(request: &PasskeyRequest) -> Result<GetAssertionRequest, PasskeyFailure> {
    let origin: libwebauthn::ops::webauthn::RequestOrigin = request
        .origin()
        .as_str()
        .try_into()
        .map_err(|e| PasskeyFailure::InvalidOptions(format!("server origin: {e}")))?;
    let settings = libwebauthn::ops::webauthn::RequestSettings {
        origin: libwebauthn::ops::webauthn::OriginValidation::Trust,
    };
    let options_json = normalized_options_json(&request.raw_options_json);
    GetAssertionRequest::prepare(&origin, &options_json, &settings)
        .await
        .map_err(|e| PasskeyFailure::InvalidOptions(e.to_string()))
}

/// The library's base64url decoder requires unpadded input,
/// while the server's options may carry padding the protocol
/// parser accepts. Strip the padding from the challenge and
/// the credential ids before the library sees them; the
/// decoded bytes are unchanged. Anything unrecognized passes
/// through verbatim and the library rejects it as before.
fn normalized_options_json(raw: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_owned();
    };
    if let Some(challenge) = value.get_mut("challenge").and_then(|c| c.as_str()) {
        let unpadded = challenge.trim_end_matches('=').to_owned();
        value["challenge"] = serde_json::Value::String(unpadded);
    }
    if let Some(credentials) =
        value.get_mut("allowCredentials").and_then(|c| c.as_array_mut())
    {
        for credential in credentials {
            if let Some(id) = credential.get_mut("id").and_then(|i| i.as_str()) {
                let unpadded = id.trim_end_matches('=').to_owned();
                credential["id"] = serde_json::Value::String(unpadded);
            }
        }
    }
    value.to_string()
}

/// The whole ceremony, under one outer budget so a wedged
/// transport (a phone that never connects, a key that never
/// answers) settles as a timeout instead of hanging the
/// gate forever.
async fn run(
    request: &PasskeyRequest,
    transport: PasskeyTransport,
    ui: &Arc<dyn CeremonyUi>,
) -> Result<ProducedAssertion, PasskeyFailure> {
    let prepared = prepare(request).await?;
    let budget = request.budget() + Duration::from_secs(30);
    let result = match transport {
        PasskeyTransport::SecurityKey => {
            tokio::time::timeout(budget, security_key(&prepared, request, ui)).await
        }
        PasskeyTransport::Phone => {
            tokio::time::timeout(budget, phone(&prepared, request, ui)).await
        }
    };
    match result {
        Ok(result) => result,
        Err(_) => Err(PasskeyFailure::Timeout),
    }
}

/// The security-key transport: HID devices first, then BLE
/// devices, each tried in turn.
async fn security_key(
    prepared: &GetAssertionRequest,
    request: &PasskeyRequest,
    ui: &Arc<dyn CeremonyUi>,
) -> Result<ProducedAssertion, PasskeyFailure> {
    ui.event(CeremonyEvent::Searching);
    let mut saw_no_credential = false;
    let mut last_failure: Option<PasskeyFailure> = None;

    match libwebauthn::transport::hid::list_devices().await {
        Ok(devices) => {
            for mut device in devices {
                match open_and_run(&mut device, prepared, request, ui).await {
                    Ok(produced) => return Ok(produced),
                    Err(failure) => {
                        record_failure(failure, &mut saw_no_credential, &mut last_failure)?;
                    }
                }
            }
        }
        Err(error) => {
            last_failure = Some(PasskeyFailure::Engine(format!(
                "could not look for a USB security key: {error}"
            )));
        }
    }

    match libwebauthn::transport::ble::list_devices().await {
        Ok(devices) => {
            for mut device in devices {
                match open_and_run(&mut device, prepared, request, ui).await {
                    Ok(produced) => return Ok(produced),
                    Err(failure) => {
                        record_failure(failure, &mut saw_no_credential, &mut last_failure)?;
                    }
                }
            }
        }
        Err(error) => {
            if last_failure.is_none() {
                last_failure = Some(PasskeyFailure::Engine(format!(
                    "could not look for a Bluetooth security key: {error}"
                )));
            }
        }
    }

    if saw_no_credential {
        return Err(PasskeyFailure::NoCredential);
    }
    if let Some(failure) = last_failure {
        return Err(failure);
    }
    Err(PasskeyFailure::NoAuthenticator)
}

/// Folds one device's failure into the running state.
/// Cancellation and lockout abort the whole ceremony by
/// returning `Err` from here; anything else is recorded
/// and the next device gets its turn.
fn record_failure(
    failure: PasskeyFailure,
    saw_no_credential: &mut bool,
    last_failure: &mut Option<PasskeyFailure>,
) -> Result<(), PasskeyFailure> {
    match failure {
        PasskeyFailure::Cancelled | PasskeyFailure::PinBlocked => Err(failure),
        PasskeyFailure::NoCredential => {
            *saw_no_credential = true;
            Ok(())
        }
        other => {
            *last_failure = Some(other);
            Ok(())
        }
    }
}

/// Opens one device's channel and runs the ceremony on it.
async fn open_and_run<'d, D, T, C>(
    device: &'d mut D,
    prepared: &GetAssertionRequest,
    request: &PasskeyRequest,
    ui: &Arc<dyn CeremonyUi>,
) -> Result<ProducedAssertion, PasskeyFailure>
where
    T: libwebauthn::transport::Transport,
    C: libwebauthn::transport::Channel<UxUpdate = UvUpdate> + 'd,
    D: libwebauthn::transport::Device<'d, T, C>,
{
    let mut channel =
        device.channel(ChannelSettings::default()).await.map_err(map_webauthn_error)?;
    let result = ceremony_on_channel(&mut channel, prepared, request, ui).await;
    channel.close().await;
    result
}

/// The phone transport: one hybrid (caBLE) device whose QR
/// code the panel shows; the channel opens when the phone
/// scans it and connects.
async fn phone(
    prepared: &GetAssertionRequest,
    request: &PasskeyRequest,
    ui: &Arc<dyn CeremonyUi>,
) -> Result<ProducedAssertion, PasskeyFailure> {
    use libwebauthn::transport::hybrid::qr_code_device::{
        PxpQrCodeDevice, PxpTransports, QrCodeOperationHint,
    };

    if !libwebauthn::transport::hybrid::is_available().await {
        return Err(PasskeyFailure::Engine(
            "Bluetooth is not available on this computer, so the phone option cannot be used"
                .to_owned(),
        ));
    }
    let mut device = PxpQrCodeDevice::new_transient(
        QrCodeOperationHint::GetAssertionRequest,
        PxpTransports::CloudAssistedOnly,
    )
    .map_err(|e| PasskeyFailure::Engine(format!("could not start the phone check: {e}")))?;
    ui.event(CeremonyEvent::PhoneQr(device.qr_code.to_string()));
    let mut channel = device
        .channel(ChannelSettings::default())
        .await
        .map_err(|e| PasskeyFailure::Engine(format!("the phone did not connect: {e}")))?;

    let forwarder = spawn_hybrid_forwarder(channel.get_ux_update_receiver(), ui.clone());
    let result = assertion_attempts(&mut channel, prepared).await;
    forwarder.abort();
    channel.close().await;
    result.map(|response| assemble(&response, prepared, request))?
}

/// Runs the ceremony on an already-open security-key
/// channel, with its UX forwarder attached.
async fn ceremony_on_channel<C>(
    channel: &mut C,
    prepared: &GetAssertionRequest,
    request: &PasskeyRequest,
    ui: &Arc<dyn CeremonyUi>,
) -> Result<ProducedAssertion, PasskeyFailure>
where
    C: libwebauthn::transport::Channel<UxUpdate = UvUpdate>,
{
    let forwarder = spawn_uv_forwarder(channel.get_ux_update_receiver(), ui.clone());
    let result = assertion_attempts(channel, prepared).await;
    forwarder.abort();
    result.map(|response| assemble(&response, prepared, request))?
}

/// The get-assertion call itself, retried on retryable
/// user errors (each retry re-prompts through the UX
/// channel: a fresh PIN prompt, a fresh touch).
async fn assertion_attempts<C>(
    channel: &mut C,
    prepared: &GetAssertionRequest,
) -> Result<libwebauthn::ops::webauthn::GetAssertionResponse, PasskeyFailure>
where
    C: libwebauthn::transport::Channel,
{
    let mut attempts = 0;
    loop {
        match channel.webauthn_get_assertion(prepared).await {
            Ok(response) => return Ok(response),
            Err(WebAuthnError::Ctap(error)) if error.is_retryable_user_error() => {
                attempts += 1;
                if attempts >= MAX_ATTEMPTS {
                    return Err(map_ctap_error(error));
                }
            }
            Err(error) => return Err(map_webauthn_error(error)),
        }
    }
}

/// Forwards a plain channel's UX updates to the UI: touch
/// prompts become events, PIN prompts become questions the
/// UI answers. Runs as its own task because the ceremony
/// future is suspended while a PIN is owed.
fn spawn_uv_forwarder(
    mut rx: tokio::sync::broadcast::Receiver<UvUpdate>,
    ui: Arc<dyn CeremonyUi>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(update) => forward_uv_update(update, &ui),
                // A lagging receiver missed some updates;
                // presence prompts are repeatable, and a
                // missed PIN prompt would surface as the
                // ceremony's own timeout, so keep going.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Forwards a hybrid channel's UX updates: transport
/// progress becomes phone-phase events, UV updates behave
/// exactly as on a local key.
fn spawn_hybrid_forwarder(
    mut rx: tokio::sync::broadcast::Receiver<
        libwebauthn::transport::hybrid::channel::HybridUxUpdate,
    >,
    ui: Arc<dyn CeremonyUi>,
) -> tokio::task::JoinHandle<()> {
    use libwebauthn::transport::hybrid::channel::{HybridUxUpdate, PxpUpdate};
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(HybridUxUpdate::UvUpdate(update)) => forward_uv_update(update, &ui),
                Ok(HybridUxUpdate::PxpUpdate(PxpUpdate::ProximityCheck)) => {
                    ui.event(CeremonyEvent::PhoneConnecting);
                }
                Ok(HybridUxUpdate::PxpUpdate(PxpUpdate::Connecting)) => {
                    ui.event(CeremonyEvent::PhoneConnecting);
                }
                Ok(HybridUxUpdate::PxpUpdate(PxpUpdate::Connected)) => {
                    ui.event(CeremonyEvent::PhoneConnected);
                }
                Ok(HybridUxUpdate::PxpUpdate(PxpUpdate::Authenticating)) => {
                    ui.event(CeremonyEvent::PhoneAuthenticating);
                }
                Ok(HybridUxUpdate::PxpUpdate(PxpUpdate::Error(_))) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Handles one UX update. PIN updates are answered through
/// the UI bridge; the update object is moved, never cloned,
/// because its reply slot accepts exactly one answer.
fn forward_uv_update(update: UvUpdate, ui: &Arc<dyn CeremonyUi>) {
    match update {
        UvUpdate::PresenceRequired => ui.event(CeremonyEvent::TouchKey),
        UvUpdate::UvRetry { attempts_left } => ui.event(CeremonyEvent::UvRetry { attempts_left }),
        UvUpdate::PinRequired(update) => {
            let prompt = PinPrompt {
                set_new: false,
                reason: match update.reason {
                    libwebauthn::pin::PinRequestReason::RelyingPartyRequest => {
                        PinReason::RelyingPartyRequest
                    }
                    libwebauthn::pin::PinRequestReason::AuthenticatorPolicy => {
                        PinReason::AuthenticatorPolicy
                    }
                    libwebauthn::pin::PinRequestReason::FallbackFromUV => {
                        PinReason::FallbackFromVerification
                    }
                },
                attempts_left: update.attempts_left,
            };
            match ui.pin(prompt) {
                Some(pin) => {
                    let _ = update.send_pin(&pin);
                }
                None => update.cancel(),
            }
        }
        UvUpdate::PinNotSet(update) => {
            let prompt = PinPrompt {
                set_new: true,
                reason: match update.reason {
                    libwebauthn::pin::PinNotSetReason::PinNotSet => PinReason::NotSet,
                    libwebauthn::pin::PinNotSetReason::PinTooShort
                    | libwebauthn::pin::PinNotSetReason::PinTooLong
                    | libwebauthn::pin::PinNotSetReason::PinPolicyViolation => {
                        PinReason::SetRejected
                    }
                    libwebauthn::pin::PinNotSetReason::PinChangeRequired => {
                        PinReason::ChangeRequired
                    }
                },
                attempts_left: None,
            };
            match ui.pin(prompt) {
                Some(pin) => {
                    let _ = update.set_pin(&pin);
                }
                None => update.cancel(),
            }
        }
    }
}

/// Maps a ceremony error onto the gate's failure wording.
fn map_webauthn_error<E: std::error::Error>(error: WebAuthnError<E>) -> PasskeyFailure {
    match error {
        WebAuthnError::Ctap(error) => map_ctap_error(error),
        WebAuthnError::Transport(error) => {
            PasskeyFailure::Engine(format!("the authenticator connection failed: {error}"))
        }
        WebAuthnError::Platform(PlatformError::Cancelled) => PasskeyFailure::Cancelled,
        WebAuthnError::Platform(error) => {
            PasskeyFailure::Engine(format!("the passkey check failed: {error}"))
        }
        other => PasskeyFailure::Engine(format!("the passkey check failed: {other}")),
    }
}

/// Maps the CTAP-level errors the gate words specially;
/// everything else crosses as a described engine failure.
fn map_ctap_error(error: CtapError) -> PasskeyFailure {
    match error {
        CtapError::NoCredentials => PasskeyFailure::NoCredential,
        CtapError::UserActionTimeout | CtapError::ActionTimeout | CtapError::Timeout => {
            PasskeyFailure::Timeout
        }
        CtapError::PINBlocked | CtapError::PINAuthBlocked | CtapError::UvBlocked => {
            PasskeyFailure::PinBlocked
        }
        CtapError::KeepAliveCancel => PasskeyFailure::Cancelled,
        other => PasskeyFailure::Engine(format!("the authenticator refused the check ({other})")),
    }
}

/// Assembles the produced assertion from the ceremony's
/// raw components, in the shape the protocol library
/// expects. The credential id comes from the response;
/// the fallbacks cover authenticators that omit it (the
/// attested id inside the authenticator data, or the one
/// credential the server allowed).
fn assemble(
    response: &libwebauthn::ops::webauthn::GetAssertionResponse,
    prepared: &GetAssertionRequest,
    request: &PasskeyRequest,
) -> Result<ProducedAssertion, PasskeyFailure> {
    let assertion = response.assertions.first().ok_or(PasskeyFailure::NoCredential)?;
    let credential_id = assertion
        .credential_id
        .as_ref()
        .map(|descriptor| descriptor.id.to_vec())
        .or_else(|| {
            assertion
                .authenticator_data
                .attested_credential
                .as_ref()
                .map(|attested| attested.credential_id.clone())
        })
        .or_else(|| {
            if request.allow_credentials.len() == 1 {
                Some(request.allow_credentials[0].clone())
            } else {
                None
            }
        })
        .ok_or_else(|| {
            PasskeyFailure::Engine("the authenticator did not say which passkey it used".to_owned())
        })?;
    let authenticator_data = assertion.authenticator_data.to_response_bytes().map_err(|e| {
        PasskeyFailure::Engine(format!("the authenticator's answer was malformed: {e}"))
    })?;
    let user_handle = assertion.user.as_ref().map(|user| user.id.to_vec());
    let assertion_json = assemble_assertion_json(
        &credential_id,
        prepared.client_data_json().as_bytes(),
        &authenticator_data,
        &assertion.signature,
        user_handle.as_deref(),
    );
    Ok(ProducedAssertion { assertion_json, credential_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gate's special CTAP errors map onto the
    /// gate's own failure kinds; everything else crosses
    /// as a described engine failure.
    #[test]
    fn ctap_errors_map_to_gate_failures() {
        assert_eq!(map_ctap_error(CtapError::NoCredentials), PasskeyFailure::NoCredential);
        assert_eq!(map_ctap_error(CtapError::UserActionTimeout), PasskeyFailure::Timeout);
        assert_eq!(map_ctap_error(CtapError::ActionTimeout), PasskeyFailure::Timeout);
        assert_eq!(map_ctap_error(CtapError::PINBlocked), PasskeyFailure::PinBlocked);
        assert_eq!(map_ctap_error(CtapError::PINAuthBlocked), PasskeyFailure::PinBlocked);
        assert_eq!(map_ctap_error(CtapError::UvBlocked), PasskeyFailure::PinBlocked);
        assert_eq!(map_ctap_error(CtapError::KeepAliveCancel), PasskeyFailure::Cancelled);
        assert!(matches!(map_ctap_error(CtapError::InvalidOption), PasskeyFailure::Engine(_)));
        assert_eq!(
            map_webauthn_error::<std::io::Error>(WebAuthnError::Platform(PlatformError::Cancelled)),
            PasskeyFailure::Cancelled
        );
    }

    /// Preparing the server's options produces the client
    /// data WhatsApp's verifier expects: a `webauthn.get`
    /// for the server's challenge under the WhatsApp
    /// origin.
    #[test]
    fn prepare_builds_the_whatsapp_client_data() {
        let request = PasskeyRequest::parse(
            &serde_json::json!({
                "challenge": encode_b64url(&[7u8; 32]),
                "rpId": "web.whatsapp.com",
                "timeout": 60000,
                "userVerification": "required",
                "allowCredentials": [],
            })
            .to_string(),
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let prepared = runtime.block_on(prepare(&request)).unwrap();
        let client_data = prepared.client_data_json();
        assert!(client_data.contains("\"type\":\"webauthn.get\""), "{client_data}");
        assert!(client_data.contains("\"origin\":\"https://web.whatsapp.com\""), "{client_data}");
        assert_eq!(prepared.relying_party_id, "web.whatsapp.com");
        assert_eq!(prepared.challenge, vec![7u8; 32]);
    }

    /// The server may pad its base64url values; the
    /// protocol parser accepts that, and preparation must
    /// too, with the decoded bytes unchanged.
    #[test]
    fn prepare_accepts_padded_base64url_options() {
        let request = PasskeyRequest::parse(
            &serde_json::json!({
                "challenge": "AQ==",
                "rpId": "web.whatsapp.com",
                "timeout": 60000,
                "userVerification": "required",
                "allowCredentials": [{ "type": "public-key", "id": "BAUG" }],
            })
            .to_string(),
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let prepared = runtime.block_on(prepare(&request)).unwrap();
        assert_eq!(prepared.challenge, vec![1]);
    }

    /// A library-shaped response assembles into the
    /// WhatsApp-shaped assertion: the raw authenticator
    /// data crosses verbatim, the user handle is carried,
    /// and the credential id is the response's.
    #[test]
    fn assemble_uses_the_response_components() {
        use libwebauthn::fido::{AuthenticatorData, AuthenticatorDataFlags};
        use libwebauthn::ops::webauthn::{
            Assertion, GetAssertionResponse, GetAssertionResponseExtensions,
        };
        use libwebauthn::proto::ctap2::{
            Ctap2PublicKeyCredentialDescriptor, Ctap2PublicKeyCredentialType,
            Ctap2PublicKeyCredentialUserEntity,
        };

        let request = PasskeyRequest::parse(
            &serde_json::json!({
                "challenge": encode_b64url(&[1u8; 16]),
                "rpId": "web.whatsapp.com",
                "allowCredentials": [],
            })
            .to_string(),
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let prepared = runtime.block_on(prepare(&request)).unwrap();

        let auth_data: Vec<u8> = (0u8..37).collect();
        let assertion: Assertion = Assertion {
            credential_id: Some(Ctap2PublicKeyCredentialDescriptor {
                id: b"the-credential".to_vec().into(),
                r#type: Ctap2PublicKeyCredentialType::PublicKey,
                transports: None,
            }),
            authenticator_data: AuthenticatorData::<GetAssertionResponseExtensions> {
                rp_id_hash: [0; 32],
                flags: AuthenticatorDataFlags::USER_PRESENT | AuthenticatorDataFlags::USER_VERIFIED,
                signature_count: 9,
                attested_credential: None,
                extensions: None,
                raw: Some(auth_data.clone()),
            },
            signature: b"the-signature".to_vec(),
            user: Some(Ctap2PublicKeyCredentialUserEntity {
                id: b"the-user".to_vec().into(),
                name: None,
                display_name: None,
            }),
            credentials_count: None,
            user_selected: None,
            unsigned_extensions_output: None,
            transport: None,
        };
        let response = GetAssertionResponse { assertions: vec![assertion] };
        let produced = assemble(&response, &prepared, &request).unwrap();
        assert_eq!(produced.credential_id, b"the-credential");
        let parsed: serde_json::Value = serde_json::from_slice(&produced.assertion_json).unwrap();
        assert_eq!(
            decode_b64url(parsed["response"]["authenticatorData"].as_str().unwrap()).unwrap(),
            auth_data
        );
        assert_eq!(
            decode_b64url(parsed["response"]["signature"].as_str().unwrap()).unwrap(),
            b"the-signature"
        );
        assert_eq!(
            decode_b64url(parsed["response"]["userHandle"].as_str().unwrap()).unwrap(),
            b"the-user"
        );
        let client_data: serde_json::Value = serde_json::from_slice(
            &decode_b64url(parsed["response"]["clientDataJSON"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(client_data["origin"], "https://web.whatsapp.com");
        assert_eq!(client_data["type"], "webauthn.get");
    }

    /// When the response omits the credential id and the
    /// server allowed exactly one, that one is the signer.
    #[test]
    fn assemble_falls_back_to_the_single_allowed_credential() {
        use libwebauthn::fido::{AuthenticatorData, AuthenticatorDataFlags};
        use libwebauthn::ops::webauthn::{
            Assertion, GetAssertionResponse, GetAssertionResponseExtensions,
        };

        let request = PasskeyRequest::parse(
            &serde_json::json!({
                "challenge": encode_b64url(&[2u8; 16]),
                "rpId": "web.whatsapp.com",
                "allowCredentials": [
                    {"type": "public-key", "id": encode_b64url(b"only-credential")}
                ],
            })
            .to_string(),
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let prepared = runtime.block_on(prepare(&request)).unwrap();
        let assertion: Assertion = Assertion {
            credential_id: None,
            authenticator_data: AuthenticatorData::<GetAssertionResponseExtensions> {
                rp_id_hash: [0; 32],
                flags: AuthenticatorDataFlags::USER_PRESENT,
                signature_count: 1,
                attested_credential: None,
                extensions: None,
                raw: Some(vec![3u8; 37]),
            },
            signature: b"sig".to_vec(),
            user: None,
            credentials_count: None,
            user_selected: None,
            unsigned_extensions_output: None,
            transport: None,
        };
        let response = GetAssertionResponse { assertions: vec![assertion] };
        let produced = assemble(&response, &prepared, &request).unwrap();
        assert_eq!(produced.credential_id, b"only-credential");
        let parsed: serde_json::Value = serde_json::from_slice(&produced.assertion_json).unwrap();
        assert!(parsed["response"]["userHandle"].is_null());
    }
}
