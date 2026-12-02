//! Fake community command handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;



pub(super) fn try_handle_community(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::CreateCommunity { name } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("create_community:{name}"));
            }
            ctx.community_counter += 1;
            let new_jid = format!("300000000{}@g.us", ctx.community_counter);
            ctx.events.emit(BackendEvent::CommunityCreated { jid: new_jid, name });
        }
        BackendCommand::LinkCommunityGroups { community_jid, group_jids } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "link_community_groups:{community_jid}:{}",
                        group_jids.join(",")
                    ),
                );
            }
            let mut linked = Vec::new();
            let mut failed = Vec::new();
            for group_jid in &group_jids {
                match ctx.chat_state.get_mut(group_jid) {
                    Some(chat)
                        if chat.kind == LiveChatKind::Group
                            && *group_jid != community_jid =>
                    {
                        chat.parent_jid = Some(community_jid.clone());
                        linked.push(group_jid.clone());
                    }
                    _ => failed.push((group_jid.clone(), 404)),
                }
            }
            ctx.events.emit(BackendEvent::CommunityGroupsLinked {
                community_jid: community_jid.clone(),
                linked: linked.clone(),
                failed,
            });
            for group_jid in &linked {
                ctx.events.emit(BackendEvent::ChatCommunity {
                    chat_jid: group_jid.clone(),
                    parent_jid: Some(community_jid.clone()),
                    is_parent: false,
                });
            }
        }
        BackendCommand::UnlinkCommunityGroups { community_jid, group_jids } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "unlink_community_groups:{community_jid}:{}",
                        group_jids.join(",")
                    ),
                );
            }
            let mut unlinked = Vec::new();
            let mut failed = Vec::new();
            for group_jid in &group_jids {
                match ctx.chat_state.get_mut(group_jid) {
                    Some(chat)
                        if chat.parent_jid.as_deref() == Some(community_jid.as_str()) =>
                    {
                        chat.parent_jid = None;
                        unlinked.push(group_jid.clone());
                    }
                    _ => failed.push((group_jid.clone(), 404)),
                }
            }
            ctx.events.emit(BackendEvent::CommunityGroupsUnlinked {
                community_jid: community_jid.clone(),
                unlinked: unlinked.clone(),
                failed,
            });
            for group_jid in &unlinked {
                ctx.events.emit(BackendEvent::ChatCommunity {
                    chat_jid: group_jid.clone(),
                    parent_jid: None,
                    is_parent: false,
                });
            }
        }
        BackendCommand::CreateCommunitySubgroup { community_jid, name } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("create_community_subgroup:{community_jid}:{name}"));
            }
            ctx.subgroup_counter += 1;
            let new_jid = format!("400000000{}@g.us", ctx.subgroup_counter);
            let group = LiveChat {
                jid: new_jid.clone(),
                title: name.clone(),
                kind: LiveChatKind::Group,
                preview: "Group created".to_owned(),
                preview_sender: None,
                timestamp: 1_700_000_500,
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
            };
            ctx.chat_state.insert(new_jid, group.clone());
            ctx.events.emit(BackendEvent::CommunitySubgroupCreated { community_jid, group });
        }
        BackendCommand::RemoveCommunityParticipants { community_jid, participants } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "remove_community_participants:{community_jid}:{}",
                        participants.join(",")
                    ),
                );
            }
            // Scripted refusal, the group-change
            // convention: an address carrying "refused"
            // is refused per participant while the rest
            // are removed, like the real backend's
            // per-participant answers.
            let (effective, refused): (Vec<&String>, Vec<&String>) =
                participants.iter().partition(|p| !p.contains("refused"));
            // Removal covers the parent group and every
            // linked subgroup, like the real backend.
            let affected: Vec<String> = ctx.chat_state
                .values()
                .filter(|c| {
                    c.jid == community_jid
                        || c.parent_jid.as_deref() == Some(community_jid.as_str())
                })
                .map(|c| c.jid.clone())
                .collect();
            for jid in &affected {
                if let Some(members) = ctx.group_state.get_mut(jid) {
                    members.retain(|(j, _, _, _)| !effective.contains(&j));
                }
            }
            ctx.events.emit(BackendEvent::CommunityParticipantsRemoved {
                community_jid: community_jid.clone(),
                participants: effective.iter().map(|p| (*p).clone()).collect(),
            });
            if !refused.is_empty() {
                ctx.events.emit(BackendEvent::ParticipantsRefused {
                    chat_jid: community_jid.clone(),
                    op: crate::ParticipantOp::Remove,
                    refused: refused
                        .iter()
                        .map(|p| ((*p).clone(), "not on WhatsApp".to_owned()))
                        .collect(),
                });
            }
            let members = ctx.group_state
                .entry(community_jid.clone())
                .or_insert_with(default_members)
                .clone();
            ctx.events.emit(BackendEvent::GroupMembers {
                own_label: ctx.own_label_state.get(&community_jid).cloned(),
                chat_jid: community_jid,
                members,
                own_admin: true,
            });
        }
        BackendCommand::DeactivateCommunity { community_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("deactivate_community:{community_jid}"));
            }
            // Subgroups survive as ordinary groups; only
            // the parent chat goes away.
            for chat in ctx.chat_state.values_mut() {
                if chat.parent_jid.as_deref() == Some(community_jid.as_str()) {
                    chat.parent_jid = None;
                }
            }
            ctx.chat_state.remove(&community_jid);
            ctx.group_state.remove(&community_jid);
            ctx.events.emit(BackendEvent::CommunityDeactivated { community_jid });
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
