//! Channel comments on community announcement group posts:
//! the send path (through the library's comments facade) and
//! the parent-linkage read for incoming comment payloads.
//! Split out of `session` / `send` / `translate` at the
//! channel-comments port; the code is unchanged.

use std::sync::Arc;

use whatsapp_rust::prelude::*;

use crate::{BackendEvent, EventSink};

use super::send::spawn_cache_warm;
use super::util::send_failure;

/// Sends one text comment on a community announcement group
/// post through the library's comments facade: the body is
/// encrypted under the parent post's captured message secret
/// and shipped as an encrypted comment envelope naming the
/// parent. The facade mints the comment's protocol ID itself
/// (it accepts no caller-chosen ID), so the returned result's
/// ID is the only name the sent comment has. A parent whose
/// secret this device never captured fails with the library's
/// typed send error, exactly like an add-on on an unknown post.
pub(super) async fn send_comment_text(
    client: &whatsapp_rust::Client,
    parent: &whatsapp_rust::MessageRef<'_>,
    text: &str,
) -> Result<SendResult, whatsapp_rust::SendError> {
    client.comments().send_text(parent, text).await
}

/// The protocol ID of the post a comment comments on, when the
/// payload itself carries the linkage: a plain comment wrapper
/// names its target post in its own target key. Encrypted
/// comments carry no in-payload linkage (the library surfaces
/// theirs beside the message, on the context), so this helper
/// is only the plain wrapper's source.
///
/// The wrapper is not necessarily the payload's top layer: a
/// comment sent from a phone arrives inside a device-sent
/// wrapper, and the future-proof envelopes the classifier
/// descends (see `classify_unwrapped_deep`) can carry one too.
/// The extraction follows the same descent, so a wrapped
/// comment keeps the linkage a top-level one carries.
pub(super) fn comment_parent_id_of(message: &wa::Message) -> Option<String> {
    fn direct(msg: &wa::Message) -> Option<String> {
        msg.comment_message
            .as_option()
            .and_then(|comment| comment.target_message_key.as_option())
            .and_then(|key| key.id.clone())
            .filter(|id| !id.is_empty())
    }
    fn find(msg: &wa::Message, depth: u32) -> Option<String> {
        if let Some(id) = direct(msg) {
            return Some(id);
        }
        if depth >= 8 {
            return None;
        }
        // The future-proof envelopes, in the classifier's own
        // list: the real message rides in the envelope's
        // `message` field.
        let envelope = msg
            .bot_invoke_message
            .as_option()
            .or_else(|| msg.bot_task_message.as_option())
            .or_else(|| msg.bot_forwarded_message.as_option())
            .or_else(|| msg.lottie_sticker_message.as_option())
            .or_else(|| msg.associated_child_message.as_option())
            .or_else(|| msg.question_message.as_option())
            .or_else(|| msg.question_reply_message.as_option())
            .or_else(|| msg.poll_creation_message_v4.as_option())
            .or_else(|| msg.group_mentioned_message.as_option())
            .or_else(|| msg.status_mention_message.as_option())
            .or_else(|| msg.group_status_mention_message.as_option())
            .or_else(|| msg.spoiler_message.as_option())
            .or_else(|| msg.limit_sharing_message.as_option())
            .or_else(|| msg.audio_sticker_message.as_option())
            .or_else(|| msg.event_cover_image.as_option())
            .or_else(|| msg.poll_creation_option_image_message.as_option())
            .or_else(|| msg.status_add_yours.as_option())
            .or_else(|| msg.newsletter_scheduled_message.as_option());
        if let Some(inner) = envelope.and_then(|e| e.message.as_option()) {
            if let Some(id) = find(inner.get_base_message(), depth + 1) {
                return Some(id);
            }
        }
        // The library's own wrapper walk (device-sent,
        // ephemeral, view-once layers): peel it and look again.
        find(msg.get_base_message(), depth + 1)
    }
    find(message, 0)
}

/// The fields of one [`crate::BackendCommand::SendComment`],
/// bundled for the extracted send below.
pub(super) struct CommentSend {
    pub(super) chat_jid: String,
    pub(super) send_id: Option<String>,
    pub(super) parent_id: String,
    pub(super) parent_sender_jid: Option<String>,
    pub(super) parent_from_me: bool,
    pub(super) body: String,
}

/// Executes one comment send: the `SendComment` arm of the
/// chat-send executor in `session`, extracted verbatim.
pub(super) async fn execute_send_comment(
    client: &Arc<whatsapp_rust::Client>,
    events: &EventSink,
    send: CommentSend,
) {
    let CommentSend { chat_jid, send_id, parent_id, parent_sender_jid, parent_from_me, body } =
        send;
    // The failure event names the caller-minted echo ID:
    // the comment send itself mints its own protocol ID,
    // so on failure the echo can only be found by the ID
    // it was filed under. On success the event carries
    // the library-assigned ID plus the echo ID as its
    // correlation, so the app binds the confirmation to
    // this send's echo alone, never to whichever pending
    // echo of the chat happens to be oldest.
    let send_id = send_id.unwrap_or_else(crate::mint_message_id);
    let fail = |failure: crate::SendFailure| {
        events.emit(BackendEvent::MessageSendFailed {
            chat_jid: chat_jid.clone(),
            message_id: send_id.clone(),
            failure,
        });
    };
    if body.trim().is_empty() || !chat_jid.ends_with("@g.us") {
        fail(crate::SendFailure {
            kind: crate::SendFailureKind::Rejected,
            stage: crate::SendFailureStage::Other,
        });
    } else {
        match chat_jid.parse::<Jid>() {
            Ok(jid) => {
                spawn_cache_warm(client, &jid);
                let sender = parent_sender_jid.and_then(|s| s.parse::<Jid>().ok());
                let parent = MessageId::new(parent_id.as_str()).and_then(|id| {
                    whatsapp_rust::MessageRef::new(&jid, id, sender.as_ref(), parent_from_me)
                });
                match parent {
                    Ok(parent) => match send_comment_text(client, &parent, &body).await {
                        Ok(sent) => events.emit(BackendEvent::MessageSent {
                            chat_jid: chat_jid.clone(),
                            message_id: sent.message_id.to_string(),
                            echo_id: Some(send_id.clone()),
                        }),
                        Err(e) => fail(send_failure(&e, true)),
                    },
                    Err(e) => {
                        tracing::warn!("a comment's parent reference is invalid: {e}");
                        fail(crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        });
                    }
                }
            }
            Err(e) => {
                events.emit(BackendEvent::Error { message: format!("Invalid chat address: {e}") });
            }
        }
    }
}
