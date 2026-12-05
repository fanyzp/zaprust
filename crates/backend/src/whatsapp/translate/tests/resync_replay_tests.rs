use super::{event_from_full_sync, is_manual_resync_replay, translate_event};
use crate::{BackendEvent, EventSink};
use whatsapp_rust::wacore::types::events::{
    ClearChatUpdate, DeleteChatUpdate, DeleteMessageForMeUpdate, Event,
};

fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
}

fn at() -> whatsapp_rust::wacore::chrono::DateTime<whatsapp_rust::wacore::chrono::Utc> {
    whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp")
}

fn delete_event() -> Event {
    delete_event_with_sync(true)
}

fn delete_event_with_sync(from_full_sync: bool) -> Event {
    let jid =
        "6281234567890@s.whatsapp.net".parse::<whatsapp_rust::prelude::Jid>().expect("valid jid");
    Event::DeleteChatUpdate(
        DeleteChatUpdate::builder()
            .jid(jid)
            .delete_media(false)
            .timestamp(at())
            .action(Box::new(
                whatsapp_rust::prelude::wa::sync_action_value::DeleteChatAction::default(),
            ))
            .from_full_sync(from_full_sync)
            .build(),
    )
}

fn clear_event() -> Event {
    clear_event_with_sync(true)
}

fn clear_event_with_sync(from_full_sync: bool) -> Event {
    let jid =
        "6281234567890@s.whatsapp.net".parse::<whatsapp_rust::prelude::Jid>().expect("valid jid");
    Event::ClearChatUpdate(
        ClearChatUpdate::builder()
            .jid(jid)
            .delete_starred(true)
            .delete_media(false)
            .timestamp(at())
            .action(Box::new(
                whatsapp_rust::prelude::wa::sync_action_value::ClearChatAction::default(),
            ))
            .from_full_sync(from_full_sync)
            .build(),
    )
}

fn delete_for_me_event() -> Event {
    delete_for_me_event_with_sync(true)
}

fn delete_for_me_event_with_sync(from_full_sync: bool) -> Event {
    let jid =
        "6281234567890@s.whatsapp.net".parse::<whatsapp_rust::prelude::Jid>().expect("valid jid");
    Event::DeleteMessageForMeUpdate(
        DeleteMessageForMeUpdate::builder()
            .chat_jid(jid)
            .message_id("m1".to_owned())
            .from_me(false)
            .timestamp(at())
            .action(Box::new(
                whatsapp_rust::prelude::wa::sync_action_value::DeleteMessageForMeAction::default(),
            ))
            .from_full_sync(from_full_sync)
            .build(),
    )
}

/// A chat deletion replayed by a snapshot resync carries the
/// replay tag across the boundary, so the app can tell a
/// repair replay from a fresh deletion and keep its archive.
#[test]
fn a_replayed_delete_is_tagged_as_from_the_snapshot_replay() {
    let (sink, rx) = sink();
    translate_event(&delete_event(), &sink, &[], &mut super::IdentityBook::default(), true);
    assert!(
        matches!(rx.try_recv(), Ok(BackendEvent::ChatDeleted { from_snapshot_replay: true, .. })),
        "the replayed delete is tagged"
    );
}

/// The same deletion arriving outside a resync is untagged:
/// it applies locally in full, as it always has.
#[test]
fn an_ordinary_delete_is_not_tagged() {
    let (sink, rx) = sink();
    translate_event(&delete_event(), &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(
        matches!(rx.try_recv(), Ok(BackendEvent::ChatDeleted { from_snapshot_replay: false, .. })),
        "the ordinary delete is untagged"
    );
}

/// A chat clear replayed by a snapshot resync carries the
/// replay tag too, with its starred policy intact.
#[test]
fn a_replayed_clear_is_tagged_as_from_the_snapshot_replay() {
    let (sink, rx) = sink();
    translate_event(&clear_event(), &sink, &[], &mut super::IdentityBook::default(), true);
    assert!(
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::ChatCleared { delete_starred: true, from_snapshot_replay: true, .. })
        ),
        "the replayed clear is tagged"
    );
}

/// The same clear arriving outside a resync is untagged.
#[test]
fn an_ordinary_clear_is_not_tagged() {
    let (sink, rx) = sink();
    translate_event(&clear_event(), &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(
        matches!(rx.try_recv(), Ok(BackendEvent::ChatCleared { from_snapshot_replay: false, .. })),
        "the ordinary clear is untagged"
    );
}

/// A per-message deletion replayed by a snapshot resync
/// carries the replay tag too, so the app can tell a repair
/// replay from a fresh delete-for-me and keep its archive.
#[test]
fn a_replayed_delete_for_me_is_tagged_as_from_the_snapshot_replay() {
    let (sink, rx) = sink();
    translate_event(&delete_for_me_event(), &sink, &[], &mut super::IdentityBook::default(), true);
    assert!(
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::MessageDeletedForMe { from_snapshot_replay: true, .. })
        ),
        "the replayed delete-for-me is tagged"
    );
}

/// The same per-message deletion arriving outside a resync
/// is untagged: it applies locally in full, as it always has.
#[test]
fn an_ordinary_delete_for_me_is_not_tagged() {
    let (sink, rx) = sink();
    translate_event(&delete_for_me_event(), &sink, &[], &mut super::IdentityBook::default(), false);
    assert!(
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::MessageDeletedForMe { from_snapshot_replay: false, .. })
        ),
        "the ordinary delete-for-me is untagged"
    );
}

/// Replay provenance comes from each event, not the resync
/// flag: a replayed record reads true whatever the flag
/// says, and a live record reads false even while a resync
/// runs, so neither direction of the old flag check can
/// mis-tag a deletion.
#[test]
fn replay_provenance_comes_from_each_event_not_the_flag() {
    assert!(event_from_full_sync(&delete_event()), "replayed delete reads true");
    assert!(event_from_full_sync(&clear_event()), "replayed clear reads true");
    assert!(event_from_full_sync(&delete_for_me_event()), "replayed delete-for-me reads true");
    assert!(!event_from_full_sync(&delete_event_with_sync(false)), "live delete reads false");
    assert!(!event_from_full_sync(&clear_event_with_sync(false)), "live clear reads false");
    assert!(
        !event_from_full_sync(&delete_for_me_event_with_sync(false)),
        "live delete-for-me reads false"
    );
}

/// Only a manual resync replay is tagged: the discriminator
/// needs the event's own provenance AND a resync run the user
/// asked for. A replayed record outside any run is an
/// automatic full sync (the initial bootstrap, a snapshot
/// recovery), and a live record during a run is a live
/// mutation: neither may be suppressed, so both read false.
#[test]
fn only_a_manual_resync_replay_is_tagged() {
    for event in [delete_event(), clear_event(), delete_for_me_event()] {
        assert!(
            is_manual_resync_replay(&event, true),
            "a replayed record during a resync run is a manual replay"
        );
        assert!(
            !is_manual_resync_replay(&event, false),
            "a replayed record outside a resync run is automatic, not manual"
        );
    }
    for event in [
        delete_event_with_sync(false),
        clear_event_with_sync(false),
        delete_for_me_event_with_sync(false),
    ] {
        assert!(
            !is_manual_resync_replay(&event, true),
            "a live record during a resync run is live, not a replay"
        );
        assert!(
            !is_manual_resync_replay(&event, false),
            "a live record outside a resync run is live, not a replay"
        );
    }
}

/// An automatic full-sync replay reaches the app untagged:
/// the server deletions it carries still apply, so a first
/// connect (or a snapshot recovery) cannot leave chats the
/// server deleted sitting in the archive.
#[test]
fn an_automatic_full_sync_replay_is_untagged_at_the_seam() {
    let (sink, rx) = sink();
    let event = delete_event();
    translate_event(
        &event,
        &sink,
        &[],
        &mut super::IdentityBook::default(),
        is_manual_resync_replay(&event, false),
    );
    assert!(
        matches!(rx.try_recv(), Ok(BackendEvent::ChatDeleted { from_snapshot_replay: false, .. })),
        "an automatic replay delete is untagged"
    );
    let event = clear_event();
    translate_event(
        &event,
        &sink,
        &[],
        &mut super::IdentityBook::default(),
        is_manual_resync_replay(&event, false),
    );
    assert!(
        matches!(rx.try_recv(), Ok(BackendEvent::ChatCleared { from_snapshot_replay: false, .. })),
        "an automatic replay clear is untagged"
    );
    let event = delete_for_me_event();
    translate_event(
        &event,
        &sink,
        &[],
        &mut super::IdentityBook::default(),
        is_manual_resync_replay(&event, false),
    );
    assert!(
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::MessageDeletedForMe { from_snapshot_replay: false, .. })
        ),
        "an automatic replay delete-for-me is untagged"
    );
}
