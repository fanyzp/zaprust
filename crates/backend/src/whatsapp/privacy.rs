//! Privacy session operations: the privacy state map and
//! exception lists.

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent, EventSink};

use super::translate::privacy_map;
use super::util::error_words;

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
    map.extend(status_audience_map(client, identities));
    map
}

/// The status-audience keys of a PrivacyState map, built from
/// the audience the client already retains locally: no fetch
/// is involved, so this half can be emitted even when a fresh
/// privacy fetch is failing.
pub(super) fn status_audience_map(
    client: &Client,
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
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

/// The PrivacyState map for one privacy answer, with the
/// confirmed exception lists riding in it: one extra key per
/// category the session has a confirmed list for, spelled
/// `{category}_exceptions` and carrying that list
/// comma-joined (empty when the confirmed list is empty).
/// The privacy fetch itself carries only category values, so
/// without these keys a rejected exception edit's read-back
/// cannot reconcile the app's exception mirror, and the
/// mirror keeps showing the rejected selection. Categories
/// with no confirmed list stay absent, which the app reads
/// as "unknown", never as an empty list.
pub(super) fn privacy_map_with_exceptions(
    resp: &whatsapp_rust::privacy_settings::PrivacySettingsResponse,
    exception_state: &std::collections::HashMap<String, (String, Vec<String>)>,
) -> std::collections::BTreeMap<String, String> {
    let mut map = privacy_map(resp);
    for (category, (_, list)) in exception_state {
        map.insert(format!("{category}_exceptions"), list.join(","));
    }
    map
}

/// Emits the reconciling PrivacyState read-back after a
/// SetPrivacyExceptions outcome: the fetched category map
/// plus the confirmed exception lists (see
/// [`privacy_map_with_exceptions`]). `confirmed` names the
/// edited category's list as the server holds it after the
/// outcome (the newly set list on success, the previously
/// known list on failure), so the category's key is present
/// even when this session had never set a list for it: the
/// app's mirror adopted the desired list optimistically, and
/// only a present key can restore it.
async fn emit_exceptions_readback(
    client: &Client,
    events: &EventSink,
    exception_state: &std::collections::HashMap<String, (String, Vec<String>)>,
    confirmed: (&str, &[String]),
) {
    if let Ok(resp) = client.fetch_privacy_settings().await {
        let mut map = privacy_map_with_exceptions(&resp, exception_state);
        map.insert(format!("{}_exceptions", confirmed.0), confirmed.1.join(","));
        events.emit(BackendEvent::PrivacyState(map));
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

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_privacy(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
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
                                message: format!("Privacy change failed: {}", error_words(&e)),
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
            handle_set_privacy_exceptions(ctx, category, jids).await;
        }
        _ => return Err(cmd),
    }
    Ok(())
}

/// The LID address a JID string names, as a string: the
/// identity key a privacy exception list is diffed by. A
/// phone-form JID resolves through the library's LID-to-phone
/// cache; a LID-form JID is its own key. `None` when the JID
/// cannot be addressed in LID form at all.
async fn lid_key_for(client: &Client, jid_str: &str) -> Option<String> {
    let jid = jid_str.parse::<Jid>().ok()?;
    if jid_str.ends_with("@lid") {
        return Some(jid.to_string());
    }
    if jid_str.ends_with("@s.whatsapp.net") {
        let entry = client.get_lid_pn_entry(&jid).await.ok().flatten()?;
        return Some(format!("{}@lid", entry.lid));
    }
    None
}

/// Which of the desired entries are adds and which of the
/// known entries are removes, compared by identity key, not
/// by the raw JID string: the same contact can stand in the
/// known list under their phone form and in the desired list
/// under their LID form (the app learns the mapping between
/// edits), and a string diff would send an Add and a Remove
/// for the very same LID-addressed entry, the Remove winning
/// and silently dropping the contact from the list. Returns
/// (adds, removes) as indices into the input lists.
fn delta_indices(known_keys: &[String], desired_keys: &[String]) -> (Vec<usize>, Vec<usize>) {
    let adds = desired_keys
        .iter()
        .enumerate()
        .filter(|(_, key)| !known_keys.contains(key))
        .map(|(i, _)| i)
        .collect();
    let removes = known_keys
        .iter()
        .enumerate()
        .filter(|(_, key)| !desired_keys.contains(key))
        .map(|(i, _)| i)
        .collect();
    (adds, removes)
}

/// The disallowed-list delta between the session's known
/// list and the desired one: an Add entry per new name and
/// a Remove per departed one, each addressed the way the
/// library's update requires. The comparison is by resolved
/// LID identity (see [`delta_indices`]), never by raw string.
/// A name with no known LID
/// address fails the whole delta with that name: sending a
/// partial update would name the wrong identity.
async fn disallowed_delta(
    client: &Client,
    known: &[String],
    desired: &[String],
) -> Result<Vec<whatsapp_rust::privacy_settings::DisallowedListUserEntry>, String> {
    use whatsapp_rust::privacy_settings::DisallowedListAction;
    let mut known_keys = Vec::with_capacity(known.len());
    for jid in known {
        match lid_key_for(client, jid).await {
            Some(key) => known_keys.push(key),
            None => return Err(jid.clone()),
        }
    }
    let mut desired_keys = Vec::with_capacity(desired.len());
    for jid in desired {
        match lid_key_for(client, jid).await {
            Some(key) => desired_keys.push(key),
            None => return Err(jid.clone()),
        }
    }
    let (adds, removes) = delta_indices(&known_keys, &desired_keys);
    let mut users = Vec::new();
    let mut added_keys: Vec<&String> = Vec::new();
    for i in adds {
        if added_keys.contains(&&desired_keys[i]) {
            continue;
        }
        added_keys.push(&desired_keys[i]);
        match disallowed_entry(client, &desired[i], DisallowedListAction::Add).await {
            Some(entry) => users.push(entry),
            None => return Err(desired[i].clone()),
        }
    }
    for i in removes {
        match disallowed_entry(client, &known[i], DisallowedListAction::Remove).await {
            Some(entry) => users.push(entry),
            None => return Err(known[i].clone()),
        }
    }
    Ok(users)
}

/// Handles [`BackendCommand::SetPrivacyExceptions`]: sends
/// the list delta, then answers with the reconciling read-back.
async fn handle_set_privacy_exceptions(
    ctx: &mut super::session::SessionCtx<'_>,
    category: String,
    jids: Vec<String>,
) {
    use whatsapp_rust::privacy_settings::{DisallowedListUpdate, PrivacyCategory};
    let parsed = match category.as_str() {
        "last" => Some(PrivacyCategory::Last),
        "profile" => Some(PrivacyCategory::Profile),
        "status" => Some(PrivacyCategory::Status),
        "groupadd" => Some(PrivacyCategory::GroupAdd),
        _ => None,
    };
    match parsed {
        None => {
            ctx.events.emit(BackendEvent::Error {
                message: format!(
                    "Privacy change failed: {category} does not take an exception list."
                ),
            });
            // The read-back restores the app's mirror
            // for this category too (confirmed list empty).
            emit_exceptions_readback(
                &ctx.client,
                &ctx.events,
                ctx.privacy_exception_state,
                (&category, &[]),
            )
            .await;
        }
        Some(parsed_category) => {
            // The delta is against the last set list, under its dhash.
            let (dhash, known) =
                ctx.privacy_exception_state.get(&category).cloned().unwrap_or_default();
            let mut desired: Vec<String> = Vec::new();
            for jid in &jids {
                if !desired.contains(jid) {
                    desired.push(jid.clone());
                }
            }
            let delta = disallowed_delta(&ctx.client, &known, &desired).await;
            match delta {
                Err(jid) => {
                    ctx.events.emit(BackendEvent::Error {
                        message: format!(
                            "Privacy change failed: no LID address is known for {jid} yet."
                        ),
                    });
                    emit_exceptions_readback(
                        &ctx.client,
                        &ctx.events,
                        ctx.privacy_exception_state,
                        (&category, &known),
                    )
                    .await;
                }
                Ok(users) => {
                    let update = DisallowedListUpdate { dhash, users };
                    match ctx.client.set_privacy_disallowed_list(parsed_category, update).await {
                        Ok(resp) => {
                            ctx.privacy_exception_state.insert(
                                category.clone(),
                                (resp.dhash.unwrap_or_default(), desired.clone()),
                            );
                            emit_exceptions_readback(
                                &ctx.client,
                                &ctx.events,
                                ctx.privacy_exception_state,
                                (&category, &desired),
                            )
                            .await;
                        }
                        Err(e) => {
                            ctx.events.emit(BackendEvent::Error {
                                message: format!("Privacy change failed: {}", error_words(&e)),
                            });
                            // The read-back carries the
                            // previously known list, so the
                            // app's mirror drops the rejection.
                            emit_exceptions_readback(
                                &ctx.client,
                                &ctx.events,
                                ctx.privacy_exception_state,
                                (&category, &known),
                            )
                            .await;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response() -> whatsapp_rust::privacy_settings::PrivacySettingsResponse {
        use whatsapp_rust::privacy_settings::{PrivacyCategory, PrivacySetting, PrivacyValue};
        whatsapp_rust::privacy_settings::PrivacySettingsResponse {
            settings: vec![PrivacySetting {
                category: PrivacyCategory::Profile,
                value: PrivacyValue::Contacts,
            }],
        }
    }

    /// The exception diff is by resolved LID identity, not
    /// raw string: one contact standing in the known list
    /// under their phone form and in the desired list under
    /// their LID form (both resolving to the same LID key)
    /// produces neither an Add nor a Remove. A raw-string
    /// diff produced both, addressed to the same LID entry,
    /// and the Remove won.
    #[test]
    fn exception_delta_by_lid_key_sends_no_add_remove_pair_for_one_contact() {
        // known=[PN form], desired=[LID form], one contact:
        // both sides resolve to the one LID key.
        let known_keys = vec!["572400000001@lid".to_owned()];
        let desired_keys = vec!["572400000001@lid".to_owned()];
        let (adds, removes) = delta_indices(&known_keys, &desired_keys);
        assert!(adds.is_empty(), "no Add for a contact already listed: {adds:?}");
        assert!(removes.is_empty(), "no Remove for a contact still desired: {removes:?}");
        // A genuinely new contact adds, a departed one removes.
        let desired_keys = vec!["572400000001@lid".to_owned(), "572400000002@lid".to_owned()];
        let (adds, removes) = delta_indices(&known_keys, &desired_keys);
        assert_eq!(adds, vec![1]);
        assert!(removes.is_empty());
        let (adds, removes) = delta_indices(&desired_keys, &known_keys);
        assert!(adds.is_empty());
        assert_eq!(removes, vec![1]);
    }

    /// The read-back map carries the confirmed exception
    /// lists in `{category}_exceptions` keys alongside the
    /// category values, so the app can reconcile its mirror
    /// after a rejected edit; a category the session never
    /// set a list for stays absent (unknown, not empty).
    #[test]
    fn readback_map_carries_the_confirmed_exception_lists() {
        let mut state = std::collections::HashMap::new();
        state.insert(
            "profile".to_owned(),
            ("dhash".to_owned(), vec!["628111222333@s.whatsapp.net".to_owned()]),
        );
        state.insert("status".to_owned(), ("dhash".to_owned(), Vec::new()));
        let map = privacy_map_with_exceptions(&response(), &state);
        assert_eq!(map.get("profile").map(String::as_str), Some("contacts"));
        assert_eq!(
            map.get("profile_exceptions").map(String::as_str),
            Some("628111222333@s.whatsapp.net")
        );
        assert_eq!(map.get("status_exceptions").map(String::as_str), Some(""));
        assert!(!map.contains_key("last_exceptions"));
    }
}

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

/// Sends the recording (or paused) chat-state for a chat, the
/// voice-note counterpart of the session's typing sends. An
/// unparseable address answers with the same invalid-address
/// error the typing path uses.
pub(super) async fn apply_recording_chatstate(
    client: &Client,
    chat_jid: &str,
    recording: bool,
    events: &EventSink,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => {
            if recording {
                let _ = client.chatstate().send_recording(&jid).await;
            } else {
                let _ = client.chatstate().send_paused(&jid).await;
            }
        }
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("Invalid chat address: {}", error_words(&e)),
        }),
    }
}

/// Publishes the account's own presence. A failed send
/// (mid-reconnect, or no push name yet) is dropped like the
/// chat-state sends: the app re-asserts its current foreground
/// state whenever it changes, and a reconnect under the manual
/// policy announces nothing until the app does.
pub(super) async fn apply_own_presence(client: &Client, available: bool) {
    if available {
        let _ = client.presence().set_available().await;
    } else {
        let _ = client.presence().set_unavailable().await;
    }
}

/// Subscribes to (or unsubscribes from) a contact's presence
/// updates. The library tracks the subscription and
/// re-subscribes on its own after a reconnect; a failed send
/// (mid-reconnect) is dropped like the typing sends, and the
/// app re-asks when the link state settles.
pub(super) async fn apply_presence_subscription(
    client: &Client,
    chat_jid: &str,
    subscribed: bool,
    events: &EventSink,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => {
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
