//! Small session helpers shared by the session modules.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::store::{SqliteDatabase, SqliteDatabaseConfig};
use whatsapp_rust::wacore::types::events::Event;

use crate::{
    BackendCommand, BackendConfig, BackendEvent, ChatAction, EventSink, LiveChat, LiveChatKind,
    ParticipantOp,
};

#[cfg(feature = "calls")]
use super::calls::{
    accept_incoming_call, create_call_link, handle_call_event, join_call_link, offer_call_id,
    preview_call_link, reject_incoming_call, set_call_video, start_group_call, start_outgoing_call,
    CallActive, CallIncoming, CallJoining,
};
use super::send::{
    delete_status, outgoing_contact_message, outgoing_location_message, outgoing_text_message,
    post_media_status, post_text_status, send_media, send_with_id, spawn_cache_warm,
    stamp_ephemeral, warm_chat_cache, with_link_preview, OutgoingMedia,
};
use super::translate::{
    event_creation_upsert, forward_upsert, participant_name, poll_creation_upsert, privacy_map,
    translate_event, translate_message, translate_special, translate_status,
};
use super::util::{
    abort_latest, app_state_error_words, build_message_target, cap_event_secrets, cap_poll_secrets,
    download_proto, error_words, event_response_payload, fetch_photo_by_ref, fetch_photo_bytes,
    fetch_video_file_by_ref, fetch_video_to_file, fetch_voice_by_ref, fetch_voice_bytes,
    lock_cache, parse_address, poll_vote_payload, proto_is_view_once, received_event_secret,
    received_poll_secret, selected_indices, send_failure, spawn_latest, unix_now, EventSecrets,
    LatestTask, PollSecrets, ProtoCache,
};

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
