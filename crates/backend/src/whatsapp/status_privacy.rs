//! Status privacy: the setting spelling map and the
//! status-privacy commands.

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

/// The library's status privacy setting for one post, from
/// the spelling the post commands carry. An unknown spelling
/// falls back to the contacts setting, the library's own
/// default, rather than refusing a post over a label.
pub(super) fn status_privacy_setting(spelling: &str) -> whatsapp_rust::StatusPrivacySetting {
    match spelling {
        "allowlist" => whatsapp_rust::StatusPrivacySetting::AllowList,
        "denylist" => whatsapp_rust::StatusPrivacySetting::DenyList,
        _ => whatsapp_rust::StatusPrivacySetting::Contacts,
    }
}

pub(super) async fn try_handle_status_privacy(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::SetStatusPrivacy { mode, jids } => {
            use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
            // The audience record the phone edits: mode
            // plus, for the two list modes, the list
            // itself in the record's user_jid field.
            let distribution = match mode.as_str() {
                "contacts" => Some(Mode::CONTACTS),
                "except" => Some(Mode::DENY_LIST),
                "share_with" => Some(Mode::ALLOW_LIST),
                _ => None,
            };
            match distribution {
                Some(distribution) => {
                    // The record stores the list in the
                    // saved set's canonical JID forms, so
                    // a pick the editor offered under a
                    // contact's other form still names the
                    // person the audience computation
                    // compares against, on this device and
                    // on the phone.
                    let jids = {
                        let book = ctx.identities
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        let mut seen = std::collections::HashSet::new();
                        jids.iter()
                            .map(|jid| book.canonical_key(jid))
                            .filter(|jid| seen.insert(jid.clone()))
                            .collect::<Vec<String>>()
                    };
                    let mut action = wa::sync_action_value::StatusPrivacyAction::default();
                    action.mode = Some(distribution.into());
                    if mode != "contacts" {
                        action.user_jid = jids;
                    }
                    let mut value = wa::SyncActionValue::default();
                    value.status_privacy = MessageField::some(action);
                    value.timestamp = Some(unix_now() * 1000);
                    match ctx.client
                        .send_app_state_action(
                            &whatsapp_rust::schemas::STATUS_PRIVACY,
                            &[],
                            &value,
                        )
                        .await
                    {
                        Ok(()) => {
                            emit_privacy_state_with_status(
                                &ctx.client,
                                &ctx.events,
                                &ctx.identities,
                            )
                            .await;
                        }
                        Err(e) => {
                            ctx.events.emit(BackendEvent::Error {
                                message: format!(
                                    "Status privacy change failed: {}",
                                    error_words(&e)
                                ),
                            });
                            // Re-assert the kept state,
                            // like a failed SetPrivacy.
                            emit_privacy_state_with_status(
                                &ctx.client,
                                &ctx.events,
                                &ctx.identities,
                            )
                            .await;
                        }
                    }
                }
                None => ctx.events.emit(BackendEvent::Error {
                    message: "Unknown status privacy mode.".to_owned(),
                }),
            }
        }
        BackendCommand::FetchStatusPrivacy => {
            emit_privacy_state_with_status(&ctx.client, &ctx.events, &ctx.identities).await;
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::privacy::emit_privacy_state_with_status;
