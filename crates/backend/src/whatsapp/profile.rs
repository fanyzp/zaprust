//! The signed-in account's own profile for the WhatsApp backend:
//! reading the push name, About and picture back from the server,
//! and applying editor changes through the library's profile API.
//! The same module carries the identity operations that are
//! not about the account itself: setting or removing a group's
//! picture (the picture domain's other write), resolving a
//! phone number to a person, fetching a contact's public
//! identity, and resolving a username to a person (the
//! contacts facade's lookups).
//!
//! The read-back is three separate sources, because that is how
//! the protocol exposes a linked device's own profile: the push
//! name is the library's local device-store value (the name the
//! phone set, kept in sync by the app-state protocol), the About
//! is the account's text status read with a USync status query
//! against the account's own JID, and the picture is the
//! protocol's picture lookup, whose result is a CDN URL the bytes
//! are then downloaded from. Each part degrades on its own: a
//! part that cannot be read comes back empty rather than failing
//! the whole profile, so the editor still opens with what the
//! server did answer.

use whatsapp_rust::prelude::*;
use whatsapp_rust::usync::{
    UsyncContext, UsyncMode, UsyncOutcome, UsyncProtocol, UsyncProtocolKind, UsyncProtocolResult,
    UsyncQuery, UsyncResponse, UsyncUser,
};
use whatsapp_rust::{
    ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType, TextStatusExpiry,
};

use crate::{BackendEvent, OwnProfile};

/// Largest profile picture download accepted, in bytes. WhatsApp
/// serves profile pictures at most a few hundred kilobytes; the
/// cap only guards against a CDN answer that is not a picture.
pub(super) const MAX_PICTURE_BYTES: u64 = 8 * 1024 * 1024;

/// Reads the account's own profile from the server (see the
/// module docs for the three sources). Never fails: parts that
/// cannot be read come back empty.
pub(super) async fn fetch_own_profile(client: &Client) -> OwnProfile {
    let name = client.push_name();
    // The account's own addresses ride along so the app can
    // identify the self chat by exact address instead of by
    // name. The non-AD spelling is the form the chat list
    // addresses DM chats by, so no translation is left to the
    // app. Either address is empty when the client does not
    // know it yet; the profile still reads back.
    let jid = client.pn().map(|jid| jid.to_non_ad().to_string()).unwrap_or_default();
    let lid = client.lid().map(|lid| lid.to_non_ad().to_string()).unwrap_or_default();
    let (about, photo) = match client.pn() {
        Some(jid) => {
            let about = fetch_about(client, &jid).await;
            let photo = fetch_own_picture(client, &jid).await;
            (about, photo)
        }
        None => (String::new(), None),
    };
    OwnProfile { name, jid, lid, about, photo }
}

/// One identity's About (its text status), read with a USync
/// status query against its JID: the account's own About for
/// the profile editor, and a contact's About for their profile
/// panel. Empty when unset, when the identity's privacy
/// refuses the query, or when the query fails: the wire does
/// not distinguish the three.
pub(super) async fn fetch_about(client: &Client, jid: &Jid) -> String {
    let query = match UsyncQuery::new(
        UsyncMode::Query,
        UsyncContext::Interactive,
        vec![UsyncProtocol::Status],
        vec![UsyncUser::from_jid(jid.clone())],
    ) {
        Ok(query) => query,
        Err(_) => return String::new(),
    };
    match client.query_usync(query).await {
        Ok(response) => about_from_usync(&response),
        Err(_) => String::new(),
    }
}

/// Extracts the About text from a USync status response: the
/// first user's status value, or empty when the response carries
/// none (unset About, an error outcome, or no user at all).
pub(super) fn about_from_usync(response: &UsyncResponse) -> String {
    let Some(user) = response.users.first() else {
        return String::new();
    };
    let Some(UsyncProtocolResult::Status(outcome)) = user.protocol(UsyncProtocolKind::Status)
    else {
        return String::new();
    };
    let UsyncOutcome::Value(result) = outcome else {
        return String::new();
    };
    result.status.as_ref().map(|s| s.to_string()).unwrap_or_default()
}

/// Fetches one contact's About for the profile panel. The
/// USync status query is phone-addressed, so a contact known
/// under a LID is queried under its phone-number form (the
/// same resolution the picture lookup performs); a LID whose
/// phone form is not known yet answers empty rather than
/// querying an address the answer would say nothing about.
pub(super) async fn fetch_contact_about(client: &Client, jid_str: &str) -> String {
    let Ok(jid) = jid_str.parse::<Jid>() else { return String::new() };
    let target = if jid_str.ends_with("@lid") {
        match client.get_lid_pn_entry(&jid).await {
            Ok(Some(entry)) => format!("{}@s.whatsapp.net", entry.phone_number)
                .parse::<Jid>()
                .unwrap_or_else(|_| jid.clone()),
            _ => return String::new(),
        }
    } else {
        jid
    };
    fetch_about(client, &target).await
}

/// One identity's certified business name, read with a USync
/// business query. The outer `None` is a transport failure
/// (the caller may ask again); `Some(None)` is the definitive
/// answer that the identity holds no certified name.
pub(super) async fn fetch_verified_name(client: &Client, jid: &Jid) -> Option<Option<String>> {
    let query = UsyncQuery::new(
        UsyncMode::Query,
        UsyncContext::Interactive,
        vec![UsyncProtocol::BusinessVerifiedName],
        vec![UsyncUser::from_jid(jid.clone())],
    )
    .ok()?;
    match client.query_usync(query).await {
        Ok(response) => Some(verified_name_from_usync(&response)),
        Err(_) => None,
    }
}

/// Extracts the verified name from a USync business response:
/// the first user's verified name text, or `None` when the
/// response carries none (not a business, an error outcome,
/// or no user at all).
pub(super) fn verified_name_from_usync(response: &UsyncResponse) -> Option<String> {
    let user = response.users.first()?;
    let UsyncProtocolResult::Business(outcome) = user.protocol(UsyncProtocolKind::Business)? else {
        return None;
    };
    let UsyncOutcome::Value(result) = outcome else {
        return None;
    };
    result.verified_name.as_ref().and_then(|v| v.name.clone()).filter(|n| !n.is_empty())
}

/// The outcome of one [`fetch_avatar`] lookup, in the terms
/// the app caches: bytes, a definitive negative (no picture, or
/// privacy refuses), or a transport failure that must stay
/// retryable and never be cached as a negative.
pub(super) enum AvatarOutcome {
    /// The picture's bytes and its server-side ID.
    Bytes {
        /// Server-side picture ID, for change detection.
        picture_id: Option<String>,
        /// The picture bytes (JPEG as served).
        bytes: Vec<u8>,
    },
    /// No picture exists for this identity, or its privacy
    /// settings refuse the lookup.
    Missing,
    /// The lookup or the download failed; nothing is known.
    Unavailable,
}

/// Fetches one identity's profile picture for display (a
/// contact, a group, or a community). The picture must belong
/// to the identity it labels, so the address form is resolved
/// before the lookup: a group is queried under its group JID,
/// and a contact known under a LID is queried under its
/// phone-number form (the same cache the title healer reads).
/// A LID whose phone form is not known yet is not queried at
/// all: the picture lookup is phone-addressed, so an answer
/// to a LID query says nothing about the picture, and treating
/// it as a definitive miss would cache a wrong negative for a
/// contact who may well have one. That case is Unavailable
/// (retryable, never cached), so a later paint retries once
/// the mapping is learned.
pub(super) async fn fetch_avatar(client: &Client, jid_str: &str, community: bool) -> AvatarOutcome {
    use whatsapp_rust::ProfilePictureLookup;
    let Ok(jid) = jid_str.parse::<Jid>() else { return AvatarOutcome::Unavailable };
    // A channel's picture is not served by the profile
    // picture lookup at all: the library's target set is
    // Contact, Group and Community, and a newsletter JID
    // queried under the Contact target is answered as if the
    // contact had no picture. That answer must not be taken
    // as a definitive miss (the app caches those for a day):
    // the channel picture rides the channel metadata as an
    // encrypted media path instead, which this lookup cannot
    // consume, so the honest outcome is Unavailable
    // (retryable, never cached).
    if jid_str.ends_with("@newsletter") {
        return AvatarOutcome::Unavailable;
    }
    let (target_jid, is_group) = if jid_str.ends_with("@g.us") {
        (jid.clone(), true)
    } else if jid_str.ends_with("@lid") {
        match client.get_lid_pn_entry(&jid).await {
            Ok(Some(entry)) => (
                format!("{}@s.whatsapp.net", entry.phone_number)
                    .parse::<Jid>()
                    .unwrap_or_else(|_| jid.clone()),
                false,
            ),
            _ => return AvatarOutcome::Unavailable,
        }
    } else {
        (jid.clone(), false)
    };
    let target = if is_group && community {
        // A community parent's picture lives under its own
        // target; asking the Group target for it answers for
        // the announcement group instead.
        ProfilePictureTarget::Community(&target_jid)
    } else if is_group {
        ProfilePictureTarget::Group(&target_jid)
    } else {
        ProfilePictureTarget::Contact(&target_jid)
    };
    let request = ProfilePictureRequest::new(target, ProfilePictureType::Preview);
    match client.pictures().lookup(request).await {
        Ok(ProfilePictureLookup::Found(picture)) => {
            let picture_id = Some(picture.id.clone());
            let url = picture.url.clone();
            match tokio::task::spawn_blocking(move || download_picture(&url)).await {
                Ok(Some(bytes)) => AvatarOutcome::Bytes { picture_id, bytes },
                _ => AvatarOutcome::Unavailable,
            }
        }
        Ok(ProfilePictureLookup::NotFound | ProfilePictureLookup::NotAuthorized) => {
            AvatarOutcome::Missing
        }
        // Unchanged cannot occur (no conditional ID is sent),
        // and a lookup error says nothing about the picture:
        // both stay retryable. The lookup enum is non-exhaustive,
        // so any future outcome lands in the same retryable arm.
        _ => AvatarOutcome::Unavailable,
    }
}

/// The account's profile picture bytes: the protocol picture
/// lookup (preview size) for the account's own JID, then a plain
/// download of the URL it returns. `None` when the account has
/// no picture or the bytes cannot be fetched.
pub(super) async fn fetch_own_picture(client: &Client, jid: &Jid) -> Option<Vec<u8>> {
    let request =
        ProfilePictureRequest::new(ProfilePictureTarget::Contact(jid), ProfilePictureType::Preview);
    let found = client.pictures().lookup(request).await.ok()?.into_found()?;
    let url = found.url;
    tokio::task::spawn_blocking(move || download_picture(&url)).await.ok().flatten()
}

/// Downloads a profile picture from its CDN URL. The URL passes
/// the same public-HTTPS gate the app's own fetches use before
/// anything is requested, and the body read is size-capped.
/// Redirects are not followed: the gate covers the URL the
/// protocol returned, and a redirect answer would leave it, so
/// a redirect simply yields no picture. Blocking HTTP; call on
/// a blocking thread.
pub(super) fn download_picture(url: &str) -> Option<Vec<u8>> {
    if !core::net::public_https_url_allowed(url) {
        return None;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .max_redirects(0)
        .build()
        .into();
    let mut response = agent.get(url).call().ok()?;
    response.body_mut().with_config().limit(MAX_PICTURE_BYTES).read_to_vec().ok()
}

/// Applies one editor save to the account's profile. Fields left
/// `None` are untouched. The first field the server refuses
/// aborts the save with a user-words error; the caller re-reads
/// the profile afterwards either way, so the UI reconciles with
/// whatever state the server kept.
pub(super) async fn update_own_profile(
    client: &Client,
    name: Option<String>,
    about: Option<String>,
    photo: Option<Option<Vec<u8>>>,
) -> Result<(), String> {
    let profile = client.profile();
    if let Some(name) = name {
        let name = name.trim();
        if name.is_empty() {
            return Err("Profile change failed: the name cannot be empty.".to_owned());
        }
        // Both outcomes mean the change was accepted: `Synced`
        // when the app-state sync already carried it, and
        // `SyncPending` when the presence frame carried the name
        // and the sync follows. The re-read after the save shows
        // the name either way.
        let outcome = profile
            .set_push_name(name)
            .await
            .map_err(|e| format!("Profile change failed: {}", super::util::error_words(&e)))?;
        match outcome {
            whatsapp_rust::PushNameOutcome::Synced
            | whatsapp_rust::PushNameOutcome::SyncPending { .. } => {}
            // The outcome enum is non-exhaustive; every variant
            // reports how an accepted change completes its sync,
            // never a refusal (refusals are the error above).
            _ => {}
        }
    }
    if let Some(about) = about {
        let about = about.trim();
        if about.is_empty() {
            profile
                .clear_text_status()
                .await
                .map_err(|e| format!("Profile change failed: {}", super::util::error_words(&e)))?;
        } else {
            profile
                .set_text_status(about, None, TextStatusExpiry::Never)
                .await
                .map_err(|e| format!("Profile change failed: {}", super::util::error_words(&e)))?;
        }
    }
    if let Some(photo) = photo {
        match photo {
            Some(jpeg) => {
                profile.set_profile_picture(jpeg).await.map_err(|e| {
                    format!("Profile change failed: {}", super::util::error_words(&e))
                })?;
            }
            None => {
                profile.remove_profile_picture().await.map_err(|e| {
                    format!("Profile change failed: {}", super::util::error_words(&e))
                })?;
            }
        }
    }
    Ok(())
}

/// Sets or removes one group's profile picture through the
/// library's groups facade. The bytes are carried as given (the
/// caller cropped and encoded them, exactly like the account's
/// own picture). Errors are worded for the user from the
/// error's structure: the protocol has no typed not-admin
/// error, so a server rejection (an active refusal, read
/// through the library's error-chain helper) is worded as a
/// refusal with admin rights named as the ordinary cause, and
/// a transport failure as a reachability failure. Neither is
/// ever collapsed into the other, and neither is silent.
pub(super) async fn set_group_picture(
    client: &Client,
    group_jid: &str,
    image: Option<Vec<u8>>,
) -> Result<(), String> {
    use whatsapp_rust::ErrorChainExt;
    let Ok(jid) = group_jid.parse::<Jid>() else {
        return Err("That group address is not usable.".to_owned());
    };
    if image.as_ref().is_some_and(|bytes| bytes.is_empty()) {
        return Err("That picture file is empty, nothing was sent.".to_owned());
    }
    let groups = client.groups();
    let result = match image {
        Some(bytes) => groups.set_profile_picture(jid, bytes).await.map(|_| ()),
        None => groups.remove_profile_picture(jid).await.map(|_| ()),
    };
    result.map_err(|e| {
        if let Some(rejection) = e.server_rejection() {
            let detail = if rejection.text.is_empty() {
                String::new()
            } else {
                format!(": {}", rejection.text)
            };
            format!(
                "The server refused the picture change{detail}. \
                 Only a group admin can change a group's picture."
            )
        } else if e.is_timeout() || e.is_transport_unavailable() {
            "The picture change could not reach the server. Check the connection and try again."
                .to_owned()
        } else {
            format!("The picture change failed: {}", super::util::error_words(&e))
        }
    })
}

/// The outcome of one [`lookup_contact`] call, in the three
/// shapes the protocol boundary keeps distinct: a resolved
/// person, a definitive not-on-WhatsApp answer, and a failed
/// lookup (which must never be reported as the second).
pub(super) enum ContactOutcome {
    /// The person is on WhatsApp; the chat is ready to open,
    /// with the person's other address form when disclosed.
    Resolved {
        /// The resolved person's chat.
        chat: crate::LiveChat,
        /// The person's LID or phone-number counterpart JID.
        alt_jid: Option<String>,
    },
    /// The number is not on WhatsApp.
    NotFound,
    /// The lookup itself failed, in user words.
    Failed(String),
}

/// Resolves one phone number (digits only, international form;
/// the caller normalized it) to the person behind it through
/// the contacts facade. The chat's title is the first name
/// source that knows the person: the business verified name
/// the lookup itself returns, then the formatted number (the
/// identity standard's fallback; a personal account's push
/// name is not something this query returns, and a name is
/// never invented). The chat is addressed by the phone-number
/// JID the user typed; the LID counterpart rides along so the
/// app can find a roster chat that already exists under it.
pub(super) async fn lookup_contact(client: &Client, digits: &str) -> ContactOutcome {
    let Ok(jid) = format!("{digits}@s.whatsapp.net").parse::<Jid>() else {
        return ContactOutcome::Failed(
            "That does not look like a phone number: use the full international format, digits only."
                .to_owned(),
        );
    };
    let results = match client.contacts().is_on_whatsapp(std::slice::from_ref(&jid)).await {
        Ok(results) => results,
        Err(e) => {
            return ContactOutcome::Failed(format!(
                "The lookup did not reach the server: {}",
                super::util::error_words(&e)
            ));
        }
    };
    let Some(result) = results.into_iter().next() else {
        return ContactOutcome::Failed("The server did not answer the lookup.".to_owned());
    };
    if let Some(error) = &result.contact_error {
        let detail = error.text.as_deref().unwrap_or("the server could not check it");
        return ContactOutcome::Failed(format!("The lookup failed for that number: {detail}"));
    }
    if !result.is_registered {
        return ContactOutcome::NotFound;
    }
    let pn_jid = result.pn_jid.clone().unwrap_or_else(|| jid.clone());
    let alt_jid = result.lid.as_ref().map(ToString::to_string);
    let title = result
        .verified_name
        .as_ref()
        .and_then(|verified| verified.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("+{digits}"));
    ContactOutcome::Resolved {
        chat: crate::LiveChat {
            jid: pn_jid.to_string(),
            title,
            kind: crate::LiveChatKind::Dm,
            preview: String::new(),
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
        },
        alt_jid,
    }
}

/// Fetches one contact's public identity through the
/// contacts facade's user-info query: About, picture id,
/// business flag and certified name, username, and the
/// person's other address forms in one round trip. The
/// query is addressed as given (PN and LID forms are both
/// eligible, unlike the phone-addressed picture lookup),
/// so no LID-to-phone resolution gates it. `Ok(None)` is
/// the server holding no entry for the address; an `Err`
/// is the lookup itself failing, in user words.
pub(super) async fn fetch_contact_info(
    client: &Client,
    jid_str: &str,
) -> Result<Option<crate::ContactUserInfo>, String> {
    let Ok(jid) = jid_str.parse::<Jid>() else {
        return Err("That contact address is not usable.".to_owned());
    };
    let infos = client.contacts().get_user_info(std::slice::from_ref(&jid)).await.map_err(|e| {
        format!("The contact info did not reach the server: {}", super::util::error_words(&e))
    })?;
    Ok(infos.into_values().next().map(|info| crate::ContactUserInfo {
        jid: info.jid.to_string(),
        pn_jid: info.pn_jid.as_ref().map(ToString::to_string),
        lid: info.lid.as_ref().map(ToString::to_string),
        about: info.status.clone().filter(|s| !s.trim().is_empty()),
        picture_id: info.picture_id.clone().filter(|s| !s.is_empty()),
        is_business: info.is_business,
        verified_name: info
            .verified_name
            .as_ref()
            .and_then(|verified| verified.name.clone())
            .filter(|name| !name.trim().is_empty()),
        username: info.username.as_ref().map(ToString::to_string).filter(|u| !u.is_empty()),
    }))
}

/// Fetches many contacts' About texts in one user-info round
/// trip (the bulk form of [`fetch_contact_info`]'s query), for
/// the contact pickers' second row line. Returns the
/// (address, About) pairs that hold a non-empty About, spelled
/// with the address the answer names; an address the server
/// holds no entry for, or whose About is empty, is simply
/// absent. An `Err` is the lookup itself failing, in user
/// words. Addresses that do not parse are skipped, never
/// fatal: the picker built them from its own roster, so a bad
/// one is a defect to survive, not a fetch to lose.
pub(super) async fn fetch_contacts_about(
    client: &Client,
    jid_strs: &[String],
) -> Result<Vec<(String, String)>, String> {
    let jids: Vec<Jid> = jid_strs.iter().filter_map(|s| s.parse::<Jid>().ok()).collect();
    if jids.is_empty() {
        return Ok(Vec::new());
    }
    let infos = client.contacts().get_user_info(&jids).await.map_err(|e| {
        format!("The contact info did not reach the server: {}", super::util::error_words(&e))
    })?;
    Ok(infos
        .into_values()
        .filter_map(|info| {
            info.status
                .clone()
                .filter(|s| !s.trim().is_empty())
                .map(|about| (info.jid.to_string(), about))
        })
        .collect())
}

/// The outcome of one [`lookup_username`] call, in the
/// shapes the protocol boundary keeps distinct: a resolved
/// person, a definitive no-such-username answer, an account
/// that withheld its identity behind its username key, and
/// a failed lookup (which must never be reported as the
/// second).
pub(super) enum UsernameOutcome {
    /// The username resolved; the chat is ready to open,
    /// with the person's other address form when disclosed.
    Resolved { chat: crate::LiveChat, alt_jid: Option<String> },
    /// No account answers to the username.
    NotFound,
    /// The account exists but withheld its identity until
    /// the lookup repeats with its username key.
    KeyRequired { server_username: Option<String> },
    /// The lookup itself failed, in user words.
    Failed(String),
}

/// Resolves one Meta username to the account behind it
/// through the contacts facade. The chat's title is the
/// certified business name the lookup returns when it
/// returns one, else the `@handle` as the server spelled
/// it (a name is never invented beyond the handle the user
/// asked for). The chat is addressed by the JID the server
/// returned (normally the person's LID, the form this
/// query addresses by); the phone-number counterpart rides
/// along so the app can find a roster chat that already
/// exists under it.
pub(super) async fn lookup_username(
    client: &Client,
    username: &str,
    username_key: Option<&str>,
) -> UsernameOutcome {
    use whatsapp_rust::UsernameLookup;
    let lookup = match client.contacts().find_by_username(username, username_key).await {
        Ok(lookup) => lookup,
        Err(e) => {
            return UsernameOutcome::Failed(format!(
                "The username lookup did not reach the server: {}",
                super::util::error_words(&e)
            ));
        }
    };
    match lookup {
        UsernameLookup::Found(user) => {
            let alt_jid = user.pn_jid.as_ref().map(ToString::to_string);
            let handle = user
                .username
                .as_ref()
                .map(ToString::to_string)
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| username.trim_start_matches('@').to_owned());
            let title = user
                .verified_name
                .as_ref()
                .and_then(|verified| verified.name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| format!("@{handle}"));
            UsernameOutcome::Resolved {
                chat: crate::LiveChat {
                    jid: user.jid.to_string(),
                    title,
                    kind: crate::LiveChatKind::Dm,
                    preview: String::new(),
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
                },
                alt_jid,
            }
        }
        UsernameLookup::KeyRequired { username } => UsernameOutcome::KeyRequired {
            server_username: username.as_ref().map(ToString::to_string).filter(|u| !u.is_empty()),
        },
        _ => UsernameOutcome::NotFound,
    }
}

/// Saves one contact (digits only, international form; the
/// caller normalized it) through the chat-actions facade: the
/// contact app-state mutation the official clients write, so
/// the name syncs to the user's other linked devices and,
/// when `save_on_primary` is set, lands in the phone's own
/// address book. The names go out verbatim, as the form
/// collected them. The outcome is the save's own: success, or
/// the failure in user words.
pub(super) async fn save_contact(
    client: &Client,
    digits: &str,
    full_name: &str,
    first_name: &str,
    save_on_primary: bool,
) -> Result<(), String> {
    let Ok(jid) = format!("{digits}@s.whatsapp.net").parse::<Jid>() else {
        return Err(
            "That does not look like a phone number: use the full international format, digits only."
                .to_owned(),
        );
    };
    client
        .chat_actions()
        .save_contact(
            &jid,
            Some(full_name.to_owned()),
            Some(first_name.to_owned()),
            save_on_primary,
        )
        .await
        .map_err(|e| format!("The contact could not be saved: {}", super::util::error_words(&e)))
}

/// Removes one saved contact (digits only, international
/// form; the caller normalized it) through the chat-actions
/// facade: the contact app-state REMOVE mutation the
/// official clients write, syncing the removal to the
/// user's other linked devices, whose receiving side drops
/// the contact from the address book it syncs. The chat and
/// its messages are untouched. The outcome is the removal's
/// own: success, or the failure in user words.
pub(super) async fn remove_contact(client: &Client, digits: &str) -> Result<(), String> {
    let Ok(jid) = format!("{digits}@s.whatsapp.net").parse::<Jid>() else {
        return Err(
            "That does not look like a phone number: use the full international format, digits only."
                .to_owned(),
        );
    };
    client
        .chat_actions()
        .remove_contact(&jid)
        .await
        .map_err(|e| format!("The contact could not be removed: {}", super::util::error_words(&e)))
}

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_profile(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::FetchVerifiedName { jid } => {
            // Verified-name lookup (see the command's
            // docs). Runs as its own task like the avatar
            // lookup; a transport failure emits nothing,
            // so the app's ask stays retryable.
            let client = ctx.client.clone();
            let events = ctx.events.clone();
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
                ctx.client.clone(),
                ctx.events.clone(),
                jids,
                ctx.identities.clone(),
            );
        }
        BackendCommand::LookupContact { phone } => {
            spawn_contact_lookup(ctx.client.clone(), ctx.events.clone(), phone);
        }
        BackendCommand::LookupUsername { username, username_key } => {
            spawn_username_lookup(ctx.client.clone(), ctx.events.clone(), username, username_key);
        }
        BackendCommand::FetchContactInfo { chat_jid } => {
            // Spawned like the lookups: the usync round
            // trip takes network time and must not stall
            // the serial dispatch loop.
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                fetch_and_emit_contact_info(&client, &events, chat_jid).await;
            });
        }
        BackendCommand::SaveContact {
            phone,
            full_name,
            first_name,
            save_on_primary,
            request_id,
        } => {
            // Contact save (see the command's docs): the command joins the ordered
            // contact queue, whose drain task runs the round trip and emits the outcome.
            let _ = ctx.save_tx.send(super::contact_ops::ContactOp::Save(
                phone,
                full_name,
                first_name,
                save_on_primary,
                request_id,
            ));
        }
        BackendCommand::RemoveContact { phone, request_id } => {
            // Contact removal (see the command's docs): it joins the same ordered
            // contact queue as saves, whose drain task runs the round trip and emits the outcome.
            let _ = ctx.save_tx.send(super::contact_ops::ContactOp::Remove(phone, request_id));
        }
        BackendCommand::FetchOwnProfile => {
            // Answered by a fresh read-back on the profile
            // fetch slot, so a fetch already in flight from
            // the connect is replaced rather than doubled.
            let sink_profile = ctx.events.clone();
            let client_profile = ctx.client.clone();
            spawn_latest(&ctx.own_profile_fetch, async move {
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
            match super::profile::update_own_profile(&ctx.client, name, about, photo).await {
                Ok(()) => {}
                Err(message) => {
                    ctx.events.emit(BackendEvent::OwnProfileSaveFailed { message });
                }
            }
            let profile = super::profile::fetch_own_profile(&ctx.client).await;
            ctx.events.emit(BackendEvent::OwnProfile(profile));
        }
        BackendCommand::FetchContactAbout { chat_jid } => {
            let about = super::profile::fetch_contact_about(&ctx.client, &chat_jid).await;
            ctx.events.emit(BackendEvent::ContactAbout { chat_jid, about });
        }
        BackendCommand::FetchContactsAbout { jids } => {
            spawn_contacts_about_fetch(ctx.client.clone(), ctx.events.clone(), jids);
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use crate::BackendCommand;

use super::heal_titles::heal_titles_with_retry;
use super::util::spawn_latest;
/// Spawns the number lookup as its own task (see
/// [`spawn_username_lookup`]): the usync round trip takes
/// network time, so it never blocks the command loop.
pub(super) fn spawn_contact_lookup(
    client: std::sync::Arc<Client>,
    events: crate::EventSink,
    phone: String,
) {
    // Number lookup (see the command's docs).
    // Runs as its own task: the usync round trip
    // takes network time.
    tokio::spawn(async move {
        match crate::phone_digits(&phone) {
            None => events.emit(BackendEvent::ContactLookupFailed {
                phone,
                message: "That does not look like a phone number: \
                          use the full international format, digits only."
                    .to_owned(),
            }),
            Some(digits) => match lookup_contact(&client, &digits).await {
                ContactOutcome::Resolved { chat, alt_jid } => {
                    events.emit(BackendEvent::ContactResolved { chat, alt_jid });
                }
                ContactOutcome::NotFound => {
                    events.emit(BackendEvent::ContactNotFound { phone });
                }
                ContactOutcome::Failed(message) => {
                    events.emit(BackendEvent::ContactLookupFailed { phone, message });
                }
            },
        }
    });
}

/// Spawns the username lookup as its own task, like the
/// number lookup.
pub(super) fn spawn_username_lookup(
    client: std::sync::Arc<Client>,
    events: crate::EventSink,
    username: String,
    username_key: Option<String>,
) {
    // Username lookup (see the command's docs).
    // Runs as its own task like the number lookup.
    tokio::spawn(async move {
        match lookup_username(&client, &username, username_key.as_deref()).await {
            UsernameOutcome::Resolved { chat, alt_jid } => {
                events.emit(BackendEvent::ContactResolved { chat, alt_jid });
            }
            UsernameOutcome::NotFound => {
                events.emit(BackendEvent::UsernameNotFound { username });
            }
            UsernameOutcome::KeyRequired { server_username } => {
                events.emit(BackendEvent::UsernameKeyRequired { username, server_username });
            }
            UsernameOutcome::Failed(message) => {
                events.emit(BackendEvent::UsernameLookupFailed { username, message });
            }
        }
    });
}

/// Fetches one contact's public identity and emits the
/// answer: the identity (or the server's no-entry answer)
/// as a ContactInfo event, a failure as ContactInfoFailed.
pub(super) async fn fetch_and_emit_contact_info(
    client: &Client,
    events: &crate::EventSink,
    chat_jid: String,
) {
    match fetch_contact_info(client, &chat_jid).await {
        Ok(info) => events.emit(crate::BackendEvent::ContactInfo { chat_jid, info }),
        Err(message) => {
            events.emit(crate::BackendEvent::ContactInfoFailed { chat_jid, message });
        }
    }
}

/// Fetches many contacts' About texts and emits the
/// answer: the pairs holding a non-empty About as a
/// ContactsAbout event, a failure as
/// ContactsAboutFailed.
pub(super) async fn fetch_and_emit_contacts_about(
    client: &Client,
    events: &crate::EventSink,
    jids: Vec<String>,
) {
    match fetch_contacts_about(client, &jids).await {
        Ok(abouts) => events.emit(crate::BackendEvent::ContactsAbout { abouts }),
        Err(message) => events.emit(crate::BackendEvent::ContactsAboutFailed { message }),
    }
}

/// Spawns the bulk About lookup as its own task, like
/// FetchContactInfo: the user-info round trip takes
/// network time and must not stall the serial dispatch
/// loop, where a Disconnect queued behind it would wait
/// out the lookup while the app has already entered
/// LoggingOut and will not issue it again.
pub(super) fn spawn_contacts_about_fetch(
    client: std::sync::Arc<Client>,
    events: crate::EventSink,
    jids: Vec<String>,
) {
    tokio::spawn(async move {
        fetch_and_emit_contacts_about(&client, &events, jids).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // The USync response types are `#[non_exhaustive]` in the
    // library, so no response fixture can be constructed here;
    // `about_from_usync` is covered by compilation against the
    // pinned library types and by the live retest, not by a
    // fixture test. What can be proven offline is the download
    // gate: a URL the gate refuses must yield no picture and no
    // request.
    #[test]
    fn picture_download_refuses_urls_the_gate_rejects() {
        assert_eq!(download_picture("http://8.8.8.8/pic.jpg"), None);
        assert_eq!(download_picture("https://127.0.0.1/pic.jpg"), None);
        assert_eq!(download_picture("https://10.0.0.5/pic.jpg"), None);
        assert_eq!(download_picture("not a url"), None);
    }
}
