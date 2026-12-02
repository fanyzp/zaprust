//! On-demand history pages: the outcome of a history sync
//! answer and the older-messages command.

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

/// What one landed on-demand history page means for its chat:
/// how many messages it carried for the chat, and whether the
/// phone's history for the chat is exhausted. Exhaustion is
/// the payload's own completion marker, or an empty page: the
/// library codifies no empty-page rule, but an on-demand
/// answer carrying nothing for the chat means the phone had
/// nothing older to give, and reading it as "maybe more"
/// would re-request the same anchor forever.
pub(super) fn history_page_outcome(
    sync: &whatsapp_rust::prelude::wa::HistorySync,
    chat_jid: &str,
) -> (u32, bool) {
    use whatsapp_rust::prelude::wa::conversation::EndOfHistoryTransferType;
    let Some(conv) = sync.conversations.iter().find(|c| c.id == chat_jid) else {
        return (0, true);
    };
    let added = u32::try_from(conv.messages.len()).unwrap_or(0);
    let marked_complete = matches!(
        conv.end_of_history_transfer_type,
        Some(EndOfHistoryTransferType::CompleteAndNoMoreMessageRemainOnPrimary)
    );
    (added, marked_complete || added == 0)
}

pub(super) async fn try_handle_history_page(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::FetchOlderMessages {
            chat_jid,
            oldest_message_id,
            oldest_from_me,
            oldest_timestamp_ms,
        } => {
            // On-demand history (see the command's docs).
            // Runs as its own task: the send and the
            // watchdog take time, and the dispatch loop
            // must not wait behind them. The pending
            // entry is recorded BEFORE the request goes
            // out, because the phone's answer can arrive
            // before the send completes.
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let request_id = ctx.client.generate_message_id();
                    let session_id = request_id.as_str().to_owned();
                    ctx.pending_history
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(session_id.clone(), chat_jid.clone());
                    let client = ctx.client.clone();
                    let events = ctx.events.clone();
                    let pending = ctx.pending_history.clone();
                    tokio::spawn(async move {
                        let sent = ctx.client
                            .fetch_message_history_with_id(
                                &jid,
                                &oldest_message_id,
                                oldest_from_me,
                                oldest_timestamp_ms,
                                HISTORY_PAGE_SIZE,
                                &request_id,
                            )
                            .await;
                        if let Err(e) = sent {
                            pending
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .remove(&session_id);
                            ctx.events.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: format!(
                                    "Asking the phone for older messages failed: {e}"
                                ),
                            });
                            return;
                        }
                        // The watchdog: the library's
                        // fetch has no timeout, so a phone
                        // that never answers is closed
                        // here as failed, never left
                        // latched. A late answer still
                        // files its messages through the
                        // normal path; it just finds no
                        // pending entry to complete.
                        tokio::time::sleep(HISTORY_FETCH_TIMEOUT).await;
                        let unanswered = pending
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .remove(&session_id)
                            .is_some();
                        if unanswered {
                            ctx.events.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: "The phone did not answer the request \
                                          for older messages."
                                    .to_owned(),
                            });
                        }
                    });
                }
                Err(e) => ctx.events.emit(BackendEvent::HistoryFetchFailed {
                    chat_jid,
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::session::{HISTORY_FETCH_TIMEOUT, HISTORY_PAGE_SIZE};
