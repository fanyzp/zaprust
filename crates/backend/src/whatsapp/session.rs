//! The backend session loop: connects the library `Bot`, bridges
//! UI commands from the std channel into library calls, and routes
//! library events through `super::translate` into `BackendEvent`s.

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
    abort_latest, build_message_target, cap_event_secrets, cap_poll_secrets, download_proto,
    error_words, event_response_payload, fetch_photo_by_ref, fetch_photo_bytes,
    fetch_video_file_by_ref, fetch_video_to_file, fetch_voice_by_ref, fetch_voice_bytes,
    lock_cache, parse_address, poll_vote_payload, proto_is_view_once, received_event_secret,
    received_poll_secret, selected_indices, send_failure, spawn_latest, unix_now, EventSecrets,
    LatestTask, PollSecrets, ProtoCache,
};

/// How many session events may wait for the event callbacks.
/// Delivery is ordered (see the builder call in `run_async`), and a
/// reconnect after time offline can release thousands of queued
/// events at once; the capacity is sized so that burst fits in
/// practice. Ordered delivery stays lossy at overflow by the
/// library's documented contract (a full mailbox drops the newest
/// event), so this is headroom, not a guarantee.
const EVENT_QUEUE_CAPACITY: usize = 4096;

/// The failure every fetch of view-once content answers with.
/// A linked device is not meant to receive view-once content
/// (the reference libraries surface only an unavailable
/// placeholder for it), so the backend serves none of it: no
/// display fetch, no playback fetch, no poster, no download.
/// The translation already withholds the content's references
/// and thumbnails; these refusals are the session-side half,
/// covering the payloads the session itself still holds in its
/// protocol cache.
const VIEW_ONCE_UNAVAILABLE: &str =
    "View-once media is not available on this device. View it on your phone.";

/// Total budget for one media send (upload plus send) at the
/// dispatch loop's call site. The library's media HTTP client
/// bounds only the connect (10 seconds), not the transfer, so a
/// connected but silent CDN could otherwise hold the serial
/// dispatch loop for as long as the OS keeps the connection.
/// The upload precedes the send, so expiring here fails the send
/// truthfully in the common case: nothing was transmitted. Ten
/// minutes sits far beyond a healthy upload of anything the app
/// sends, and a send that hits it reports failure instead of
/// wedging every later command.
const SEND_MEDIA_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Budget for the graceful shutdown flush. The flush writes the
/// device snapshot, buffered receipts and message secrets over
/// the network; on a dead connection it must not hold app exit
/// hostage, so past the budget the session ends anyway and the
/// runtime drop aborts the bot.
const SHUTDOWN_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long an on-demand history request may wait for the
/// phone's answer before the backend closes it as failed. The
/// library's fetch is fire-and-forget with no timeout of its
/// own: a phone that is off would otherwise leave the app's
/// loading state latched forever.
const HISTORY_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

/// Messages requested per older-history page: the service's
/// own default page size (its AB-prop default), so a page is
/// what the phone would send a first-party client.
const HISTORY_PAGE_SIZE: i32 = 50;

/// On-demand history requests in flight: request ID to chat
/// JID. The command handler records an entry BEFORE the
/// request goes out (the library's own docs warn the answer
/// can arrive before the send completes); the event handler
/// removes the entry when the answering history sync lands
/// and reports the page; the watchdog removes it when the
/// phone never answers.
type PendingHistory = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>;

/// What one landed on-demand history page means for its chat:
/// how many messages it carried for the chat, and whether the
/// phone's history for the chat is exhausted. Exhaustion is
/// the payload's own completion marker, or an empty page: the
/// library codifies no empty-page rule, but an on-demand
/// answer carrying nothing for the chat means the phone had
/// nothing older to give, and reading it as "maybe more"
/// would re-request the same anchor forever.
fn history_page_outcome(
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

/// (jid, display name) rows for a membership-request list. The
/// protocol carries no name for a requester, so the display name
/// is empty: the app resolves a label from its own data or masks
/// the identifier. The raw phone number or LID must never be
/// substituted as the name.
fn request_rows(list: &[whatsapp_rust::MembershipRequest]) -> Vec<(String, String)> {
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
fn logout_problem(outcome: &whatsapp_rust::DeregistrationOutcome) -> Option<String> {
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

/// How awaiting one command handler ended.
enum HandlerEnd<O> {
    /// The handler ran to completion.
    Finished,
    /// Shutdown arrived (the Shutdown command, or every command
    /// sender went away): the handler was dropped mid-flight.
    Shutdown,
    /// The bot run loop ended on its own: the handler was
    /// dropped mid-flight, and this is the run's outcome.
    RunEnded(O),
}

/// Awaits one command handler without letting it hold the
/// session hostage. While the handler runs, the command channel
/// and the bot handle stay watched: commands that arrive are
/// queued into `pending`, in arrival order, for the dispatch
/// loop to handle next, but Shutdown (or the channel closing,
/// which means the same thing) and the bot run loop ending
/// preempt the handler, dropping its future wherever it is
/// suspended. A dropped library call fails harmlessly: its
/// response waiter is dropped with it, and the events it would
/// have emitted simply never arrive.
async fn await_handler<O, R>(
    handler: impl std::future::Future<Output = ()>,
    cmd_rx: &mut tokio::sync::mpsc::Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
    run: &mut R,
) -> HandlerEnd<O>
where
    R: std::future::Future<Output = O> + Unpin,
{
    tokio::pin!(handler);
    loop {
        tokio::select! {
            biased;
            () = &mut handler => return HandlerEnd::Finished,
            next = cmd_rx.recv() => match next {
                Some(BackendCommand::Shutdown) | None => return HandlerEnd::Shutdown,
                Some(next) => pending.push_back(next),
            },
            outcome = &mut *run => return HandlerEnd::RunEnded(outcome),
        }
    }
}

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
fn heal_unresolved_titles(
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
fn emit_mapping_learned(sink: &crate::EventSink, lid_jid: &str, pn_jid: &str) {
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
fn on_mapping_learned(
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
async fn heal_one(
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
fn heal_titles_with_retry(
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

/// One media-retry recovery for a media fetch or download
/// that already failed: asks the message author's device to
/// re-upload the media (the protocol's media-retry flow),
/// reports the fresh CDN path so the app can persist it with
/// the archived reference, and returns it for the caller's
/// second attempt. `None` when the recovery is unavailable
/// (the message's addressing is unknown this session, or the
/// flow did not answer with a fresh path): the original
/// failure stands either way.
async fn media_retry_path(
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
async fn retry_fetch_bytes(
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
async fn retry_download_file(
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

/// Re-reports one group's community structure from a fresh
/// metadata fetch, after a link or unlink changed it
/// server-side. Best-effort: a failed fetch leaves the last
/// known structure in place rather than failing the operation
/// that already succeeded.
async fn emit_community_structure(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    group_jid: &str,
) {
    let Ok(parsed) = group_jid.parse::<Jid>() else { return };
    if let Ok(meta) = client.groups().fetch_metadata(&parsed).await {
        events.emit(BackendEvent::ChatCommunity {
            chat_jid: group_jid.to_owned(),
            parent_jid: meta.parent_group_jid.as_ref().map(|p| p.to_string()),
            is_parent: meta.is_parent_group,
        });
    }
}

/// The member rows a `GroupMembers` answer carries: address,
/// server-rendered name, admin flag, and the member's own
/// label in this group when they have set one.
fn member_rows(meta: &whatsapp_rust::GroupMetadata) -> Vec<crate::GroupMemberRow> {
    meta.participants
        .iter()
        .map(|p| {
            let label = p
                .details
                .as_ref()
                .and_then(|d| d.participant_label.as_ref())
                .map(|label| label.to_string())
                .filter(|label| !label.trim().is_empty());
            (p.jid.to_string(), participant_name(p), p.is_admin(), label)
        })
        .collect()
}

/// Emits the `GroupMembers` answer for one group from a fresh
/// metadata fetch: the same member rows and own-role computation
/// [`BackendCommand::FetchGroupMembers`] answers with, reused
/// after a community participant removal so the community home
/// re-renders from server truth.
/// The account's own member label in a member row set: the
/// row whose address is one of the account's own addresses
/// (phone form or LID form).
fn own_label_of(
    client: &whatsapp_rust::Client,
    members: &[(String, String, bool, Option<String>)],
) -> Option<String> {
    let own: Vec<String> = [client.pn(), client.lid()]
        .into_iter()
        .flatten()
        .map(|jid| jid.to_non_ad().to_string())
        .collect();
    members
        .iter()
        .find(|(jid, ..)| own.iter().any(|mine| mine == jid))
        .and_then(|(_, _, _, label)| label.clone())
}

async fn emit_group_members(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    chat_jid: &str,
) {
    let Ok(jid) = chat_jid.parse::<Jid>() else { return };
    let Ok(meta) = client.groups().fetch_metadata(&jid).await else { return };
    let members = member_rows(&meta);
    let own_admin = [client.pn(), client.lid()].into_iter().flatten().any(|own| {
        let own = own.to_non_ad().to_string();
        meta.participants.iter().any(|p| p.is_admin() && p.jid.to_non_ad().to_string() == own)
    });
    let own_label = own_label_of(client, &members);
    events.emit(BackendEvent::GroupMembers {
        chat_jid: chat_jid.to_owned(),
        members,
        own_admin,
        own_label,
    });
}

/// The PrivacyState map for one privacy answer: the fetched
/// categories, plus the account's status-privacy audience when
/// the library holds one synced from the phone. The audience
/// rides in two extra keys (`statusprivacy`,
/// `statusprivacy_list`) because it is not a privacy-IQ
/// category: it lives in the app-state status-privacy record
/// the library keeps. No audience observed yet means the keys
/// stay absent, which the app reads as "unknown", never as an
/// all-contacts audience. The list leaves the backend in the
/// saved set's canonical JID forms (rewritten through the
/// identity book), because the record's entries arrive in
/// whichever form the writing device used while the app's
/// audience computation compares against canonical keys.
fn privacy_state_with_status(
    client: &Client,
    resp: &whatsapp_rust::privacy_settings::PrivacySettingsResponse,
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
) -> std::collections::BTreeMap<String, String> {
    let mut map = privacy_map(resp);
    if let Some(action) = client.status().audience() {
        // The mode's wire values are the proto's
        // StatusDistributionMode numbering: ALLOW_LIST 0,
        // DENY_LIST 1, CONTACTS 2, CLOSE_FRIENDS 3,
        // CUSTOM_LIST 4.
        let mode = match action.mode.map(|m| m.to_i32()) {
            Some(1) => "except",
            Some(0) => "share_with",
            // CONTACTS, and the list modes this client does not
            // offer (close friends, custom lists), all present
            // as the plain contacts audience: their extra lists
            // are not editable here, and the send path's
            // recipient computation for them is the contacts
            // fan-out the phone's own setting would produce for
            // the contacts this client knows.
            _ => "contacts",
        };
        map.insert("statusprivacy".to_owned(), mode.to_owned());
        let book = identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut seen = std::collections::HashSet::new();
        let list: Vec<String> = action
            .user_jid
            .iter()
            .map(|jid| book.canonical_key(jid))
            .filter(|jid| seen.insert(jid.clone()))
            .collect();
        map.insert("statusprivacy_list".to_owned(), list.join(","));
    }
    map
}

/// Fetches the privacy categories and emits the merged
/// PrivacyState (see [`privacy_state_with_status`]). Used by
/// the status-privacy commands, whose answers must carry the
/// audience keys alongside the categories.
async fn emit_privacy_state_with_status(
    client: &Client,
    events: &EventSink,
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
) {
    if let Ok(resp) = client.fetch_privacy_settings().await {
        events
            .emit(BackendEvent::PrivacyState(privacy_state_with_status(client, &resp, identities)));
    }
}

/// One disallowed-list entry for a privacy exception update,
/// addressed the way the library's update requires: the
/// contact's LID form as the entry's JID, with the phone form
/// alongside. The LID is resolved through the library's
/// LID-to-phone cache; a contact with no known mapping cannot
/// be addressed in LID form at all, so the entry is `None` and
/// the caller refuses the whole set rather than sending an
/// update that names the wrong identity.
async fn disallowed_entry(
    client: &Client,
    jid_str: &str,
    action: whatsapp_rust::privacy_settings::DisallowedListAction,
) -> Option<whatsapp_rust::privacy_settings::DisallowedListUserEntry> {
    let jid = jid_str.parse::<Jid>().ok()?;
    let entry = client.get_lid_pn_entry(&jid).await.ok().flatten();
    let (lid_jid, pn_jid) = if jid_str.ends_with("@lid") {
        let pn =
            entry.and_then(|e| format!("{}@s.whatsapp.net", e.phone_number).parse::<Jid>().ok());
        (jid, pn)
    } else if jid_str.ends_with("@s.whatsapp.net") {
        let lid = entry.and_then(|e| format!("{}@lid", e.lid).parse::<Jid>().ok())?;
        (lid, Some(jid))
    } else {
        return None;
    };
    Some(whatsapp_rust::privacy_settings::DisallowedListUserEntry { action, jid: lid_jid, pn_jid })
}

/// The library's status privacy setting for one post, from
/// the spelling the post commands carry. An unknown spelling
/// falls back to the contacts setting, the library's own
/// default, rather than refusing a post over a label.
fn status_privacy_setting(spelling: &str) -> whatsapp_rust::StatusPrivacySetting {
    match spelling {
        "allowlist" => whatsapp_rust::StatusPrivacySetting::AllowList,
        "denylist" => whatsapp_rust::StatusPrivacySetting::DenyList,
        _ => whatsapp_rust::StatusPrivacySetting::Contacts,
    }
}

/// Whether a JID addresses a broadcast list: any `@broadcast`
/// address except the status broadcast, which is not a list.
/// Creating and viewing broadcast lists are unsupported on
/// linked devices and the reference libraries refuse sends
/// addressed to them, so this backend refuses them too.
fn is_broadcast_list(jid: &str) -> bool {
    jid != super::translate::STATUS_BROADCAST_JID && jid.ends_with("@broadcast")
}

/// The chat a command sends to, when the command is one of the
/// six chat-send kinds: those are the commands the dispatch loop
/// routes onto per-chat send queues. Everything else returns
/// `None` and keeps the serial dispatch path.
fn chat_send_target(cmd: &BackendCommand) -> Option<&str> {
    match cmd {
        BackendCommand::SendText { chat_jid, .. }
        | BackendCommand::SendMedia { chat_jid, .. }
        | BackendCommand::SendLocation { chat_jid, .. }
        | BackendCommand::SendContact { chat_jid, .. }
        | BackendCommand::SendInteractive { chat_jid, .. }
        | BackendCommand::SendInteractiveResponse { chat_jid, .. } => Some(chat_jid),
        _ => None,
    }
}

/// One FIFO queue of pending sends per chat, plus the set of
/// chats that currently own a drain task. The discipline that
/// makes the split safe: a chat's drain flag is released only
/// when a pop finds the queue empty, never when the last item
/// is popped, so while a drain is executing a send, a fresh
/// enqueue for the same chat appends instead of spawning a
/// second drain (two drains on one chat would reorder its
/// sends). Enqueues for a chat with no drain report `true` so
/// the caller spawns one.
struct ChatSendQueues {
    queues: std::collections::HashMap<String, VecDeque<BackendCommand>>,
    draining: std::collections::HashSet<String>,
    /// Set once when the owning session's dispatch loop ends.
    /// A closed queue never executes another send: drains check
    /// it before every execution (see the drain loop) because a
    /// detached drain task can outlive the dispatch loop, and
    /// executing a dead session's sends into whatever the
    /// client now belongs to would be worse than failing them.
    /// Closing also hands every still-queued send back to the
    /// caller so each one is failed explicitly instead of
    /// being dropped silently (a dropped send's echo would
    /// otherwise restore as Sending after a restart, with
    /// nothing ever reconciling it).
    closed: bool,
}

impl ChatSendQueues {
    fn new() -> Self {
        Self {
            queues: std::collections::HashMap::new(),
            draining: std::collections::HashSet::new(),
            closed: false,
        }
    }

    /// Whether the owning session has ended and no queued send
    /// may execute any more.
    fn is_closed(&self) -> bool {
        self.closed
    }

    /// Closes the queues and takes every still-queued send, in
    /// per-chat enqueue order (chats in no particular order
    /// relative to each other). The caller fails each taken
    /// send; after this call every drain finds its chat's queue
    /// gone and exits.
    fn close_and_take_all(&mut self) -> Vec<BackendCommand> {
        self.closed = true;
        self.draining.clear();
        self.queues.drain().flat_map(|(_, queue)| queue).collect()
    }

    /// Takes one chat's still-queued sends and releases its
    /// drain slot, for a drain that observed the closed flag
    /// and must fail what remains instead of executing it.
    /// Whoever takes the sends owns failing them, so a send is
    /// failed exactly once: either the session-end path takes
    /// it via [`Self::close_and_take_all`], or a drain takes it
    /// here, never both, because both removals happen under
    /// the same lock.
    fn take_chat(&mut self, chat: &str) -> Vec<BackendCommand> {
        self.draining.remove(chat);
        self.queues.remove(chat).map(|q| q.into_iter().collect()).unwrap_or_default()
    }

    /// Appends one send to its chat's queue. Returns `true`
    /// when the chat had no live drain and the caller must
    /// spawn one.
    fn enqueue(&mut self, chat: String, cmd: BackendCommand) -> bool {
        self.queues.entry(chat.clone()).or_default().push_back(cmd);
        self.draining.insert(chat)
    }

    /// Pops the next send for a chat, in enqueue order. A pop
    /// that finds the queue empty releases the chat's drain
    /// slot and queue, so the next enqueue starts a fresh drain.
    fn pop_next(&mut self, chat: &str) -> Option<BackendCommand> {
        let next = self.queues.get_mut(chat).and_then(VecDeque::pop_front);
        if next.is_none() {
            self.queues.remove(chat);
            self.draining.remove(chat);
        }
        next
    }
}

/// The chat and caller-minted send ID of one queued send, for
/// naming its failure event when the send itself cannot report
/// one (it panicked, or the session ended before it ran). Every
/// send kind carries both fields; anything else yields `None`.
fn queued_send_identity(cmd: &BackendCommand) -> Option<(String, Option<String>)> {
    match cmd {
        BackendCommand::SendText { chat_jid, send_id, .. }
        | BackendCommand::SendMedia { chat_jid, send_id, .. }
        | BackendCommand::SendLocation { chat_jid, send_id, .. }
        | BackendCommand::SendContact { chat_jid, send_id, .. }
        | BackendCommand::SendInteractive { chat_jid, send_id, .. }
        | BackendCommand::SendInteractiveResponse { chat_jid, send_id, .. } => {
            Some((chat_jid.clone(), send_id.clone()))
        }
        _ => None,
    }
}

/// Fails sends that will never execute, one
/// `MessageSendFailed` each, so their echoes settle as failed
/// instead of restoring as Sending forever. The kind is
/// Offline: the session that owned the send is gone, which is
/// the honest reason it did not go out, and the stage stays
/// Other because no step of the send ever ran. A failure event
/// is emitted only when the queued send carries a send ID: a
/// fabricated ID would be rebound by the app to an unrelated
/// pending echo, orphaning that echo's real protocol ID, so an
/// id-less send is logged and skipped instead of failed by a
/// name it never carried.
fn fail_queued_sends(events: &EventSink, cmds: Vec<BackendCommand>) {
    for cmd in &cmds {
        if let Some((chat_jid, send_id)) = queued_send_identity(cmd) {
            match send_id {
                Some(message_id) => {
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid,
                        message_id,
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Offline,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
                None => {
                    tracing::warn!(
                        "an id-less queued send to {chat_jid} cannot be failed by name; \
                         skipping its failure event"
                    );
                }
            }
        }
    }
}

/// Executes one queued send with panic isolation: the send
/// runs on its own task, so a panic inside it is observed as a
/// join error here instead of killing the chat's drain task.
/// Without this, one panicking send would leave the chat's
/// draining flag set forever and every later send to that chat
/// would enqueue and never run or fail. The panicked send is
/// failed with kind Other (nothing about it can be claimed
/// honestly, not even which step it reached), and the drain
/// loop continues with the next queued send.
/// Runs one send future on its own task and reports the join
/// outcome, so a panic inside the future is an observed error
/// for the caller instead of a silently dead task. Split out
/// from the drain's guard so the isolation itself is testable
/// without a live client.
async fn run_send_isolated(
    fut: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), tokio::task::JoinError> {
    tokio::spawn(fut).await
}

async fn execute_chat_send_guarded(
    client: &Arc<whatsapp_rust::Client>,
    events: &EventSink,
    link_previews_enabled: bool,
    cmd: BackendCommand,
) {
    let identity = queued_send_identity(&cmd);
    let client = client.clone();
    let events_owned = events.clone();
    let join = run_send_isolated(async move {
        execute_chat_send(&client, &events_owned, link_previews_enabled, cmd).await;
    })
    .await;
    if let Err(join_error) = join {
        tracing::error!("a chat send task failed to complete: {join_error}");
        if join_error.is_panic() {
            if let Some((chat_jid, send_id)) = identity {
                match send_id {
                    Some(message_id) => {
                        events.emit(BackendEvent::MessageSendFailed {
                            chat_jid,
                            message_id,
                            failure: crate::SendFailure {
                                kind: crate::SendFailureKind::Other,
                                stage: crate::SendFailureStage::Other,
                            },
                        });
                    }
                    None => {
                        // The executing send minted its own ID
                        // internally and nobody recorded it, so
                        // no honest failure event can be named
                        // for this send; a fabricated ID would be
                        // rebound to an unrelated pending echo.
                        tracing::warn!(
                            "a panicked id-less send to {chat_jid} cannot be failed by name; \
                             skipping its failure event"
                        );
                    }
                }
            }
        }
    }
}

/// Executes one chat send from a chat's send queue: the six
/// send kinds, with the same behavior (same cache warm,
/// same link preview, same 600-second media budget, same
/// outcome events),
/// except that each send now goes out under a known protocol
/// ID: the caller-minted `send_id` when the command carried
/// one, otherwise an ID minted here in the same format, so the
/// failure event can always name the exact ID the send carried
/// (a library-minted ID would be unknowable on the error path).
async fn execute_chat_send(
    client: &Arc<whatsapp_rust::Client>,
    events: &EventSink,
    link_previews_enabled: bool,
    cmd: BackendCommand,
) {
    match cmd {
        BackendCommand::SendText { chat_jid, send_id, body, quoted, ephemeral_secs } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    // Race the send's preparatory queries ahead
                    // in the background (see spawn_cache_warm):
                    // the drain itself never waits on them.
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_text_message(&body, quoted.as_ref(), &jid);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    // The preview fetch is best-effort by
                    // construction: it returns the message
                    // unchanged on any failure, so a preview can
                    // never FAIL this send. It can delay it,
                    // though, because the preview runs inside
                    // this chat's ordered queue: the delay is
                    // bounded by the preview's total time budget
                    // (see `PREVIEW_TOTAL_BUDGET` in the send
                    // module), and other chats are unaffected
                    // because each chat has its own queue.
                    let message = with_link_preview(message, &body, link_previews_enabled).await;
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {e}"),
                    });
                }
            }
        }
        BackendCommand::SendMedia {
            chat_jid,
            send_id,
            kind,
            data,
            mime,
            caption,
            file_name,
            gif_playback,
            seconds,
            view_once,
            ephemeral_secs,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            if data.is_empty() {
                events.emit(BackendEvent::Error {
                    message: "That media file is empty, nothing was sent.".to_owned(),
                });
            } else {
                match chat_jid.parse::<Jid>() {
                    Ok(jid) => {
                        spawn_cache_warm(client, &jid);
                        let outgoing = OutgoingMedia {
                            kind,
                            send_id: Some(&send_id),
                            data,
                            mime: &mime,
                            caption: &caption,
                            file_name: file_name.as_deref(),
                            gif_playback,
                            seconds,
                            view_once,
                            ephemeral_secs,
                        };
                        // The upload's HTTP layer has no total
                        // timeout (see SEND_MEDIA_TIMEOUT), so
                        // the budget is enforced here.
                        match tokio::time::timeout(
                            SEND_MEDIA_TIMEOUT,
                            send_media(client, &jid, outgoing),
                        )
                        .await
                        {
                            Ok(Ok(sent)) => {
                                events.emit(BackendEvent::MessageSent {
                                    chat_jid: chat_jid.clone(),
                                    message_id: sent.message_id.to_string(),
                                });
                            }
                            Ok(Err(failure)) => {
                                events.emit(BackendEvent::MessageSendFailed {
                                    chat_jid: chat_jid.clone(),
                                    message_id: send_id.clone(),
                                    failure,
                                });
                            }
                            Err(_) => {
                                // The budget expired mid upload or
                                // send; which step was running is
                                // not knowable here, so the stage
                                // stays Other instead of a guess.
                                tracing::warn!(
                                    "media send to {chat_jid} abandoned after \
                                     {} seconds at the backend budget",
                                    SEND_MEDIA_TIMEOUT.as_secs()
                                );
                                events.emit(BackendEvent::MessageSendFailed {
                                    chat_jid: chat_jid.clone(),
                                    message_id: send_id.clone(),
                                    failure: crate::SendFailure {
                                        kind: crate::SendFailureKind::Timeout,
                                        stage: crate::SendFailureStage::Other,
                                    },
                                });
                            }
                        }
                    }
                    Err(e) => {
                        events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {e}"),
                        });
                    }
                }
            }
        }
        BackendCommand::SendLocation {
            chat_jid,
            send_id,
            name,
            latitude,
            longitude,
            ephemeral_secs,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_location_message(&name, latitude, longitude);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {e}"),
                    });
                }
            }
        }
        BackendCommand::SendContact { chat_jid, send_id, name, phone, ephemeral_secs } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_contact_message(&name, &phone);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {e}"),
                    });
                }
            }
        }
        BackendCommand::SendInteractive { chat_jid, send_id, spec } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let message = super::send::outgoing_interactive_message(&spec);
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {e}"),
                    });
                }
            }
        }
        BackendCommand::SendInteractiveResponse {
            chat_jid,
            send_id,
            message_id,
            sender_jid,
            from_me: _,
            is_list,
            choice_id,
            choice_text,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let message = super::send::outgoing_interactive_response(
                        &jid,
                        &message_id,
                        sender_jid.as_deref(),
                        is_list,
                        &choice_id,
                        &choice_text,
                    );
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {e}"),
                    });
                }
            }
        }
        // The dispatch loop routes only the six send kinds here;
        // anything else is a routing bug, and dropping it loudly
        // in the log beats silently losing a command.
        other => {
            tracing::warn!("a non-send command reached the chat send queue: {other:?}");
        }
    }
}

pub(super) async fn run_async(
    config: &BackendConfig,
    commands: Receiver<BackendCommand>,
    events: EventSink,
    logged_out: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    // Startup failures return Err instead of emitting an Error event
    // and returning quietly: a quiet return looks like a clean exit
    // to the supervisor, which then never restarts and never closes
    // the command channel, leaving live mode silently dead. An Err
    // is treated like a crash (see `Backend::run`), so the failure
    // gets the restart, and its text reaches the user as the Crashed
    // summary.
    if let Err(e) = std::fs::create_dir_all(config.account_dir()) {
        return Err(format!("Could not create the account data folder: {e}"));
    }
    let db_path = config.session_db_path().to_string_lossy().into_owned();
    // This client pairs once and stays connected for weeks, which is
    // the long-lived profile the library documents for its SQLite
    // store: a warm page cache for a database that grows far beyond
    // what the defaults assume, two reader connections so lookups
    // never queue behind a write, and memory-mapped reads. The store
    // defaults are tuned for many small per-session stores instead.
    // Device 1 is the account this database has always held.
    // The session store is encrypted at rest: the
    // library's connection init hook exists for exactly this, it
    // runs `PRAGMA key` before any other statement on every pooled
    // connection, and the schema read proves the key before the
    // store's own setup proceeds. The tree links a SQLCipher build
    // of SQLite, so the pragma actually encrypts; the plaintext
    // database of an older build is converted by the app before
    // this runs (see `store::encrypt_file_in_place`).
    // The same hook switches on secure_delete, so protocol
    // state the library deletes (consumed
    // prekeys, replaced sessions) is zeroed as its pages are
    // freed instead of lingering in the file. That is as far as
    // this repo's control reaches: the library owns the pooled
    // connections' lifecycle, so no VACUUM or checkpoint can be
    // driven from here. The proportionate measure is the pragma:
    // this store holds device keys and protocol state only,
    // never message bodies (those live in the archive, whose
    // store does reclaim; see the store crate).
    let key_hex = {
        use std::fmt::Write;
        let mut hex = String::with_capacity(64);
        for b in config.db_key {
            let _ = write!(hex, "{b:02x}");
        }
        hex
    };
    let store_config =
        SqliteDatabaseConfig { cache_size_kib: 16 * 1024, read_pool_size: 2, ..Default::default() }
            .with_mmap_size(256 * 1024 * 1024)
            .with_connection_init(move |conn| {
                use diesel::RunQueryDsl;
                diesel::sql_query(format!("PRAGMA key = \"x'{key_hex}'\"")).execute(conn)?;
                diesel::sql_query("PRAGMA secure_delete = ON").execute(conn)?;
                diesel::sql_query("SELECT count(*) FROM sqlite_master").execute(conn)?;
                Ok(())
            });
    let store = match SqliteDatabase::open(&db_path, store_config).await {
        Ok(db) => db.store(1),
        Err(e) => {
            return Err(format!("Could not open the session store: {e}"));
        }
    };

    // Original protocol payloads for messages seen this session.
    // Forwarding and media download need the source proto (CDN
    // references, encryption keys), which the archive deliberately
    // does not store; both operations are therefore session-scoped
    // and say so when a message is not in the cache.
    let proto_cache: ProtoCache = std::sync::Arc::new(std::sync::Mutex::new((
        std::collections::HashMap::new(),
        std::collections::VecDeque::new(),
    )));
    let cache_for_messages = proto_cache.clone();
    // Prepared group history shares kept for a retry:
    // the library's retry token is opaque and session-bound,
    // so it lives here and never crosses the contract.
    let history_retries = super::groups::new_history_retries();
    // Media-retry addressing for every message this session
    // translates (live and history): when a media download
    // fails, the retry flow asks the author's device to
    // re-upload, and it needs the author's identity, which the
    // archive does not store.
    let retry_targets: super::util::RetryTargets = std::sync::Arc::new(std::sync::Mutex::new((
        std::collections::HashMap::new(),
        std::collections::VecDeque::new(),
    )));
    let retry_for_messages = retry_targets.clone();
    let retry_for_events = retry_targets.clone();
    let retry_for_commands = retry_targets.clone();
    let poll_secrets: PollSecrets =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let secrets_for_messages = poll_secrets.clone();
    let event_secrets: EventSecrets =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let event_secrets_for_messages = event_secrets.clone();
    // Call state: the ringing incoming call (kept as its event so
    // accept can borrow the offer) and the live call, if any.
    #[cfg(feature = "calls")]
    let call_incoming: CallIncoming = std::sync::Arc::new(std::sync::Mutex::new(None));
    #[cfg(feature = "calls")]
    let call_incoming_events = call_incoming.clone();
    #[cfg(feature = "calls")]
    let call_active: CallActive = std::sync::Arc::new(std::sync::Mutex::new(None));
    // A call-link join in flight (its start can sit in a
    // waiting room for as long as the host takes): the flag
    // EndCall cancels through.
    #[cfg(feature = "calls")]
    let call_joining: CallJoining = std::sync::Arc::new(std::sync::Mutex::new(None));
    // The privacy-settings fetch spawned by `on_connected`. The slot
    // keeps only the newest fetch: a reconnect aborts the fetch it
    // replaces, so a slow fetch from an earlier connect can never
    // land after a newer one and overwrite it with stale state.
    let privacy_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let privacy_fetch_conn = privacy_fetch.clone();
    // The blocklist fetch spawned by `on_connected`, same slot
    // discipline as the privacy fetch: only the newest fetch may
    // land, so a reconnect never adopts a stale blocklist.
    let blocklist_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let blocklist_fetch_conn = blocklist_fetch.clone();
    // The own-profile fetch, spawned by `on_connected` and by the
    // FetchOwnProfile command, same slot discipline as the privacy
    // fetch: only the newest read-back may land, so the editor
    // never adopts a profile older than the one it just saved.
    let own_profile_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let own_profile_fetch_conn = own_profile_fetch.clone();

    let sink = events.clone();
    let sink_pair = events.clone();
    let sink_conn = events.clone();
    let sink_out = events.clone();
    let sink_msg = events.clone();
    let sink_all = events.clone();
    // Chat titles already sent to the identity healer this run,
    // so repeated history chunks do not refetch the same group
    // metadata or LID mapping.
    let heal_attempts: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let heal_attempts_events = heal_attempts.clone();
    let heal_attempts_msg = heal_attempts.clone();
    // The session identity book: every identity source the
    // session learns (history payloads, contact updates, live
    // messages' push names and alternate addresses) accumulates
    // here, and both translation paths resolve through it.
    let identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>> =
        std::sync::Arc::new(std::sync::Mutex::new(super::translate::IdentityBook::default()));
    let identities_events = identities.clone();
    let identities_msg = identities.clone();
    let identities_commands = identities.clone();
    // (sender JID, name) pairs already broadcast as SenderNamed
    // from the live path, so a name learned mid-session is
    // announced once, not on every message its sender sends.
    let named_broadcasts: std::sync::Arc<
        std::sync::Mutex<std::collections::HashSet<(String, String)>>,
    > = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let named_broadcasts_msg = named_broadcasts.clone();
    // On-demand history requests in flight (see PendingHistory).
    let pending_history: PendingHistory =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let pending_history_events = pending_history.clone();
    let pending_history_commands = pending_history.clone();
    // The logout flag the caller wipes the account directory on:
    // set by the library's logged-out callback (this device was
    // unlinked, here or from the phone) and by the Disconnect
    // handler below, whose own logout is what ends the run.
    let logged_out_flag = logged_out.clone();

    let bot = match Bot::builder()
        .with_backend(store)
        // The linked-device identity the phone shows in its
        // Linked devices list. Without this override the library
        // presents its own defaults (os "rust", platform Unknown)
        // and the account owner sees an unknown device; the
        // documented mechanism is DevicePropsOverride (library
        // bot.rs, `with_device_props`). Applied at pairing time
        // only, which is the library's contract.
        .with_device_props(
            whatsapp_rust::wacore::store::DevicePropsOverride::new().with_os("ZapRust".to_owned()),
        )
        // Arrival order matters here: the callbacks below upsert
        // messages and apply their receipts, and a receipt that
        // overtakes its upsert lands on a message that does not
        // exist yet. The library default runs callbacks concurrently
        // and drops events when its smaller queue fills, so ordered
        // delivery is requested explicitly.
        .with_event_delivery(EventDelivery::Ordered { capacity: EVENT_QUEUE_CAPACITY })
        .on_qr_code(move |code, timeout| {
            let sink = sink.clone();
            async move {
                sink.emit(BackendEvent::QrCode { payload: code, valid_for: timeout });
            }
        })
        .on_pair_code(move |code, _timeout| {
            let sink = sink_pair.clone();
            async move {
                sink.emit(BackendEvent::PairCode { code });
            }
        })
        .on_connected(move |client| {
            let sink = sink_conn.clone();
            let fetch_slot = privacy_fetch_conn.clone();
            let blocklist_slot = blocklist_fetch_conn.clone();
            let profile_slot = own_profile_fetch_conn.clone();
            async move {
                sink.emit(BackendEvent::Connected { account: "WhatsApp account".to_owned() });
                // The privacy fetch is a network round trip and this
                // callback runs on the library's single ordered
                // delivery worker: awaiting it here would stall every
                // queued message and receipt behind it on each
                // connect, worst case for the library's IQ timeout.
                // It runs as its own task instead and emits
                // PrivacyState when it lands; a failed fetch stays
                // silent, exactly as before.
                let sink_privacy = sink.clone();
                let client_privacy = client.clone();
                spawn_latest(&fetch_slot, async move {
                    if let Ok(resp) = client_privacy.fetch_privacy_settings().await {
                        sink_privacy.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                    }
                });
                // The own-profile fetch rides the same pattern: the
                // profile editor and the account surfaces show the
                // account's real name, About and picture, read back
                // from the server (see whatsapp::profile). Parts
                // that cannot be read come back empty rather than
                // failing the fetch.
                let sink_profile = sink.clone();
                let client_profile = client.clone();
                spawn_latest(&profile_slot, async move {
                    let profile = super::profile::fetch_own_profile(&client_profile).await;
                    sink_profile.emit(BackendEvent::OwnProfile(profile));
                });
                // The channel sweep below clones before the
                // blocklist spawn, which moves the originals.
                let sink_channels = sink.clone();
                let client_channels = client.clone();
                // The blocklist fetch rides the same pattern: the
                // app seeds its blocked set from the server's list,
                // so blocks made on the phone (or before a restart)
                // show correctly. A failed fetch stays silent and
                // the app keeps its persisted copy.
                spawn_latest(&blocklist_slot, async move {
                    if let Ok(entries) = client.blocking().get_blocklist().await {
                        let jids = entries.iter().map(|e| e.jid.to_string()).collect::<Vec<_>>();
                        sink.emit(BackendEvent::Blocklist(jids));
                    }
                });
                // The channel sweep rides the same pattern: one
                // list of every followed channel per connect,
                // renaming each from its newsletter metadata.
                // Channels have no other name source (no payload
                // book carries them), so without this sweep a
                // channel no history payload named keeps its raw
                // JID as its title. Renames are monotonic on the
                // receiving side, and a failed list stays silent.
                tokio::spawn(async move {
                    if let Ok(subscribed) = client_channels.newsletter().list_subscribed().await {
                        for meta in subscribed {
                            if !meta.name.trim().is_empty() {
                                sink_channels.emit(BackendEvent::ChatRenamed {
                                    chat_jid: meta.jid.to_string(),
                                    title: meta.name.clone(),
                                    authoritative: false,
                                });
                            }
                        }
                    }
                });
            }
        })
        .on_logged_out(move |_info| {
            let sink = sink_out.clone();
            let logged_out = logged_out_flag.clone();
            async move {
                logged_out.store(true, std::sync::atomic::Ordering::SeqCst);
                sink.emit(BackendEvent::LoggedOut);
            }
        })
        .on_message(move |ctx| {
            let sink = sink_msg.clone();
            let cache = cache_for_messages.clone();
            let secrets = secrets_for_messages.clone();
            let event_secrets = event_secrets_for_messages.clone();
            let retry = retry_for_messages.clone();
            let heal_attempts = heal_attempts_msg.clone();
            let identities = identities_msg.clone();
            let named_broadcasts = named_broadcasts_msg.clone();
            async move {
                super::util::record_retry_target(
                    &retry,
                    &ctx.info.source.chat.to_string(),
                    ctx.info.id.as_ref(),
                    super::util::RetryMark {
                        from_me: ctx.info.source.is_from_me,
                        sender_jid: Some(ctx.info.source.sender.to_string()),
                    },
                );
                // A received poll creation carries its secret in
                // the message context info; caching it here is what
                // makes voting on other people's polls possible
                // later in the session.
                if let Some((secret, names)) = received_poll_secret(&ctx.message) {
                    lock_cache(&secrets).insert(
                        (ctx.info.source.chat.to_string(), ctx.info.id.to_string()),
                        (ctx.info.source.sender.to_string(), secret, names),
                    );
                    cap_poll_secrets(&secrets);
                }
                // A received event creation carries its secret
                // the same way; caching it is what makes answering
                // other people's events, and reading their
                // answers, possible later in the session.
                if let Some(secret) = received_event_secret(&ctx.message) {
                    lock_cache(&event_secrets).insert(
                        (ctx.info.source.chat.to_string(), ctx.info.id.to_string()),
                        (ctx.info.source.sender.to_string(), secret),
                    );
                    cap_event_secrets(&event_secrets);
                }
                // A poll vote is a standalone encrypted message,
                // never a chat message: decrypt it against the
                // poll's creation secret and report the voter's
                // current selection. The decryption runs inline:
                // it is local work (the client's alias cache plus
                // the vote crypto, no network), and inline keeps
                // votes in arrival order behind the poll creation
                // they belong to, which last-vote-wins relies on.
                // A vote whose secret this session does not know
                // (and the app has not registered from its
                // archive) cannot be read and is dropped, never
                // guessed at.
                if let Some((poll_id, payload, iv)) = poll_vote_payload(&ctx.message) {
                    let chat_jid = ctx.info.source.chat.to_string();
                    let cached =
                        lock_cache(&secrets).get(&(chat_jid.clone(), poll_id.clone())).cloned();
                    if let Some((creator, secret, names)) = cached {
                        let voter = ctx.info.source.sender.clone();
                        if let Ok(creator_jid) = creator.parse::<Jid>() {
                            let ciphertext = whatsapp_rust::PollVoteCiphertext {
                                enc_payload: &payload,
                                enc_iv: &iv,
                            };
                            if let Ok(hashes) = ctx
                                .client
                                .polls()
                                .decrypt_vote_raw(
                                    ciphertext,
                                    &secret,
                                    &poll_id,
                                    &creator_jid,
                                    &voter,
                                )
                                .await
                            {
                                sink.emit(BackendEvent::PollVote {
                                    chat_jid,
                                    message_id: poll_id,
                                    voter_jid: voter.to_non_ad().to_string(),
                                    from_me: ctx.info.source.is_from_me,
                                    selected: selected_indices(&names, &hashes),
                                });
                            }
                        }
                    }
                    return;
                }
                // An event response is a standalone encrypted
                // message, never a chat message: decrypt it
                // against the event's creation secret and report
                // the responder's current answer. Like the poll
                // vote above, the decryption runs inline (local
                // work, no network) so answers stay in arrival
                // order behind the event they belong to, which
                // last-response-wins relies on. A response whose
                // secret this session does not know (and the app
                // has not registered from its archive) cannot be
                // read and is dropped, never guessed at.
                if let Some((event_id, payload, iv)) = event_response_payload(&ctx.message) {
                    let chat_jid = ctx.info.source.chat.to_string();
                    let cached = lock_cache(&event_secrets)
                        .get(&(chat_jid.clone(), event_id.clone()))
                        .cloned();
                    if let Some((creator, secret)) = cached {
                        let responder = ctx.info.source.sender.clone();
                        let creator_str =
                            creator.parse::<Jid>().map(|j| j.to_non_ad_string()).unwrap_or(creator);
                        let decoded =
                            whatsapp_rust::wacore::event::decrypt_event_response_with_secret(
                                &payload,
                                &iv,
                                &secret,
                                &event_id,
                                &creator_str,
                                &responder.to_non_ad_string(),
                            );
                        if let Ok(decoded) = decoded {
                            let response = match decoded.response {
                                Some(whatsapp_rust::EventResponseType::Going) => {
                                    Some(crate::EventRsvp::Going)
                                }
                                Some(whatsapp_rust::EventResponseType::Maybe) => {
                                    Some(crate::EventRsvp::Maybe)
                                }
                                Some(whatsapp_rust::EventResponseType::NotGoing) => {
                                    Some(crate::EventRsvp::NotGoing)
                                }
                                _ => None,
                            };
                            if let Some(response) = response {
                                sink.emit(BackendEvent::EventResponse {
                                    chat_jid,
                                    message_id: event_id,
                                    responder_jid: responder.to_non_ad().to_string(),
                                    from_me: ctx.info.source.is_from_me,
                                    response,
                                    extra_guest_count: decoded.extra_guest_count,
                                });
                            }
                        }
                    }
                    return;
                }
                // An edit of a secret-carrying message arrives as
                // an encrypted envelope the library does not
                // auto-decrypt (its message_edit module documents
                // this consumer flow). When the envelope targets
                // an event whose secret this session knows,
                // decrypt it here and report the event's new
                // field set; envelopes targeting anything else
                // keep the existing fall-through behavior.
                if let Some(envelope) =
                    whatsapp_rust::features::message_edit::extract_envelope(&ctx.message)
                {
                    if let Some(target_id) = envelope.target_id() {
                        let chat_jid = ctx.info.source.chat.to_string();
                        let cached = lock_cache(&event_secrets)
                            .get(&(chat_jid.clone(), target_id.to_string()))
                            .cloned();
                        if let Some((_, secret)) = cached {
                            let editor = ctx.info.source.sender.clone();
                            let original_sender = envelope.original_sender_for_dispatch(
                                ctx.info.source.is_from_me,
                                &editor,
                                &editor,
                            );
                            let decrypted = whatsapp_rust::features::message_edit::decrypt(
                                envelope.enc_payload,
                                envelope.enc_iv,
                                &secret,
                                target_id,
                                &original_sender,
                                &editor,
                            );
                            if let Ok(inner) = decrypted {
                                if let Some(edited) = inner
                                    .protocol_message
                                    .as_option()
                                    .and_then(|p| p.edited_message.as_option())
                                {
                                    if let Some(event) = edited.event_message.as_option() {
                                        sink.emit(
                                            super::translate::event_fields(event)
                                                .into_edited(chat_jid, target_id.to_string()),
                                        );
                                        return;
                                    }
                                }
                            }
                            // A known event's envelope that does
                            // not decrypt, or decrypts to something
                            // else, is still an edit envelope, not
                            // a chat message: never let it render.
                            return;
                        }
                    }
                }
                {
                    let key = (ctx.info.source.chat.to_string(), ctx.info.id.to_string());
                    let mut guard = lock_cache(&cache);
                    // True FIFO eviction: the order queue tracks
                    // insertion, so the cap drops the OLDEST entries,
                    // never the recent ones.
                    if guard.0.len() > 1000 {
                        for _ in 0..100 {
                            if let Some(old) = guard.1.pop_front() {
                                guard.0.remove(&old);
                            }
                        }
                    }
                    if !guard.0.contains_key(&key) {
                        guard.1.push_back(key.clone());
                    }
                    guard.0.insert(key, ctx.message.clone());
                }
                // This message's identity evidence joins the
                // session book before translation: the sender's
                // push name as the wire states it now, and the
                // alternate address as the counterpart mapping.
                let mut learned: Option<(String, String)> = None;
                let book = {
                    let mut guard =
                        identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    if !ctx.info.source.is_from_me {
                        guard.note_push(
                            &ctx.info.source.sender.to_string(),
                            ctx.info.push_name.trim(),
                        );
                    }
                    if let Some(alt) = &ctx.info.source.sender_alt {
                        learned = guard
                            .note_mapping(&ctx.info.source.sender.to_string(), &alt.to_string());
                    }
                    if learned.is_some() {
                        // This path runs outside the event
                        // funnel whose end hook re-reports the
                        // saved contacts, so a mapping learned
                        // here for a saved contact is reported
                        // from here instead; the hook itself
                        // stays silent when nothing the report
                        // carries changed.
                        guard.report_saved_contacts(&sink);
                    }
                    guard
                };
                // A mapping this message just taught the book is
                // acted on at once (the library cache feed and
                // the re-heal), not left for a reconnect.
                if let Some((lid, pn)) = learned {
                    emit_mapping_learned(&sink, &lid, &pn);
                    on_mapping_learned(
                        ctx.client.clone(),
                        sink.clone(),
                        identities.clone(),
                        lid,
                        pn,
                    );
                }
                if translate_special(&ctx, &sink, &book) {
                    return;
                }
                // A status post is not a message in a
                // conversation: it feeds the Updates screen's
                // status list and never becomes a chat (the
                // broadcast address must not enter the chat
                // machinery). Special payloads addressed to the
                // broadcast (reactions to a status, a status
                // revoke) were already handled above and carry
                // the broadcast address for the app to route.
                if ctx.info.source.chat.to_string() == super::translate::STATUS_BROADCAST_JID {
                    if let Some(status) = translate_status(&ctx, &book) {
                        sink.emit(BackendEvent::StatusReceived { status: Box::new(status) });
                    }
                    return;
                }
                if let Some((chat, msg)) = translate_message(&ctx, &book) {
                    sink.emit(BackendEvent::ChatUpsert(chat.clone()));
                    sink.emit(BackendEvent::MessageUpsert(msg.clone()));
                    // A sender this message names with a real
                    // name (the book resolved what an earlier
                    // message could not) is announced once, so
                    // the host rewrites any stored labels that
                    // still show the raw identifier, the same
                    // healing the history path broadcasts.
                    if let (Some(sender_jid), Some(name)) = (&msg.sender_jid, &msg.sender) {
                        if !super::translate::is_raw_identifier(name) {
                            let pair = (sender_jid.clone(), name.clone());
                            let fresh = named_broadcasts
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .insert(pair);
                            if fresh {
                                sink.emit(BackendEvent::SenderNamed {
                                    sender_jid: sender_jid.clone(),
                                    name: name.clone(),
                                });
                            }
                        }
                    }
                    // A chat whose live upsert still carries its
                    // raw identifier as the title is reported to
                    // the healer: live traffic creates chats
                    // outside the history path, and the attempts set
                    // keeps the report to once per run per chat.
                    if super::translate::title_is_unresolved(&chat.title, &chat.jid) {
                        heal_unresolved_titles(
                            ctx.client.clone(),
                            sink.clone(),
                            vec![(chat.jid.clone(), chat.kind)],
                            heal_attempts.clone(),
                            identities.clone(),
                        );
                    }
                }
            }
        })
        .on_event(move |event: Arc<Event>, client| {
            let sink = sink_all.clone();
            let heal_attempts = heal_attempts_events.clone();
            let pending_history = pending_history_events.clone();
            let retry = retry_for_events.clone();
            let identities = identities_events.clone();
            #[cfg(feature = "calls")]
            let incoming_slot = call_incoming_events.clone();
            async move {
                #[cfg(feature = "calls")]
                handle_call_event(&event, &incoming_slot, &sink);
                // The account's own JIDs (non-AD spellings, the
                // form notifications carry): translate_event uses
                // them to tell the account-wide disappearing
                // default apart from a per-chat timer change.
                let own_jids: Vec<String> = [client.pn(), client.lid()]
                    .into_iter()
                    .flatten()
                    .map(|jid| jid.to_non_ad().to_string())
                    .collect();
                // An on-demand history answer is claimed before
                // translation: the pending entry comes out now,
                // but the completion is reported only after
                // translate_event has filed the page's messages,
                // so the app clears its loading state against
                // content that is already on screen.
                let history_claim = match &*event {
                    Event::HistorySync(lazy) => {
                        lazy.peer_data_request_session_id().and_then(|sid| {
                            pending_history
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .remove(sid)
                        })
                    }
                    _ => None,
                };
                let (unresolved, marks, learned_mappings) = {
                    let mut book =
                        identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    translate_event(&event, &sink, &own_jids, &mut book)
                };
                // Mappings this event taught the book (a contact
                // update's JID pair) are acted on at once: the
                // library cache feed and the re-heal.
                for (lid, pn) in learned_mappings {
                    emit_mapping_learned(&sink, &lid, &pn);
                    on_mapping_learned(client.clone(), sink.clone(), identities.clone(), lid, pn);
                }
                if let Some(chat_jid) = history_claim {
                    if let Event::HistorySync(lazy) = &*event {
                        match lazy.get() {
                            Some(sync) => {
                                let (added, end_of_history) = history_page_outcome(sync, &chat_jid);
                                sink.emit(BackendEvent::HistoryPageFetched {
                                    chat_jid,
                                    added,
                                    end_of_history,
                                });
                            }
                            None => sink.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: "The phone's answer could not be read.".to_owned(),
                            }),
                        }
                    }
                }
                for (chat_jid, message_id, mark) in marks {
                    super::util::record_retry_target(&retry, &chat_jid, &message_id, mark);
                }
                if !unresolved.is_empty() {
                    heal_unresolved_titles(
                        client.clone(),
                        sink.clone(),
                        unresolved,
                        heal_attempts.clone(),
                        identities.clone(),
                    );
                }
            }
        })
        .build()
        .await
    {
        Ok(bot) => bot,
        Err(e) => {
            return Err(format!("Could not start the client: {}", error_words(&e)));
        }
    };

    let mut run_handle = bot.spawn();
    let client = run_handle.client();

    // Bridge std commands into the async loop.
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<BackendCommand>(64);
    std::thread::Builder::new()
        .name("zaprust-command-bridge".to_owned())
        .spawn(move || {
            while let Ok(cmd) = commands.recv() {
                if cmd_tx.blocking_send(cmd).is_err() {
                    break;
                }
            }
        })
        .ok();

    // Set when the bot run loop ends on its own (logout, a stopped
    // connection); stays None when the UI asks to shut down first.
    let mut run_outcome = None;

    // Commands that arrive while a handler is running wait here,
    // in arrival order, and are handled before anything newer is
    // received.
    let mut pending: VecDeque<BackendCommand> = VecDeque::new();

    // Channels whose live updates this session has armed
    // (BackendCommand::WatchChannel): one renewal loop per
    // channel, so a repeated watch is a no-op.
    let mut watched_channels: std::collections::HashSet<String> = std::collections::HashSet::new();

    // Whether outgoing text messages get a generated link
    // preview (Settings > Privacy & Security > Link previews).
    // Defaults to on, matching the persisted setting's own
    // default; the app re-sends the stored value when the
    // session starts and whenever the toggle changes. Behind an
    // atomic because the per-chat send drains (below) read it
    // from their own tasks while the dispatch loop writes it.
    let link_previews_enabled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));

    // Privacy exception lists this session has set, per
    // category: the server's dhash after the last successful
    // set (the conflict token the next set must present) and
    // the JIDs that set named, so the next edit can diff
    // against them and send only adds and removes. The
    // protocol fetch does not return a list the phone
    // configured, so the first set of a session starts from an
    // empty known list and an empty dhash; a server conflict
    // (409) surfaces as the command's error instead of being
    // retried blind.
    let mut privacy_exception_state: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();

    // The per-chat send queues: chat sends (text, media,
    // location, contact, interactive, interactive response)
    // leave the serial dispatch path and run on their own chat's
    // queue, drained in order by one task per chat, so a slow
    // send to one chat (a big upload, a cold device-list query)
    // no longer stalls sends to every other chat.
    let send_queues = std::sync::Arc::new(std::sync::Mutex::new(ChatSendQueues::new()));

    // Contact saves run on one ordered queue, drained by a
    // single task: saves then commit in dispatch order, so an
    // earlier save for a number cannot land after a later one
    // and silently revert the name the later save stored (the
    // app discards the stale outcome event, which would
    // otherwise hide the revert completely).
    let (save_tx, mut save_rx) =
        tokio::sync::mpsc::unbounded_channel::<(String, String, String, bool, u64)>();
    {
        let client = client.clone();
        let events = events.clone();
        tokio::spawn(async move {
            while let Some((phone, full_name, first_name, save_on_primary, request_id)) =
                save_rx.recv().await
            {
                match crate::phone_digits(&phone) {
                    None => events.emit(BackendEvent::ContactSaveFailed {
                        phone,
                        message: "That does not look like a phone number: \
                                  use the full international format, digits only."
                            .to_owned(),
                        request_id,
                    }),
                    Some(digits) => {
                        match super::profile::save_contact(
                            &client,
                            &digits,
                            &full_name,
                            &first_name,
                            save_on_primary,
                        )
                        .await
                        {
                            Ok(()) => events.emit(BackendEvent::ContactSaved { phone, request_id }),
                            Err(message) => events.emit(BackendEvent::ContactSaveFailed {
                                phone,
                                message,
                                request_id,
                            }),
                        }
                    }
                }
            }
        });
    }

    // Dispatch contract: non-send commands run one at a time, in
    // arrival order, and chat sends run one at a time PER CHAT,
    // in the order the dispatch loop received them. Per-chat
    // order is the load-bearing part: a chat's sends complete in
    // issue order, so the app binds each MessageSent (and each
    // send failure, which now also names its protocol ID) to
    // that chat's echoes in the order they were filed. No
    // non-send command orders against an in-flight send in a way
    // the split can break: the commands that act on a message
    // (edit, revoke, react) name a protocol ID the app only
    // learns from the send's own confirmation, so they cannot
    // be issued for a send that has not completed yet. What
    // keeps the serial loop from becoming a stall is that every
    // handler runs interruptibly (see `await_handler`): Shutdown,
    // a closed command channel, or the bot run loop ending drops
    // the in-flight handler and proceeds to teardown at once.
    // The waits that remain are bounded: one library IQ round
    // trip by the library's 75-second default IQ timeout, call
    // audio readiness by the audio module's 10-second timeout,
    // and a media send by SEND_MEDIA_TIMEOUT at its call site
    // (the upload's HTTP layer bounds only the connect, not the
    // transfer; the same budget applies on the send queues).
    'dispatch: loop {
        let received = if let Some(cmd) = pending.pop_front() {
            Some(cmd)
        } else {
            tokio::select! {
                cmd = cmd_rx.recv() => cmd,
                outcome = &mut run_handle => {
                    run_outcome = Some(outcome);
                    break 'dispatch;
                }
            }
        };
        let cmd = match received {
            Some(BackendCommand::Shutdown) | None => break 'dispatch,
            Some(cmd) => cmd,
        };
        // Chat sends leave the serial path here: the command is
        // appended to its chat's queue (arrival order is queue
        // order, because this loop is the only producer), and a
        // drain task is spawned when the chat has none. The
        // drain owns the send from here: its preparation (cache
        // warm, link preview, upload) happens inside the chat's
        // own order, and its outcome flows back through the same
        // event channel as every serial handler's.
        if let Some(chat) = chat_send_target(&cmd).map(str::to_owned) {
            if is_broadcast_list(&chat) {
                // A send addressed to a broadcast list never
                // reaches the send queues: broadcast lists are
                // not supported on linked devices, so the send
                // is refused here, in the one place every chat
                // send passes. The refusal names the send's own
                // ID, like every other send failure; an id-less
                // send is dropped instead of failed by a name it
                // never carried (the fail_queued_sends rule).
                if let Some((chat_jid, Some(message_id))) = queued_send_identity(&cmd) {
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid,
                        message_id,
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
                continue;
            }
            let spawn_drain = send_queues
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .enqueue(chat.clone(), cmd);
            if spawn_drain {
                let client = client.clone();
                let events = events.clone();
                let queues = send_queues.clone();
                let previews = link_previews_enabled.clone();
                tokio::spawn(async move {
                    loop {
                        // Session liveness is checked before
                        // every execution, not just at spawn:
                        // this task is detached and can outlive
                        // the dispatch loop, and a dead
                        // session's queued sends must be failed,
                        // never executed into whatever session
                        // the client belongs to next. Whoever
                        // takes the queued sends owns failing
                        // them (see `take_chat`), so the
                        // session-end path and this drain cannot
                        // fail the same send twice.
                        if queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .is_closed()
                        {
                            let stranded = queues
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .take_chat(&chat);
                            fail_queued_sends(&events, stranded);
                            break;
                        }
                        let next = queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .pop_next(&chat);
                        let Some(next) = next else { break };
                        // The close could have landed between
                        // the check above and this pop; the
                        // popped send was already removed from
                        // the queue, so the session-end path
                        // will not see it, and failing it here
                        // (with whatever is still queued) is
                        // this drain's job.
                        if queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .is_closed()
                        {
                            let mut stranded = vec![next];
                            stranded.extend(
                                queues
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .take_chat(&chat),
                            );
                            fail_queued_sends(&events, stranded);
                            break;
                        }
                        execute_chat_send_guarded(
                            &client,
                            &events,
                            previews.load(std::sync::atomic::Ordering::Relaxed),
                            next,
                        )
                        .await;
                    }
                });
            }
            continue;
        }
        // The handler runs as a future so `await_handler` can
        // watch the command channel and the bot handle while it
        // runs, and drop it the moment either says the session
        // is over.
        let handler = async {
            match cmd {
                BackendCommand::ConnectQr => {
                    // The bot emits QR payloads on its own while
                    // unpaired, and Connected when already linked;
                    // there is nothing extra to request.
                }
                BackendCommand::ConnectPairCode { phone } => {
                    let options = PairCodeOptions { phone_number: phone, ..Default::default() };
                    if let Err(e) = client.pair_with_code(options).await {
                        events.emit(BackendEvent::Error {
                            message: format!("Pairing code request failed: {}", error_words(&e)),
                        });
                    }
                }
                BackendCommand::SetLinkPreviews { enabled } => {
                    link_previews_enabled.store(enabled, std::sync::atomic::Ordering::Relaxed);
                }
                BackendCommand::SendText { .. }
                | BackendCommand::SendMedia { .. }
                | BackendCommand::SendLocation { .. }
                | BackendCommand::SendContact { .. }
                | BackendCommand::SendInteractive { .. }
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
                        let client = client.clone();
                        tokio::spawn(async move {
                            warm_chat_cache(&client, &jid).await;
                        });
                    }
                }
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
                        events.emit(BackendEvent::StatusPostFailed {
                            message: "That status is empty, nothing was posted.".to_owned(),
                        });
                    } else if audience.is_empty() {
                        events.emit(BackendEvent::StatusPostFailed {
                            message: "There is nobody to post that status to.".to_owned(),
                        });
                    } else {
                        match post_text_status(
                            &client,
                            &text,
                            &audience,
                            status_privacy_setting(&privacy),
                        )
                        .await
                        {
                            Ok(sent) => events.emit(BackendEvent::StatusPosted {
                                text,
                                message_id: sent.message_id.to_string(),
                            }),
                            Err(e) => events.emit(BackendEvent::StatusPostFailed {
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
                        events.emit(BackendEvent::StatusPostFailed {
                            message: "That file is empty, nothing was posted.".to_owned(),
                        });
                    } else if !matches!(kind, crate::MediaKind::Photo | crate::MediaKind::Video) {
                        events.emit(BackendEvent::StatusPostFailed {
                            message: "Only a photo or a video can be posted as a status."
                                .to_owned(),
                        });
                    } else if audience.is_empty() {
                        events.emit(BackendEvent::StatusPostFailed {
                            message: "There is nobody to post that status to.".to_owned(),
                        });
                    } else {
                        let data_len = data.len() as u64;
                        match post_media_status(
                            &client,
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
                                    author_jid: client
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
                                events.emit(BackendEvent::StatusMediaPosted {
                                    status: Box::new(status),
                                });
                            }
                            Err(e) => events.emit(BackendEvent::StatusPostFailed {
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
                        events.emit(BackendEvent::StatusDeleteFailed {
                            message_id,
                            message: "There is nobody to send that delete to.".to_owned(),
                        });
                    } else {
                        match delete_status(&client, &message_id, &audience).await {
                            Ok(_) => events.emit(BackendEvent::StatusDeleted { message_id }),
                            Err(e) => events.emit(BackendEvent::StatusDeleteFailed {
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
                                client.chat_actions().set_user_status_mute(&jid, muted).await
                            {
                                events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Changing the status mute failed: {}",
                                        error_words(&e)
                                    ),
                                });
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                    }
                }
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
                                let book = identities_commands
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
                            match client
                                .send_app_state_action(
                                    &whatsapp_rust::schemas::STATUS_PRIVACY,
                                    &[],
                                    &value,
                                )
                                .await
                            {
                                Ok(()) => {
                                    emit_privacy_state_with_status(
                                        &client,
                                        &events,
                                        &identities_commands,
                                    )
                                    .await;
                                }
                                Err(e) => {
                                    events.emit(BackendEvent::Error {
                                        message: format!(
                                            "Status privacy change failed: {}",
                                            error_words(&e)
                                        ),
                                    });
                                    // Re-assert the kept state,
                                    // like a failed SetPrivacy.
                                    emit_privacy_state_with_status(
                                        &client,
                                        &events,
                                        &identities_commands,
                                    )
                                    .await;
                                }
                            }
                        }
                        None => events.emit(BackendEvent::Error {
                            message: "Unknown status privacy mode.".to_owned(),
                        }),
                    }
                }
                BackendCommand::FetchStatusPrivacy => {
                    emit_privacy_state_with_status(&client, &events, &identities_commands).await;
                }
                BackendCommand::FetchChannels => {
                    super::channels::fetch_channels(&client, &events).await;
                }
                BackendCommand::LookupChannel { code } => {
                    super::channels::lookup_channel(&client, &events, &code).await;
                }
                BackendCommand::FollowChannel { jid } => {
                    super::channels::follow_channel(&client, &events, &jid).await;
                }
                BackendCommand::UnfollowChannel { jid } => {
                    super::channels::unfollow_channel(&client, &events, &jid).await;
                }
                BackendCommand::CreateChannel { name, description } => {
                    super::channels::create_channel(&client, &events, &name, &description).await;
                }
                BackendCommand::FetchChannelHistory { jid, count, before } => {
                    super::channels::fetch_channel_history(&client, &events, &jid, count, before)
                        .await;
                }
                BackendCommand::WatchChannel { jid } => {
                    if watched_channels.insert(jid.clone()) {
                        super::channels::watch_channel(client.clone(), &jid).await;
                    }
                }
                BackendCommand::ReactToChannelUpdate { jid, server_id, emoji } => {
                    super::channels::react_to_channel_update(
                        &client, &events, &jid, server_id, &emoji,
                    )
                    .await;
                }
                BackendCommand::CreateChannelPoll { jid, question, options, multiple } => {
                    super::channels::create_channel_poll(
                        &client, &events, &jid, &question, &options, multiple,
                    )
                    .await;
                }
                BackendCommand::VoteChannelPoll { jid, server_id, options } => {
                    super::channels::vote_channel_poll(&client, &events, &jid, server_id, &options)
                        .await;
                }
                BackendCommand::EditChannelUpdate { jid, message_id, text } => {
                    super::channels::edit_channel_update(
                        &client,
                        &events,
                        &jid,
                        &message_id,
                        &text,
                    )
                    .await;
                }
                BackendCommand::RevokeChannelUpdate { jid, message_id } => {
                    super::channels::revoke_channel_update(&client, &events, &jid, &message_id)
                        .await;
                }
                BackendCommand::FetchChannelInfo { jid } => {
                    super::channels::fetch_channel_info(&client, &events, &jid).await;
                }
                BackendCommand::SetChannelMuted { jid, muted } => {
                    super::channels::set_channel_muted(&client, &events, &jid, muted).await;
                }
                BackendCommand::SetDisappearingTimer { chat_jid, duration_secs } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            // Groups take the group IQ path;
                            // direct chats take the protocol
                            // message path (the library rejects
                            // group JIDs there, and vice versa).
                            let result = if chat_jid.ends_with("@g.us") {
                                client
                                    .groups()
                                    .set_ephemeral(jid, duration_secs)
                                    .await
                                    .map_err(|e| error_words(&e).to_string())
                            } else {
                                client
                                    .set_chat_disappearing_timer(jid, duration_secs)
                                    .await
                                    .map(|_| ())
                                    .map_err(|e| error_words(&e).to_string())
                            };
                            match result {
                                Ok(()) => events.emit(BackendEvent::DisappearingChanged {
                                    chat_jid,
                                    duration_secs,
                                }),
                                Err(e) => events.emit(BackendEvent::DisappearingTimerFailed {
                                    chat_jid: chat_jid.clone(),
                                    message: format!(
                                        "Changing disappearing messages failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => {
                            events.emit(BackendEvent::DisappearingTimerFailed {
                                chat_jid: chat_jid.clone(),
                                message: format!("Invalid chat address: {}", error_words(&e)),
                            });
                        }
                    }
                }
                BackendCommand::CreatePoll { chat_jid, question, options, multiple } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let selectable = if multiple {
                                u32::try_from(options.len()).unwrap_or(1).max(1)
                            } else {
                                1
                            };
                            match client
                                .polls()
                                .create(jid.clone(), &question, &options, selectable)
                                .await
                            {
                                Ok(created) => {
                                    // Cache the creation secret so
                                    // this poll stays votable for
                                    // the rest of the session.
                                    lock_cache(&poll_secrets).insert(
                                        (
                                            jid.to_string(),
                                            created.send_result().message_id.to_string(),
                                        ),
                                        (
                                            created.creator().to_string(),
                                            created.secret().as_bytes().to_vec(),
                                            options.clone(),
                                        ),
                                    );
                                    cap_poll_secrets(&poll_secrets);
                                    // The creation upsert: the
                                    // only confirmation a poll
                                    // send gets, carrying the
                                    // secret and creator the
                                    // app archives.
                                    events.emit(BackendEvent::MessageUpsert(poll_creation_upsert(
                                        &chat_jid,
                                        &question,
                                        &options,
                                        multiple,
                                        created.send_result().message_id.as_ref(),
                                        created.secret().as_bytes(),
                                        &created.creator().to_string(),
                                        unix_now(),
                                    )));
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Creating the poll failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::RegisterPollSecret {
                    chat_jid,
                    message_id,
                    creator_jid,
                    secret,
                    options,
                } => {
                    // The app kept this poll's creation secret in
                    // its archive from an earlier session; putting
                    // it in the session cache makes the poll
                    // votable and its incoming votes decryptable
                    // again. Silent by contract: nothing answers.
                    lock_cache(&poll_secrets)
                        .insert((chat_jid, message_id), (creator_jid, secret, options));
                    cap_poll_secrets(&poll_secrets);
                }
                BackendCommand::VotePoll { chat_jid, message_id, options } => {
                    // Voting needs the poll's creation secret.
                    // It is cached at creation for own polls and
                    // on receipt for other people's polls (the
                    // secret travels inside the creation message,
                    // the secret-extraction tests), and the
                    // app re-registers the secrets it archived for
                    // polls from earlier sessions. A poll whose
                    // secret none of those paths supplied gets an
                    // honest error, never a fake vote.
                    let cached = lock_cache(&poll_secrets)
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    // Failures answer with PollVoteFailed, not
                    // the generic Error: the app applied the vote
                    // optimistically and can only roll it back if
                    // the failure names its poll.
                    let fail = |message: String| {
                        events.emit(BackendEvent::PollVoteFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match (cached, chat_jid.parse::<Jid>()) {
                        (Some((creator, secret, names)), Ok(jid)) => {
                            let options: Vec<String> =
                                options.iter().filter_map(|i| names.get(*i).cloned()).collect();
                            match creator.parse::<Jid>() {
                                Ok(creator_jid) => {
                                    if let Err(e) = client
                                        .polls()
                                        .vote_raw(jid, &message_id, &creator_jid, &secret, &options)
                                        .await
                                    {
                                        fail(format!("Voting failed: {}", error_words(&e)));
                                    }
                                }
                                Err(e) => {
                                    fail(format!(
                                        "Invalid poll creator address: {}",
                                        error_words(&e)
                                    ));
                                }
                            }
                        }
                        (None, _) => fail(
                            "This poll cannot be voted on from ZapRust: its \
                                          creation secret is not available. The secret \
                                          travels with the poll when it is created or \
                                          received, and ZapRust keeps it with the archived \
                                          poll; this poll's secret never reached this \
                                          device, so the poll predates the archive or the \
                                          sender's client did not include it."
                                .to_owned(),
                        ),
                        (_, Err(e)) => {
                            fail(format!("Invalid chat address: {}", error_words(&e)));
                        }
                    }
                }
                BackendCommand::CreateEvent {
                    chat_jid,
                    name,
                    description,
                    start_time,
                    end_time,
                    location,
                    join_link,
                    scheduled_call,
                    extra_guests,
                } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            // The creation upsert below is
                            // answered from the draft's own
                            // fields; the params builder
                            // consumes them, so it keeps its
                            // copies first.
                            let sent_name = name.clone();
                            let sent_description = description.clone();
                            let sent_location = location.clone();
                            let sent_join_link = join_link.clone();
                            // The builder is a typestate builder:
                            // optional fields go through the
                            // `maybe_` setters, which accept the
                            // whole Option and keep one chain.
                            let location_msg = if location.is_empty() {
                                None
                            } else {
                                let mut loc =
                                    whatsapp_rust::prelude::wa::message::LocationMessage::default();
                                loc.name = Some(location);
                                Some(loc)
                            };
                            let params = whatsapp_rust::EventCreationParams::builder()
                                .name(name)
                                .maybe_description(if description.is_empty() {
                                    None
                                } else {
                                    Some(description)
                                })
                                .maybe_start_time(if start_time > 0 {
                                    Some(start_time)
                                } else {
                                    None
                                })
                                .maybe_end_time(if end_time > 0 { Some(end_time) } else { None })
                                .maybe_location(location_msg)
                                .maybe_join_link(if join_link.is_empty() {
                                    None
                                } else {
                                    Some(join_link)
                                })
                                .maybe_is_scheduled_call(scheduled_call.then_some(true))
                                .maybe_extra_guests_allowed(extra_guests.then_some(true))
                                .build();
                            match client.events().create(jid.clone(), params).await {
                                Ok(created) => {
                                    // Cache the creation secret so
                                    // this event stays answerable
                                    // and editable for the rest of
                                    // the session.
                                    lock_cache(&event_secrets).insert(
                                        (
                                            jid.to_string(),
                                            created.send_result().message_id.to_string(),
                                        ),
                                        (
                                            created.creator().to_string(),
                                            created.secret().as_bytes().to_vec(),
                                        ),
                                    );
                                    cap_event_secrets(&event_secrets);
                                    // The creation upsert: the
                                    // only confirmation an
                                    // event send gets, carrying
                                    // the secret and creator
                                    // the app archives.
                                    events.emit(BackendEvent::MessageUpsert(
                                        event_creation_upsert(
                                            &chat_jid,
                                            &sent_name,
                                            &sent_description,
                                            start_time,
                                            end_time,
                                            &sent_location,
                                            &sent_join_link,
                                            scheduled_call,
                                            extra_guests,
                                            created.send_result().message_id.as_ref(),
                                            created.secret().as_bytes(),
                                            &created.creator().to_string(),
                                            unix_now(),
                                        ),
                                    ));
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Creating the event failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::RegisterEventSecret {
                    chat_jid,
                    message_id,
                    creator_jid,
                    secret,
                } => {
                    // The app kept this event's creation secret in
                    // its archive from an earlier session; putting
                    // it in the session cache makes the event
                    // answerable and its incoming responses
                    // decryptable again. Silent by contract:
                    // nothing answers.
                    lock_cache(&event_secrets)
                        .insert((chat_jid, message_id), (creator_jid, secret));
                    cap_event_secrets(&event_secrets);
                }
                BackendCommand::RespondEvent {
                    chat_jid,
                    message_id,
                    response,
                    extra_guest_count,
                } => {
                    // Answering needs the event's creation secret,
                    // cached at creation for own events and on
                    // receipt for other people's events, and
                    // re-registered by the app for events from
                    // earlier sessions. An event whose secret none
                    // of those paths supplied gets an honest
                    // error, never a fake answer.
                    let cached = lock_cache(&event_secrets)
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    // Failures answer with EventRespondFailed, not
                    // the generic Error: the app applied the
                    // response optimistically and can only roll it
                    // back if the failure names its event.
                    let fail = |message: String| {
                        events.emit(BackendEvent::EventRespondFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    let response_type = match response {
                        crate::EventRsvp::Going => whatsapp_rust::EventResponseType::Going,
                        crate::EventRsvp::Maybe => whatsapp_rust::EventResponseType::Maybe,
                        crate::EventRsvp::NotGoing => whatsapp_rust::EventResponseType::NotGoing,
                    };
                    match (cached, chat_jid.parse::<Jid>()) {
                        (Some((creator, secret)), Ok(jid)) => match creator.parse::<Jid>() {
                            Ok(creator_jid) => {
                                if let Err(e) = client
                                    .events()
                                    .respond_raw(
                                        jid,
                                        &message_id,
                                        &creator_jid,
                                        &secret,
                                        response_type,
                                        extra_guest_count,
                                    )
                                    .await
                                {
                                    fail(format!("Answering failed: {}", error_words(&e)));
                                }
                            }
                            Err(e) => {
                                fail(format!("Invalid event creator address: {}", error_words(&e)));
                            }
                        },
                        (None, _) => fail(
                            "This event cannot be answered from ZapRust: its \
                                          creation secret is not available. The secret \
                                          travels with the event when it is created or \
                                          received, and ZapRust keeps it with the archived \
                                          event; this event's secret never reached this \
                                          device, so the event predates the archive or the \
                                          sender's client did not include it."
                                .to_owned(),
                        ),
                        (_, Err(e)) => {
                            fail(format!("Invalid chat address: {}", error_words(&e)));
                        }
                    }
                }
                BackendCommand::EditEvent {
                    chat_jid,
                    message_id,
                    name,
                    description,
                    start_time,
                    end_time,
                    location,
                    join_link,
                    scheduled_call,
                    extra_guests,
                    canceled,
                } => {
                    // Editing an event replaces the whole payload
                    // and is encrypted under the event's creation
                    // secret: the library routes secret-carrying
                    // replacement content to its encrypted edit
                    // kind when the request carries the secret.
                    // Failures answer with EventEditFailed, not
                    // the generic Error: the app applied the edit
                    // optimistically and can only restore the
                    // event's previous fields if the failure names
                    // its event.
                    let fail = |message: String| {
                        events.emit(BackendEvent::EventEditFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    let cached = lock_cache(&event_secrets)
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    match cached {
                        None => fail(
                            "This event cannot be edited from ZapRust: its \
                                          creation secret is not available. The secret \
                                          travels with the event when it is created or \
                                          received, and ZapRust keeps it with the archived \
                                          event; this event's secret never reached this \
                                          device, so the event predates the archive or the \
                                          sender's client did not include it."
                                .to_owned(),
                        ),
                        Some((creator, secret)) => {
                            // The reference borrows the parsed
                            // parts, so they are destructured and
                            // used in this scope (the same shape
                            // as the plain message edit arm).
                            match (
                                build_message_target(&chat_jid, &message_id, None, true),
                                creator.parse::<Jid>(),
                                whatsapp_rust::MessageSecret::try_from(secret.as_slice()),
                            ) {
                                (Ok((jid, sender, mid)), Ok(creator_jid), Ok(secret)) => {
                                    match whatsapp_rust::MessageRef::new(
                                        &jid,
                                        mid,
                                        sender.as_ref(),
                                        true,
                                    ) {
                                        Ok(target) => {
                                            let mut event = whatsapp_rust::prelude::wa::message::EventMessage::default();
                                            event.name = Some(name);
                                            if !description.is_empty() {
                                                event.description = Some(description);
                                            }
                                            if start_time > 0 {
                                                event.start_time = Some(start_time);
                                            }
                                            if end_time > 0 {
                                                event.end_time = Some(end_time);
                                            }
                                            if !location.is_empty() {
                                                let mut loc = whatsapp_rust::prelude::wa::message::LocationMessage::default();
                                                loc.name = Some(location);
                                                event.location =
                                                    whatsapp_rust::prelude::MessageField::some(loc);
                                            }
                                            if !join_link.is_empty() {
                                                event.join_link = Some(join_link);
                                            }
                                            if scheduled_call {
                                                event.is_schedule_call = Some(true);
                                            }
                                            if extra_guests {
                                                event.extra_guests_allowed = Some(true);
                                            }
                                            if canceled {
                                                event.is_canceled = Some(true);
                                            }
                                            let mut content =
                                                whatsapp_rust::prelude::wa::Message::default();
                                            content.event_message =
                                                whatsapp_rust::prelude::MessageField::some(event);
                                            let request =
                                                whatsapp_rust::EditRequest::new(target, content)
                                                    .with_secret(&creator_jid, &secret);
                                            if let Err(e) = client.edit_message(request).await {
                                                fail(format!(
                                                    "Editing the event failed: {}",
                                                    error_words(&e)
                                                ));
                                            }
                                        }
                                        Err(_) => {
                                            fail("That message reference is invalid.".to_owned());
                                        }
                                    }
                                }
                                (Err(e), _, _) => fail(e),
                                (_, Err(e), _) => {
                                    fail(format!(
                                        "Invalid event creator address: {}",
                                        error_words(&e)
                                    ));
                                }
                                (_, _, Err(_)) => {
                                    fail(
                                        "The event's archived creation secret is malformed."
                                            .to_owned(),
                                    );
                                }
                            }
                        }
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::StartCall { chat_jid, video } => {
                    start_outgoing_call(&client, &events, &call_active, &chat_jid, video).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::StartGroupCall { chat_jid, video } => {
                    start_group_call(&client, &events, &call_active, &chat_jid, video).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::CreateCallLink { video } => {
                    create_call_link(&client, &events, video).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::PreviewCallLink { link } => {
                    preview_call_link(&client, &events, &link).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::JoinCallLink { link, video } => {
                    join_call_link(
                        client.clone(),
                        &events,
                        &call_active,
                        &call_joining,
                        link,
                        video,
                    )
                    .await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::SetCallVideo { on } => {
                    set_call_video(&events, &call_active, on).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::SendCallReaction { emoji } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match handle {
                        Some(handle) => {
                            if let Err(e) = handle.send_reaction(emoji) {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::Reaction,
                                    message: format!(
                                        "Sending the reaction failed: {}",
                                        error_words(&e)
                                    ),
                                });
                            }
                        }
                        None => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Reaction,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::SetCallHandRaised { raised } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match handle {
                        Some(handle) => {
                            if let Err(e) = handle.set_hand_raised(raised).await {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::Hand,
                                    message: format!(
                                        "Raising your hand failed: {}",
                                        error_words(&e)
                                    ),
                                });
                            }
                        }
                        None => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Hand,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::InviteCallParticipant { jid } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match (handle, jid.parse::<Jid>()) {
                        (Some(handle), Ok(target)) => {
                            if let Err(e) = handle.invite_participant(&target).await {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::Invite,
                                    message: format!("Inviting them failed: {}", error_words(&e)),
                                });
                            }
                        }
                        (Some(_), Err(e)) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Invite,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                        (None, _) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Invite,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::AdmitWaitingUser { jid } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match (handle, jid.parse::<Jid>()) {
                        (Some(handle), Ok(user)) => {
                            if let Err(e) = handle.admit_waiting_user(&user).await {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::WaitingAdmit,
                                    message: format!("Letting them in failed: {}", error_words(&e)),
                                });
                            }
                        }
                        (Some(_), Err(e)) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                        (None, _) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::DenyWaitingUser { jid } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match (handle, jid.parse::<Jid>()) {
                        (Some(handle), Ok(user)) => {
                            if let Err(e) = handle.deny_waiting_user(&user).await {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::WaitingAdmit,
                                    message: format!("Refusing them failed: {}", error_words(&e)),
                                });
                            }
                        }
                        (Some(_), Err(e)) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                        (None, _) => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::SetCallApproval { enabled } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match handle {
                        Some(handle) => {
                            if let Err(e) = handle.set_approval_required(enabled).await {
                                events.emit(BackendEvent::CallControlFailed {
                                    control: crate::CallControl::Approval,
                                    message: format!(
                                        "Changing the waiting room failed: {}",
                                        error_words(&e)
                                    ),
                                });
                            }
                        }
                        None => events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Approval,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::AcceptCall => {
                    accept_incoming_call(&client, &events, &call_active, &call_incoming).await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::RejectCall => {
                    let client = client.clone();
                    reject_incoming_call(&call_incoming, &events, move |event| async move {
                        match &*event {
                            Event::IncomingCall(ic) => client
                                .voip()
                                .reject(ic)
                                .await
                                .map_err(|e| error_words(&e).to_owned()),
                            _ => Ok(()),
                        }
                    })
                    .await;
                }
                #[cfg(feature = "calls")]
                BackendCommand::EndCall => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    // The joining slot is taken under its own
                    // short lock hold: an if-let would keep the
                    // guard alive across the awaits below. It is
                    // only taken when no call is active, exactly
                    // as the branch order below implies.
                    let joining =
                        if handle.is_none() { lock_cache(&call_joining).take() } else { None };
                    if let Some(handle) = handle {
                        // The pump notices the end and
                        // emits the final CallChanged.
                        let _ = handle.terminate().await;
                    } else if let Some(cancelled) = joining {
                        // A call-link join still waiting (for
                        // the host, or for the network): cancel
                        // it and end the overlay now. The join
                        // task sees the flag when its start
                        // returns and terminates whatever
                        // arrived, silently.
                        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                        events.emit(BackendEvent::CallChanged {
                            call_id: String::new(),
                            chat_jid: String::new(),
                            phase: crate::CallPhase::Ended,
                            seconds: 0,
                            reason: Some("Call ended".to_owned()),
                        });
                    } else {
                        // Ringing incoming call: EndCall
                        // declines it.
                        let stored = lock_cache(&call_incoming).take();
                        match stored {
                            Some(event) => {
                                if let Event::IncomingCall(ic) = &*event {
                                    let _ = client.voip().reject(ic).await;
                                    let (call_id, chat) = offer_call_id(ic);
                                    events.emit(BackendEvent::CallChanged {
                                        call_id,
                                        chat_jid: chat,
                                        phase: crate::CallPhase::Ended,
                                        seconds: 0,
                                        reason: Some("Declined".to_owned()),
                                    });
                                }
                            }
                            None => events.emit(BackendEvent::Error {
                                message: "No call is in progress.".to_owned(),
                            }),
                        }
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::SetCallMuted { muted } => {
                    let handle = lock_cache(&call_active).as_ref().map(|a| a.handle.clone());
                    match handle {
                        Some(handle) => {
                            if let Err(e) = handle.set_muted(muted).await {
                                events.emit(BackendEvent::CallAudioFailed {
                                    control: crate::CallAudioControl::Mute,
                                    message: format!("Setting mute failed: {}", error_words(&e)),
                                });
                            } else {
                                events.emit(BackendEvent::CallAudioState {
                                    muted: Some(muted),
                                    speaker: None,
                                });
                            }
                        }
                        None => events.emit(BackendEvent::CallAudioFailed {
                            control: crate::CallAudioControl::Mute,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(feature = "calls")]
                BackendCommand::SetCallSpeaker { speaker } => {
                    let audio_speaker =
                        lock_cache(&call_active).as_ref().map(|a| a.audio.speaker.clone());
                    match audio_speaker {
                        Some(flag) => {
                            flag.store(speaker, std::sync::atomic::Ordering::Relaxed);
                            events.emit(BackendEvent::CallAudioState {
                                muted: None,
                                speaker: Some(speaker),
                            });
                        }
                        None => events.emit(BackendEvent::CallAudioFailed {
                            control: crate::CallAudioControl::Speaker,
                            message: "No call is in progress.".to_owned(),
                        }),
                    }
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SetCallMuted { .. } => {
                    events.emit(BackendEvent::CallAudioFailed {
                        control: crate::CallAudioControl::Mute,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SetCallSpeaker { .. } => {
                    events.emit(BackendEvent::CallAudioFailed {
                        control: crate::CallAudioControl::Speaker,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SetCallVideo { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Video,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SendCallReaction { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Reaction,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SetCallHandRaised { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Hand,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::InviteCallParticipant { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Invite,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::AdmitWaitingUser { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::WaitingAdmit,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::DenyWaitingUser { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::WaitingAdmit,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::SetCallApproval { .. } => {
                    events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Approval,
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::CreateCallLink { .. } | BackendCommand::PreviewCallLink { .. } => {
                    events.emit(BackendEvent::CallLinkFailed {
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                #[cfg(not(feature = "calls"))]
                BackendCommand::StartCall { .. }
                | BackendCommand::StartGroupCall { .. }
                | BackendCommand::JoinCallLink { .. }
                | BackendCommand::AcceptCall
                | BackendCommand::RejectCall
                | BackendCommand::EndCall => {
                    events.emit(BackendEvent::Error {
                        message: "Calls are not compiled into this build.".to_owned(),
                    });
                }
                BackendCommand::React { chat_jid, message_id, sender_jid, from_me, emoji } => {
                    // Failures answer with ReactionFailed, not the
                    // generic Error: the app must roll the one
                    // optimistic reaction back, and the generic
                    // path would also fail pending message echoes
                    // that have nothing to do with this reaction.
                    let fail = |message: String| {
                        events.emit(BackendEvent::ReactionFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                            let id = MessageId::new(message_id.as_str());
                            let target = id.and_then(|id| {
                                whatsapp_rust::MessageRef::new(&jid, id, sender.as_ref(), from_me)
                            });
                            match target {
                                Ok(target) => {
                                    if let Err(e) = client.send_reaction(&target, &emoji).await {
                                        fail(format!("Reaction failed: {}", error_words(&e)));
                                    }
                                }
                                Err(e) => {
                                    fail(format!("Reaction target invalid: {}", error_words(&e)))
                                }
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::MarkAsRead { chat_jid, sender_jid, message_ids } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                            let ids: Vec<&str> = message_ids.iter().map(String::as_str).collect();
                            let _ = client.mark_as_read(&jid, sender.as_ref(), &ids).await;
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::MarkAsPlayed { chat_jid, sender_jid, message_ids } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                            let ids: Vec<&str> = message_ids.iter().map(String::as_str).collect();
                            // The library applies the played-self
                            // downgrade itself for direct chats
                            // when the account's receipts are off,
                            // so this send is never gated here.
                            let _ = client.mark_as_played(&jid, sender.as_ref(), &ids).await;
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetTyping { chat_jid, typing } => match chat_jid.parse::<Jid>() {
                    Ok(jid) => {
                        if typing {
                            let _ = client.chatstate().send_composing(&jid).await;
                        } else {
                            let _ = client.chatstate().send_paused(&jid).await;
                        }
                    }
                    Err(e) => events.emit(BackendEvent::Error {
                        message: format!("Invalid chat address: {}", error_words(&e)),
                    }),
                },
                BackendCommand::SetPresenceSubscription { chat_jid, subscribed } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            // The library tracks the subscription
                            // and re-subscribes on its own after a
                            // reconnect; a failed send (mid-reconnect)
                            // is dropped like the typing sends above,
                            // and the app re-asks when the link state
                            // settles.
                            if subscribed {
                                let _ = client.presence().subscribe(jid).await;
                            } else {
                                let _ = client.presence().unsubscribe(&jid).await;
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::EditMessage { chat_jid, message_id, new_body } => {
                    use whatsapp_rust::wacore::proto_helpers::MessageBuilderExt;
                    // EditMessageFailed, not the generic Error,
                    // for the same reason as StarFailed: only the
                    // app can restore the message's previous body,
                    // and only if the failure names its message.
                    let fail = |message: String| {
                        events.emit(BackendEvent::EditMessageFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, None, true) {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(&jid, mid, sender.as_ref(), true) {
                                Ok(target) => {
                                    let request = whatsapp_rust::EditRequest::new(
                                        target,
                                        whatsapp_rust::prelude::wa::Message::text(new_body),
                                    );
                                    if let Err(e) = client.edit_message(request).await {
                                        fail(format!("Editing failed: {}", error_words(&e)));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::RevokeMessage { chat_jid, message_id, sender_jid, from_me } => {
                    // The target carries the message's author, like
                    // star and pin: the library branches on it, a
                    // from-me target revoking as the sender and
                    // another member's group message revoking as
                    // an admin delete (refused by the library when
                    // the author is missing, and by the server
                    // when the account is not an admin there).
                    // Failures answer with RevokeMessageFailed so
                    // the app can restore the not-deleted state.
                    let fail = |message: String| {
                        events.emit(BackendEvent::RevokeMessageFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
                    {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                from_me,
                            ) {
                                Ok(target) => {
                                    if let Err(e) = client.revoke_message(&target).await {
                                        fail(format!(
                                            "Deleting for everyone failed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::DeleteMessageForMe {
                    chat_jid,
                    message_id,
                    sender_jid,
                    from_me,
                    delete_media,
                    message_timestamp,
                } => {
                    // Failures answer with DeleteForMeFailed so
                    // the app can restore the message it removed
                    // optimistically, archive row included.
                    let fail = |message: String| {
                        events.emit(BackendEvent::DeleteForMeFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
                    {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                from_me,
                            ) {
                                Ok(target) => {
                                    if let Err(e) = client
                                        .chat_actions()
                                        .delete_message_for_me(
                                            &target,
                                            delete_media,
                                            message_timestamp,
                                        )
                                        .await
                                    {
                                        fail(format!(
                                            "Deleting the message failed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::KeepMessage { chat_jid, message_id, sender_jid, from_me, keep } => {
                    // KeepFailed, not the generic Error, for the
                    // same reason as StarFailed: only the app can
                    // roll the optimistic kept state back, and
                    // only if the failure names its message.
                    let fail = |message: String| {
                        events.emit(BackendEvent::KeepFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
                    {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                from_me,
                            ) {
                                Ok(target) => {
                                    if let Err(e) = client.keep_message(&target, keep).await {
                                        fail(format!(
                                            "Keeping the message failed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::ForwardMessage { from_chat_jid, message_id, to_chat_jid } => {
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(from_chat_jid.clone(), message_id.clone()))
                        .cloned();
                    match (proto, to_chat_jid.parse::<Jid>()) {
                        (Some(_), Ok(_)) if is_broadcast_list(&to_chat_jid) => {
                            // Forwarding into a broadcast list is
                            // a send like any other, and sends to
                            // broadcast lists are refused on
                            // linked devices.
                            events.emit(BackendEvent::Error {
                                message: "Sending to a broadcast list is not supported \
                                          on linked devices."
                                    .to_owned(),
                            });
                        }
                        (Some(proto), Ok(_)) if proto_is_view_once(&proto) => {
                            // The app gates this too; the backend
                            // refuses as well so no caller can relay
                            // media the sender marked view-once.
                            events.emit(BackendEvent::Error {
                                message: "View-once media cannot be forwarded.".to_owned(),
                            });
                        }
                        (Some(proto), Ok(to)) => {
                            match client.forward_message(to, &proto).await {
                                Ok(sent) => {
                                    // The forward's upsert:
                                    // the only confirmation
                                    // a forward gets, built
                                    // from the send result's
                                    // own encoded proto.
                                    let book = identities_commands
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                                    if let Some(msg) = forward_upsert(
                                        &to_chat_jid,
                                        sent.message_id.as_ref(),
                                        &sent.message,
                                        &book,
                                        &client
                                            .pn()
                                            .map(|jid| jid.to_non_ad().to_string())
                                            .unwrap_or_default(),
                                        unix_now(),
                                    ) {
                                        events.emit(BackendEvent::MessageUpsert(msg));
                                    }
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!("Forwarding failed: {}", error_words(&e)),
                                }),
                            }
                        }
                        (None, _) => events.emit(BackendEvent::Error {
                            message: "Only messages received or sent during this session \
                                          can be forwarded."
                                .to_owned(),
                        }),
                        (_, Err(e)) => events.emit(BackendEvent::Error {
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::StarMessage { chat_jid, message_id, sender_jid, from_me, star } => {
                    // Failures answer with StarFailed, not the
                    // generic Error: the app must roll the one
                    // optimistic star back, and the generic path
                    // would also fail pending message echoes that
                    // have nothing to do with this star.
                    let fail = |message: String| {
                        events.emit(BackendEvent::StarFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
                    {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                from_me,
                            ) {
                                Ok(target) => {
                                    let result = if star {
                                        client.chat_actions().star_message(&target).await
                                    } else {
                                        client.chat_actions().unstar_message(&target).await
                                    };
                                    if let Err(e) = result {
                                        fail(format!("Starring failed: {}", error_words(&e)));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::PinMessage {
                    chat_jid,
                    message_id,
                    sender_jid,
                    from_me,
                    pin,
                    duration,
                } => {
                    // PinFailed, not the generic Error, for the
                    // same reason as StarFailed above: only the
                    // app can roll the optimistic pin back, and
                    // only if the failure names its message.
                    let fail = |message: String| {
                        events.emit(BackendEvent::PinFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: message_id.clone(),
                            message,
                        });
                    };
                    match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
                    {
                        Ok((jid, sender, mid)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                from_me,
                            ) {
                                Ok(target) => {
                                    let result = if pin {
                                        let duration = match duration {
                                            crate::PinDuration::Hours24 => {
                                                whatsapp_rust::PinDuration::Hours24
                                            }
                                            crate::PinDuration::Days7 => {
                                                whatsapp_rust::PinDuration::Days7
                                            }
                                            crate::PinDuration::Days30 => {
                                                whatsapp_rust::PinDuration::Days30
                                            }
                                        };
                                        client.pin_message(&target, duration).await
                                    } else {
                                        client.unpin_message(&target).await
                                    };
                                    if let Err(e) = result {
                                        fail(format!(
                                            "Pinning the message failed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        Err(e) => fail(e),
                    }
                }
                BackendCommand::ChatAction { chat_jid, action } => {
                    // Failures answer with ChatActionFailed so
                    // the app can roll the chat's state back to
                    // its snapshot; the generic Error cannot name
                    // the chat or the action.
                    let fail = |message: String| {
                        events.emit(BackendEvent::ChatActionFailed {
                            chat_jid: chat_jid.clone(),
                            action,
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let actions = client.chat_actions();
                            let result = match action {
                                ChatAction::Archive => actions.archive_chat(&jid, None).await,
                                ChatAction::Unarchive => actions.unarchive_chat(&jid, None).await,
                                ChatAction::Pin => actions.pin_chat(&jid).await,
                                ChatAction::Unpin => actions.unpin_chat(&jid).await,
                                ChatAction::Mute => actions.mute_chat(&jid).await,
                                ChatAction::MuteUntil(until_ms) => {
                                    actions.mute_chat_until(&jid, until_ms).await
                                }
                                ChatAction::Unmute => actions.unmute_chat(&jid).await,
                                ChatAction::Lock => actions.lock_chat(&jid).await,
                                ChatAction::Unlock => actions.unlock_chat(&jid).await,
                            };
                            if let Err(e) = result {
                                fail(format!("That chat action failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::ClearChat { chat_jid, keep_starred } => {
                    // Failures answer with ClearChatFailed: the
                    // app destroys nothing locally until the
                    // confirming ChatCleared sync event lands, so
                    // a failure only needs its notice.
                    let fail = |message: String| {
                        events.emit(BackendEvent::ClearChatFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let options = whatsapp_rust::ClearChatOptions::default()
                                .with_starred_messages(if keep_starred {
                                    whatsapp_rust::StarredMessages::Keep
                                } else {
                                    whatsapp_rust::StarredMessages::Delete
                                })
                                .with_media(whatsapp_rust::MediaDeletion::Delete);
                            if let Err(e) = client
                                .chat_actions()
                                .clear_chat_with_options(&jid, options, None)
                                .await
                            {
                                fail(format!("Clearing the chat failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::DeleteChat { chat_jid } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::DeleteChatFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if let Err(e) =
                                client.chat_actions().delete_chat(&jid, true, None).await
                            {
                                fail(format!("Deleting the chat failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::MarkChatUnread { chat_jid } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::MarkUnreadFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if let Err(e) =
                                client.chat_actions().mark_chat_as_read(&jid, false, None).await
                            {
                                fail(format!(
                                    "Marking the chat as unread failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::MarkChatRead { chat_jid } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::MarkReadFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if let Err(e) =
                                client.chat_actions().mark_chat_as_read(&jid, true, None).await
                            {
                                fail(format!(
                                    "Marking the chat as read failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::ReportSpam {
                    chat_jid,
                    message_id,
                    sender_jid,
                    message_timestamp,
                } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::SpamReportFailed { message });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                            let mut request = whatsapp_rust::SpamReportRequest {
                                message_id: message_id.clone(),
                                message_timestamp: u64::try_from(message_timestamp).unwrap_or(0),
                                spam_flow: whatsapp_rust::SpamFlow::MessageMenu,
                                ..Default::default()
                            };
                            if chat_jid.ends_with("@g.us") {
                                request.group_jid = Some(jid.clone());
                                request.participant_jid = sender.clone();
                            } else {
                                request.from_jid = sender.clone().or_else(|| Some(jid.clone()));
                            }
                            match client.send_spam_report(request).await {
                                Ok(_) => events.emit(BackendEvent::SpamReported {
                                    chat_jid: chat_jid.clone(),
                                }),
                                Err(e) => fail(format!("Reporting failed: {}", error_words(&e))),
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::BlockContact { chat_jid, block } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::BlockFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let result = if block {
                                client.blocking().block(&jid).await
                            } else {
                                client.blocking().unblock(&jid).await
                            };
                            if let Err(e) = result {
                                fail(format!("Blocking failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
                    }
                }
                BackendCommand::CreateCommunity { name } => {
                    match whatsapp_rust::CreateCommunityOptions::new(name.clone()) {
                        Ok(options) => match client.community().create(options).await {
                            Ok(result) => {
                                events.emit(BackendEvent::CommunityCreated {
                                    jid: result.metadata.id.to_string(),
                                    name,
                                });
                            }
                            Err(e) => events.emit(BackendEvent::Error {
                                message: format!(
                                    "Creating the community failed: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Creating the community failed: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::LinkCommunityGroups { community_jid, group_jids } => {
                    let parsed = (
                        community_jid.parse::<Jid>(),
                        group_jids
                            .iter()
                            .map(|g| g.parse::<Jid>())
                            .collect::<Result<Vec<Jid>, _>>(),
                    );
                    match parsed {
                        (Ok(parent), Ok(groups)) => {
                            match client.community().link_subgroups(parent, &groups).await {
                                Ok(result) => {
                                    let linked: Vec<String> =
                                        result.linked_jids.iter().map(|j| j.to_string()).collect();
                                    events.emit(BackendEvent::CommunityGroupsLinked {
                                        community_jid: community_jid.clone(),
                                        linked: linked.clone(),
                                        failed: result
                                            .failed_groups
                                            .iter()
                                            .map(|f| (f.jid.to_string(), f.code))
                                            .collect(),
                                    });
                                    for group in &linked {
                                        emit_community_structure(&client, &events, group).await;
                                    }
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Linking the group failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        (Err(e), _) | (_, Err(e)) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::UnlinkCommunityGroups { community_jid, group_jids } => {
                    let parsed = (
                        community_jid.parse::<Jid>(),
                        group_jids
                            .iter()
                            .map(|g| g.parse::<Jid>())
                            .collect::<Result<Vec<Jid>, _>>(),
                    );
                    match parsed {
                        (Ok(parent), Ok(groups)) => {
                            match client.community().unlink_subgroups(parent, &groups, false).await
                            {
                                Ok(result) => {
                                    let unlinked: Vec<String> = result
                                        .unlinked_jids
                                        .iter()
                                        .map(|j| j.to_string())
                                        .collect();
                                    events.emit(BackendEvent::CommunityGroupsUnlinked {
                                        community_jid: community_jid.clone(),
                                        unlinked: unlinked.clone(),
                                        failed: result
                                            .failed_groups
                                            .iter()
                                            .map(|f| (f.jid.to_string(), f.code))
                                            .collect(),
                                    });
                                    for group in &unlinked {
                                        emit_community_structure(&client, &events, group).await;
                                    }
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Unlinking the group failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        (Err(e), _) | (_, Err(e)) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::CreateCommunitySubgroup { community_jid, name } => {
                    match community_jid.parse::<Jid>() {
                        Ok(parent) => {
                            match client
                                .community()
                                .create_subgroup(name.clone(), &[], parent)
                                .await
                            {
                                Ok(result) => {
                                    let meta = result.metadata;
                                    events.emit(BackendEvent::CommunitySubgroupCreated {
                                        community_jid: community_jid.clone(),
                                        group: LiveChat {
                                            jid: meta.id.to_string(),
                                            title: name,
                                            kind: LiveChatKind::Group,
                                            preview: "Group created".to_owned(),
                                            preview_sender: None,
                                            timestamp: unix_now(),
                                            unread: 0,
                                            unread_reported: false,
                                            archived: false,
                                            locked: false,
                                            pinned: false,
                                            ephemeral_secs: 0,
                                            muted: false,
                                            mute_until: 0,
                                            parent_jid: Some(community_jid.clone()),
                                            is_parent: false,
                                            from_history: false,
                                        },
                                    });
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Creating the subgroup failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid community address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::RemoveCommunityParticipants { community_jid, participants } => {
                    let parsed = (
                        community_jid.parse::<Jid>(),
                        participants
                            .iter()
                            .map(|p| parse_address(p))
                            .collect::<Result<Vec<Jid>, String>>(),
                    );
                    match parsed {
                        (Ok(parent), Ok(parts)) => {
                            match client.community().remove_participants(parent, &parts).await {
                                Ok(changes) => {
                                    // Per-participant answers,
                                    // like the group change: the
                                    // removed event names only
                                    // who actually left, and the
                                    // refused half is reported
                                    // by name instead of being
                                    // claimed as removed.
                                    let removed: Vec<String> = changes
                                        .iter()
                                        .filter(|change| change.is_ok())
                                        .map(|change| change.jid.to_string())
                                        .collect();
                                    events.emit(BackendEvent::CommunityParticipantsRemoved {
                                        community_jid: community_jid.clone(),
                                        participants: removed,
                                    });
                                    let refused = super::groups::participant_refusals(
                                        ParticipantOp::Remove,
                                        &changes,
                                    );
                                    if !refused.is_empty() {
                                        events.emit(BackendEvent::ParticipantsRefused {
                                            chat_jid: community_jid.clone(),
                                            op: ParticipantOp::Remove,
                                            refused,
                                        });
                                    }
                                    emit_group_members(&client, &events, &community_jid).await;
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Removing the member failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        (Err(e), _) => events.emit(BackendEvent::Error {
                            message: format!("Invalid community address: {}", error_words(&e)),
                        }),
                        (_, Err(e)) => events.emit(BackendEvent::Error { message: e }),
                    }
                }
                BackendCommand::DeactivateCommunity { community_jid } => {
                    match community_jid.parse::<Jid>() {
                        Ok(parent) => match client.community().deactivate(parent).await {
                            Ok(()) => {
                                events.emit(BackendEvent::CommunityDeactivated {
                                    community_jid: community_jid.clone(),
                                });
                            }
                            Err(e) => events.emit(BackendEvent::Error {
                                message: format!(
                                    "Deactivating the community failed: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid community address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::CreateGroup { name, participants } => {
                    let jids: Result<Vec<Jid>, String> =
                        participants.iter().map(|p| parse_address(p)).collect();
                    match jids {
                        Ok(jids) => {
                            let options = whatsapp_rust::GroupCreateOptions::new(name.clone())
                                .with_participants(
                                    jids.into_iter()
                                        .map(whatsapp_rust::GroupParticipantOptions::new)
                                        .collect(),
                                );
                            match client.groups().create_group(options).await {
                                Ok(result) => {
                                    let meta = result.metadata;
                                    events.emit(BackendEvent::ChatUpsert(LiveChat {
                                        jid: meta.id.to_string(),
                                        title: name,
                                        kind: LiveChatKind::Group,
                                        preview: "Group created".to_owned(),
                                        preview_sender: None,
                                        timestamp: unix_now(),
                                        unread: 0,
                                        unread_reported: false,
                                        archived: false,
                                        locked: false,
                                        pinned: false,
                                        ephemeral_secs: 0,
                                        muted: false,
                                        mute_until: 0,
                                        parent_jid: None,
                                        is_parent: false,
                                        from_history: false,
                                    }));
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Creating the group failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error { message: e }),
                    }
                }
                BackendCommand::GroupParticipants { chat_jid, participants, op } => {
                    let parsed = (
                        chat_jid.parse::<Jid>(),
                        participants
                            .iter()
                            .map(|p| parse_address(p))
                            .collect::<Result<Vec<Jid>, String>>(),
                    );
                    match parsed {
                        (Ok(jid), Ok(parts)) => {
                            let groups = client.groups();
                            let result = match op {
                                ParticipantOp::Add => groups.add_participants(jid, &parts).await,
                                ParticipantOp::Remove => {
                                    groups.remove_participants(jid, &parts).await
                                }
                                ParticipantOp::Promote => {
                                    groups.promote_participants(jid, &parts).await
                                }
                                ParticipantOp::Demote => {
                                    groups.demote_participants(jid, &parts).await
                                }
                            };
                            match result {
                                Ok(changes) => {
                                    // The server answers per
                                    // participant: a refusal for
                                    // one does not fail the rest,
                                    // and the refused half is
                                    // reported by name, like the
                                    // add-with-history outcome.
                                    // The member refresh the app
                                    // already runs shows the half
                                    // that landed.
                                    let refused = super::groups::participant_refusals(op, &changes);
                                    if !refused.is_empty() {
                                        events.emit(BackendEvent::ParticipantsRefused {
                                            chat_jid: chat_jid.clone(),
                                            op,
                                            refused,
                                        });
                                    }
                                }
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "That group change failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        (Err(e), _) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                        (_, Err(e)) => events.emit(BackendEvent::Error { message: e }),
                    }
                }
                BackendCommand::AddGroupParticipantsWithHistory {
                    chat_jid,
                    participants,
                    history,
                } => {
                    super::groups::add_participants_with_history(
                        &client,
                        &events,
                        &history_retries,
                        &chat_jid,
                        &participants,
                        &history,
                    )
                    .await;
                }
                BackendCommand::RetryGroupHistoryShare { chat_jid } => {
                    super::groups::retry_history_share(
                        &client,
                        &events,
                        &history_retries,
                        &chat_jid,
                    )
                    .await;
                }
                BackendCommand::SetOwnMemberLabel { chat_jid, label } => {
                    super::groups::set_own_member_label(&client, &events, &chat_jid, &label).await;
                }
                BackendCommand::ReportMessageToAdmins { chat_jid, message_id } => {
                    super::groups::report_message_to_admins(
                        &client,
                        &events,
                        &chat_jid,
                        &message_id,
                    )
                    .await;
                }
                BackendCommand::FetchReportedMessages { chat_jid } => {
                    super::groups::fetch_reported_messages(&client, &events, &chat_jid).await;
                }
                BackendCommand::SetGroupInfo { chat_jid, subject, description } => {
                    // The two fields are separate server calls
                    // and can fail independently. Both are
                    // attempted; the command answers with exactly
                    // one outcome event: GroupInfoSaved only when
                    // every carried field landed, GroupInfoFailed
                    // with the first failure otherwise. The app
                    // claims nothing (and changes no title) until
                    // one of them arrives.
                    let mut failure: Option<String> = None;
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if let Some(subject) = subject {
                                match whatsapp_rust::GroupSubject::new(subject) {
                                    Ok(subject) => {
                                        if let Err(e) =
                                            client.groups().set_subject(jid.clone(), subject).await
                                        {
                                            failure = Some(format!(
                                                "Renaming the group failed: {}",
                                                error_words(&e)
                                            ));
                                        }
                                    }
                                    Err(e) => {
                                        failure = Some(format!(
                                            "That group name is not allowed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                            }
                            if let Some(description) = description {
                                // Empty means an intentional clear;
                                // anything else must VALIDATE. A
                                // validation failure is an error,
                                // never a silent clear (that wiped
                                // descriptions before).
                                let parsed = if description.is_empty() {
                                    Ok(None)
                                } else {
                                    whatsapp_rust::GroupDescription::new(description)
                                        .map(Some)
                                        .map_err(|e| {
                                            format!(
                                                "That description is not allowed: {}",
                                                error_words(&e)
                                            )
                                        })
                                };
                                match parsed {
                                    Ok(description) => {
                                        if let Err(e) = client
                                            .groups()
                                            .set_description(
                                                jid,
                                                description,
                                                whatsapp_rust::PreviousDescription::Resolve,
                                            )
                                            .await
                                        {
                                            failure.get_or_insert_with(|| {
                                                format!(
                                                    "Changing the description failed: {}",
                                                    error_words(&e)
                                                )
                                            });
                                        }
                                    }
                                    Err(message) => {
                                        failure.get_or_insert(message);
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            failure = Some(format!("Invalid group address: {}", error_words(&e)));
                        }
                    }
                    match failure {
                        Some(message) => events.emit(BackendEvent::GroupInfoFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        }),
                        None => {
                            events.emit(BackendEvent::GroupInfoSaved { chat_jid: chat_jid.clone() })
                        }
                    }
                }
                BackendCommand::FetchGroupMembers { chat_jid } => match chat_jid.parse::<Jid>() {
                    Ok(jid) => match client.groups().fetch_metadata(&jid).await {
                        Ok(meta) => {
                            let members = member_rows(&meta);
                            // My own role comes from the same
                            // metadata: my addresses (phone form
                            // and LID form) against the admin
                            // participants. The app gates its
                            // admin-only actions on this and never
                            // guesses a role itself.
                            let own_admin =
                                [client.pn(), client.lid()].into_iter().flatten().any(|own| {
                                    let own = own.to_non_ad().to_string();
                                    meta.participants.iter().any(|p| {
                                        p.is_admin() && p.jid.to_non_ad().to_string() == own
                                    })
                                });
                            let own_label = own_label_of(&client, &members);
                            events.emit(BackendEvent::GroupMembers {
                                chat_jid: chat_jid.clone(),
                                members,
                                own_admin,
                                own_label,
                            });
                            // The same metadata is the group's
                            // identity source: its subject heals a
                            // raw group title, and its participant
                            // names heal raw sender labels, under
                            // the host's monotonic guards.
                            if let Some(subject) =
                                meta.subject.clone().filter(|s| !s.trim().is_empty())
                            {
                                events.emit(BackendEvent::ChatRenamed {
                                    chat_jid: chat_jid.clone(),
                                    title: subject,
                                    authoritative: false,
                                });
                            }
                            for participant in &meta.participants {
                                let name = participant_name(participant);
                                if !name.is_empty() {
                                    events.emit(BackendEvent::SenderNamed {
                                        sender_jid: participant.jid.to_string(),
                                        name,
                                    });
                                }
                            }
                            events.emit(BackendEvent::GroupApprovalState {
                                chat_jid: chat_jid.clone(),
                                enabled: meta.membership_approval,
                            });
                            events.emit(BackendEvent::GroupModesState {
                                chat_jid: chat_jid.clone(),
                                announce: meta.is_announcement,
                                locked: meta.is_locked,
                            });
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Could not load the member list: {}", error_words(&e)),
                        }),
                    },
                    Err(e) => events.emit(BackendEvent::Error {
                        message: format!("Invalid group address: {}", error_words(&e)),
                    }),
                },
                BackendCommand::FetchGroupInviteLink { chat_jid, reset } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => match client.groups().get_invite_link(jid, reset).await {
                            Ok(link) => events.emit(BackendEvent::GroupInviteLink {
                                chat_jid: chat_jid.clone(),
                                link,
                            }),
                            Err(e) => events.emit(BackendEvent::Error {
                                message: format!(
                                    "Could not load the invite link: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetMembershipApproval { chat_jid, enabled } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            let mode = if enabled {
                                whatsapp_rust::MembershipApprovalMode::On
                            } else {
                                whatsapp_rust::MembershipApprovalMode::Off
                            };
                            match client.groups().set_membership_approval(jid, mode).await {
                                Ok(()) => events.emit(BackendEvent::GroupApprovalState {
                                    chat_jid: chat_jid.clone(),
                                    enabled,
                                }),
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Changing the approval setting failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::FetchJoinRequests { chat_jid } => match chat_jid.parse::<Jid>() {
                    Ok(jid) => match client.groups().get_membership_requests(jid).await {
                        Ok(list) => {
                            let requests = request_rows(&list);
                            events.emit(BackendEvent::JoinRequests {
                                chat_jid: chat_jid.clone(),
                                requests,
                            });
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Could not load the requests: {}", error_words(&e)),
                        }),
                    },
                    Err(e) => events.emit(BackendEvent::Error {
                        message: format!("Invalid group address: {}", error_words(&e)),
                    }),
                },
                BackendCommand::ReviewJoinRequest { chat_jid, participant, approve } => {
                    let parsed = (chat_jid.parse::<Jid>(), parse_address(&participant));
                    match parsed {
                        (Ok(jid), Ok(who)) => {
                            let groups = client.groups();
                            let result = if approve {
                                groups
                                    .approve_membership_requests(jid.clone(), &[who])
                                    .await
                                    .map(|_| ())
                            } else {
                                groups
                                    .reject_membership_requests(jid.clone(), &[who])
                                    .await
                                    .map(|_| ())
                            };
                            match result {
                                Ok(()) => match groups.get_membership_requests(jid).await {
                                    Ok(list) => {
                                        let requests = request_rows(&list);
                                        events.emit(BackendEvent::JoinRequests {
                                            chat_jid: chat_jid.clone(),
                                            requests,
                                        });
                                    }
                                    Err(e) => events.emit(BackendEvent::Error {
                                        message: format!(
                                            "Could not reload the requests: {}",
                                            error_words(&e)
                                        ),
                                    }),
                                },
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "That review did not go through: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        (Err(e), _) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                        (_, Err(e)) => events.emit(BackendEvent::Error { message: e }),
                    }
                }
                BackendCommand::SetGroupAnnounce { chat_jid, announce } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            match client.groups().set_announce(jid.clone(), announce).await {
                                Ok(()) => match client.groups().fetch_metadata(&jid).await {
                                    Ok(meta) => events.emit(BackendEvent::GroupModesState {
                                        chat_jid: chat_jid.clone(),
                                        announce: meta.is_announcement,
                                        locked: meta.is_locked,
                                    }),
                                    Err(e) => events.emit(BackendEvent::Error {
                                        message: format!(
                                            "Could not reload the group modes: {}",
                                            error_words(&e)
                                        ),
                                    }),
                                },
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Changing who can send messages failed: {}",
                                        error_words(&e)
                                    ),
                                }),
                            }
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetGroupLocked { chat_jid, locked } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => match client.groups().set_locked(jid.clone(), locked).await {
                            Ok(()) => match client.groups().fetch_metadata(&jid).await {
                                Ok(meta) => events.emit(BackendEvent::GroupModesState {
                                    chat_jid: chat_jid.clone(),
                                    announce: meta.is_announcement,
                                    locked: meta.is_locked,
                                }),
                                Err(e) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Could not reload the group modes: {}",
                                        error_words(&e)
                                    ),
                                }),
                            },
                            Err(e) => events.emit(BackendEvent::Error {
                                message: format!(
                                    "Changing who can edit the group failed: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Invalid group address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetDefaultDisappearingTimer { duration_secs } => {
                    if let Err(e) = client.set_default_disappearing_mode(duration_secs).await {
                        events.emit(BackendEvent::Error {
                            message: format!(
                                "Setting the default timer failed: {}",
                                error_words(&e)
                            ),
                        });
                    }
                }
                BackendCommand::JoinGroupByLink { link } => {
                    match client.groups().join_with_invite_code(&link).await {
                        Ok(whatsapp_rust::JoinGroupResult::PendingApproval(_)) => {
                            // Not a member yet: no chat row
                            // may appear until an admin approves.
                            // A pending approval is a successful
                            // outcome with its own event, never an
                            // error.
                            events.emit(BackendEvent::JoinRequestPending);
                        }
                        Ok(joined) => {
                            let group_jid = joined.group_jid().clone();
                            let jid = group_jid.to_string();
                            let title = client
                                .groups()
                                .fetch_metadata(&group_jid)
                                .await
                                .ok()
                                .and_then(|m| m.subject.as_ref().map(|s| s.as_str().to_owned()))
                                .unwrap_or_else(|| "Group".to_owned());
                            events.emit(BackendEvent::ChatUpsert(crate::LiveChat {
                                jid,
                                title,
                                kind: crate::LiveChatKind::Group,
                                preview: "Group joined".to_owned(),
                                preview_sender: None,
                                timestamp: 0,
                                unread: 0,
                                unread_reported: false,
                                archived: false,
                                locked: false,
                                pinned: false,
                                ephemeral_secs: 0,
                                muted: false,
                                mute_until: 0,
                                parent_jid: None,
                                is_parent: false,
                                from_history: false,
                            }));
                        }
                        Err(e) => events.emit(BackendEvent::Error {
                            message: format!("Joining that group failed: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::LeaveGroup { chat_jid } => {
                    let fail = |message: String| {
                        events.emit(BackendEvent::LeaveGroupFailed {
                            chat_jid: chat_jid.clone(),
                            message,
                        });
                    };
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if let Err(e) = client.groups().leave(jid).await {
                                fail(format!("Leaving the group failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => fail(format!("Invalid group address: {}", error_words(&e))),
                    }
                }
                BackendCommand::DownloadMedia { chat_jid, message_id, document_ref } => {
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    // View-once content is never downloaded on
                    // a linked device (see
                    // VIEW_ONCE_UNAVAILABLE): the app refuses
                    // the gesture already, and the backend
                    // refuses as well so no caller can save
                    // media the sender sealed.
                    let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                    if sealed {
                        events.emit(BackendEvent::Error {
                            message: "View-once media cannot be downloaded.".to_owned(),
                        });
                    }
                    // A document received before this session is
                    // no longer in the protocol cache; its
                    // archived reference still downloads it, the
                    // same fallback the display fetches use.
                    let handled_by_ref = !sealed && proto.is_none() && document_ref.is_some();
                    if !sealed && proto.is_none() {
                        if let Some(reference) = document_ref {
                            let client = client.clone();
                            let events = events.clone();
                            let targets = retry_for_commands.clone();
                            let dir = config.data_dir.join("downloads");
                            let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                            let chat_jid = chat_jid.clone();
                            let message_id = message_id.clone();
                            tokio::spawn(async move {
                                let saved = super::util::download_document_by_ref(
                                    &client, &reference, &dir, &stem,
                                )
                                .await;
                                let saved = match saved {
                                    Ok(path) => Ok(path),
                                    Err(message) => {
                                        let fields = super::util::document_fields(&reference);
                                        retry_download_file(
                                            &client,
                                            &events,
                                            &targets,
                                            &chat_jid,
                                            &message_id,
                                            &fields,
                                            &dir,
                                            &stem,
                                            "bin",
                                        )
                                        .await
                                        .ok_or(message)
                                    }
                                };
                                match saved {
                                    Ok(path) => events.emit(BackendEvent::MediaSaved {
                                        chat_jid,
                                        message_id,
                                        path: path.to_string_lossy().into_owned(),
                                    }),
                                    Err(e) => {
                                        events.emit(BackendEvent::Error { message: e });
                                    }
                                }
                            });
                        }
                    }
                    if !sealed && !handled_by_ref {
                        match proto {
                            Some(proto) => {
                                // The download runs as its own task: a
                                // transfer takes as long as the network
                                // takes, and the dispatch loop (Shutdown
                                // included) must not wait behind it. The
                                // outcome arrives as the same MediaSaved
                                // / Error events as before.
                                let client = client.clone();
                                let events = events.clone();
                                let targets = retry_for_commands.clone();
                                let dir = config.data_dir.join("downloads");
                                // The stem is the naming contract the
                                // app's deletion paths match downloads
                                // by (see `downloaded_media_stem`).
                                let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                                tokio::spawn(async move {
                                    let saved = download_proto(&client, &proto, &dir, &stem).await;
                                    // One media-retry recovery on
                                    // failure, same as the display
                                    // fetches: an expired CDN object
                                    // is re-uploaded by the author's
                                    // device and saved under the same
                                    // file name.
                                    let saved = match saved {
                                        Ok(path) => Ok(path),
                                        Err(message) => {
                                            let fields = super::util::media_fields_of(&proto);
                                            match fields {
                                                Some(fields) => {
                                                    let ext = match fields.media_type {
                                                        whatsapp_rust::download::MediaType::Image => {
                                                            "jpg"
                                                        }
                                                        whatsapp_rust::download::MediaType::Video => {
                                                            "mp4"
                                                        }
                                                        whatsapp_rust::download::MediaType::Audio => {
                                                            "ogg"
                                                        }
                                                        whatsapp_rust::download::MediaType::Sticker => {
                                                            "webp"
                                                        }
                                                        _ => "bin",
                                                    };
                                                    retry_download_file(
                                                        &client,
                                                        &events,
                                                        &targets,
                                                        &chat_jid,
                                                        &message_id,
                                                        &fields,
                                                        &dir,
                                                        &stem,
                                                        ext,
                                                    )
                                                    .await
                                                    .ok_or(message)
                                                }
                                                None => Err(message),
                                            }
                                        }
                                    };
                                    match saved {
                                        Ok(path) => events.emit(BackendEvent::MediaSaved {
                                            chat_jid,
                                            message_id,
                                            path: path.to_string_lossy().into_owned(),
                                        }),
                                        Err(e) => {
                                            events.emit(BackendEvent::Error { message: e });
                                        }
                                    }
                                });
                            }
                            None => events.emit(BackendEvent::Error {
                                message: "That media is not available: it was received \
                                              before this session and has no stored \
                                              download reference."
                                    .to_owned(),
                            }),
                        }
                    }
                }
                BackendCommand::FetchPhoto { chat_jid, message_id, photo_ref } => {
                    // Display fetch, in memory only (see the
                    // command's docs). Resolution order: the
                    // session's protocol payload first (it is the
                    // message as received, wrappers and all), then
                    // the archived reference the caller archived
                    // with the message. Like the download, the
                    // transfer runs as its own task so the dispatch
                    // loop never waits behind the network.
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    let client = client.clone();
                    let events = events.clone();
                    let targets = retry_for_commands.clone();
                    tokio::spawn(async move {
                        // View-once content is never served on a
                        // linked device (see
                        // VIEW_ONCE_UNAVAILABLE): the refusal
                        // replaces the fetch and its media-retry
                        // recovery alike, because the retry would
                        // re-request the sealed bytes from the
                        // author's device.
                        let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                        let fetched = if sealed {
                            Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                        } else {
                            let fetched = match (&proto, &photo_ref) {
                                (Some(proto), _) => fetch_photo_bytes(&client, proto).await,
                                (None, Some(reference)) => {
                                    fetch_photo_by_ref(&client, reference).await
                                }
                                (None, None) => {
                                    Err("That photo is not available: it was received \
                                                     before this session and has no stored \
                                                     download reference."
                                        .to_owned())
                                }
                            };
                            // A failed download gets one media-retry
                            // recovery: WhatsApp media objects expire
                            // from the CDN, history photos above all,
                            // and the author's device can re-upload.
                            match fetched {
                                Ok(bytes) => Ok(bytes),
                                Err(message) => {
                                    let fields = proto
                                        .as_ref()
                                        .and_then(|p| super::util::media_fields_of(p))
                                        .or_else(|| {
                                            photo_ref.as_ref().map(super::util::photo_fields)
                                        });
                                    match fields {
                                        Some(fields) => retry_fetch_bytes(
                                            &client,
                                            &events,
                                            &targets,
                                            &chat_jid,
                                            &message_id,
                                            &fields,
                                        )
                                        .await
                                        .ok_or(message),
                                        None => Err(message),
                                    }
                                }
                            }
                        };
                        match fetched {
                            Ok(bytes) => events.emit(BackendEvent::PhotoBytes {
                                chat_jid,
                                message_id,
                                bytes,
                            }),
                            Err(message) => events.emit(BackendEvent::PhotoFetchFailed {
                                chat_jid,
                                message_id,
                                message,
                            }),
                        }
                    });
                }
                BackendCommand::FetchVoice { chat_jid, message_id, voice_ref } => {
                    // Playback fetch, in memory only (see the
                    // command's docs). Resolution order mirrors
                    // FetchPhoto: the session's protocol payload
                    // first, then the archived reference. The
                    // transfer runs as its own task so the dispatch
                    // loop never waits behind the network.
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    let client = client.clone();
                    let events = events.clone();
                    let targets = retry_for_commands.clone();
                    tokio::spawn(async move {
                        // View-once content is never served on a
                        // linked device (see
                        // VIEW_ONCE_UNAVAILABLE): the refusal
                        // replaces the fetch and its media-retry
                        // recovery alike.
                        let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                        let fetched = if sealed {
                            Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                        } else {
                            let fetched = match (&proto, &voice_ref) {
                                (Some(proto), _) => fetch_voice_bytes(&client, proto).await,
                                (None, Some(reference)) => {
                                    fetch_voice_by_ref(&client, reference).await
                                }
                                (None, None) => {
                                    Err("That voice note is not available: it was received \
                                                     before this session and has no stored \
                                                     download reference."
                                        .to_owned())
                                }
                            };
                            // One media-retry recovery on failure,
                            // same as FetchPhoto.
                            match fetched {
                                Ok(bytes) => Ok(bytes),
                                Err(message) => {
                                    let fields = proto
                                        .as_ref()
                                        .and_then(|p| super::util::media_fields_of(p))
                                        .or_else(|| {
                                            voice_ref.as_ref().map(super::util::voice_fields)
                                        });
                                    match fields {
                                        Some(fields) => retry_fetch_bytes(
                                            &client,
                                            &events,
                                            &targets,
                                            &chat_jid,
                                            &message_id,
                                            &fields,
                                        )
                                        .await
                                        .ok_or(message),
                                        None => Err(message),
                                    }
                                }
                            }
                        };
                        match fetched {
                            Ok(bytes) => events.emit(BackendEvent::VoiceBytes {
                                chat_jid,
                                message_id,
                                bytes,
                            }),
                            Err(message) => events.emit(BackendEvent::VoiceFetchFailed {
                                chat_jid,
                                message_id,
                                message,
                            }),
                        }
                    });
                }
                BackendCommand::FetchVideo { chat_jid, message_id, video_ref, view_once } => {
                    // Playback fetch (see the command's docs).
                    // Resolution order mirrors FetchPhoto: the
                    // session's protocol payload first, then the
                    // archived reference, streaming into the video
                    // cache folder. The transfer runs as its own
                    // task so the dispatch loop never waits behind
                    // the network. View-once videos are refused
                    // before any of that: whether the caller
                    // states the flag or the cached payload
                    // carries it, no byte of view-once content
                    // moves on a linked device, in memory or into
                    // the cache folder alike (see
                    // VIEW_ONCE_UNAVAILABLE).
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    let sealed = view_once || proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                    if sealed {
                        events.emit(BackendEvent::VideoFetchFailed {
                            chat_jid,
                            message_id,
                            message: VIEW_ONCE_UNAVAILABLE.to_owned(),
                        });
                    } else {
                        let client = client.clone();
                        let events = events.clone();
                        let targets = retry_for_commands.clone();
                        let dir = config.data_dir.join("video-cache");
                        // The stem follows the same naming contract
                        // as media downloads (see FetchPhoto's sibling
                        // DownloadMedia arm), so the app's bookkeeping
                        // can name the cached file without a second
                        // scheme.
                        let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                        tokio::spawn(async move {
                            let fetched = match (&proto, &video_ref) {
                                (Some(proto), _) => {
                                    fetch_video_to_file(&client, proto, &dir, &stem).await
                                }
                                (None, Some(reference)) => {
                                    fetch_video_file_by_ref(&client, reference, &dir, &stem).await
                                }
                                (None, None) => {
                                    Err("That video is not available: it was received \
                                                     before this session and has no stored \
                                                     download reference."
                                        .to_owned())
                                }
                            };
                            // One media-retry recovery on failure,
                            // same as FetchPhoto, streaming into
                            // the same cache file name.
                            let fetched = match fetched {
                                Ok(path) => Ok(path),
                                Err(message) => {
                                    let fields = proto
                                        .as_ref()
                                        .and_then(|p| super::util::media_fields_of(p))
                                        .or_else(|| {
                                            video_ref.as_ref().map(super::util::video_fields)
                                        });
                                    match fields {
                                        Some(fields) => retry_download_file(
                                            &client,
                                            &events,
                                            &targets,
                                            &chat_jid,
                                            &message_id,
                                            &fields,
                                            &dir,
                                            &stem,
                                            "mp4",
                                        )
                                        .await
                                        .ok_or(message),
                                        None => Err(message),
                                    }
                                }
                            };
                            match fetched {
                                Ok(path) => {
                                    // The cache is a bounded
                                    // working set: landing a new
                                    // video evicts the oldest
                                    // ones past the cap.
                                    crate::evict_video_cache(
                                        &dir,
                                        crate::VIDEO_CACHE_CAP_BYTES,
                                        &path,
                                    );
                                    events.emit(BackendEvent::VideoReady {
                                        chat_jid,
                                        message_id,
                                        path: path.to_string_lossy().into_owned(),
                                    });
                                }
                                Err(message) => events.emit(BackendEvent::VideoFetchFailed {
                                    chat_jid,
                                    message_id,
                                    message,
                                }),
                            }
                        });
                    }
                }
                BackendCommand::FetchVideoPoster { chat_jid, message_id, poster_ref } => {
                    // Display fetch, in memory only, mirroring
                    // FetchPhoto: the session's protocol payload
                    // first, then the archived reference. Unlike
                    // the media fetches there is no media-retry
                    // recovery: the re-upload flow is addressed
                    // by the message's own media key and answers
                    // for the media object, and the poster is a
                    // separate object whose digest pair would
                    // reject the video's bytes anyway, so a retry
                    // could only spend a request to stand still.
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        let fetched = match (&proto, &poster_ref) {
                            // A view-once video's poster is a
                            // frame of the sealed content: never
                            // served on a linked device (see
                            // VIEW_ONCE_UNAVAILABLE).
                            _ if proto.as_ref().is_some_and(|p| proto_is_view_once(p)) => {
                                Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                            }
                            (Some(proto), _) => {
                                super::util::fetch_poster_bytes(&client, proto).await
                            }
                            (None, Some(reference)) => {
                                super::util::fetch_poster_by_ref(&client, reference).await
                            }
                            (None, None) => Err("That video's poster is not available: it was \
                                                 received before this session and has no stored \
                                                 poster reference."
                                .to_owned()),
                        };
                        match fetched {
                            Ok(bytes) => events.emit(BackendEvent::VideoPosterBytes {
                                chat_jid,
                                message_id,
                                bytes,
                            }),
                            Err(message) => events.emit(BackendEvent::VideoPosterFetchFailed {
                                chat_jid,
                                message_id,
                                message,
                            }),
                        }
                    });
                }
                BackendCommand::FetchSticker { chat_jid, message_id, sticker_ref } => {
                    // Display fetch, in memory only, mirroring
                    // FetchPhoto: the session's protocol payload
                    // first, then the archived reference, with
                    // one media-retry recovery on failure.
                    let proto = lock_cache(&proto_cache)
                        .0
                        .get(&(chat_jid.clone(), message_id.clone()))
                        .cloned();
                    let client = client.clone();
                    let events = events.clone();
                    let targets = retry_for_commands.clone();
                    tokio::spawn(async move {
                        // A view-once sticker's bytes are sealed
                        // content: never served on a linked
                        // device, and the media-retry recovery
                        // below must not re-request them either
                        // (see VIEW_ONCE_UNAVAILABLE).
                        let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                        let fetched = match (&proto, &sticker_ref) {
                            _ if sealed => Err(String::new()),
                            (Some(proto), _) => {
                                super::util::fetch_sticker_bytes(&client, proto).await
                            }
                            (None, Some(reference)) => {
                                super::util::fetch_sticker_by_ref(&client, reference).await
                            }
                            (None, None) => Err("That sticker is not available: it was received \
                                                 before this session and has no stored \
                                                 download reference."
                                .to_owned()),
                        };
                        let fetched = match fetched {
                            Ok(bytes) => Ok(bytes),
                            Err(message) if sealed => Err(message),
                            Err(message) => {
                                let fields = proto
                                    .as_ref()
                                    .and_then(|p| super::util::media_fields_of(p))
                                    .or_else(|| {
                                        sticker_ref.as_ref().map(super::util::sticker_fields)
                                    });
                                match fields {
                                    Some(fields) => retry_fetch_bytes(
                                        &client,
                                        &events,
                                        &targets,
                                        &chat_jid,
                                        &message_id,
                                        &fields,
                                    )
                                    .await
                                    .ok_or(message),
                                    None => Err(message),
                                }
                            }
                        };
                        match fetched {
                            Ok(bytes) => events.emit(BackendEvent::StickerBytes {
                                chat_jid,
                                message_id,
                                bytes,
                            }),
                            Err(_) => events
                                .emit(BackendEvent::StickerFetchFailed { chat_jid, message_id }),
                        }
                    });
                }
                BackendCommand::FetchStickerByRef { filehash, sticker_ref } => {
                    // By-reference display fetch for the
                    // picker's synced stickers: the archived
                    // reference is the complete download
                    // material, so the fetch is the plain CDN
                    // download. The media-retry recovery does
                    // not apply here: it re-requests an upload
                    // for a message, and this command names no
                    // message.
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        match super::util::fetch_sticker_by_ref(&client, &sticker_ref).await {
                            Ok(bytes) => {
                                events.emit(BackendEvent::StickerRefBytes { filehash, bytes });
                            }
                            Err(_) => {
                                events.emit(BackendEvent::StickerRefFetchFailed { filehash });
                            }
                        }
                    });
                }
                BackendCommand::FetchAvatar { jid, community } => {
                    // Profile picture lookup (see the command's
                    // docs). Runs as its own task: the lookup and
                    // the CDN download take network time, and the
                    // dispatch loop must not wait behind them.
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        use super::profile::AvatarOutcome;
                        match super::profile::fetch_avatar(&client, &jid, community).await {
                            AvatarOutcome::Bytes { picture_id, bytes } => {
                                events.emit(BackendEvent::AvatarBytes { jid, picture_id, bytes });
                            }
                            AvatarOutcome::Missing => {
                                events.emit(BackendEvent::AvatarMissing { jid });
                            }
                            AvatarOutcome::Unavailable => {
                                events.emit(BackendEvent::AvatarUnavailable { jid });
                            }
                        }
                    });
                }
                BackendCommand::FetchVerifiedName { jid } => {
                    // Verified-name lookup (see the command's
                    // docs). Runs as its own task like the avatar
                    // lookup; a transport failure emits nothing,
                    // so the app's ask stays retryable.
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        let parsed = jid.parse::<Jid>();
                        let answer = match &parsed {
                            Ok(parsed_jid) => {
                                super::profile::fetch_verified_name(&client, parsed_jid).await
                            }
                            Err(_) => Some(None),
                        };
                        if let Some(name) = answer {
                            events.emit(BackendEvent::VerifiedNameResult { jid, name });
                        }
                    });
                }
                BackendCommand::ResolveTitles { jids } => {
                    heal_titles_with_retry(
                        client.clone(),
                        events.clone(),
                        jids,
                        identities_commands.clone(),
                    );
                }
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
                            let request_id = client.generate_message_id();
                            let session_id = request_id.as_str().to_owned();
                            pending_history_commands
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .insert(session_id.clone(), chat_jid.clone());
                            let client = client.clone();
                            let events = events.clone();
                            let pending = pending_history_commands.clone();
                            tokio::spawn(async move {
                                let sent = client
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
                                    events.emit(BackendEvent::HistoryFetchFailed {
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
                                    events.emit(BackendEvent::HistoryFetchFailed {
                                        chat_jid,
                                        message: "The phone did not answer the request \
                                                  for older messages."
                                            .to_owned(),
                                    });
                                }
                            });
                        }
                        Err(e) => events.emit(BackendEvent::HistoryFetchFailed {
                            chat_jid,
                            message: format!("Invalid chat address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetGroupPicture { chat_jid, image } => {
                    // Group picture write (see the command's
                    // docs). Runs as its own task like the other
                    // picture operations.
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        match super::profile::set_group_picture(&client, &chat_jid, image).await {
                            Ok(()) => {
                                events.emit(BackendEvent::GroupPictureChanged { chat_jid });
                            }
                            Err(message) => {
                                events.emit(BackendEvent::GroupPictureFailed { chat_jid, message });
                            }
                        }
                    });
                }
                BackendCommand::LookupContact { phone } => {
                    // Number lookup (see the command's docs).
                    // Runs as its own task: the usync round trip
                    // takes network time.
                    let client = client.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        use super::profile::ContactOutcome;
                        match crate::phone_digits(&phone) {
                            None => events.emit(BackendEvent::ContactLookupFailed {
                                phone,
                                message: "That does not look like a phone number: \
                                          use the full international format, digits only."
                                    .to_owned(),
                            }),
                            Some(digits) => {
                                match super::profile::lookup_contact(&client, &digits).await {
                                    ContactOutcome::Resolved { chat, alt_jid } => {
                                        events
                                            .emit(BackendEvent::ContactResolved { chat, alt_jid });
                                    }
                                    ContactOutcome::NotFound => {
                                        events.emit(BackendEvent::ContactNotFound { phone });
                                    }
                                    ContactOutcome::Failed(message) => {
                                        events.emit(BackendEvent::ContactLookupFailed {
                                            phone,
                                            message,
                                        });
                                    }
                                }
                            }
                        }
                    });
                }
                BackendCommand::SaveContact {
                    phone,
                    full_name,
                    first_name,
                    save_on_primary,
                    request_id,
                } => {
                    // Contact save (see the command's docs): the
                    // command joins the ordered save queue (see
                    // its setup above), whose single drain task
                    // runs the app-state round trip and emits
                    // the outcome.
                    let _ =
                        save_tx.send((phone, full_name, first_name, save_on_primary, request_id));
                }
                BackendCommand::SetPrivacy { category, value } => {
                    use whatsapp_rust::privacy_settings::{PrivacyCategory, PrivacyValue};
                    let (category_name, value_name) = (category.clone(), value.clone());
                    let category = match category.as_str() {
                        "last" => Some(PrivacyCategory::Last),
                        "online" => Some(PrivacyCategory::Online),
                        "profile" => Some(PrivacyCategory::Profile),
                        "status" => Some(PrivacyCategory::Status),
                        "groupadd" => Some(PrivacyCategory::GroupAdd),
                        "readreceipts" => Some(PrivacyCategory::ReadReceipts),
                        "calladd" => Some(PrivacyCategory::CallAdd),
                        "messages" => Some(PrivacyCategory::Messages),
                        "defense" => Some(PrivacyCategory::DefenseMode),
                        _ => None,
                    };
                    let value = match value.as_str() {
                        "all" => Some(PrivacyValue::All),
                        "contacts" => Some(PrivacyValue::Contacts),
                        "none" => Some(PrivacyValue::None),
                        "contact_blacklist" => Some(PrivacyValue::ContactBlacklist),
                        "match_last_seen" => Some(PrivacyValue::MatchLastSeen),
                        "known" => Some(PrivacyValue::Known),
                        "off" => Some(PrivacyValue::Off),
                        "on_standard" => Some(PrivacyValue::OnStandard),
                        _ => None,
                    };
                    // The pair is validated here, at the boundary,
                    // before anything is sent. The library only
                    // debug-asserts that a value fits its category,
                    // so an invalid pair (e.g. `contacts` for
                    // `online`, which accepts only `all` and
                    // `match_last_seen`) would otherwise go out and
                    // fail at the server. And `contact_blacklist`,
                    // though a valid value for its categories,
                    // names a per-contact exception list this
                    // command cannot carry: sending it bare would
                    // discard the list the phone configured.
                    let refusal = match (&category, &value) {
                        (Some(_), Some(PrivacyValue::ContactBlacklist)) => Some(
                            "Privacy change failed: an exception list cannot be set without its contacts."
                                .to_owned(),
                        ),
                        (Some(c), Some(v)) if !c.is_valid_value(v) => Some(format!(
                            "Privacy change failed: {category_name} does not accept {value_name}."
                        )),
                        _ => None,
                    };
                    match refusal {
                        Some(message) => events.emit(BackendEvent::Error { message }),
                        None => match (category, value) {
                            (Some(c), Some(v)) => match client.set_privacy_setting(c, v).await {
                                Ok(_) => {
                                    if let Ok(resp) = client.fetch_privacy_settings().await {
                                        events.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                                    }
                                }
                                Err(e) => {
                                    events.emit(BackendEvent::Error {
                                        message: format!(
                                            "Privacy change failed: {}",
                                            error_words(&e)
                                        ),
                                    });
                                    // Re-assert the account's actual
                                    // settings after the failure: the
                                    // app applies privacy changes
                                    // optimistically, and this fetch is
                                    // what reconciles its state with
                                    // the value the server kept.
                                    if let Ok(resp) = client.fetch_privacy_settings().await {
                                        events.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                                    }
                                }
                            },
                            _ => events.emit(BackendEvent::Error {
                                message: "Unknown privacy category or value.".to_owned(),
                            }),
                        },
                    }
                }
                BackendCommand::SetPrivacyExceptions { category, jids } => {
                    use whatsapp_rust::privacy_settings::{
                        DisallowedListAction, DisallowedListUpdate, PrivacyCategory,
                    };
                    let parsed = match category.as_str() {
                        "last" => Some(PrivacyCategory::Last),
                        "profile" => Some(PrivacyCategory::Profile),
                        "status" => Some(PrivacyCategory::Status),
                        "groupadd" => Some(PrivacyCategory::GroupAdd),
                        _ => None,
                    };
                    match parsed {
                        None => events.emit(BackendEvent::Error {
                            message: format!(
                                "Privacy change failed: {category} does not take an exception list."
                            ),
                        }),
                        Some(parsed_category) => {
                            // The update is a delta against the
                            // list this session last set: adds for
                            // the new names, removes for the ones
                            // that left, under the dhash the last
                            // set returned.
                            let (dhash, known) =
                                privacy_exception_state.get(&category).cloned().unwrap_or_default();
                            let mut desired: Vec<String> = Vec::new();
                            for jid in &jids {
                                if !desired.contains(jid) {
                                    desired.push(jid.clone());
                                }
                            }
                            let mut users = Vec::new();
                            let mut unaddressable: Option<String> = None;
                            for jid in desired.iter().filter(|j| !known.contains(j)) {
                                match disallowed_entry(&client, jid, DisallowedListAction::Add)
                                    .await
                                {
                                    Some(entry) => users.push(entry),
                                    None => unaddressable = Some(jid.clone()),
                                }
                            }
                            if unaddressable.is_none() {
                                for jid in known.iter().filter(|j| !desired.contains(j)) {
                                    match disallowed_entry(
                                        &client,
                                        jid,
                                        DisallowedListAction::Remove,
                                    )
                                    .await
                                    {
                                        Some(entry) => users.push(entry),
                                        None => unaddressable = Some(jid.clone()),
                                    }
                                }
                            }
                            match unaddressable {
                                Some(jid) => events.emit(BackendEvent::Error {
                                    message: format!(
                                        "Privacy change failed: no LID address is known for {jid} yet."
                                    ),
                                }),
                                None => {
                                    let update =
                                        DisallowedListUpdate { dhash, users };
                                    match client
                                        .set_privacy_disallowed_list(parsed_category, update)
                                        .await
                                    {
                                        Ok(resp) => {
                                            privacy_exception_state.insert(
                                                category.clone(),
                                                (resp.dhash.unwrap_or_default(), desired),
                                            );
                                            if let Ok(resp) =
                                                client.fetch_privacy_settings().await
                                            {
                                                events.emit(BackendEvent::PrivacyState(
                                                    privacy_map(&resp),
                                                ));
                                            }
                                        }
                                        Err(e) => {
                                            events.emit(BackendEvent::Error {
                                                message: format!(
                                                    "Privacy change failed: {}",
                                                    error_words(&e)
                                                ),
                                            });
                                            if let Ok(resp) =
                                                client.fetch_privacy_settings().await
                                            {
                                                events.emit(BackendEvent::PrivacyState(
                                                    privacy_map(&resp),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                BackendCommand::FetchOwnProfile => {
                    // Answered by a fresh read-back on the profile
                    // fetch slot, so a fetch already in flight from
                    // the connect is replaced rather than doubled.
                    let sink_profile = events.clone();
                    let client_profile = client.clone();
                    spawn_latest(&own_profile_fetch, async move {
                        let profile = super::profile::fetch_own_profile(&client_profile).await;
                        sink_profile.emit(BackendEvent::OwnProfile(profile));
                    });
                }
                BackendCommand::UpdateOwnProfile { name, about, photo } => {
                    // Applied inline, like SetPrivacy: one save is
                    // one outcome. Either way the profile is read
                    // back afterwards, so the editor reconciles
                    // with the state the server actually kept; a
                    // failure is reported first, in user words.
                    match super::profile::update_own_profile(&client, name, about, photo).await {
                        Ok(()) => {}
                        Err(message) => {
                            events.emit(BackendEvent::OwnProfileSaveFailed { message });
                        }
                    }
                    let profile = super::profile::fetch_own_profile(&client).await;
                    events.emit(BackendEvent::OwnProfile(profile));
                }
                BackendCommand::FetchBusinessProfile { chat_jid } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            match super::business::fetch_business_profile(&client, &jid).await {
                                Ok(profile) => events.emit(BackendEvent::BusinessProfileFetched {
                                    chat_jid,
                                    profile,
                                }),
                                Err(message) => {
                                    events.emit(BackendEvent::BusinessProfileFetchFailed {
                                        chat_jid,
                                        message,
                                    })
                                }
                            }
                        }
                        Err(e) => events.emit(BackendEvent::BusinessProfileFetchFailed {
                            chat_jid,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::FetchContactAbout { chat_jid } => {
                    let about = super::profile::fetch_contact_about(&client, &chat_jid).await;
                    events.emit(BackendEvent::ContactAbout { chat_jid, about });
                }
                BackendCommand::FetchCatalog { chat_jid, after } => match chat_jid.parse::<Jid>() {
                    Ok(jid) => match super::business::fetch_catalog(&client, &jid, after).await {
                        Ok((products, after_cursor)) => events.emit(BackendEvent::CatalogFetched {
                            chat_jid,
                            products,
                            after_cursor,
                        }),
                        Err(message) => {
                            events.emit(BackendEvent::CatalogFetchFailed { chat_jid, message })
                        }
                    },
                    Err(e) => events.emit(BackendEvent::CatalogFetchFailed {
                        chat_jid,
                        message: format!("Invalid address: {}", error_words(&e)),
                    }),
                },
                BackendCommand::FetchCollections { chat_jid } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => match super::business::fetch_collections(&client, &jid).await {
                            Ok(collections) => events
                                .emit(BackendEvent::CollectionsFetched { chat_jid, collections }),
                            Err(message) => events
                                .emit(BackendEvent::CollectionsFetchFailed { chat_jid, message }),
                        },
                        Err(e) => events.emit(BackendEvent::CollectionsFetchFailed {
                            chat_jid,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::FetchProductImage { url } => {
                    // A hosted image download, on a blocking
                    // thread like the profile picture download.
                    let sink_image = events.clone();
                    tokio::task::spawn_blocking(move || {
                        match super::business::download_product_image(&url) {
                            Some(bytes) => {
                                sink_image.emit(BackendEvent::ProductImageBytes { url, bytes })
                            }
                            None => sink_image.emit(BackendEvent::ProductImageFetchFailed { url }),
                        }
                    });
                }
                BackendCommand::FetchOrderDetails { chat_jid, order_id, token } => {
                    match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            match super::business::fetch_order(&client, &jid, &order_id, &token)
                                .await
                            {
                                Ok(order) => events.emit(BackendEvent::OrderDetailsFetched {
                                    chat_jid,
                                    order_id,
                                    order,
                                }),
                                Err(message) => {
                                    events.emit(BackendEvent::OrderDetailsFetchFailed {
                                        chat_jid,
                                        order_id,
                                        message,
                                    })
                                }
                            }
                        }
                        Err(e) => events.emit(BackendEvent::OrderDetailsFetchFailed {
                            chat_jid,
                            order_id,
                            message: format!("Invalid address: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::FetchOwnBusinessProfile => {
                    // The account's own JID, phone form first:
                    // the business profile query addresses the
                    // account the same way it addresses any
                    // business.
                    match client.pn().or_else(|| client.lid()) {
                        Some(jid) => {
                            match super::business::fetch_business_profile(&client, &jid).await {
                                Ok(profile) => {
                                    events.emit(BackendEvent::OwnBusinessProfileFetched { profile })
                                }
                                Err(message) => events
                                    .emit(BackendEvent::OwnBusinessProfileFetchFailed { message }),
                            }
                        }
                        None => events.emit(BackendEvent::OwnBusinessProfileFetchFailed {
                            message: "The account address is not known yet.".to_owned(),
                        }),
                    }
                }
                BackendCommand::UpdateOwnBusinessProfile { update } => {
                    match super::business::update_own_business_profile(&client, &update).await {
                        Ok(()) => events.emit(BackendEvent::OwnBusinessProfileSaved),
                        Err(message) => {
                            events.emit(BackendEvent::OwnBusinessProfileSaveFailed { message })
                        }
                    }
                }
                BackendCommand::SaveLabel { label_id, name, color } => {
                    if let Err(e) = client.labels().create_label(&label_id, &name, color).await {
                        events.emit(BackendEvent::LabelActionFailed {
                            action: crate::LabelAction::Save { label_id, name, color },
                            message: format!("Label change failed: {}", error_words(&e)),
                        });
                    }
                }
                BackendCommand::DeleteLabel { label_id } => {
                    match client.labels().delete_label(&label_id).await {
                        Ok(()) => events.emit(BackendEvent::LabelDeleted { label_id }),
                        Err(e) => events.emit(BackendEvent::LabelDeleteFailed {
                            label_id,
                            message: format!("Deleting the label failed: {}", error_words(&e)),
                        }),
                    }
                }
                BackendCommand::SetChatLabel { label_id, chat_jid, labeled } => {
                    let result = match chat_jid.parse::<Jid>() {
                        Ok(jid) => {
                            if labeled {
                                client.labels().add_chat_label(&label_id, &jid).await
                            } else {
                                client.labels().remove_chat_label(&label_id, &jid).await
                            }
                        }
                        Err(e) => Err(whatsapp_rust::AppStateError::InvalidRequest(format!(
                            "invalid chat address: {}",
                            error_words(&e)
                        ))),
                    };
                    if let Err(e) = result {
                        events.emit(BackendEvent::LabelActionFailed {
                            action: crate::LabelAction::SetChat { label_id, chat_jid, labeled },
                            message: format!("Label change failed: {}", error_words(&e)),
                        });
                    }
                }
                BackendCommand::SetMessageLabel { label_id, chat_jid, message_id, labeled } => {
                    let parsed = chat_jid
                        .parse::<Jid>()
                        .map_err(|e| {
                            whatsapp_rust::AppStateError::InvalidRequest(format!(
                                "invalid chat address: {}",
                                error_words(&e)
                            ))
                        })
                        .and_then(|jid| {
                            whatsapp_rust::MessageId::new(&message_id)
                                .map(|mid| (jid, mid))
                                .map_err(|_| {
                                    whatsapp_rust::AppStateError::InvalidRequest(
                                        "invalid message id".to_owned(),
                                    )
                                })
                        });
                    let result = match parsed {
                        Ok((jid, mid)) => {
                            if labeled {
                                client.labels().add_message_label(&label_id, &jid, &mid).await
                            } else {
                                client.labels().remove_message_label(&label_id, &jid, &mid).await
                            }
                        }
                        Err(e) => Err(e),
                    };
                    if let Err(e) = result {
                        events.emit(BackendEvent::LabelActionFailed {
                            action: crate::LabelAction::SetMessage {
                                label_id,
                                chat_jid,
                                message_id,
                                labeled,
                            },
                            message: format!("Label change failed: {}", error_words(&e)),
                        });
                    }
                }
                BackendCommand::SaveQuickReply { id, shortcut, message, keywords, count } => {
                    if let Err(e) = client
                        .quick_replies()
                        .set_quick_reply(&id, &shortcut, &message, keywords, count)
                        .await
                    {
                        events.emit(BackendEvent::QuickReplyFailed {
                            id,
                            message: format!("Quick reply change failed: {}", error_words(&e)),
                        });
                    }
                }
                BackendCommand::DeleteQuickReply { id } => {
                    match client.quick_replies().delete_quick_reply(&id).await {
                        Ok(()) => events.emit(BackendEvent::QuickReplyDeleted { id }),
                        Err(e) => events.emit(BackendEvent::QuickReplyDeleteFailed {
                            id,
                            message: format!(
                                "Deleting the quick reply failed: {}",
                                error_words(&e)
                            ),
                        }),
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
                    let report = client.logout().await;
                    // This device is unlinked from this side,
                    // whatever the server answered (an offline
                    // logout is reported below, but the user's
                    // intent and the local teardown stand): the
                    // caller wipes the account directory once the
                    // session has fully ended.
                    logged_out.store(true, std::sync::atomic::Ordering::SeqCst);
                    if let Some(problem) = logout_problem(&report.deregistration) {
                        events.emit(BackendEvent::Error { message: problem });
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
            }
        };
        match await_handler(handler, &mut cmd_rx, &mut pending, &mut run_handle).await {
            HandlerEnd::Finished => {}
            HandlerEnd::Shutdown => break 'dispatch,
            HandlerEnd::RunEnded(outcome) => {
                run_outcome = Some(outcome);
                break 'dispatch;
            }
        }
    }

    // The session is over: close the per-chat send queues and
    // fail every send that never executed, so no echo is left
    // restoring as Sending with nothing to reconcile it. Sends
    // a live drain already popped are that drain's to settle:
    // it either finishes the one in flight or, seeing the
    // closed flag before its next execution, fails what it
    // still holds (see the drain loop and `take_chat`).
    let stranded_sends =
        send_queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_and_take_all();
    fail_queued_sends(&events, stranded_sends);

    // A privacy fetch still in flight belongs to this session: stop
    // it so it cannot emit PrivacyState after the session has ended.
    // (The runtime drop at the end of `Backend::run` would abort it
    // anyway; doing it here keeps the guarantee local.)
    abort_latest(&privacy_fetch);
    // Same for a blocklist fetch: it must not land after the
    // session it was fetched for has ended.
    abort_latest(&blocklist_fetch);
    // Same for an own-profile fetch.
    abort_latest(&own_profile_fetch);

    match run_outcome {
        Some(outcome) => {
            tracing::info!("session run ended: {outcome:?}");
        }
        None => {
            // The UI asked to stop while the bot was still running. Shut
            // it down gracefully so the library flushes the device
            // snapshot, buffered receipts and message secrets instead of
            // dropping them the way an abort would. The flush talks to
            // the network, so it gets a budget (SHUTDOWN_FLUSH_TIMEOUT):
            // on a dead connection the session ends anyway once the
            // budget expires, and whatever the flush could not deliver
            // is the same state an abrupt exit would have lost.
            match tokio::time::timeout(SHUTDOWN_FLUSH_TIMEOUT, run_handle.shutdown()).await {
                Ok(report) => {
                    if let Err(e) = &report.shutdown.device {
                        tracing::warn!("flushing the session snapshot on shutdown failed: {e}");
                    }
                    if report.shutdown.message_secrets.failed_batches > 0 {
                        tracing::warn!(
                            "flushing message secrets on shutdown failed for {} batches",
                            report.shutdown.message_secrets.failed_batches
                        );
                    }
                    tracing::info!("session shut down: {:?}", report.run);
                }
                Err(_) => {
                    tracing::warn!(
                        "the shutdown flush did not finish within {} seconds; \
                         ending the session anyway",
                        SHUTDOWN_FLUSH_TIMEOUT.as_secs()
                    );
                }
            }
        }
    }
    // Reaching here means the run ended on purpose: the UI sent
    // Shutdown, the command channel closed, or the bot run loop
    // ended on its own (logout, a stopped connection). All are
    // clean exits the supervisor must not restart.
    Ok(())
}

/// Removes a logged-out account's session directory.
///
/// A logout unlinks the device, but unlinking is protocol-level:
/// without this, the encrypted session store (the device
/// identity keys and protocol state) would sit in
/// `accounts/<id>/` forever, an identity a later local attacker
/// or a copied directory could still pick up. The chat
/// archive is a separate, deliberate local store
/// at the data-dir root and is NOT removed: logging out ends
/// the link, it does not erase the user's saved chats, which
/// stay readable (and deletable) as a local archive.
///
/// The caller runs this only after the session has fully ended
/// (the runtime is down, the store's connections are closed),
/// so nothing can recreate the directory behind the removal.
/// Best-effort: a missing directory is success, and any other
/// failure is logged and left for a future logout to retry.
pub(super) fn remove_account_dir_after_logout(account_dir: &std::path::Path) {
    match std::fs::remove_dir_all(account_dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            tracing::warn!(
                "removing the logged-out account folder {} failed: {e}",
                account_dir.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    fn run_test(future: impl std::future::Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime builds")
            .block_on(future);
    }

    /// The post-logout wipe: the account's
    /// session directory, device identity included, is removed,
    /// and the chat archive at the data-dir root, a separate
    /// local store the logout does not own, is untouched.
    #[test]
    fn logout_wipe_removes_the_session_dir_and_keeps_the_archive() {
        let root =
            std::env::temp_dir().join(format!("zaprust-logout-wipe-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let account = root.join("accounts").join("default");
        std::fs::create_dir_all(&account).expect("account dir");
        std::fs::write(account.join("session.db"), b"device identity").expect("session store");
        std::fs::write(root.join("archive.db"), b"chat archive").expect("archive");
        remove_account_dir_after_logout(&account);
        assert!(!account.exists(), "the session directory is gone after logout");
        assert_eq!(
            std::fs::read(root.join("archive.db")).expect("archive survives"),
            b"chat archive",
            "the archive is a separate store and stays"
        );
        // A second wipe over a missing directory is not an error.
        remove_account_dir_after_logout(&account);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A server-confirmed logout is the clean case: nothing to
    /// tell the user.
    #[test]
    fn confirmed_logout_reports_no_problem() {
        use whatsapp_rust::DeregistrationOutcome;
        assert!(logout_problem(&DeregistrationOutcome::Confirmed).is_none());
    }

    /// The broadcast-list refusal keys on the address alone:
    /// every `@broadcast` address except the status feed is a
    /// broadcast list, and ordinary chats never match.
    #[test]
    fn broadcast_list_addresses_are_recognized() {
        assert!(is_broadcast_list("12345@broadcast"));
        assert!(!is_broadcast_list("status@broadcast"));
        assert!(!is_broadcast_list("12345@s.whatsapp.net"));
        assert!(!is_broadcast_list("120363123456789012@g.us"));
        assert!(!is_broadcast_list("12345@newsletter"));
    }

    /// A logout that never reached the server (the socket was
    /// down) must be reported: the phone still lists this device
    /// as linked, and silence would read as a completed logout.
    #[test]
    fn offline_logout_reports_a_problem() {
        use whatsapp_rust::{DeregistrationOutcome, DeregistrationSkipReason};
        let outcome = DeregistrationOutcome::NotAttempted(DeregistrationSkipReason::Offline);
        let problem = logout_problem(&outcome).expect("offline logout is reported");
        assert!(problem.contains("still appear linked"), "honest wording: {problem}");
    }

    /// A handler that announces it started, then sleeps far past
    /// every test budget: the stand-in for a slow network call
    /// occupying the dispatch loop.
    async fn slow_handler(
        started: std::sync::Arc<AtomicBool>,
        finished: std::sync::Arc<AtomicBool>,
    ) {
        started.store(true, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(30)).await;
        finished.store(true, Ordering::SeqCst);
    }

    /// Runs `await_handler` over a slow handler on its own task,
    /// resolving to how the wait ended.
    fn spawn_wait(
        started: std::sync::Arc<AtomicBool>,
        finished: std::sync::Arc<AtomicBool>,
    ) -> (tokio::sync::mpsc::Sender<BackendCommand>, tokio::task::JoinHandle<&'static str>) {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
        let handle = tokio::spawn(async move {
            let mut pending: VecDeque<BackendCommand> = VecDeque::new();
            let mut run = std::future::pending::<()>();
            match await_handler(slow_handler(started, finished), &mut rx, &mut pending, &mut run)
                .await
            {
                HandlerEnd::Finished => "finished",
                HandlerEnd::Shutdown => "shutdown",
                HandlerEnd::RunEnded(()) => "run ended",
            }
        });
        (tx, handle)
    }

    async fn wait_until_started(started: &AtomicBool) {
        while !started.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
    }

    /// The core guarantee of the dispatch contract: Shutdown does
    /// not queue behind a slow in-flight command. It drops the
    /// handler where it sleeps and ends the wait at once.
    #[test]
    fn shutdown_preempts_a_slow_handler() {
        let started = std::sync::Arc::new(AtomicBool::new(false));
        let finished = std::sync::Arc::new(AtomicBool::new(false));
        let started_wait = started.clone();
        let finished_wait = finished.clone();
        run_test(async move {
            let (tx, waiting) = spawn_wait(started_wait, finished_wait);
            wait_until_started(&started).await;
            tx.send(BackendCommand::Shutdown).await.expect("channel open");
            let end = tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .expect("shutdown must preempt promptly, not after the handler")
                .expect("the waiting task did not panic");
            assert_eq!(end, "shutdown");
            assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
        });
    }

    /// A closed command channel means the UI is gone: the same
    /// preemption as Shutdown, with nothing ever sent.
    #[test]
    fn channel_closure_preempts_like_shutdown() {
        let started = std::sync::Arc::new(AtomicBool::new(false));
        let finished = std::sync::Arc::new(AtomicBool::new(false));
        let started_wait = started.clone();
        let finished_wait = finished.clone();
        run_test(async move {
            let (tx, waiting) = spawn_wait(started_wait, finished_wait);
            wait_until_started(&started).await;
            drop(tx);
            let end = tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .expect("closure must preempt promptly, not after the handler")
                .expect("the waiting task did not panic");
            assert_eq!(end, "shutdown");
            assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
        });
    }

    /// The bot run loop ending on its own (logout, a stopped
    /// connection) also preempts: the session is over, so the
    /// in-flight command's result no longer matters.
    #[test]
    fn run_end_preempts_a_slow_handler() {
        let started = std::sync::Arc::new(AtomicBool::new(false));
        let finished = std::sync::Arc::new(AtomicBool::new(false));
        let started_in = started.clone();
        let finished_in = finished.clone();
        run_test(async move {
            let (_tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
            let mut pending: VecDeque<BackendCommand> = VecDeque::new();
            // The run is already over by the time the wait starts.
            let mut run = std::future::ready(7_u32);
            let end = tokio::time::timeout(
                Duration::from_secs(5),
                await_handler(
                    slow_handler(started_in, finished_in),
                    &mut rx,
                    &mut pending,
                    &mut run,
                ),
            )
            .await
            .expect("the run outcome must preempt promptly");
            assert!(matches!(end, HandlerEnd::RunEnded(7)));
            assert!(started.load(Ordering::SeqCst), "the handler was in flight");
            assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
        });
    }

    /// The per-chat send queues drain strictly in enqueue order
    /// per chat, chats do not block each other, and the drain
    /// slot discipline holds: the first enqueue for a chat asks
    /// for a drain, enqueues while that drain is live (including
    /// while it is executing the last queued send) do not, and
    /// once a pop finds the queue empty the next enqueue asks
    /// for a fresh drain.
    #[test]
    fn chat_send_queues_drain_in_order_per_chat() {
        fn text(chat: &str, body: &str) -> BackendCommand {
            BackendCommand::SendText {
                chat_jid: chat.to_owned(),
                send_id: None,
                body: body.to_owned(),
                quoted: None,
                ephemeral_secs: 0,
            }
        }
        fn body_of(cmd: &BackendCommand) -> &str {
            match cmd {
                BackendCommand::SendText { body, .. } => body,
                other => panic!("expected a text send, got {other:?}"),
            }
        }
        let mut queues = ChatSendQueues::new();
        assert!(queues.enqueue("a@x".to_owned(), text("a@x", "a1")), "first send spawns a drain");
        assert!(queues.enqueue("b@x".to_owned(), text("b@x", "b1")), "another chat, its own drain");
        assert!(
            !queues.enqueue("a@x".to_owned(), text("a@x", "a2")),
            "a live drain takes the append"
        );
        // Chat B drains fully while A still holds its queue.
        assert_eq!(body_of(&queues.pop_next("b@x").unwrap()), "b1");
        assert!(queues.pop_next("b@x").is_none(), "an empty pop releases the drain slot");
        assert!(queues.enqueue("b@x".to_owned(), text("b@x", "b2")), "a released chat spawns anew");
        // A drains in issue order, and while its drain is
        // executing the last popped send, a fresh enqueue still
        // appends instead of spawning a competing drain.
        assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a1");
        assert!(
            !queues.enqueue("a@x".to_owned(), text("a@x", "a3")),
            "mid-drain append, no new drain"
        );
        assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a2");
        assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a3");
        assert!(queues.pop_next("a@x").is_none());
        assert!(queues.enqueue("a@x".to_owned(), text("a@x", "a4")), "a drained chat spawns anew");
    }

    /// Closing the queues (the session-end path) hands back
    /// every still-queued send across all chats, in per-chat
    /// order, marks the queues closed so no drain executes
    /// another send, and releases every drain slot. A drain
    /// that wakes afterwards takes nothing for its chat.
    #[test]
    fn chat_send_queues_close_takes_all_queued_sends() {
        fn text(chat: &str, body: &str) -> BackendCommand {
            BackendCommand::SendText {
                chat_jid: chat.to_owned(),
                send_id: Some(format!("id-{body}")),
                body: body.to_owned(),
                quoted: None,
                ephemeral_secs: 0,
            }
        }
        let mut queues = ChatSendQueues::new();
        assert!(!queues.is_closed());
        queues.enqueue("a@x".to_owned(), text("a@x", "a1"));
        queues.enqueue("a@x".to_owned(), text("a@x", "a2"));
        queues.enqueue("b@x".to_owned(), text("b@x", "b1"));
        // One send is in flight (popped) when the session ends;
        // it is the executing drain's to settle, not the close's.
        let in_flight = queues.pop_next("a@x").expect("a1 popped");
        assert_eq!(
            queued_send_identity(&in_flight).map(|(_, id)| id),
            Some(Some("id-a1".to_owned()))
        );
        let stranded = queues.close_and_take_all();
        assert!(queues.is_closed());
        // Chats come back in no particular order relative to
        // each other (the map decides), so compare as a set;
        // per-chat order is what the queue discipline promises.
        let mut ids: Vec<Option<String>> =
            stranded.iter().filter_map(queued_send_identity).map(|(_, id)| id).collect();
        ids.sort();
        assert_eq!(ids, vec![Some("id-a2".to_owned()), Some("id-b1".to_owned())]);
        assert!(queues.take_chat("a@x").is_empty(), "nothing left for a late drain to take");
        assert!(queues.pop_next("b@x").is_none());
    }

    /// Sends that will never execute are each failed with one
    /// MessageSendFailed naming their own send ID and the
    /// Offline kind, so their echoes settle instead of
    /// restoring as Sending after a restart.
    #[test]
    fn fail_queued_sends_emits_one_offline_failure_per_send() {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let cmd = BackendCommand::SendText {
            chat_jid: "a@x".to_owned(),
            send_id: Some("id-a1".to_owned()),
            body: "hello".to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        };
        fail_queued_sends(&sink, vec![cmd]);
        match rx.try_recv() {
            Ok(BackendEvent::MessageSendFailed { chat_jid, message_id, failure }) => {
                assert_eq!(chat_jid, "a@x");
                assert_eq!(message_id, "id-a1");
                assert_eq!(failure.kind, crate::SendFailureKind::Offline);
                assert_eq!(failure.stage, crate::SendFailureStage::Other);
            }
            other => panic!("expected one MessageSendFailed, got {other:?}"),
        }
        assert!(rx.try_recv().is_err(), "exactly one failure event");
    }

    /// An id-less queued send cannot be failed by name: mixed
    /// with an id-carrying send it emits nothing, and the one
    /// failure event names the carried ID exactly.
    #[test]
    fn fail_queued_sends_skips_id_less_sends() {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let with_id = BackendCommand::SendText {
            chat_jid: "a@x".to_owned(),
            send_id: Some("id-a1".to_owned()),
            body: "hello".to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        };
        let without_id = BackendCommand::SendText {
            chat_jid: "a@x".to_owned(),
            send_id: None,
            body: "hello again".to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        };
        fail_queued_sends(&sink, vec![with_id, without_id]);
        match rx.try_recv() {
            Ok(BackendEvent::MessageSendFailed { chat_jid, message_id, failure }) => {
                assert_eq!(chat_jid, "a@x");
                assert_eq!(message_id, "id-a1");
                assert_eq!(failure.kind, crate::SendFailureKind::Offline);
                assert_eq!(failure.stage, crate::SendFailureStage::Other);
            }
            other => panic!("expected one MessageSendFailed, got {other:?}"),
        }
        assert!(rx.try_recv().is_err(), "exactly one failure event");
    }

    /// An id-less queued send alone emits no failure event at
    /// all, rather than one naming a fabricated ID.
    #[test]
    fn fail_queued_sends_emits_nothing_for_id_less_send_alone() {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
        let without_id = BackendCommand::SendText {
            chat_jid: "a@x".to_owned(),
            send_id: None,
            body: "hello".to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        };
        fail_queued_sends(&sink, vec![without_id]);
        assert!(rx.try_recv().is_err(), "no failure event for an id-less send");
    }

    /// The drain's panic isolation: a panicking send future is
    /// an observed join error (so the guard can fail that send
    /// and the drain can continue), and a normal future joins
    /// cleanly.
    #[test]
    fn send_isolation_observes_a_panic() {
        run_test(async move {
            let panicked = run_send_isolated(async move {
                panic!("a send blew up");
            })
            .await;
            assert!(panicked.expect_err("the panic must surface").is_panic());
            run_send_isolated(async move {}).await.expect("a calm send joins cleanly");
        });
    }

    /// Commands that arrive while a handler runs are not lost and
    /// not reordered: they queue into `pending`, in arrival order,
    /// and the handler still runs to completion.
    #[test]
    fn commands_arriving_mid_handler_queue_in_order() {
        run_test(async move {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
            tx.send(BackendCommand::ConnectQr).await.expect("channel open");
            tx.send(BackendCommand::ConnectPairCode { phone: "123".to_owned() })
                .await
                .expect("channel open");
            let mut pending: VecDeque<BackendCommand> = VecDeque::new();
            let mut run = std::future::pending::<()>();
            let handler = async {
                tokio::time::sleep(Duration::from_millis(50)).await;
            };
            let end = await_handler(handler, &mut rx, &mut pending, &mut run).await;
            assert!(matches!(end, HandlerEnd::Finished));
            assert_eq!(
                pending.into_iter().collect::<Vec<_>>(),
                vec![
                    BackendCommand::ConnectQr,
                    BackendCommand::ConnectPairCode { phone: "123".to_owned() },
                ]
            );
        });
    }
}
