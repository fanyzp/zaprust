//! Command dispatch: the router and the core commands.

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
use super::super::calls::{
    accept_incoming_call, create_call_link, handle_call_event, join_call_link, offer_call_id,
    preview_call_link, reject_incoming_call, set_call_video, start_group_call, start_outgoing_call,
    CallActive, CallIncoming, CallJoining,
};
use super::super::send::{
    delete_status, outgoing_contact_message, outgoing_location_message, outgoing_text_message,
    post_media_status, post_text_status, send_media, send_with_id, spawn_cache_warm,
    stamp_ephemeral, warm_chat_cache, with_link_preview, OutgoingMedia,
};
use super::super::translate::{
    event_creation_upsert, forward_upsert, participant_name, poll_creation_upsert, privacy_map,
    translate_event, translate_message, translate_special, translate_status,
};
use super::super::util::{
    abort_latest, app_state_error_words, build_message_target, cap_event_secrets, cap_poll_secrets,
    download_proto, error_words, event_response_payload, fetch_photo_by_ref, fetch_photo_bytes,
    fetch_video_file_by_ref, fetch_video_to_file, fetch_voice_by_ref, fetch_voice_bytes,
    lock_cache, parse_address, poll_vote_payload, proto_is_view_once, received_event_secret,
    received_poll_secret, selected_indices, send_failure, spawn_latest, unix_now, EventSecrets,
    LatestTask, PollSecrets, ProtoCache,
};
use super::SessionCtx;

pub(super) async fn try_handle_core(ctx: &mut super::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::ConnectQr => {
            // The bot emits QR payloads on its own while
            // unpaired, and Connected when already linked;
            // there is nothing extra to request.
        }
        BackendCommand::ConnectPairCode { phone } => {
            let options = PairCodeOptions { phone_number: phone, ..Default::default() };
            if let Err(e) = ctx.client.pair_with_code(options).await {
                ctx.events.emit(BackendEvent::Error {
                    message: format!("Pairing code request failed: {}", error_words(&e)),
                });
            }
        }
        BackendCommand::SetLinkPreviews { enabled } => {
            ctx.link_previews_enabled.store(enabled, std::sync::atomic::Ordering::Relaxed);
        }
        BackendCommand::SendText { .. }
        | BackendCommand::SendMedia { .. }
        | BackendCommand::SendLocation { .. }
        | BackendCommand::SendContact { .. }
        | BackendCommand::SendInteractiveResponse { .. } => {
            // Chat sends never reach the handler: the
            // dispatch loop intercepts them and runs them
            // on their chat's own send queue (see
            // `execute_chat_send`), so one chat's slow
            // send cannot stall another chat's.
            unreachable!("chat sends run on the per-chat send queues")
        }
        BackendCommand::WarmChatCache { chat_jid } => {
            // Fire-and-forget by contract: the warm runs
            // in the background so this serial dispatch
            // loop never waits on its queries, and no
            // event answers it. An unusable address is
            // dropped silently, like every warm failure.
            if let Ok(jid) = chat_jid.parse::<Jid>() {
                let client = ctx.client.clone();
                tokio::spawn(async move {
                    warm_chat_cache(&client, &jid).await;
                });
            }
        }
        BackendCommand::Disconnect => {
            // The local teardown always happens inside
            // logout; what can silently fail is the
            // deregistration reaching the server. Surface
            // that, or the user believes they logged out
            // while the phone still lists this device as
            // linked. The loop's own ending is unchanged:
            // termination still arrives via the run loop's
            // outcome, as it does for a clean logout.
            let report = ctx.client.logout().await;
            // This device is unlinked from this side,
            // whatever the server answered (an offline
            // logout is reported below, but the user's
            // intent and the local teardown stand): the
            // caller wipes the account directory once the
            // session has fully ended.
            ctx.logged_out.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(problem) = logout_problem(&report.deregistration) {
                ctx.events.emit(BackendEvent::Error { message: problem });
            }
        }
        // Shutdown never reaches the handler: the
        // dispatch loop intercepts it while obtaining the
        // command, and `await_handler` intercepts it while
        // a handler runs. If that invariant ever breaks,
        // failing loudly (the supervisor contains the
        // panic and restarts) beats silently ignoring a
        // shutdown request.
        BackendCommand::Shutdown => {
            unreachable!("Shutdown is intercepted before dispatch")
        }
        _ => return Err(cmd),
    }
    Ok(())
}

/// Routes one command to the per-domain handlers, in turn;
/// every command is claimed by exactly one of them.
pub(super) async fn dispatch_command(ctx: &mut SessionCtx<'_>, cmd: BackendCommand) {
    let cmd = match super::dispatch_messages::try_handle_messages(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_media::try_handle_media(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_calls::try_handle_calls(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_status::try_handle_status(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::channels::try_handle_channels(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::groups::try_handle_groups(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::community::try_handle_community(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::business::try_handle_business(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::profile::try_handle_profile(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::privacy::try_handle_privacy(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::status_privacy::try_handle_status_privacy(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::history_page::try_handle_history_page(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match try_handle_core(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let _ = cmd;
    unreachable!("a command reached the end of dispatch unclaimed");
}

use super::super::session_helpers::logout_problem;
