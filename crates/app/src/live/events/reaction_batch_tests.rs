//! Proof tests for reaction write ordering inside one
//! event batch. Split out of `burst_drain_tests.rs` under
//! the module fences' successor-swap pattern (see
//! MODULES.md); the harness helpers stay there.

use super::burst_drain_tests::{drain_all, incoming, live_app};
use super::*;

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
const BASE_TS: i64 = 1_700_000_000;

/// Proof test (CodeRabbit sweep, reaction ordering): two
/// reaction changes and a message upsert for one message in
/// a single event batch must leave the NEWEST reaction
/// summary in the archive, not whichever write the flush
/// happens to land last.
#[test]
pub(super) fn batched_reaction_changes_leave_the_newest_summary_stored() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(incoming("r1", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    // One batch: reaction one, the message's own upsert,
    // reaction two (a different actor, a different emoji).
    tx.send(BackendEvent::ReactionUpdate {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
        actor: "Alice".to_owned(),
        emoji: "\u{1f600}".to_owned(),
    })
    .unwrap();
    tx.send(incoming("r1", BASE_TS)).unwrap();
    tx.send(BackendEvent::ReactionUpdate {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
        actor: "Bob".to_owned(),
        emoji: "\u{1f622}".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let stored = {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        store
            .messages(CHAT_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "r1")
            .map(|(m, _)| m.reactions.clone())
            .unwrap_or_default()
    };
    let mut sorted = stored.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        vec![("\u{1f600}".to_owned(), 1), ("\u{1f622}".to_owned(), 1)],
        "the stored summary carries both reactions from the batch"
    );
}
