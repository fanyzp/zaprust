//! The per-chat send queues: chat sends leave the serial
//! dispatch path and run one at a time per chat.

use std::collections::VecDeque;
use std::sync::Arc;

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent, EventSink};

use super::util::send_failure;

/// Whether a JID addresses a broadcast list: any `@broadcast`
/// address except the status broadcast, which is not a list.
/// Creating and viewing broadcast lists are unsupported on
/// linked devices and the reference libraries refuse sends
/// addressed to them, so this backend refuses them too.
pub(super) fn is_broadcast_list(jid: &str) -> bool {
    jid != super::translate::STATUS_BROADCAST_JID && jid.ends_with("@broadcast")
}

/// The chat a command sends to, when the command is one of the
/// six chat-send kinds: those are the commands the dispatch loop
/// routes onto per-chat send queues. Everything else returns
/// `None` and keeps the serial dispatch path.
pub(super) fn chat_send_target(cmd: &BackendCommand) -> Option<&str> {
    match cmd {
        BackendCommand::SendText { chat_jid, .. }
        | BackendCommand::SendMedia { chat_jid, .. }
        | BackendCommand::SendLocation { chat_jid, .. }
        | BackendCommand::SendContact { chat_jid, .. }
        | BackendCommand::SendComment { chat_jid, .. }
        | BackendCommand::SendInteractiveResponse { chat_jid, .. } => Some(chat_jid),
        _ => None,
    }
}

/// One FIFO queue of pending sends per chat, plus the set of
/// chats that currently own a drain task. The discipline that
/// makes the split safe: a chat's drain flag is released only
/// when a pop finds the queue empty, never when the last item
/// is popped, so while a drain is executing a send, a fresh
/// enqueue for the same chat appends instead of spawning a
/// second drain (two drains on one chat would reorder its
/// sends). Enqueues for a chat with no drain report `true` so
/// the caller spawns one.
pub(super) struct ChatSendQueues {
    queues: std::collections::HashMap<String, VecDeque<BackendCommand>>,
    draining: std::collections::HashSet<String>,
    /// Set once when the owning session's dispatch loop ends.
    /// A closed queue never executes another send: drains check
    /// it before every execution (see the drain loop) because a
    /// detached drain task can outlive the dispatch loop, and
    /// executing a dead session's sends into whatever the
    /// client now belongs to would be worse than failing them.
    /// Closing also hands every still-queued send back to the
    /// caller so each one is failed explicitly instead of
    /// being dropped silently (a dropped send's echo would
    /// otherwise restore as Sending after a restart, with
    /// nothing ever reconciling it).
    closed: bool,
}

/// The chat and caller-minted send ID of one queued send, for
/// naming its failure event when the send itself cannot report
/// one (it panicked, or the session ended before it ran). Every
/// send kind carries both fields; anything else yields `None`.
pub(super) fn queued_send_identity(cmd: &BackendCommand) -> Option<(String, Option<String>)> {
    match cmd {
        BackendCommand::SendText { chat_jid, send_id, .. }
        | BackendCommand::SendMedia { chat_jid, send_id, .. }
        | BackendCommand::SendLocation { chat_jid, send_id, .. }
        | BackendCommand::SendContact { chat_jid, send_id, .. }
        | BackendCommand::SendComment { chat_jid, send_id, .. }
        | BackendCommand::SendInteractiveResponse { chat_jid, send_id, .. } => {
            Some((chat_jid.clone(), send_id.clone()))
        }
        _ => None,
    }
}

/// Fails sends that will never execute, one
/// `MessageSendFailed` each, so their echoes settle as failed
/// instead of restoring as Sending forever. The kind is
/// Offline: the session that owned the send is gone, which is
/// the honest reason it did not go out, and the stage stays
/// Other because no step of the send ever ran. A failure event
/// is emitted only when the queued send carries a send ID: a
/// fabricated ID would be rebound by the app to an unrelated
/// pending echo, orphaning that echo's real protocol ID, so an
/// id-less send is logged and skipped instead of failed by a
/// name it never carried.
pub(super) fn fail_queued_sends(events: &EventSink, cmds: Vec<BackendCommand>) {
    for cmd in &cmds {
        if let Some((chat_jid, send_id)) = queued_send_identity(cmd) {
            match send_id {
                Some(message_id) => {
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid,
                        message_id,
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Offline,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
                None => {
                    tracing::warn!(
                        "an id-less queued send to {chat_jid} cannot be failed by name; \
                         skipping its failure event"
                    );
                }
            }
        }
    }
}

/// Fails every send stranded at session end: the ones still
/// in the per-chat queues (closed and taken here) and the
/// ones parked in the dispatch `pending` buffer, which never
/// reached the queues at all. Non-send commands in the
/// buffer carry no echo and are skipped by the same rule as
/// id-less sends (see `fail_queued_sends`).
pub(super) fn fail_stranded_sends(
    events: &EventSink,
    queues: &std::sync::Mutex<ChatSendQueues>,
    pending: &mut VecDeque<BackendCommand>,
) {
    let mut stranded =
        queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_and_take_all();
    stranded.extend(pending.drain(..));
    fail_queued_sends(events, stranded);
}

/// Executes one queued send with panic isolation: the send
/// runs on its own task, so a panic inside it is observed as a
/// join error here instead of killing the chat's drain task.
/// Without this, one panicking send would leave the chat's
/// draining flag set forever and every later send to that chat
/// would enqueue and never run or fail. The panicked send is
/// failed with kind Other (nothing about it can be claimed
/// honestly, not even which step it reached), and the drain
/// loop continues with the next queued send.
/// Runs one send future on its own task and reports the join
/// outcome, so a panic inside the future is an observed error
/// for the caller instead of a silently dead task. Split out
/// from the drain's guard so the isolation itself is testable
/// without a live client.
pub(super) async fn run_send_isolated(
    fut: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), tokio::task::JoinError> {
    tokio::spawn(fut).await
}

pub(super) async fn execute_chat_send_guarded(
    client: &Arc<whatsapp_rust::Client>,
    events: &EventSink,
    link_previews_enabled: bool,
    bot_personas: super::bots::BotPersonas,
    cmd: BackendCommand,
) {
    let identity = queued_send_identity(&cmd);
    let client = client.clone();
    let events_owned = events.clone();
    let join = run_send_isolated(async move {
        execute_chat_send(&client, &events_owned, link_previews_enabled, &bot_personas, cmd).await;
    })
    .await;
    if let Err(join_error) = join {
        tracing::error!("a chat send task failed to complete: {join_error}");
        if join_error.is_panic() {
            if let Some((chat_jid, send_id)) = identity {
                match send_id {
                    Some(message_id) => {
                        events.emit(BackendEvent::MessageSendFailed {
                            chat_jid,
                            message_id,
                            failure: crate::SendFailure {
                                kind: crate::SendFailureKind::Other,
                                stage: crate::SendFailureStage::Other,
                            },
                        });
                    }
                    None => {
                        // The executing send minted its own ID
                        // internally and nobody recorded it, so
                        // no honest failure event can be named
                        // for this send; a fabricated ID would be
                        // rebound to an unrelated pending echo.
                        tracing::warn!(
                            "a panicked id-less send to {chat_jid} cannot be failed by name; \
                             skipping its failure event"
                        );
                    }
                }
            }
        }
    }
}

/// Executes one chat send from a chat's send queue: the six
/// send kinds, with the same behavior (same cache warm,
/// same link preview, same 600-second media budget, same
/// outcome events),
/// except that each send now goes out under a known protocol
/// ID: the caller-minted `send_id` when the command carried
/// one, otherwise an ID minted here in the same format, so the
/// failure event can always name the exact ID the send carried
/// (a library-minted ID would be unknowable on the error path).
pub(super) async fn execute_chat_send(
    client: &Arc<whatsapp_rust::Client>,
    events: &EventSink,
    link_previews_enabled: bool,
    bot_personas: &super::bots::BotPersonas,
    cmd: BackendCommand,
) {
    match cmd {
        BackendCommand::SendText { chat_jid, send_id, body, quoted, ephemeral_secs } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    // Race the send's preparatory queries ahead
                    // in the background (see spawn_cache_warm):
                    // the drain itself never waits on them.
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_text_message(&body, quoted.as_ref(), &jid);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    // The preview fetch is best-effort by
                    // construction: it returns the message
                    // unchanged on any failure, so a preview can
                    // never FAIL this send. It can delay it,
                    // though, because the preview runs inside
                    // this chat's ordered queue: the delay is
                    // bounded by the preview's total time budget
                    // (see `PREVIEW_TOTAL_BUDGET` in the send
                    // module), and other chats are unaffected
                    // because each chat has its own queue.
                    let mut message =
                        with_link_preview(message, &body, link_previews_enabled).await;
                    // A send to a bot the directory offered
                    // carries the bot's persona (see
                    // `stamp_bot_persona`): without it the
                    // server has no persona to answer as and
                    // the reply's secret is never minted.
                    if let Some(persona_id) = super::bots::persona_for(bot_personas, &chat_jid) {
                        stamp_bot_persona(&mut message, &persona_id);
                    }
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                            echo_id: None,
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    tracing::warn!("invalid chat address for the send: {e}");
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid: chat_jid.clone(),
                        message_id: send_id.clone(),
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
            }
        }
        BackendCommand::SendMedia {
            chat_jid,
            send_id,
            kind,
            data,
            mime,
            caption,
            file_name,
            gif_playback,
            seconds,
            view_once,
            ephemeral_secs,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            if data.is_empty() {
                events.emit(BackendEvent::Error {
                    message: "That media file is empty, nothing was sent.".to_owned(),
                });
            } else {
                match chat_jid.parse::<Jid>() {
                    Ok(jid) => {
                        spawn_cache_warm(client, &jid);
                        let outgoing = OutgoingMedia {
                            kind,
                            send_id: Some(&send_id),
                            data,
                            mime: &mime,
                            caption: &caption,
                            file_name: file_name.as_deref(),
                            gif_playback,
                            seconds,
                            view_once,
                            ephemeral_secs,
                        };
                        // The upload's HTTP layer has no total
                        // timeout (see SEND_MEDIA_TIMEOUT), so
                        // the budget is enforced here.
                        match tokio::time::timeout(
                            SEND_MEDIA_TIMEOUT,
                            send_media(client, &jid, outgoing),
                        )
                        .await
                        {
                            Ok(Ok(sent)) => {
                                events.emit(BackendEvent::MessageSent {
                                    chat_jid: chat_jid.clone(),
                                    message_id: sent.message_id.to_string(),
                                    echo_id: None,
                                });
                            }
                            Ok(Err(failure)) => {
                                events.emit(BackendEvent::MessageSendFailed {
                                    chat_jid: chat_jid.clone(),
                                    message_id: send_id.clone(),
                                    failure,
                                });
                            }
                            Err(_) => {
                                // The budget expired mid upload or
                                // send; which step was running is
                                // not knowable here, so the stage
                                // stays Other instead of a guess.
                                tracing::warn!(
                                    "media send to {chat_jid} abandoned after \
                                     {} seconds at the backend budget",
                                    SEND_MEDIA_TIMEOUT.as_secs()
                                );
                                events.emit(BackendEvent::MessageSendFailed {
                                    chat_jid: chat_jid.clone(),
                                    message_id: send_id.clone(),
                                    failure: crate::SendFailure {
                                        kind: crate::SendFailureKind::Timeout,
                                        stage: crate::SendFailureStage::Other,
                                    },
                                });
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("invalid chat address for the send: {e}");
                        events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: crate::SendFailure {
                                kind: crate::SendFailureKind::Rejected,
                                stage: crate::SendFailureStage::Other,
                            },
                        });
                    }
                }
            }
        }
        BackendCommand::SendLocation {
            chat_jid,
            send_id,
            name,
            latitude,
            longitude,
            ephemeral_secs,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_location_message(&name, latitude, longitude);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                            echo_id: None,
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    tracing::warn!("invalid chat address for the send: {e}");
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid: chat_jid.clone(),
                        message_id: send_id.clone(),
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
            }
        }
        BackendCommand::SendContact { chat_jid, send_id, name, phone, ephemeral_secs } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let mut message = outgoing_contact_message(&name, &phone);
                    stamp_ephemeral(&mut message, ephemeral_secs);
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                            echo_id: None,
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    tracing::warn!("invalid chat address for the send: {e}");
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid: chat_jid.clone(),
                        message_id: send_id.clone(),
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
            }
        }
        BackendCommand::SendInteractiveResponse {
            chat_jid,
            send_id,
            message_id,
            sender_jid,
            from_me: _,
            is_list,
            flavor,
            choice_index,
            choice_id,
            choice_text,
        } => {
            let send_id = send_id.unwrap_or_else(crate::mint_message_id);
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    spawn_cache_warm(client, &jid);
                    let is_group = chat_jid.ends_with("@g.us");
                    let message = super::send::outgoing_interactive_response(
                        &jid,
                        &message_id,
                        sender_jid.as_deref(),
                        is_list,
                        flavor,
                        choice_index,
                        &choice_id,
                        &choice_text,
                    );
                    match send_with_id(client, jid, message, Some(&send_id)).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                            echo_id: None,
                        }),
                        Err(e) => events.emit(BackendEvent::MessageSendFailed {
                            chat_jid: chat_jid.clone(),
                            message_id: send_id.clone(),
                            failure: send_failure(&e, is_group),
                        }),
                    }
                }
                Err(e) => {
                    tracing::warn!("invalid chat address for the send: {e}");
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid: chat_jid.clone(),
                        message_id: send_id.clone(),
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
            }
        }
        BackendCommand::SendComment {
            chat_jid,
            send_id,
            parent_id,
            parent_sender_jid,
            parent_from_me,
            body,
        } => {
            let send = super::comments::CommentSend {
                chat_jid,
                send_id,
                parent_id,
                parent_sender_jid,
                parent_from_me,
                body,
            };
            super::comments::execute_send_comment(client, events, send).await;
        }
        // The dispatch loop routes only the six send kinds here;
        // anything else is a routing bug, and dropping it loudly
        // in the log beats silently losing a command.
        other => {
            tracing::warn!("a non-send command reached the chat send queue: {other:?}");
        }
    }
}

use super::session::SEND_MEDIA_TIMEOUT;

impl ChatSendQueues {
    pub(super) fn new() -> Self {
        Self {
            queues: std::collections::HashMap::new(),
            draining: std::collections::HashSet::new(),
            closed: false,
        }
    }

    /// Whether the owning session has ended and no queued send
    /// may execute any more.
    pub(super) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Closes the queues and takes every still-queued send, in
    /// per-chat enqueue order (chats in no particular order
    /// relative to each other). The caller fails each taken
    /// send; after this call every drain finds its chat's queue
    /// gone and exits.
    pub(super) fn close_and_take_all(&mut self) -> Vec<BackendCommand> {
        self.closed = true;
        self.draining.clear();
        self.queues.drain().flat_map(|(_, queue)| queue).collect()
    }

    /// Takes one chat's still-queued sends and releases its
    /// drain slot, for a drain that observed the closed flag
    /// and must fail what remains instead of executing it.
    /// Whoever takes the sends owns failing them, so a send is
    /// failed exactly once: either the session-end path takes
    /// it via [`Self::close_and_take_all`], or a drain takes it
    /// here, never both, because both removals happen under
    /// the same lock.
    pub(super) fn take_chat(&mut self, chat: &str) -> Vec<BackendCommand> {
        self.draining.remove(chat);
        self.queues.remove(chat).map(|q| q.into_iter().collect()).unwrap_or_default()
    }

    /// Appends one send to its chat's queue. Returns `true`
    /// when the chat had no live drain and the caller must
    /// spawn one.
    pub(super) fn enqueue(&mut self, chat: String, cmd: BackendCommand) -> bool {
        self.queues.entry(chat.clone()).or_default().push_back(cmd);
        self.draining.insert(chat)
    }

    /// Pops the next send for a chat, in enqueue order. A pop
    /// that finds the queue empty releases the chat's drain
    /// slot and queue, so the next enqueue starts a fresh drain.
    pub(super) fn pop_next(&mut self, chat: &str) -> Option<BackendCommand> {
        let next = self.queues.get_mut(chat).and_then(VecDeque::pop_front);
        if next.is_none() {
            self.queues.remove(chat);
            self.draining.remove(chat);
        }
        next
    }
}

use super::send::{
    outgoing_contact_message, outgoing_location_message, outgoing_text_message, send_media,
    send_with_id, spawn_cache_warm, stamp_bot_persona, stamp_ephemeral, with_link_preview,
    OutgoingMedia,
};
