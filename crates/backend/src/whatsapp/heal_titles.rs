//! Chat title healing: resolving titles a history payload
//! could not resolve, from the client's stores.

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

/// Heals chat titles a history payload could not resolve from
/// its own identity data, using the client's stores: a group's
/// subject comes from its metadata (whose participant list also
/// names senders whose stored labels are still raw), and a direct
/// chat's phone number comes from the library's learned
/// LID-to-phone cache. Each chat is attempted once per run
/// (`attempts`), and every correction crosses as a rename event
/// whose store guard makes it monotonic: a resolved name is never
/// downgraded. Failures are silent by design: healing is a
/// best-effort improvement pass over a roster that already works,
/// and a title that stays raw is retried on the next run or when
/// the chat's member list is fetched.
pub(super) fn heal_unresolved_titles(
    client: std::sync::Arc<whatsapp_rust::Client>,
    sink: crate::EventSink,
    unresolved: Vec<(String, crate::LiveChatKind)>,
    attempts: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>>,
) {
    let fresh: Vec<(String, crate::LiveChatKind)> = {
        let mut guard = attempts.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        unresolved.into_iter().filter(|(jid, _)| guard.insert(jid.clone())).collect()
    };
    if fresh.is_empty() {
        return;
    }
    tokio::spawn(async move {
        for (jid, kind) in fresh {
            heal_one(&client, &sink, &jid, kind, &identities).await;
        }
    });
}

/// Announces a newly learned LID-to-phone mapping to the app:
/// the person's stored sender labels (filed under either JID
/// form) rewrite to the formatted phone number at once, the
/// same announcement the healer makes when it resolves a DM.
pub(super) fn emit_mapping_learned(sink: &crate::EventSink, lid_jid: &str, pn_jid: &str) {
    let phone = format!("+{}", super::translate::user_part(pn_jid));
    for jid in [lid_jid, pn_jid] {
        sink.emit(BackendEvent::SenderNamed { sender_jid: jid.to_owned(), name: phone.clone() });
    }
}

/// Acts on a LID-to-phone mapping learned mid-session: feeds it
/// to the library's own LID-PN cache (which nothing wrote to
/// before, so the healer's lookups kept missing what the
/// session's own book already knew) and re-runs the heal for
/// that person's direct chat, outside the once-per-run attempts
/// set: the mapping is exactly the evidence the earlier attempt
/// was missing.
pub(super) fn on_mapping_learned(
    client: std::sync::Arc<whatsapp_rust::Client>,
    sink: crate::EventSink,
    identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>>,
    lid_jid: String,
    pn_jid: String,
) {
    tokio::spawn(async move {
        let _ = client
            .add_lid_pn_mappings(
                vec![(super::translate::user_part(&lid_jid), super::translate::user_part(&pn_jid))],
                whatsapp_rust::lid_pn_cache::LearningSource::Other,
            )
            .await;
        heal_one(&client, &sink, &lid_jid, crate::LiveChatKind::Dm, &identities).await;
    });
}

/// Heals one chat's title from the client's stores, returning
/// true when the chat is settled (a rename was emitted, or the
/// lookup succeeded and had nothing better to offer) and false
/// when the lookup itself failed and a retry could succeed.
pub(super) async fn heal_one(
    client: &whatsapp_rust::Client,
    sink: &crate::EventSink,
    jid: &str,
    kind: crate::LiveChatKind,
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
) -> bool {
    match kind {
        crate::LiveChatKind::Group => {
            let Ok(parsed) = jid.parse::<Jid>() else { return true };
            let Ok(meta) = client.groups().fetch_metadata(&parsed).await else { return false };
            // The same metadata carries the community hierarchy:
            // surface it so the Communities panel works from the
            // real structure, not from name tags.
            sink.emit(BackendEvent::ChatCommunity {
                chat_jid: jid.to_owned(),
                parent_jid: meta.parent_group_jid.as_ref().map(|p| p.to_string()),
                is_parent: meta.is_parent_group,
            });
            let mut renamed = false;
            if let Some(subject) = meta.subject.clone().filter(|s| !s.trim().is_empty()) {
                sink.emit(BackendEvent::ChatRenamed {
                    chat_jid: jid.to_owned(),
                    title: subject,
                    authoritative: false,
                });
                renamed = true;
            }
            for participant in &meta.participants {
                let name = participant_name(participant);
                if !name.is_empty() {
                    sink.emit(BackendEvent::SenderNamed {
                        sender_jid: participant.jid.to_string(),
                        name,
                    });
                }
            }
            // A fetch that succeeds without a subject has not
            // settled the title: the retrying pass must get its
            // attempts instead of recording a success that
            // leaves the raw JID in place forever.
            renamed
        }
        crate::LiveChatKind::Dm => {
            // A name the session already learned (a saved
            // contact name from a payload's inline contacts or a
            // contact update, or a push name) outranks the
            // number: the heal exists to bring exactly that name
            // to a chat the payloads titled by number alone.
            let known_name = {
                let book = identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                book.name_for(jid).filter(|name| !super::translate::is_raw_identifier(name))
            };
            if let Some(name) = known_name {
                sink.emit(BackendEvent::ChatRenamed {
                    chat_jid: jid.to_owned(),
                    title: name,
                    authoritative: false,
                });
                return true;
            }
            if jid.ends_with("@s.whatsapp.net") {
                // The title is the phone number itself; the
                // formatted form is the improvement the
                // precedence order asks for, and it needs no
                // lookup.
                sink.emit(BackendEvent::ChatRenamed {
                    chat_jid: jid.to_owned(),
                    title: format!("+{}", super::translate::user_part(jid)),
                    authoritative: false,
                });
                true
            } else if let Ok(parsed) = jid.parse::<Jid>() {
                match client.get_lid_pn_entry(&parsed).await {
                    Ok(Some(entry)) => {
                        let phone = format!("+{}", entry.phone_number);
                        sink.emit(BackendEvent::ChatRenamed {
                            chat_jid: jid.to_owned(),
                            title: phone.clone(),
                            authoritative: false,
                        });
                        sink.emit(BackendEvent::SenderNamed {
                            sender_jid: jid.to_owned(),
                            name: phone,
                        });
                        true
                    }
                    // No mapping learned yet is not a settled
                    // outcome: the library learns LID-to-phone
                    // mappings from traffic over time, so the
                    // retrying pass re-asks instead of giving up
                    // for the whole session.
                    Ok(None) => false,
                    Err(_) => false,
                }
            } else {
                true
            }
        }
        crate::LiveChatKind::Channel => {
            // A channel's name lives in its newsletter
            // metadata; without this arm a channel that no
            // payload named keeps its raw JID forever, because
            // no other path ever looks the name up.
            let Ok(parsed) = jid.parse::<Jid>() else { return true };
            match client.newsletter().get_metadata(&parsed).await {
                Ok(meta) if !meta.name.trim().is_empty() => {
                    sink.emit(BackendEvent::ChatRenamed {
                        chat_jid: jid.to_owned(),
                        title: meta.name.clone(),
                        authoritative: false,
                    });
                    true
                }
                Ok(_) => false,
                Err(_) => false,
            }
        }
        crate::LiveChatKind::Broadcast => {
            // A broadcast list has no contact or metadata name
            // to heal: its translated title already reads
            // "Broadcast list", never the raw id.
            true
        }
    }
}

/// Heals titles the app explicitly reported as raw (the
/// `ResolveTitles` command, sent when a session connects with
/// every chat whose stored title is still a raw identifier).
/// Unlike the history-driven pass this one retries: a metadata
/// fetch that fails during the pairing sync storm is exactly
/// the failure this command exists to outlast, so each chat
/// gets up to three attempts with growing pauses. The kind is
/// derived from the JID form, the only thing the app needs to
/// send.
pub(super) fn heal_titles_with_retry(
    client: std::sync::Arc<whatsapp_rust::Client>,
    sink: crate::EventSink,
    jids: Vec<String>,
    identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>>,
) {
    if jids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        for jid in jids {
            // The kind comes from the JID's suffix, the same
            // derivation the translation uses: a newsletter JID
            // sent down the DM arm could never be named, which
            // is how channels stayed raw through every retry.
            let kind = super::translate::kind_of(&jid);
            for attempt in 0..3 {
                if attempt > 0 {
                    let pause = if attempt == 1 { 3 } else { 8 };
                    tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
                }
                if heal_one(&client, &sink, &jid, kind, &identities).await {
                    break;
                }
            }
        }
    });
}
