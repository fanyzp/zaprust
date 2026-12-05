//! The favorite toggle's outbound path: the backend command,
//! the pending snapshot, and the rollback on failure. Split
//! out of chat_state_routing_tests.rs so that legacy file
//! keeps its size ceiling; the harness helpers are shared
//! from it.

use super::chat_state_routing_tests::{
    archived_favorites, chat_favorite, drain_all, live_app, seed_chat, CHAT_JID,
};
use super::*;
use backend::ChatAction;

/// The row menu's favorite toggle (apply_favorite,
/// the handler the menu pick lands in) flips the mirror at
/// once, writes the flag through to the archive, and sends
/// the matching backend chat action: favorites are an
/// account property, and the backend rewrites the account's
/// whole favorites list from the toggle.
#[test]
pub(super) fn favorite_toggle_sends_the_backend_command_and_persists_locally() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    assert!(!chat_favorite(&app));
    assert!(archived_favorites(&app).is_empty());

    app.apply_favorite(chat_id, true);
    assert!(chat_favorite(&app), "the local flip applies at once");
    assert_eq!(
        archived_favorites(&app),
        vec![CHAT_JID.to_owned()],
        "the archive write-through carries the flag"
    );
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::ChatAction {
            chat_jid: CHAT_JID.to_owned(),
            action: ChatAction::Favorite
        }),
        "favoriting in live mode must reach the backend"
    );
    assert!(app.conversation.pending_favorites.contains_key(&chat_id), "the toggle is unsettled");

    app.apply_favorite(chat_id, false);
    assert!(!chat_favorite(&app));
    assert!(archived_favorites(&app).is_empty());
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::ChatAction {
            chat_jid: CHAT_JID.to_owned(),
            action: ChatAction::Unfavorite
        }),
        "unfavoriting in live mode must reach the backend"
    );
}

/// A favorite action the backend refuses (for example
/// because the account's favorites have not synced this
/// session) answers with ChatActionFailed: the optimistic
/// flip rolls back in the mirror and the archive alike, so
/// the app never shows a favorite the account does not
/// have.
#[test]
pub(super) fn favorite_action_failure_restores_the_flag() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    app.apply_favorite(chat_id, true);
    assert!(chat_favorite(&app));
    assert_eq!(archived_favorites(&app), vec![CHAT_JID.to_owned()]);

    tx.send(BackendEvent::ChatActionFailed {
        chat_jid: CHAT_JID.to_owned(),
        action: ChatAction::Favorite,
        message: "Favorites have not synced yet.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!chat_favorite(&app), "the failed toggle rolls the mirror back");
    assert!(archived_favorites(&app).is_empty(), "and the archive agrees");
    assert!(app.conversation.pending_favorites.is_empty(), "the failure settles the toggle");
}
