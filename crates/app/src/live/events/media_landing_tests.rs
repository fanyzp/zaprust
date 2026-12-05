//! Regression tests for the PR #146 landing findings: a
//! rejected privacy exception edit (N11) and media that
//! lands after its chat was deleted (N10). Kept out of the
//! burst-drain suite so that file stays inside its fence.

use super::burst_drain_tests::{drain_all, live_app, make_real, seed_media_files, video_message};
use super::*;

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
const BASE_TS: i64 = 1_700_000_000;

/// Regression (PR #146 N11): a rejected exception edit must
/// restore the confirmed list in the mirror, not leave the
/// rejected selection checked. The backend's failure
/// read-back carries the confirmed list in the category's
/// `{category}_exceptions` key; before the fix the read-back
/// carried only category values and `apply_privacy_state`
/// never touched the mirror, so the rejected JID stayed.
#[test]
fn rejected_privacy_exception_edit_restores_the_confirmed_list() {
    const KEPT: &str = "628111222333@s.whatsapp.net";
    const REJECTED: &str = "628444555666@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let readback = |category: &str, value: &str, confirmed: &str| {
        let mut map = std::collections::BTreeMap::new();
        map.insert(category.to_owned(), value.to_owned());
        map.insert(format!("{category}_exceptions"), confirmed.to_owned());
        BackendEvent::PrivacyState(map)
    };
    // A first edit lands and the backend confirms it.
    app.set_privacy_exceptions("profile", vec![KEPT.to_owned()]);
    tx.send(readback("profile", "contact_blacklist", KEPT)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("profile"),
        Some(&vec![KEPT.to_owned()]),
        "the confirmed list is the mirror's list"
    );
    // A second edit is adopted optimistically, then
    // rejected: the read-back names the list the server
    // kept, and the mirror follows it.
    app.set_privacy_exceptions("profile", vec![KEPT.to_owned(), REJECTED.to_owned()]);
    assert_eq!(app.session.privacy_exception_lists["profile"].len(), 2);
    tx.send(readback("profile", "contacts", KEPT)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("profile"),
        Some(&vec![KEPT.to_owned()]),
        "the rejected name leaves the mirror"
    );
    // A rejected first-ever edit for another category
    // restores the empty confirmed list.
    app.set_privacy_exceptions("last", vec![REJECTED.to_owned()]);
    tx.send(readback("last", "contacts", "")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("last"),
        Some(&Vec::<String>::new()),
        "a category with no confirmed list reconciles to empty"
    );
}

/// Regression (PR #146 N10): a video fetch or a media
/// download that lands after its chat was deleted must not
/// leave the chat's plaintext on disk. The deletion swept
/// both folders once, but the detached fetch owns no
/// cancellation, so its landed file recreated the deleted
/// chat's file in the video cache (and a download in the
/// downloads folder) until size eviction happened to reach
/// it. The landing handlers now re-run the per-message
/// removal when the chat no longer exists.
#[test]
pub(super) fn landed_fetch_for_a_deleted_chat_is_removed_on_arrival() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-9", BASE_TS, false, true))).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "the chat starts present");
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.chatlist.chats.iter().all(|c| c.id != chat_id), "the chat is deleted");
    // The in-flight fetches land after the sweep, writing
    // the files the way the backend's fetch tasks do.
    let (download, cache) = seed_media_files(CHAT_JID, "vid-9");
    assert!(download.exists() && cache.exists(), "the landed files start on disk");
    tx.send(BackendEvent::VideoReady {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-9".to_owned(),
        path: cache.to_string_lossy().into_owned(),
    })
    .unwrap();
    tx.send(BackendEvent::MediaSaved {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-9".to_owned(),
        path: download.to_string_lossy().into_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!cache.exists(), "the landed video cache file is removed for the deleted chat");
    assert!(!download.exists(), "the landed download is removed for the deleted chat");
    let mid = message_id(CHAT_JID, "vid-9");
    assert!(!app.media.video_files.contains_key(&mid), "no playable file is kept for the chat");
}
