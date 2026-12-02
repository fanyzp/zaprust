//! Media reupload retries: asking the author's device to
//! re-upload media a download failed on.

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

/// One media-retry recovery for a media fetch or download
/// that already failed: asks the message author's device to
/// re-upload the media (the protocol's media-retry flow),
/// reports the fresh CDN path so the app can persist it with
/// the archived reference, and returns it for the caller's
/// second attempt. `None` when the recovery is unavailable
/// (the message's addressing is unknown this session, or the
/// flow did not answer with a fresh path): the original
/// failure stands either way.
pub(super) async fn media_retry_path(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<String> {
    let mark = lock_cache(targets).0.get(&(chat_jid.to_owned(), message_id.to_owned())).cloned()?;
    let direct_path =
        super::util::request_media_reupload(client, chat_jid, message_id, &mark, &fields.media_key)
            .await?;
    events.emit(BackendEvent::MediaRefreshed {
        chat_jid: chat_jid.to_owned(),
        message_id: message_id.to_owned(),
        direct_path: direct_path.clone(),
    });
    Some(direct_path)
}

/// The in-memory second attempt after [`media_retry_path`].
pub(super) async fn retry_fetch_bytes(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<Vec<u8>> {
    let direct_path =
        media_retry_path(client, events, targets, chat_jid, message_id, fields).await?;
    super::util::fetch_media_by_fields(client, &fields.with_direct_path(direct_path)).await.ok()
}

/// The to-file second attempt after [`media_retry_path`].
#[allow(clippy::too_many_arguments)]
pub(super) async fn retry_download_file(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
    dir: &std::path::Path,
    stem: &str,
    ext: &str,
) -> Option<std::path::PathBuf> {
    let direct_path =
        media_retry_path(client, events, targets, chat_jid, message_id, fields).await?;
    super::util::download_fields_to_file(
        client,
        &fields.with_direct_path(direct_path),
        dir,
        stem,
        ext,
    )
    .await
    .ok()
}
