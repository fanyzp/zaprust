//! Community session operations.

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent, EventSink, LiveChat, LiveChatKind, ParticipantOp};

use super::translate::participant_name;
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

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_community(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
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
                        message: format!("Creating the community failed: {}", error_words(&e)),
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
                group_jids.iter().map(|g| g.parse::<Jid>()).collect::<Result<Vec<Jid>, _>>(),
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
                            message: format!("Linking the group failed: {}", error_words(&e)),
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
                group_jids.iter().map(|g| g.parse::<Jid>()).collect::<Result<Vec<Jid>, _>>(),
            );
            match parsed {
                (Ok(parent), Ok(groups)) => {
                    match ctx.client.community().unlink_subgroups(parent, &groups, false).await {
                        Ok(result) => {
                            let unlinked: Vec<String> =
                                result.unlinked_jids.iter().map(|j| j.to_string()).collect();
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
                            message: format!("Unlinking the group failed: {}", error_words(&e)),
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
                    match ctx.client.community().create_subgroup(name.clone(), &[], parent).await {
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
                            message: format!("Creating the subgroup failed: {}", error_words(&e)),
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
                participants.iter().map(|p| parse_address(p)).collect::<Result<Vec<Jid>, String>>(),
            );
            match parsed {
                (Ok(parent), Ok(parts)) => {
                    match ctx.client.community().remove_participants(parent, &parts).await {
                        Ok(changes) => {
                            // Per-participant answers, like the group change: the
                            // removed event names only who actually left, and the
                            // refused half is reported by name instead of being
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
                            message: format!("Removing the member failed: {}", error_words(&e)),
                        }),
                    }
                }
                (Err(e), _) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid community address: {}", error_words(&e)),
                }),
                (_, Err(e)) => ctx.events.emit(BackendEvent::Error { message: e }),
            }
        }
        BackendCommand::FetchParticipatingCommunities => {
            fetch_participating(&ctx.client, &ctx.events).await;
        }
        BackendCommand::FetchCommunitySubgroups { community_jid } => {
            fetch_subgroups(&ctx.client, &ctx.events, community_jid).await;
        }
        BackendCommand::JoinCommunitySubgroup { community_jid, subgroup_jid } => {
            join_subgroup(&ctx.client, &ctx.events, community_jid, subgroup_jid).await;
        }
        BackendCommand::FetchCommunityLinkedParticipants { community_jid } => {
            fetch_linked(&ctx.client, &ctx.events, community_jid).await;
        }
        BackendCommand::DeactivateCommunity { community_jid } => {
            deactivate(ctx, community_jid).await;
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::groups::emit_group_members;

/// Deactivate a community (moved unchanged from the
/// session's command match).
async fn deactivate(ctx: &mut super::session::SessionCtx<'_>, community_jid: String) {
    match community_jid.parse::<Jid>() {
        Ok(parent) => match ctx.client.community().deactivate(parent).await {
            Ok(()) => {
                ctx.events.emit(BackendEvent::CommunityDeactivated {
                    community_jid: community_jid.clone(),
                });
            }
            Err(e) => ctx.events.emit(BackendEvent::Error {
                message: format!("Deactivating the community failed: {}", error_words(&e)),
            }),
        },
        Err(e) => ctx.events.emit(BackendEvent::Error {
            message: format!("Invalid community address: {}", error_words(&e)),
        }),
    }
}

/// The participating list is the source of truth for the
/// set; the full metadata fetch only enriches it.
pub(super) async fn fetch_participating(client: &whatsapp_rust::Client, events: &EventSink) {
    // The participating list is the source of
    // truth for the set; the full metadata fetch
    // only enriches it (name, description, count).
    // A metadata failure degrades to the slim
    // list rather than failing the whole query.
    match client.community().list_participating().await {
        Ok(overviews) => {
            let metadata =
                client.community().fetch_participating_metadata().await.unwrap_or_default();
            let communities = overviews
                .iter()
                .map(|overview| {
                    let meta = metadata.get(&overview.id);
                    crate::CommunityOverview {
                        jid: overview.id.to_string(),
                        name: meta
                            .and_then(|m| m.subject.clone())
                            .or_else(|| overview.subject.clone())
                            .filter(|s| !s.trim().is_empty()),
                        description: meta
                            .and_then(|m| m.description.clone())
                            .filter(|s| !s.trim().is_empty()),
                        participant_count: meta
                            .and_then(|m| m.participant_count)
                            .or(overview.participant_count),
                    }
                })
                .collect();
            events.emit(BackendEvent::ParticipatingCommunities { communities });
        }
        Err(e) => events.emit(BackendEvent::CommunityQueryFailed {
            community_jid: None,
            message: format!("Fetching the communities failed: {}", error_words(&e)),
        }),
    }
}

/// One community's subgroups, with the dedicated count
/// query filling counts the subgroup list did not carry.
pub(super) async fn fetch_subgroups(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    community_jid: String,
) {
    match community_jid.parse::<Jid>() {
        Ok(parent) => match client.community().get_subgroups(&parent).await {
            Ok(subgroups) => {
                // The dedicated count query fills
                // counts the subgroup list itself
                // did not carry; its failure leaves
                // the listed counts standing.
                let counts: std::collections::HashMap<String, u32> = client
                    .community()
                    .get_subgroup_participant_counts(&parent)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(jid, count)| (jid.to_string(), count))
                    .collect();
                let infos: Vec<crate::CommunitySubgroupInfo> = subgroups
                    .iter()
                    .map(|sg| crate::CommunitySubgroupInfo {
                        jid: sg.id.to_string(),
                        subject: sg.subject.clone(),
                        participant_count: sg
                            .participant_count
                            .or_else(|| counts.get(&sg.id.to_string()).copied()),
                        is_default_sub_group: sg.is_default_sub_group,
                        is_general_chat: sg.is_general_chat,
                        is_hidden_group: sg.is_hidden_group,
                    })
                    .collect();
                for info in &infos {
                    events.emit(BackendEvent::ChatCommunity {
                        chat_jid: info.jid.clone(),
                        parent_jid: Some(community_jid.clone()),
                        is_parent: false,
                    });
                }
                events.emit(BackendEvent::CommunitySubgroups {
                    community_jid: community_jid.clone(),
                    subgroups: infos,
                });
            }
            Err(e) => events.emit(BackendEvent::CommunityQueryFailed {
                community_jid: Some(community_jid.clone()),
                message: format!("Fetching the community groups failed: {}", error_words(&e)),
            }),
        },
        Err(e) => events.emit(BackendEvent::CommunityQueryFailed {
            community_jid: Some(community_jid.clone()),
            message: format!("Invalid community address: {}", error_words(&e)),
        }),
    }
}

/// Join one of a community's subgroups: a landed join
/// answers with the roster entry, an approval-gated join
/// with the approval-required event.
pub(super) async fn join_subgroup(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    community_jid: String,
    subgroup_jid: String,
) {
    let parsed = (community_jid.parse::<Jid>(), subgroup_jid.parse::<Jid>());
    match parsed {
        (Ok(parent), Ok(subgroup)) => {
            match client.community().join_subgroup(parent, subgroup).await {
                Ok(meta) => {
                    events.emit(BackendEvent::CommunitySubgroupJoined {
                        community_jid: community_jid.clone(),
                        group: LiveChat {
                            jid: meta.id.to_string(),
                            title: meta
                                .subject
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_default(),
                            kind: LiveChatKind::Group,
                            preview: String::new(),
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
                Err(whatsapp_rust::CommunityError::MembershipApprovalRequired(_)) => {
                    events.emit(BackendEvent::CommunitySubgroupJoinApprovalRequired {
                        community_jid: community_jid.clone(),
                        subgroup_jid: subgroup_jid.clone(),
                    });
                }
                Err(e) => events.emit(BackendEvent::Error {
                    message: format!("Joining the group failed: {}", error_words(&e)),
                }),
            }
        }
        (Err(e), _) | (_, Err(e)) => events.emit(BackendEvent::Error {
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The participants across all of a community's linked
/// groups, as group member rows.
pub(super) async fn fetch_linked(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    community_jid: String,
) {
    match community_jid.parse::<Jid>() {
        Ok(parent) => match client.community().get_linked_groups_participants(parent).await {
            Ok(participants) => {
                let members: Vec<crate::GroupMemberRow> = participants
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
                    .collect();
                events.emit(BackendEvent::CommunityLinkedParticipants {
                    community_jid: community_jid.clone(),
                    members,
                });
            }
            Err(e) => events.emit(BackendEvent::CommunityQueryFailed {
                community_jid: Some(community_jid.clone()),
                message: format!("Fetching the community members failed: {}", error_words(&e)),
            }),
        },
        Err(e) => events.emit(BackendEvent::CommunityQueryFailed {
            community_jid: Some(community_jid.clone()),
            message: format!("Invalid community address: {}", error_words(&e)),
        }),
    }
}
