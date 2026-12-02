//! Small session helpers shared by the session modules.


use whatsapp_rust::prelude::*;


#[cfg(feature = "calls")]

/// (jid, display name) rows for a membership-request list. The
/// protocol carries no name for a requester, so the display name
/// is empty: the app resolves a label from its own data or masks
/// the identifier. The raw phone number or LID must never be
/// substituted as the name.
pub(super) fn request_rows(list: &[whatsapp_rust::MembershipRequest]) -> Vec<(String, String)> {
    list.iter().map(|r| (r.jid.to_string(), String::new())).collect()
}

/// What the user should be told about a logout's deregistration
/// outcome, if anything. The library always performs its local
/// teardown, so the local session ends either way; the question
/// is only whether the server confirmed the deregistration. An
/// attempt the server did not confirm, and one that could not be
/// made because the socket was down, both leave this device
/// listed as linked on the phone, and reporting neither would
/// let the user believe the logout fully landed. A logout that
/// was never attempted because there is no phone-number identity
/// has nothing registered to remove, so it stays silent.
pub(super) fn logout_problem(outcome: &whatsapp_rust::DeregistrationOutcome) -> Option<String> {
    use whatsapp_rust::{DeregistrationOutcome, DeregistrationSkipReason};
    match outcome {
        DeregistrationOutcome::Failed { source } => Some(format!(
            "Logging out did not reach the server: {source}. \
             This device may still appear linked on your phone."
        )),
        DeregistrationOutcome::NotAttempted(DeregistrationSkipReason::Offline) => Some(
            "Logging out could not reach the server while offline. \
             This device may still appear linked on your phone."
                .to_owned(),
        ),
        _ => None,
    }
}
