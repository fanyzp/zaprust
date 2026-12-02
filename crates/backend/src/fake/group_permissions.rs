//! Fake group permission command handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;



pub(super) fn try_handle_group_permissions(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::SetGroupAnnounce { chat_jid, announce } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("group_announce:{chat_jid}:{announce}"));
            }
            let modes = ctx.mode_state.entry(chat_jid.clone()).or_insert((false, false));
            modes.0 = announce;
            let (announce, locked) = *modes;
            ctx.events.emit(BackendEvent::GroupModesState { chat_jid, announce, locked });
        }
        BackendCommand::SetGroupLocked { chat_jid, locked } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("group_locked:{chat_jid}:{locked}"));
            }
            let modes = ctx.mode_state.entry(chat_jid.clone()).or_insert((false, false));
            modes.1 = locked;
            let (announce, locked) = *modes;
            ctx.events.emit(BackendEvent::GroupModesState { chat_jid, announce, locked });
        }
        BackendCommand::SetMembershipApproval { chat_jid, enabled } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("membership_approval:{chat_jid}:{enabled}"));
            }
            ctx.approval_state.insert(chat_jid.clone(), enabled);
            ctx.events.emit(BackendEvent::GroupApprovalState { chat_jid, enabled });
        }
        BackendCommand::FetchJoinRequests { chat_jid } => {
            let requests = ctx.join_request_state.get(&chat_jid).cloned().unwrap_or_default();
            ctx.events.emit(BackendEvent::JoinRequests { chat_jid, requests });
        }
        BackendCommand::ReviewJoinRequest { chat_jid, participant, approve } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!("review_join_request:{chat_jid}:{participant}:{approve}"),
                );
            }
            let mut approved_name = None;
            if let Some(list) = ctx.join_request_state.get_mut(&chat_jid) {
                if let Some(pos) = list.iter().position(|(j, _)| j == &participant) {
                    let (_, name) = list.remove(pos);
                    if approve {
                        approved_name = Some(name);
                    }
                }
            }
            if let Some(name) = approved_name {
                let members =
                    ctx.group_state.entry(chat_jid.clone()).or_insert_with(default_members);
                if !members.iter().any(|(j, _, _, _)| j == &participant) {
                    members.push((participant.clone(), name, false, None));
                    let members = members.clone();
                    ctx.events.emit(BackendEvent::GroupMembers {
                        own_label: ctx.own_label_state.get(&chat_jid).cloned(),
                        chat_jid: chat_jid.clone(),
                        members,
                        own_admin: true,
                    });
                }
            }
            let requests = ctx.join_request_state.get(&chat_jid).cloned().unwrap_or_default();
            ctx.events.emit(BackendEvent::JoinRequests { chat_jid, requests });
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
