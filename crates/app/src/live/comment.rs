//! Channel comments on community announcement group posts,
//! the app side: the announcement gate, the armed comment
//! target resolution, and the comment send with its local
//! echo. The `App` methods of `live/session.rs` at the
//! channel-comments port, as free functions (the module
//! fences keep `impl App` to the legacy files); the code is
//! unchanged.

use backend::BackendCommand;
use core::model::{Delivery, Message};

use crate::state::App;

use super::message_id;

/// Whether the open chat is a community announcement
/// group: the backend's community tag for a parent group
/// maps the chat to itself in `chat_parents`. Only an
/// announcement group's posts can be commented on (the
/// library's comments facade refuses every other origin),
/// so this is the gate for the Comment affordance.
pub(crate) fn open_chat_is_announcement(app: &App) -> bool {
    app.session.chat_parents.get(&app.chatlist.selected_chat) == Some(&app.chatlist.selected_chat)
}

/// The comment target the armed `composer.comment_to`
/// names, resolved at send time like the reply quote: the
/// parent post's protocol ID, its author's JID, and whether
/// the post is this account's own. A target outside the
/// open conversation resolves to nothing, so a comment can
/// never be sent into the wrong chat.
pub(crate) fn live_comment_target(app: &App) -> Option<(u64, String, Option<String>, bool)> {
    let (id, _, _) = app.conversation.composer.comment_to.as_ref()?;
    if !app.in_open_conversation(*id) {
        return None;
    }
    let parent_id = app.session.protocol_ids.get(id)?.clone();
    let parent_sender_jid = app.session.sender_jids.get(id).cloned();
    let parent_from_me = app
        .conversation
        .conversation
        .iter()
        .find(|m| m.id == *id)
        .is_some_and(|m| m.sender.is_none());
    Some((*id, parent_id, parent_sender_jid, parent_from_me))
}

/// Sends the composer's text as a comment on the armed
/// announcement post: the same local-echo discipline as
/// [`Self::send_live_text`] (the echo is filed under a
/// minted protocol ID and marked Sending; the backend's
/// confirmation binds it to the ID the library assigned,
/// and its upsert replaces it), except the echo carries
/// the comment's parent linkage and the archive write
/// carries it too, so the thread survives a restart.
pub(crate) fn send_live_comment(app: &mut App, body: &str) {
    let Some((parent_app_id, parent_id, parent_sender_jid, parent_from_me)) =
        live_comment_target(app)
    else {
        return;
    };
    let Some(jid) =
        app.session.live.as_ref().and_then(|s| s.jids.get(&app.chatlist.selected_chat).cloned())
    else {
        return;
    };
    let proto_id = backend::mint_message_id();
    let dispatched = app.send_backend_outcome(BackendCommand::SendComment {
        chat_jid: jid.clone(),
        send_id: Some(proto_id.clone()),
        parent_id: parent_id.clone(),
        parent_sender_jid,
        parent_from_me,
        body: body.to_owned(),
    });
    app.conversation.sent_counter += 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let echo_app_id = message_id(&jid, &proto_id);
    let mut echo = Message {
        delivery: Some(if dispatched { Delivery::Sending } else { Delivery::Failed }),
        ..Message::mine(echo_app_id, body.to_owned(), "\u{2026}")
    };
    echo.comment_parent = Some(parent_app_id);
    app.session.protocol_ids.insert(echo_app_id, proto_id.clone());
    app.push_local_message(app.chatlist.selected_chat, now, echo);
    if let Some(session) = &mut app.session.live {
        if let Some(store) = &session.store {
            let mut archived = backend::LiveMessage::text(
                proto_id.clone(),
                jid.clone(),
                None,
                body.to_owned(),
                now,
                true,
            );
            archived.delivery = Some(if dispatched {
                backend::DeliveryState::Sending
            } else {
                backend::DeliveryState::Failed
            });
            archived.comment_parent_id = Some(parent_id);
            let _ = store.upsert_message(&archived, 0);
        }
    }
    app.sync_conversation();
}

/// A comment with no quote of its own borrows its
/// parent post's identity for the quote header, the
/// flattened presentation of the thread: the header
/// names the post it comments on, in the quote
/// grammar every bubble already speaks. The real
/// linkage stays on `comment_parent`; this is only
/// its display. A parent the mirror does not hold
/// (not yet loaded) leaves the header empty rather
/// than inventing one. Returns the converted
/// message's `deleted` flag, which the caller files
/// before the borrow (the order the upsert path
/// always used).
pub(crate) fn borrow_comment_quote(converted: &mut Message, entry: &[(i64, Message)]) -> bool {
    let placed_deleted = converted.deleted;
    if converted.quoted_body.is_none() {
        if let Some(parent_id) = converted.comment_parent {
            if let Some((_, parent)) = entry.iter().find(|(_, m)| m.id == parent_id) {
                converted.quoted_sender =
                    Some(parent.sender.clone().unwrap_or_else(|| "You".to_owned()));
                // A deleted parent's raw body must not ride
                // into the quote header: the parent bubble
                // itself renders the tombstone in its place
                // (see the bubble's deleted placeholder), so
                // the borrowed quote names the tombstone too.
                converted.quoted_body = Some(if parent.deleted && !parent.deleted_by_sender {
                    "This message was deleted".to_owned()
                } else {
                    parent.body.clone()
                });
            }
        }
    }
    placed_deleted
}
