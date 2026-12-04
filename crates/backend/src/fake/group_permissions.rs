//! Fake group permission command handlers.

use crate::{BackendCommand, BackendEvent};

use super::*;

/// Emits one group's current permission settings.
fn emit_permissions(ctx: &FakeCtx<'_>, chat_jid: &str) {
    let (add, link, forwarded, reports, sharing) =
        ctx.permission_state.get(chat_jid).copied().unwrap_or_default();
    ctx.events.emit(BackendEvent::GroupPermissionsState {
        chat_jid: chat_jid.to_owned(),
        member_add_admins_only: add,
        member_link_admins_only: link,
        no_frequently_forwarded: forwarded,
        allow_admin_reports: reports,
        limit_sharing: sharing,
    });
}

/// Reports one group's permission settings alongside its
/// member list answer.
pub(super) fn report_permissions(ctx: &FakeCtx<'_>, chat_jid: &str) {
    emit_permissions(ctx, chat_jid);
}

/// Logs one permission setter command in the fake's
/// command log, in the log's own spelling.
fn log_command(ctx: &FakeCtx<'_>, entry: String) {
    if let Some(log) = &ctx.command_log {
        log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(entry);
    }
}

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_group_permissions(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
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
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("review_join_request:{chat_jid}:{participant}:{approve}"));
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

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_group_permission_setters(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::SetGroupMemberAddMode { chat_jid, admins_only } => {
            log_command(ctx, format!("group_member_add_mode:{chat_jid}:{admins_only}"));
            ctx.permission_state.entry(chat_jid.clone()).or_default().0 = admins_only;
            emit_permissions(ctx, &chat_jid);
        }
        BackendCommand::SetGroupMemberLinkMode { chat_jid, admins_only } => {
            log_command(ctx, format!("group_member_link_mode:{chat_jid}:{admins_only}"));
            ctx.permission_state.entry(chat_jid.clone()).or_default().1 = admins_only;
            emit_permissions(ctx, &chat_jid);
        }
        BackendCommand::SetGroupNoFrequentlyForwarded { chat_jid, restrict } => {
            log_command(ctx, format!("group_no_frequently_forwarded:{chat_jid}:{restrict}"));
            ctx.permission_state.entry(chat_jid.clone()).or_default().2 = restrict;
            emit_permissions(ctx, &chat_jid);
        }
        BackendCommand::SetGroupAllowAdminReports { chat_jid, allow } => {
            log_command(ctx, format!("group_allow_admin_reports:{chat_jid}:{allow}"));
            ctx.permission_state.entry(chat_jid.clone()).or_default().3 = allow;
            emit_permissions(ctx, &chat_jid);
        }
        BackendCommand::SetGroupLimitSharing { chat_jid, enabled } => {
            log_command(ctx, format!("group_limit_sharing:{chat_jid}:{enabled}"));
            ctx.permission_state.entry(chat_jid.clone()).or_default().4 = enabled;
            emit_permissions(ctx, &chat_jid);
        }
        BackendCommand::FetchGroupInviteInfo { link } => {
            log_command(ctx, format!("group_invite_info:{link}"));
            let code = link.rsplit('/').next().unwrap_or("").trim();
            if code.is_empty() || code.contains("invalid") || code.contains("revoked") {
                ctx.events.emit(BackendEvent::GroupInviteInfoFailed {
                    link,
                    message: "That invite link could not be checked: the invite link is invalid or revoked."
                        .to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::GroupInviteInfo {
                    link,
                    group_jid: "10000000077@g.us".to_owned(),
                    title: "Joined via link".to_owned(),
                    member_count: 3,
                });
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
