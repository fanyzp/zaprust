//! Fake group fixtures and command handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;

/// A deterministic fake invite code for a group, changing with
/// each reset generation so a reset visibly mints a new link.
pub(super) fn fake_invite_code(chat_jid: &str, generation: u32) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyz";
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in chat_jid.bytes().chain(generation.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut out = String::with_capacity(22);
    let mut state = hash;
    for _ in 0..22 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push(ALPHABET[(state % ALPHABET.len() as u64) as usize] as char);
    }
    out
}

/// The scripted group's default member rows: (jid, name,
/// admin, member label). Emma carries a label so the member
/// label surface is visible in demo mode.
pub(super) fn default_members() -> Vec<crate::GroupMemberRow> {
    vec![
        ("10000000001@s.whatsapp.net".to_owned(), "Sarah Miller".to_owned(), true, None),
        ("10000000004@s.whatsapp.net".to_owned(), "Mike Johnson".to_owned(), false, None),
        (
            "10000000007@s.whatsapp.net".to_owned(),
            "Emma Wilson".to_owned(),
            false,
            Some("Design".to_owned()),
        ),
    ]
}

/// One scripted participant in a fake group or link call.
#[derive(Debug, Clone)]
pub(super) struct FakeParticipant {
    pub(super)jid: String,
    pub(super)state: String,
    pub(super)hand_raised: bool,
    pub(super)sharing: bool,
}

/// The scripted group call's roster at ring time: the DM
/// contact plus the two scripted members, all ringing.
pub(super) fn scripted_group_participants() -> Vec<FakeParticipant> {
    [FAKE_DM_JID, FAKE_MEMBER2_JID, FAKE_MEMBER3_JID]
        .iter()
        .map(|jid| FakeParticipant {
            jid: (*jid).to_owned(),
            state: "ringing".to_owned(),
            hand_raised: false,
            sharing: false,
        })
        .collect()
}

pub(super) fn try_handle_groups(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::CreateGroup { name, participants } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("create_group:{name}:{}", participants.len()));
            }
            ctx.group_counter += 1;
            let new_jid = format!("200000000{}@g.us", ctx.group_counter);
            ctx.group_state.insert(
                new_jid.clone(),
                participants
                    .iter()
                    .map(|p| (p.clone(), String::new(), false, None))
                    .collect(),
            );
            ctx.chat_state.insert(
                new_jid.clone(),
                LiveChat {
                    jid: new_jid.clone(),
                    title: name.clone(),
                    kind: LiveChatKind::Group,
                    from_history: false,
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
                    parent_jid: None,
                    is_parent: false,
                },
            );
            ctx.events.emit(BackendEvent::ChatUpsert(LiveChat {
                jid: new_jid,
                title: name,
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
                parent_jid: None,
                is_parent: false,
                from_history: false,
            }));
        }
        BackendCommand::GroupParticipants { chat_jid, participants, op } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "group_participants:{chat_jid}:{op:?}:{}",
                        participants.join(",")
                    ),
                );
            }
            // Scripted refusal, the add-with-history
            // convention: an address carrying "refused"
            // is refused per participant (not on
            // WhatsApp) while the rest of the change
            // lands, like the real backend's
            // per-participant answers.
            let (effective, refused): (Vec<&String>, Vec<&String>) =
                participants.iter().partition(|p| !p.contains("refused"));
            let members =
                ctx.group_state.entry(chat_jid.clone()).or_insert_with(default_members);
            match op {
                crate::ParticipantOp::Add => {
                    for p in &effective {
                        if !members.iter().any(|(j, _, _, _)| j == *p) {
                            members.push(((*p).clone(), String::new(), false, None));
                        }
                    }
                }
                crate::ParticipantOp::Remove => {
                    members.retain(|(j, _, _, _)| !effective.contains(&j));
                }
                crate::ParticipantOp::Promote => {
                    for m in members.iter_mut() {
                        if effective.contains(&&m.0) {
                            m.2 = true;
                        }
                    }
                }
                crate::ParticipantOp::Demote => {
                    for m in members.iter_mut() {
                        if effective.contains(&&m.0) {
                            m.2 = false;
                        }
                    }
                }
            }
            let members = members.clone();
            ctx.events.emit(BackendEvent::GroupMembers {
                own_label: ctx.own_label_state.get(&chat_jid).cloned(),
                chat_jid: chat_jid.clone(),
                members,
                own_admin: true,
            });
            if !refused.is_empty() {
                ctx.events.emit(BackendEvent::ParticipantsRefused {
                    chat_jid,
                    op,
                    refused: refused
                        .iter()
                        .map(|p| ((*p).clone(), "not on WhatsApp".to_owned()))
                        .collect(),
                });
            }
        }
        BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid,
            participants,
            history,
        } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "add_with_history:{chat_jid}:{}:{}",
                        participants.join(","),
                        history.len()
                    ),
                );
            }
            if take_failure(&mut ctx.fail_next, "AddGroupParticipantsWithHistory") {
                ctx.events.emit(BackendEvent::Error {
                    message: "That group change failed: connection lost".to_owned(),
                });
            } else {
                // Scripted refusal: an address carrying
                // "refused" is not on WhatsApp.
                let (added_refs, refused_refs): (Vec<&String>, Vec<&String>) =
                    participants.iter().partition(|p| !p.contains("refused"));
                let added: Vec<String> = added_refs.iter().map(|p| (*p).clone()).collect();
                let refused: Vec<(String, String)> = refused_refs
                    .iter()
                    .map(|p| ((*p).clone(), "not on WhatsApp".to_owned()))
                    .collect();
                let members =
                    ctx.group_state.entry(chat_jid.clone()).or_insert_with(default_members);
                for p in &added {
                    if !members.iter().any(|(j, _, _, _)| j == p) {
                        members.push((p.clone(), String::new(), false, None));
                    }
                }
                let members = members.clone();
                ctx.events.emit(BackendEvent::GroupMembers {
                    own_label: ctx.own_label_state.get(&chat_jid).cloned(),
                    chat_jid: chat_jid.clone(),
                    members,
                    own_admin: true,
                });
                // Scripted history outcomes: a "flaky"
                // participant makes the share send fail
                // retryably (the retry arm below then
                // succeeds); no records means nothing
                // was eligible; otherwise shared.
                let report = if participants.iter().any(|p| p.contains("flaky")) {
                    if !history.is_empty() {
                        ctx.history_retry_state.insert(chat_jid.clone(), history.len());
                    }
                    crate::HistoryShareReport::Failed {
                        error: "sharing the history failed: connection lost".to_owned(),
                        retryable: true,
                    }
                } else if history.is_empty() {
                    crate::HistoryShareReport::Skipped {
                        reason: "there were no messages the protocol can share".to_owned(),
                    }
                } else {
                    crate::HistoryShareReport::Shared { messages: history.len() }
                };
                ctx.events.emit(BackendEvent::GroupHistoryReported {
                    chat_jid,
                    added,
                    refused,
                    report,
                });
            }
        }
        BackendCommand::RetryGroupHistoryShare { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("retry_history:{chat_jid}"));
            }
            let report = if take_failure(&mut ctx.fail_next, "RetryGroupHistoryShare") {
                // An injected failure changes no fake
                // state, like a send that never reached a
                // server: the prepared share survives and
                // the answer is the retryable failure, so
                // a later retry can still land it.
                crate::HistoryShareReport::Failed {
                    error: "sharing the history failed: connection lost".to_owned(),
                    retryable: true,
                }
            } else {
                match ctx.history_retry_state.remove(&chat_jid) {
                    Some(messages) => crate::HistoryShareReport::Shared { messages },
                    None => crate::HistoryShareReport::Failed {
                        error: "the prepared share did not survive; add the members again to share history"
                            .to_owned(),
                        retryable: false,
                    },
                }
            };
            ctx.events.emit(BackendEvent::GroupHistoryReported {
                chat_jid,
                added: Vec::new(),
                refused: Vec::new(),
                report,
            });
        }
        BackendCommand::SetOwnMemberLabel { chat_jid, label } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("member_label:{chat_jid}:{label}"));
            }
            if take_failure(&mut ctx.fail_next, "SetOwnMemberLabel") {
                ctx.events.emit(BackendEvent::MemberLabelFailed {
                    chat_jid,
                    message: "Setting your member label failed: connection lost".to_owned(),
                });
            } else {
                if label.is_empty() {
                    ctx.own_label_state.remove(&chat_jid);
                } else {
                    ctx.own_label_state.insert(chat_jid.clone(), label.clone());
                }
                ctx.events.emit(BackendEvent::MemberLabelSet { chat_jid, label });
            }
        }
        BackendCommand::ReportMessageToAdmins { chat_jid, message_id } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("report_to_admins:{chat_jid}:{message_id}"));
            }
            if take_failure(&mut ctx.fail_next, "ReportMessageToAdmins") {
                ctx.events.emit(BackendEvent::ReportToAdminsFailed {
                    chat_jid,
                    message_id,
                    message: "Reporting that message failed: connection lost".to_owned(),
                });
            } else {
                ctx.reported_state.entry(chat_jid.clone()).or_default().push(
                    crate::ReportedMessageEntry {
                        message_id: message_id.clone(),
                        reporters: vec!["You".to_owned()],
                    },
                );
                ctx.events.emit(BackendEvent::MessageReportedToAdmins { chat_jid, message_id });
            }
        }
        BackendCommand::FetchReportedMessages { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("fetch_reported:{chat_jid}"));
            }
            if take_failure(&mut ctx.fail_next, "FetchReportedMessages") {
                ctx.events.emit(BackendEvent::ReportedMessagesFailed {
                    chat_jid,
                    message: "Loading the reported messages failed: connection lost"
                        .to_owned(),
                });
            } else {
                let reports = ctx.reported_state.get(&chat_jid).cloned().unwrap_or_default();
                ctx.events.emit(BackendEvent::ReportedMessages { chat_jid, reports });
            }
        }
        BackendCommand::SetGroupInfo { chat_jid, subject, description } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "group_info:{chat_jid}:{}:{}",
                        subject.as_deref().unwrap_or("-"),
                        description.as_deref().unwrap_or("-")
                    ),
                );
            }
            if take_failure(&mut ctx.fail_next, "SetGroupInfo") {
                ctx.events.emit(BackendEvent::GroupInfoFailed {
                    chat_jid,
                    message: "Renaming the group failed: connection lost".to_owned(),
                });
            } else {
                if let (Some(subject), Some(chat)) =
                    (subject, ctx.chat_state.get_mut(&chat_jid))
                {
                    chat.title = subject;
                    let chat = chat.clone();
                    ctx.events.emit(BackendEvent::ChatUpsert(chat));
                }
                // The outcome event the real backend
                // answers with; the app applies its title
                // and its saved notice only from it.
                ctx.events.emit(BackendEvent::GroupInfoSaved { chat_jid });
            }
        }
        BackendCommand::FetchGroupMembers { chat_jid } => {
            let members =
                ctx.group_state.entry(chat_jid.clone()).or_insert_with(default_members).clone();
            // The scripted account is an admin of the
            // scripted group (Sarah's row carries the
            // admin flag in the demo data's own terms);
            // the flag is what the app gates on.
            ctx.events.emit(BackendEvent::GroupMembers {
                own_label: ctx.own_label_state.get(&chat_jid).cloned(),
                chat_jid: chat_jid.clone(),
                members,
                own_admin: true,
            });
            ctx.events.emit(BackendEvent::GroupApprovalState {
                enabled: ctx.approval_state.get(&chat_jid).copied().unwrap_or(false),
                chat_jid: chat_jid.clone(),
            });
            let (announce, locked) =
                ctx.mode_state.get(&chat_jid).copied().unwrap_or((false, false));
            ctx.events.emit(BackendEvent::GroupModesState { chat_jid, announce, locked });
        }
        BackendCommand::FetchGroupInviteLink { chat_jid, reset } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("invite_link:{chat_jid}:{reset}"));
            }
            if reset {
                *ctx.invite_resets.entry(chat_jid.clone()).or_insert(0) += 1;
            }
            let generation = ctx.invite_resets.get(&chat_jid).copied().unwrap_or(0);
            ctx.events.emit(BackendEvent::GroupInviteLink {
                link: format!(
                    "https://chat.whatsapp.com/{}",
                    fake_invite_code(&chat_jid, generation)
                ),
                chat_jid,
            });
        }
        BackendCommand::JoinGroupByLink { link } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("join_group_by_link:{link}"));
            }
            let code = link.rsplit('/').next().unwrap_or("").trim();
            if code.is_empty() {
                ctx.events.emit(BackendEvent::Error {
                    message: "That invite link does not carry a code.".to_owned(),
                });
            } else if code.contains("approval") {
                // Scripted approval shape: the
                // same outcome the live backend reports
                // for an approval-gated group, so the
                // pending state can be rehearsed. No chat
                // row appears.
                ctx.events.emit(BackendEvent::JoinRequestPending);
            } else if code.contains("invalid") || code.contains("revoked") {
                // Scripted refusal shape.
                ctx.events.emit(BackendEvent::Error {
                    message:
                        "Joining that group failed: the invite link is invalid or revoked."
                            .to_owned(),
                });
            } else {
                let jid = "10000000077@g.us".to_owned();
                let chat = LiveChat {
                    jid: jid.clone(),
                    title: "Joined via link".to_owned(),
                    kind: LiveChatKind::Group,
                    from_history: false,
                    preview: "Group joined".to_owned(),
                    preview_sender: None,
                    timestamp: 1_700_000_600,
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
                };
                ctx.chat_state.insert(jid, chat.clone());
                ctx.events.emit(BackendEvent::ChatUpsert(chat));
            }
        }
        BackendCommand::LeaveGroup { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("leave_group:{chat_jid}"));
            }
            if take_failure(&mut ctx.fail_next, "LeaveGroup") {
                ctx.events.emit(BackendEvent::LeaveGroupFailed {
                    chat_jid,
                    message: "Leaving the group failed: connection lost".to_owned(),
                });
            } else if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                chat.archived = true;
                let chat = chat.clone();
                ctx.events.emit(BackendEvent::ChatUpsert(chat));
            }
        }
        BackendCommand::SetGroupPicture { chat_jid, image } => {
            let is_group =
                ctx.chat_state.get(&chat_jid).is_some_and(|c| c.kind == LiveChatKind::Group);
            if !is_group {
                ctx.events.emit(BackendEvent::GroupPictureFailed {
                    chat_jid,
                    message: "That group is not available in the demo.".to_owned(),
                });
            } else if image.as_ref().is_some_and(|bytes| bytes.is_empty()) {
                ctx.events.emit(BackendEvent::GroupPictureFailed {
                    chat_jid,
                    message: "That picture file is empty.".to_owned(),
                });
            } else {
                ctx.group_picture_state.insert(chat_jid.clone(), image);
                ctx.events.emit(BackendEvent::GroupPictureChanged { chat_jid });
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
