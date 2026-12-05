use super::translate_event;
use crate::{BackendEvent, EventSink};
use whatsapp_rust::wacore::types::events::{ClearChatUpdate, DeleteChatUpdate, Event};

fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
}

fn at() -> whatsapp_rust::wacore::chrono::DateTime<whatsapp_rust::wacore::chrono::Utc> {
    whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp")
}

fn delete_event() -> Event {
    let jid = "6281234567890@s.whatsapp.net"
        .parse::<whatsapp_rust::prelude::Jid>()
        .expect("valid jid");
    Event::DeleteChatUpdate(
        DeleteChatUpdate::builder()
            .jid(jid)
            .delete_media(false)
            .timestamp(at())
            .action(Box::new(
                whatsapp_rust::prelude::wa::sync_action_value::DeleteChatAction::default(),
            ))
            .from_full_sync(true)
            .build(),
    )
}

fn clear_event() -> Event {
    let jid = "6281234567890@s.whatsapp.net"
        .parse::<whatsapp_rust::prelude::Jid>()
        .expect("valid jid");
    Event::ClearChatUpdate(
        ClearChatUpdate::builder()
            .jid(jid)
            .delete_starred(true)
            .delete_media(false)
            .timestamp(at())
            .action(Box::new(
                whatsapp_rust::prelude::wa::sync_action_value::ClearChatAction::default(),
            ))
            .from_full_sync(true)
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
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::ChatDeleted { from_snapshot_replay: true, .. })
        ),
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
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::ChatDeleted { from_snapshot_replay: false, .. })
        ),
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
            Ok(BackendEvent::ChatCleared {
                delete_starred: true,
                from_snapshot_replay: true,
                ..
            })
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
        matches!(
            rx.try_recv(),
            Ok(BackendEvent::ChatCleared { from_snapshot_replay: false, .. })
        ),
        "the ordinary clear is untagged"
    );
}
