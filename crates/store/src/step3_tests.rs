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

/// A batch carrying one corrupt row still archives the
/// valid rows around it: the corrupt row's own rewrite is
/// refused and reported, but the batch commits the rest
/// instead of rolling everything back.
#[test]
fn a_corrupt_row_does_not_roll_back_the_rest_of_a_batch() {
    let store = Store::open_in_memory().unwrap();
    let mut corrupt = scripted_messages()[0].clone();
    store.upsert_message(&corrupt, 0).unwrap();
    store
        .conn
        .execute(
            "UPDATE messages SET data = 'not-json' WHERE chat_jid = ?1 AND id = ?2",
            params![corrupt.chat_jid, corrupt.id],
        )
        .unwrap();
    corrupt.body = "a rewrite that must not land".to_owned();
    let fresh = scripted_messages()[1].clone();
    let err = store.upsert_messages(&[(corrupt, 0), (fresh.clone(), 0)]).unwrap_err();
    assert!(matches!(err, StoreError::CorruptData { .. }), "got {err:?}");
    let fresh_body: Option<String> = store
        .conn
        .query_row(
            "SELECT body FROM messages WHERE chat_jid = ?1 AND id = ?2",
            params![fresh.chat_jid, fresh.id],
            |row| row.get(0),
        )
        .ok();
    assert_eq!(fresh_body.as_deref(), Some(fresh.body.as_str()), "the valid row committed");
}

/// A corrupt newest message still decides its chat's
/// preview: the preview was derived from it, its kind is
/// unknown, and a legacy view-once caption sitting in the
/// preview must not survive the scrub just because the
/// row itself cannot be decoded.
#[test]
fn scrub_hides_a_preview_derived_from_a_corrupt_newest_row() {
    let store = Store::open_in_memory().unwrap();
    let mut older = scripted_messages()[0].clone();
    let mut chat = titled_chat(&older.chat_jid, "Chat");
    chat.preview = "a leaked view-once caption".to_owned();
    store.upsert_chat(&chat).unwrap();
    store.upsert_message(&older, 0).unwrap();
    let mut newest = scripted_messages()[1].clone();
    newest.chat_jid.clone_from(&older.chat_jid);
    newest.timestamp = older.timestamp + 100;
    store.upsert_message(&newest, 0).unwrap();
    store
        .conn
        .execute(
            "UPDATE messages SET data = 'not-json' WHERE chat_jid = ?1 AND id = ?2",
            params![newest.chat_jid, newest.id],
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
    let preview: String = store
        .conn
        .query_row("SELECT preview FROM chats WHERE jid = ?1", params![older.chat_jid], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(preview, core::model::VIEW_ONCE_PREVIEW, "the leaked caption is hidden");
}

/// Two people whose numbers share one masked form: a
/// rename for one of them must not rewrite the other's
/// chat preview just because the preview text matches.
/// The preview match is scoped by sender identity.
#[test]
fn rename_sender_does_not_rewrite_a_preview_sharing_the_mask() {
    let store = Store::open_in_memory().unwrap();
    // Both numbers mask to "+628 ••• 2222".
    let a = "62811112222@s.whatsapp.net";
    let b = "62899992222@s.whatsapp.net";
    let shared_mask = "+628 ••• 2222";
    for (chat_jid, sender_jid) in [("120363430176830541@g.us", a), ("120363430176830542@g.us", b)] {
        let mut chat = titled_chat(chat_jid, "Group");
        chat.preview_sender = Some(shared_mask.to_owned());
        store.upsert_chat(&chat).unwrap();
        let mut msg = LiveMessage::text(
            "m1",
            chat_jid,
            Some(shared_mask.to_owned()),
            "halo",
            1_700_000_100,
            false,
        );
        msg.sender_jid = Some(sender_jid.to_owned());
        store.upsert_message(&msg, 0).unwrap();
    }
    store.rename_sender(a, "Andi Wijaya").unwrap();
    let chats = store.chats().unwrap();
    let preview = |jid: &str| chats.iter().find(|c| c.jid == jid).unwrap().preview_sender.clone();
    assert_eq!(
        preview("120363430176830541@g.us").as_deref(),
        Some("Andi Wijaya"),
        "the renamed sender's own preview heals"
    );
    assert_eq!(
        preview("120363430176830542@g.us").as_deref(),
        Some(shared_mask),
        "the other person's preview keeps the shared mask"
    );
}
