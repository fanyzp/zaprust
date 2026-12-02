//! Command dispatch: status posting.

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
use super::super::status_privacy::status_privacy_setting;

pub(super) async fn try_handle_status(ctx: &mut super::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::PostTextStatus { text, recipients, privacy } => {
            // A status post is a sender-key fan-out to
            // its audience, so the command carries the
            // audience JIDs. Unusable entries are dropped;
            // an empty text, or a post with nobody left
            // to receive it, is refused honestly instead
            // of being sent to nobody.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if text.trim().is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That status is empty, nothing was posted.".to_owned(),
                });
            } else if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                match post_text_status(
                    &ctx.client,
                    &text,
                    &audience,
                    status_privacy_setting(&privacy),
                )
                .await
                {
                    Ok(sent) => ctx.events.emit(BackendEvent::StatusPosted {
                        text,
                        message_id: sent.message_id.to_string(),
                    }),
                    Err(e) => ctx.events.emit(BackendEvent::StatusPostFailed {
                        message: format!("Posting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::PostMediaStatus {
            kind,
            data,
            mime: _,
            caption,
            thumbnail,
            seconds,
            recipients,
            privacy,
        } => {
            // The same refusal rules as a text post, plus
            // the payload itself: an empty payload, a kind
            // that cannot be a status, or nobody left to
            // receive it is refused before any upload.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if data.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That file is empty, nothing was posted.".to_owned(),
                });
            } else if !matches!(kind, crate::MediaKind::Photo | crate::MediaKind::Video) {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Only a photo or a video can be posted as a status."
                        .to_owned(),
                });
            } else if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                let data_len = data.len() as u64;
                match post_media_status(
                    &ctx.client,
                    kind,
                    data,
                    &caption,
                    thumbnail,
                    seconds,
                    &audience,
                    status_privacy_setting(&privacy),
                )
                .await
                {
                    Ok(sent) => {
                        // The adopted post is the
                        // LiveStatus the app files under
                        // My Status: media references are
                        // none (the bytes are the ones
                        // just uploaded; the app keeps
                        // them for the session view).
                        let status = crate::LiveStatus {
                            id: sent.message_id.to_string(),
                            author_jid: ctx.client
                                .pn()
                                .map(|j| j.to_string())
                                .unwrap_or_default(),
                            author_name: None,
                            body: caption.clone(),
                            timestamp: unix_now(),
                            from_me: true,
                            kind: crate::LiveMessageKind::Media {
                                media: kind,
                                caption,
                                seconds,
                                size_bytes: data_len,
                            },
                            background_argb: None,
                            reactions: Vec::new(),
                            my_reaction: None,
                            photo_ref: None,
                            photo_thumbnail: None,
                            video_ref: None,
                            video_thumbnail: None,
                            poster_ref: None,
                            video_width: None,
                            video_height: None,
                        };
                        ctx.events.emit(BackendEvent::StatusMediaPosted {
                            status: Box::new(status),
                        });
                    }
                    Err(e) => ctx.events.emit(BackendEvent::StatusPostFailed {
                        message: format!("Posting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::DeleteStatus { message_id, recipients } => {
            // The revoke fans out to the post's audience;
            // with nobody to receive it there is nothing
            // to revoke to, so it is refused honestly.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "There is nobody to send that delete to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "Deleting status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                match delete_status(&ctx.client, &message_id, &audience).await {
                    Ok(_) => ctx.events.emit(BackendEvent::StatusDeleted { message_id }),
                    Err(e) => ctx.events.emit(BackendEvent::StatusDeleteFailed {
                        message_id,
                        message: format!("Deleting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::SetStatusMute { author_jid, muted } => {
            match author_jid.parse::<Jid>() {
                Ok(jid) => {
                    // The library's app-state action is
                    // the account-level record: it syncs
                    // the mute to the user's other devices.
                    if let Err(e) =
                        ctx.client.chat_actions().set_user_status_mute(&jid, muted).await
                    {
                        ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Changing the status mute failed: {}",
                                error_words(&e)
                            ),
                        });
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}
