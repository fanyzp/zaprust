//! The WhatsApp backend's group permission surface: the
//! five permission setters and the invite-link preview,
//! answered from fresh group metadata like the member list.

use whatsapp_rust::prelude::*;

use super::util::error_words;
use crate::{BackendEvent, EventSink};

/// The `GroupPermissionsState` event one group's metadata
/// carries: the permission settings beyond announce and
/// locked, read in the forms the app's switches use.
pub(super) fn group_permissions_event(
    chat_jid: &str,
    meta: &whatsapp_rust::GroupMetadata,
) -> BackendEvent {
    BackendEvent::GroupPermissionsState {
        chat_jid: chat_jid.to_owned(),
        member_add_admins_only: matches!(
            meta.member_add_mode,
            Some(whatsapp_rust::MemberAddMode::AdminAdd)
        ),
        member_link_admins_only: matches!(
            meta.member_link_mode,
            Some(whatsapp_rust::MemberLinkMode::AdminLink)
        ),
        no_frequently_forwarded: meta.no_frequently_forwarded,
        allow_admin_reports: meta.allow_admin_reports,
        limit_sharing: meta.is_limit_sharing_enabled,
    }
}

/// Re-reports one group's permission settings from a fresh
/// metadata fetch, after a setter changed them server-side.
/// Best-effort like `emit_community_structure`: a failed
/// fetch leaves the last known settings in place rather than
/// failing the operation that already succeeded.
pub(super) async fn emit_group_permissions(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    chat_jid: &str,
) {
    let Ok(parsed) = chat_jid.parse::<Jid>() else { return };
    if let Ok(meta) = client.groups().fetch_metadata(&parsed).await {
        events.emit(group_permissions_event(chat_jid, &meta));
    }
}

/// The set-member-add-mode command: who can add members
/// to a group, answered with a fresh `GroupPermissionsState`
/// fetch after the setter lands.
pub(super) async fn set_member_add_mode(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    admins_only: bool,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => {
            let mode = if admins_only {
                whatsapp_rust::MemberAddMode::AdminAdd
            } else {
                whatsapp_rust::MemberAddMode::AllMemberAdd
            };
            match client.groups().set_member_add_mode(jid, mode).await {
                Ok(()) => emit_group_permissions(client, events, chat_jid).await,
                Err(e) => events.emit(BackendEvent::Error {
                    message: format!("Changing who can add members failed: {}", error_words(&e)),
                }),
            }
        }
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The set-member-link-mode command: who can share a
/// group's invite link, answered with a fresh
/// `GroupPermissionsState` fetch after the setter lands.
pub(super) async fn set_member_link_mode(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    admins_only: bool,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => {
            let mode = if admins_only {
                whatsapp_rust::MemberLinkMode::AdminLink
            } else {
                whatsapp_rust::MemberLinkMode::AllMemberLink
            };
            match client.groups().set_member_link_mode(&jid, mode).await {
                Ok(()) => emit_group_permissions(client, events, chat_jid).await,
                Err(e) => events.emit(BackendEvent::Error {
                    message: format!(
                        "Changing who can share the invite link failed: {}",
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

/// The set-no-frequently-forwarded command, answered with
/// a fresh `GroupPermissionsState` fetch after the setter
/// lands.
pub(super) async fn set_no_frequently_forwarded(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    restrict: bool,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => match client.groups().set_no_frequently_forwarded(jid, restrict).await {
            Ok(()) => emit_group_permissions(client, events, chat_jid).await,
            Err(e) => events.emit(BackendEvent::Error {
                message: format!(
                    "Changing the forwarded messages setting failed: {}",
                    error_words(&e)
                ),
            }),
        },
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The set-allow-admin-reports command: whether members
/// can send messages to the group's admins for review,
/// answered with a fresh `GroupPermissionsState` fetch
/// after the setter lands.
pub(super) async fn set_allow_admin_reports(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    allow: bool,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => match client.groups().set_allow_admin_reports(jid, allow).await {
            Ok(()) => emit_group_permissions(client, events, chat_jid).await,
            Err(e) => events.emit(BackendEvent::Error {
                message: format!("Changing the admin review setting failed: {}", error_words(&e)),
            }),
        },
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The set-limit-sharing command, answered with a fresh
/// `GroupPermissionsState` fetch after the setter lands.
pub(super) async fn set_limit_sharing(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    enabled: bool,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => match client.groups().set_limit_sharing(&jid, enabled).await {
            Ok(()) => emit_group_permissions(client, events, chat_jid).await,
            Err(e) => events.emit(BackendEvent::Error {
                message: format!("Changing the limit sharing setting failed: {}", error_words(&e)),
            }),
        },
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The fetch-invite-info command: what an invite link
/// points at, without joining it.
pub(super) async fn fetch_group_invite_info(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    link: &str,
) {
    match client.groups().get_invite_info(link).await {
        Ok(meta) => {
            let member_count = meta.participant_count.unwrap_or(meta.participants.len() as u32);
            events.emit(BackendEvent::GroupInviteInfo {
                link: link.to_owned(),
                group_jid: meta.id.to_string(),
                title: meta
                    .subject
                    .clone()
                    .filter(|subject| !subject.trim().is_empty())
                    .unwrap_or_else(|| "Group".to_owned()),
                member_count,
            });
        }
        Err(e) => events.emit(BackendEvent::GroupInviteInfoFailed {
            link: link.to_owned(),
            message: format!("That invite link could not be checked: {}", error_words(&e)),
        }),
    }
}
