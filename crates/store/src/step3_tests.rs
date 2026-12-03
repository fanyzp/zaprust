//! Regression tests for the step-3 store fixes, kept in a
//! dedicated test file so the host file's fence ceiling is
//! untouched (see scripts/module-fences.conf).

use super::{Store, StoreError};
use backend::fake::scripted_messages;
use backend::{LiveChat, LiveMessage};
use rusqlite::params;

fn titled_chat(jid: &str, title: &str) -> LiveChat {
    LiveChat {
        jid: jid.to_owned(),
        title: title.to_owned(),
        kind: backend::LiveChatKind::Group,
        preview: String::new(),
        preview_sender: None,
        timestamp: 1_700_000_000,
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
    }
}

/// A rewrite over a row whose stored payload no longer
/// decodes is refused, whatever kind the rewrite carries:
/// the row is not replayed as plain text, not overwritten,
/// and the caller sees the corruption instead of a success.
#[test]
fn upsert_refuses_to_rewrite_a_corrupt_payload_row() {
    let store = Store::open_in_memory().unwrap();
    let mut msg = scripted_messages()[0].clone();
    store.upsert_message(&msg, 0).unwrap();
    store
        .conn
        .execute(
            "UPDATE messages SET data = 'not-json' WHERE chat_jid = ?1 AND id = ?2",
            params![msg.chat_jid, msg.id],
        )
        .unwrap();
    msg.body = "a rewrite that must not land".to_owned();
    let err = store.upsert_message(&msg, 0).unwrap_err();
    assert!(matches!(err, StoreError::CorruptData { .. }), "got {err:?}");
    let body: String = store
        .conn
        .query_row(
            "SELECT body FROM messages WHERE chat_jid = ?1 AND id = ?2",
            params![msg.chat_jid, msg.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(body, "a rewrite that must not land", "the corrupt row is untouched");
}

/// The view-once caption scrub skips a row it cannot read
/// instead of aborting: one corrupt payload must not block
/// the archive open that runs the scrub, and the readable
/// view-once rows around it are still scrubbed and the
/// scrub stamps itself done.
#[test]
fn scrub_skips_an_unreadable_row_and_still_scrubs_the_rest() {
    let store = Store::open_in_memory().unwrap();
    let mut msg = scripted_messages()[0].clone();
    msg.view_once = true;
    msg.body = "a caption that must not survive".to_owned();
    store.upsert_message(&msg, 0).unwrap();
    let mut good = scripted_messages()[1].clone();
    good.view_once = true;
    good.body = "a readable caption that must be scrubbed".to_owned();
    store.upsert_message(&good, 0).unwrap();
    store
        .conn
        .execute(
            "UPDATE messages SET data = 'not-json' WHERE chat_jid = ?1 AND id = ?2",
            params![msg.chat_jid, msg.id],
        )
        .unwrap();
    store
        .conn
        .execute(
            "DELETE FROM store_meta WHERE key = ?1",
            params![super::VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
        )
        .unwrap();
    store.scrub_view_once_captions_once().unwrap();
    let stamped: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM store_meta WHERE key = ?1)",
            params![super::VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
            |row| row.get(0),
        )
        .unwrap();
    assert!(stamped, "the scrub stamped itself done despite the corrupt row");
    let good_body: String = store
        .conn
        .query_row(
            "SELECT body FROM messages WHERE chat_jid = ?1 AND id = ?2",
            params![good.chat_jid, good.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(good_body.is_empty(), "the readable view-once caption was scrubbed");
}

