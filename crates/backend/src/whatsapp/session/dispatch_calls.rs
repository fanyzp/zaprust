//! Command dispatch: calls.

use crate::{BackendCommand, BackendEvent};
#[cfg(feature = "calls")]
use whatsapp_rust::prelude::*;
#[cfg(feature = "calls")]
use whatsapp_rust::wacore::types::events::Event;

#[cfg(feature = "calls")]
use super::super::calls::{
    accept_incoming_call, create_call_link, join_call_link, offer_call_id, preview_call_link,
    reject_incoming_call, set_call_video, start_group_call, start_outgoing_call, CallActive,
    CallJoining,
};

/// The slots EndCall acts on, read under one combined lock
/// hold: while the joining guard is held, a completing join
/// cannot clear its slot between the two reads, so a join
/// landing mid-EndCall is either already active (terminated
/// by the caller) or still in the joining slot (cancelled by
/// the caller), never neither. The joining slot is only
/// taken when no call is active. When both come back empty,
/// the active slot is read once more: a join that cleared
/// its slot just before the snapshot lands there as soon as
/// the locks are released.
#[cfg(feature = "calls")]
fn end_call_slots(
    active: &CallActive,
    joining: &CallJoining,
) -> (Option<whatsapp_rust::voip::CallHandle>, Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)
{
    let (mut handle, taken) = {
        let active_guard = lock_cache(active);
        let mut joining_guard = lock_cache(joining);
        let handle = active_guard.as_ref().map(|a| a.handle.clone());
        let taken = if handle.is_none() { joining_guard.take() } else { None };
        (handle, taken)
    };
    if handle.is_none() && taken.is_none() {
        handle = lock_cache(active).as_ref().map(|a| a.handle.clone());
    }
    (handle, taken)
}
#[cfg(feature = "calls")]
use super::super::util::{error_words, lock_cache};

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_calls(
    ctx: &mut super::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        #[cfg(feature = "calls")]
        BackendCommand::StartCall { chat_jid, video } => {
            start_outgoing_call(&ctx.client, &ctx.events, &ctx.call_active, &chat_jid, video).await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::StartGroupCall { chat_jid, video } => {
            start_group_call(&ctx.client, &ctx.events, &ctx.call_active, &chat_jid, video).await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::CreateCallLink { video } => {
            create_call_link(&ctx.client, &ctx.events, video).await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::PreviewCallLink { link } => {
            preview_call_link(&ctx.client, &ctx.events, &link).await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::JoinCallLink { link, video } => {
            join_call_link(
                ctx.client.clone(),
                &ctx.events,
                &ctx.call_active,
                &ctx.call_joining,
                link,
                video,
            )
            .await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::SetCallVideo { on } => {
            set_call_video(&ctx.events, &ctx.call_active, on).await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::SendCallReaction { emoji } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match handle {
                Some(handle) => {
                    if let Err(e) = handle.send_reaction(emoji) {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Reaction,
                            message: format!("Sending the reaction failed: {}", error_words(&e)),
                        });
                    }
                }
                None => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Reaction,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::SetCallHandRaised { raised } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match handle {
                Some(handle) => {
                    if let Err(e) = handle.set_hand_raised(raised).await {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Hand,
                            message: format!("Raising your hand failed: {}", error_words(&e)),
                        });
                    }
                }
                None => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Hand,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::InviteCallParticipant { jid } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match (handle, jid.parse::<Jid>()) {
                (Some(handle), Ok(target)) => {
                    if let Err(e) = handle.invite_participant(&target).await {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Invite,
                            message: format!("Inviting them failed: {}", error_words(&e)),
                        });
                    }
                }
                (Some(_), Err(e)) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Invite,
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
                (None, _) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Invite,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::AdmitWaitingUser { jid } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match (handle, jid.parse::<Jid>()) {
                (Some(handle), Ok(user)) => {
                    if let Err(e) = handle.admit_waiting_user(&user).await {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: format!("Letting them in failed: {}", error_words(&e)),
                        });
                    }
                }
                (Some(_), Err(e)) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
                (None, _) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::DenyWaitingUser { jid } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match (handle, jid.parse::<Jid>()) {
                (Some(handle), Ok(user)) => {
                    if let Err(e) = handle.deny_waiting_user(&user).await {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::WaitingAdmit,
                            message: format!("Refusing them failed: {}", error_words(&e)),
                        });
                    }
                }
                (Some(_), Err(e)) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
                (None, _) => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::SetCallApproval { enabled } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match handle {
                Some(handle) => {
                    if let Err(e) = handle.set_approval_required(enabled).await {
                        ctx.events.emit(BackendEvent::CallControlFailed {
                            control: crate::CallControl::Approval,
                            message: format!(
                                "Changing the waiting room failed: {}",
                                error_words(&e)
                            ),
                        });
                    }
                }
                None => ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Approval,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::AcceptCall => {
            accept_incoming_call(&ctx.client, &ctx.events, &ctx.call_active, &ctx.call_incoming)
                .await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::RejectCall => {
            let client = ctx.client.clone();
            reject_incoming_call(&ctx.call_incoming, &ctx.events, move |event| async move {
                match &*event {
                    Event::IncomingCall(ic) => {
                        client.voip().reject(ic).await.map_err(|e| error_words(&e).to_owned())
                    }
                    _ => Ok(()),
                }
            })
            .await;
        }
        #[cfg(feature = "calls")]
        BackendCommand::EndCall => {
            let (handle, joining) = end_call_slots(&ctx.call_active, &ctx.call_joining);
            if let Some(handle) = handle {
                // The pump notices the end and
                // emits the final CallChanged.
                let _ = handle.terminate().await;
            } else if let Some(cancelled) = joining {
                // A call-link join still waiting (for
                // the host, or for the network): cancel
                // it and end the overlay now. The join
                // task sees the flag when its start
                // returns and terminates whatever
                // arrived, silently.
                cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                ctx.events.emit(BackendEvent::CallChanged {
                    call_id: String::new(),
                    chat_jid: String::new(),
                    phase: crate::CallPhase::Ended,
                    seconds: 0,
                    reason: Some("Call ended".to_owned()),
                });
            } else {
                // Ringing incoming call: EndCall
                // declines it.
                let stored = lock_cache(&ctx.call_incoming).take();
                match stored {
                    Some(event) => {
                        if let Event::IncomingCall(ic) = &*event {
                            let _ = ctx.client.voip().reject(ic).await;
                            let (call_id, chat) = offer_call_id(ic);
                            ctx.events.emit(BackendEvent::CallChanged {
                                call_id,
                                chat_jid: chat,
                                phase: crate::CallPhase::Ended,
                                seconds: 0,
                                reason: Some("Declined".to_owned()),
                            });
                        }
                    }
                    None => ctx.events.emit(BackendEvent::Error {
                        message: "No call is in progress.".to_owned(),
                    }),
                }
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::SetCallMuted { muted } => {
            let handle = lock_cache(&ctx.call_active).as_ref().map(|a| a.handle.clone());
            match handle {
                Some(handle) => {
                    if let Err(e) = handle.set_muted(muted).await {
                        ctx.events.emit(BackendEvent::CallAudioFailed {
                            control: crate::CallAudioControl::Mute,
                            message: format!("Setting mute failed: {}", error_words(&e)),
                        });
                    } else {
                        ctx.events.emit(BackendEvent::CallAudioState {
                            muted: Some(muted),
                            speaker: None,
                        });
                    }
                }
                None => ctx.events.emit(BackendEvent::CallAudioFailed {
                    control: crate::CallAudioControl::Mute,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(feature = "calls")]
        BackendCommand::SetCallSpeaker { speaker } => {
            let audio_speaker =
                lock_cache(&ctx.call_active).as_ref().map(|a| a.audio.speaker.clone());
            match audio_speaker {
                Some(flag) => {
                    flag.store(speaker, std::sync::atomic::Ordering::Relaxed);
                    ctx.events
                        .emit(BackendEvent::CallAudioState { muted: None, speaker: Some(speaker) });
                }
                None => ctx.events.emit(BackendEvent::CallAudioFailed {
                    control: crate::CallAudioControl::Speaker,
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SetCallMuted { .. } => {
            ctx.events.emit(BackendEvent::CallAudioFailed {
                control: crate::CallAudioControl::Mute,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SetCallSpeaker { .. } => {
            ctx.events.emit(BackendEvent::CallAudioFailed {
                control: crate::CallAudioControl::Speaker,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SetCallVideo { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::Video,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SendCallReaction { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::Reaction,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SetCallHandRaised { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::Hand,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::InviteCallParticipant { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::Invite,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::AdmitWaitingUser { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::WaitingAdmit,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::DenyWaitingUser { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::WaitingAdmit,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::SetCallApproval { .. } => {
            ctx.events.emit(BackendEvent::CallControlFailed {
                control: crate::CallControl::Approval,
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::CreateCallLink { .. } | BackendCommand::PreviewCallLink { .. } => {
            ctx.events.emit(BackendEvent::CallLinkFailed {
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        #[cfg(not(feature = "calls"))]
        BackendCommand::StartCall { .. }
        | BackendCommand::StartGroupCall { .. }
        | BackendCommand::JoinCallLink { .. }
        | BackendCommand::AcceptCall
        | BackendCommand::RejectCall
        | BackendCommand::EndCall => {
            ctx.events.emit(BackendEvent::Error {
                message: "Calls are not compiled into this build.".to_owned(),
            });
        }
        _ => return Err(cmd),
    }
    Ok(())
}
