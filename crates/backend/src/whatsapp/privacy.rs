//! Privacy session operations: the privacy state map and
//! exception lists.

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
pub(super) fn privacy_state_with_status(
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
pub(super) async fn emit_privacy_state_with_status(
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
pub(super) async fn disallowed_entry(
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

pub(super) async fn try_handle_privacy(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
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
                Some(message) => ctx.events.emit(BackendEvent::Error { message }),
                None => match (category, value) {
                    (Some(c), Some(v)) => match ctx.client.set_privacy_setting(c, v).await {
                        Ok(_) => {
                            if let Ok(resp) = ctx.client.fetch_privacy_settings().await {
                                ctx.events.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                            }
                        }
                        Err(e) => {
                            ctx.events.emit(BackendEvent::Error {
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
                            if let Ok(resp) = ctx.client.fetch_privacy_settings().await {
                                ctx.events.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                            }
                        }
                    },
                    _ => ctx.events.emit(BackendEvent::Error {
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
                None => ctx.events.emit(BackendEvent::Error {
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
                        ctx.privacy_exception_state.get(&category).cloned().unwrap_or_default();
                    let mut desired: Vec<String> = Vec::new();
                    for jid in &jids {
                        if !desired.contains(jid) {
                            desired.push(jid.clone());
                        }
                    }
                    let mut users = Vec::new();
                    let mut unaddressable: Option<String> = None;
                    for jid in desired.iter().filter(|j| !known.contains(j)) {
                        match disallowed_entry(&ctx.client, jid, DisallowedListAction::Add)
                            .await
                        {
                            Some(entry) => users.push(entry),
                            None => unaddressable = Some(jid.clone()),
                        }
                    }
                    if unaddressable.is_none() {
                        for jid in known.iter().filter(|j| !desired.contains(j)) {
                            match disallowed_entry(
                                &ctx.client,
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
                        Some(jid) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Privacy change failed: no LID address is known for {jid} yet."
                            ),
                        }),
                        None => {
                            let update =
                                DisallowedListUpdate { dhash, users };
                            match ctx.client
                                .set_privacy_disallowed_list(parsed_category, update)
                                .await
                            {
                                Ok(resp) => {
                                    ctx.privacy_exception_state.insert(
                                        category.clone(),
                                        (resp.dhash.unwrap_or_default(), desired),
                                    );
                                    if let Ok(resp) =
                                        ctx.client.fetch_privacy_settings().await
                                    {
                                        ctx.events.emit(BackendEvent::PrivacyState(
                                            privacy_map(&resp),
                                        ));
                                    }
                                }
                                Err(e) => {
                                    ctx.events.emit(BackendEvent::Error {
                                        message: format!(
                                            "Privacy change failed: {}",
                                            error_words(&e)
                                        ),
                                    });
                                    if let Ok(resp) =
                                        ctx.client.fetch_privacy_settings().await
                                    {
                                        ctx.events.emit(BackendEvent::PrivacyState(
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
        _ => return Err(cmd),
    }
    Ok(())
}
