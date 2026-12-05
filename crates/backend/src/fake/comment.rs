//! The fake backend's channel-comment send: the
//! `SendComment` arm of the fake's message handler, in its
//! own module like the other per-domain fake handlers.

use super::*;

/// The fields of one [`BackendCommand::SendComment`] the fake
/// acts on, bundled for the extracted arm below.
pub(super) struct CommentCommand {
    pub(super) chat_jid: String,
    pub(super) send_id: Option<String>,
    pub(super) parent_id: String,
    pub(super) body: String,
}

/// Answers one `SendComment` command exactly as the real
/// backend's contract reads: log it, refuse an empty body or a
/// non-group chat by name, honor an injected failure, else
/// echo the comment threaded under its parent post. A success
/// is confirmed under a fresh protocol ID the fake mints
/// itself, never the caller-minted echo ID: the real facade
/// assigns the ID, so fake-backed checks must exercise the
/// echo-ID change and the archive rekey it drives.
pub(super) fn send_comment(ctx: &mut FakeCtx<'_>, cmd: CommentCommand) {
    let CommentCommand { chat_jid, send_id, parent_id, body } = cmd;
    if let Some(log) = &ctx.command_log {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(format!("send_comment:{chat_jid}:{parent_id}:{body}"));
    }
    // The real backend refuses an empty body and
    // a non-group chat before any send runs, and
    // answers with the structured failure event
    // naming the caller-minted echo ID; the fake
    // keeps that contract.
    let echo_id = send_id.unwrap_or_else(|| format!("fake-sent-{}", ctx.sent_counter + 1));
    if body.trim().is_empty() || !chat_jid.ends_with("@g.us") {
        ctx.events.emit(BackendEvent::MessageSendFailed {
            chat_jid: chat_jid.clone(),
            message_id: echo_id,
            failure: crate::SendFailure {
                kind: crate::SendFailureKind::Rejected,
                stage: crate::SendFailureStage::Other,
            },
        });
    } else if take_failure(&mut ctx.fail_next, "SendComment") {
        ctx.events.emit(BackendEvent::MessageSendFailed {
            chat_jid: chat_jid.clone(),
            message_id: echo_id,
            failure: crate::SendFailure {
                kind: crate::SendFailureKind::Offline,
                stage: crate::SendFailureStage::Other,
            },
        });
    } else {
        ctx.sent_counter += 1;
        let mut id = format!("fake-sent-{}", ctx.sent_counter);
        if id == echo_id {
            id = format!("{id}-lib");
        }
        let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
        let mut echo =
            LiveMessage::text(id.clone(), chat_jid.clone(), None, body.clone(), ts, true);
        echo.comment_parent_id = Some(parent_id.clone());
        ctx.events.emit(BackendEvent::MessageSent {
            chat_jid: chat_jid.clone(),
            message_id: id.clone(),
            echo_id: Some(echo_id),
        });
        ctx.events.emit(BackendEvent::MessageUpsert(echo));
        ctx.events.emit(BackendEvent::Receipt {
            chat_jid,
            message_ids: vec![id],
            kind: crate::ReceiptKind::Delivered,
            at: ts,
            actor: None,
        });
    }
}
