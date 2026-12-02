//! Community session operations.


use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent, LiveChat, LiveChatKind, ParticipantOp};
use super::util::error_words;

#[cfg(feature = "calls")]
use super::util::{error_words, parse_address, unix_now};

/// Re-reports one group's community structure from a fresh
/// metadata fetch, after a link or unlink changed it
/// server-side. Best-effort: a failed fetch leaves the last
/// known structure in place rather than failing the operation
/// that already succeeded.
pub(super) async fn emit_community_structure(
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

pub(super) async fn try_handle_community(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::CreateCommunity { name } => {
            match whatsapp_rust::CreateCommunityOptions::new(name.clone()) {
                Ok(options) => match ctx.client.community().create(options).await {
                    Ok(result) => {
                        ctx.events.emit(BackendEvent::CommunityCreated {
                            jid: result.metadata.id.to_string(),
                            name,
                        });
                    }
                    Err(e) => ctx.events.emit(BackendEvent::Error {
                        message: format!(
                            "Creating the community failed: {}",
                            error_words(&e)
                        ),
                    }),
                },
                Err(e) => ctx.events.emit(BackendEvent::Error {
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
                    match ctx.client.community().link_subgroups(parent, &groups).await {
                        Ok(result) => {
                            let linked: Vec<String> =
                                result.linked_jids.iter().map(|j| j.to_string()).collect();
                            ctx.events.emit(BackendEvent::CommunityGroupsLinked {
                                community_jid: community_jid.clone(),
                                linked: linked.clone(),
                                failed: result
                                    .failed_groups
                                    .iter()
                                    .map(|f| (f.jid.to_string(), f.code))
                                    .collect(),
                            });
                            for group in &linked {
                                emit_community_structure(&ctx.client, &ctx.events, group).await;
                            }
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Linking the group failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                (Err(e), _) | (_, Err(e)) => ctx.events.emit(BackendEvent::Error {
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
                    match ctx.client.community().unlink_subgroups(parent, &groups, false).await
                    {
                        Ok(result) => {
                            let unlinked: Vec<String> = result
                                .unlinked_jids
                                .iter()
                                .map(|j| j.to_string())
                                .collect();
                            ctx.events.emit(BackendEvent::CommunityGroupsUnlinked {
                                community_jid: community_jid.clone(),
                                unlinked: unlinked.clone(),
                                failed: result
                                    .failed_groups
                                    .iter()
                                    .map(|f| (f.jid.to_string(), f.code))
                                    .collect(),
                            });
                            for group in &unlinked {
                                emit_community_structure(&ctx.client, &ctx.events, group).await;
                            }
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Unlinking the group failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                (Err(e), _) | (_, Err(e)) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::CreateCommunitySubgroup { community_jid, name } => {
            match community_jid.parse::<Jid>() {
                Ok(parent) => {
                    match ctx.client
                        .community()
                        .create_subgroup(name.clone(), &[], parent)
                        .await
                    {
                        Ok(result) => {
                            let meta = result.metadata;
                            ctx.events.emit(BackendEvent::CommunitySubgroupCreated {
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
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Creating the subgroup failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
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
                    match ctx.client.community().remove_participants(parent, &parts).await {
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
                            ctx.events.emit(BackendEvent::CommunityParticipantsRemoved {
                                community_jid: community_jid.clone(),
                                participants: removed,
                            });
                            let refused = super::groups::participant_refusals(
                                ParticipantOp::Remove,
                                &changes,
                            );
                            if !refused.is_empty() {
                                ctx.events.emit(BackendEvent::ParticipantsRefused {
                                    chat_jid: community_jid.clone(),
                                    op: ParticipantOp::Remove,
                                    refused,
                                });
                            }
                            emit_group_members(&ctx.client, &ctx.events, &community_jid).await;
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Removing the member failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                (Err(e), _) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid community address: {}", error_words(&e)),
                }),
                (_, Err(e)) => ctx.events.emit(BackendEvent::Error { message: e }),
            }
        }
        BackendCommand::DeactivateCommunity { community_jid } => {
            match community_jid.parse::<Jid>() {
                Ok(parent) => match ctx.client.community().deactivate(parent).await {
                    Ok(()) => {
                        ctx.events.emit(BackendEvent::CommunityDeactivated {
                            community_jid: community_jid.clone(),
                        });
                    }
                    Err(e) => ctx.events.emit(BackendEvent::Error {
                        message: format!(
                            "Deactivating the community failed: {}",
                            error_words(&e)
                        ),
                    }),
                },
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid community address: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::groups::emit_group_members;

use super::util::{parse_address, unix_now};
