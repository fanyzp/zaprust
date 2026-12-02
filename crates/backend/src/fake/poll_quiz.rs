//! Fake poll and quiz command handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;



pub(super) fn try_handle_poll_quiz(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::CreatePoll { chat_jid, question, options, multiple } => {
            ctx.sent_counter += 1;
            let mut msg = LiveMessage::text(
                format!("fake-poll-sent-{}", ctx.sent_counter),
                chat_jid,
                None,
                question.clone(),
                1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0),
                true,
            );
            msg.kind = crate::LiveMessageKind::Poll {
                question,
                options: options.into_iter().map(|o| (o, 0)).collect(),
                multiple,
                my_votes: Vec::new(),
                correct: None,
            };
            // A created poll carries its (placeholder)
            // secret and creator, like the real backend's
            // creation upsert does.
            msg.poll_secret = Some(vec![0xFA; 32]);
            msg.poll_creator = Some(FAKE_OWN_JID.to_owned());
            ctx.polls.insert(msg.id.clone(), msg.clone());
            ctx.events.emit(BackendEvent::MessageUpsert(msg));
        }
        BackendCommand::RegisterPollSecret { chat_jid, message_id, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("poll_secret:{chat_jid}:{message_id}"));
            }
        }
        BackendCommand::VotePoll { chat_jid, message_id, options } => {
            // The contract matches the real backend: a
            // vote is answered by a PollVote event carrying
            // my new full selection (replace-set semantics:
            // the payload is my whole current vote set, not
            // a sequence of toggle clicks, and an empty set
            // retracts). Tallies are the app's aggregation
            // job; the fake only keeps its own record of my
            // votes so its model of the poll stays coherent.
            // An unknown poll answers with the honest
            // failure, like the real backend does when a
            // poll's secret never reached the device.
            if take_failure(&mut ctx.fail_next, "VotePoll") {
                ctx.events.emit(BackendEvent::PollVoteFailed {
                    chat_jid,
                    message_id,
                    message: "Voting failed: connection lost".to_owned(),
                });
            } else if let Some(msg) = ctx.polls.get_mut(&message_id) {
                if let crate::LiveMessageKind::Poll { my_votes, .. } = &mut msg.kind {
                    *my_votes = options.clone();
                }
                ctx.events.emit(BackendEvent::PollVote {
                    chat_jid,
                    message_id,
                    voter_jid: FAKE_OWN_JID.to_owned(),
                    from_me: true,
                    selected: options,
                });
            } else {
                ctx.events.emit(BackendEvent::PollVoteFailed {
                    chat_jid,
                    message_id,
                    message: "Voting failed: that poll is not part of this chat."
                        .to_owned(),
                });
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
