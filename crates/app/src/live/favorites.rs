//! Favorite toggles in live mode: the outbound dispatch and
//! the rollback of a toggle the backend refused. Split out of
//! actions.rs and changed.rs so those legacy files keep their
//! size ceilings; the entry points are free functions taking
//! the app, called from `apply_favorite` and the chat-action
//! failure handler.

/// The outbound half of `apply_favorite`: snapshots the
/// chat's current flag, refuses a toggle that changes nothing,
/// and in live mode sends the backend chat action before the
/// caller flips anything (the flip and its archive
/// write-through are durable, while the failure event that
/// would roll them back can only answer a command that left).
/// Returns whether the caller should apply the flip.
pub(crate) fn begin_favorite_toggle(
    app: &mut crate::state::App,
    chat_id: u64,
    favorite: bool,
) -> bool {
    let was_favorite = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .or_else(|| app.conversation.detached_chat.as_ref().filter(|c| c.id == chat_id))
        .map_or(favorite, |c| c.favorite);
    if favorite == was_favorite {
        return false;
    }
    if app.session.live.is_some() {
        if let Some(jid) = app.live_jid(chat_id) {
            use backend::{BackendCommand, ChatAction};
            if !app.send_backend_outcome(BackendCommand::ChatAction {
                chat_jid: jid,
                action: if favorite { ChatAction::Favorite } else { ChatAction::Unfavorite },
            }) {
                return false;
            }
        }
    }
    if app.session.live.is_some() {
        app.conversation.pending_favorites.entry(chat_id).or_insert(was_favorite);
    }
    true
}

/// Puts the favorite flag back after a favorite action
/// failed: the whole-list rewrite never reached the
/// server, so the snapshot value is the truth again, in
/// the mirror and the archive alike. The archive write
/// takes the same deferred path as the toggle itself.
pub(crate) fn restore_favorite_action(
    app: &mut crate::state::App,
    chat_id: u64,
    was_favorite: bool,
) {
    let mut flipped = false;
    if let Some(c) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
        flipped = c.favorite != was_favorite;
        c.favorite = was_favorite;
    }
    if flipped {
        if let Some(session) = &mut app.session.live {
            session.note_roster_change();
        }
    }
    if let Some(c) = app.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id) {
        c.favorite = was_favorite;
    }
    if let Some(session) = &app.session.live {
        if app.session.event_batch.active {
            if let Some(jid) = session.jids.get(&chat_id) {
                app.session.event_batch.favorite_writes.push((jid.clone(), was_favorite));
            }
        } else if let (Some(store), Some(jid)) = (&session.store, session.jids.get(&chat_id)) {
            let _ = store.set_chat_favorite(jid, was_favorite);
        }
    }
}

/// Settles a failed chat action whose rollback snapshot is a
/// single flag (the favorite and lock groups): restores the
/// flag from its pending snapshot when one is recorded.
/// Returns whether the group was one of these, so the caller
/// knows the snapshot-based restore does not apply.
pub(crate) fn restore_pending_flag_action(
    app: &mut crate::state::App,
    group: &str,
    chat_id: u64,
) -> bool {
    if group == "favorite" {
        if let Some(was_favorite) = app.conversation.pending_favorites.remove(&chat_id) {
            // The whole-list rewrite never landed:
            // the flag goes back to its snapshot, in
            // the mirror and the archive alike.
            restore_favorite_action(app, chat_id, was_favorite);
        }
        true
    } else if group == "lock" {
        if let Some(was_locked) = app.conversation.pending_lock_actions.remove(&chat_id) {
            // The lock change never reached the
            // server: the flag goes back to its
            // snapshot, in the mirror and the
            // archive alike.
            app.restore_lock_action(chat_id, was_locked);
        }
        true
    } else {
        false
    }
}
