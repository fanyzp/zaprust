//! The remove-contact flow's event-side tests, split into
//! their own suite because the burst-drain suite is at its
//! fence ceiling. The test body is the ported PR's, with
//! field accesses expressed in the partitioned state layout.

use super::burst_drain_tests::{dm_upsert_titled, drain_all, live_app, saved_contact, SAVED_JID};
use super::*;

/// Removing a saved contact from the contact info dock:
/// the confirmation dispatches one RemoveContact naming
/// the number, the landed outcome drops the saved entry
/// from the session copy at once, a stale outcome is
/// ignored, and a failure is spoken without dropping
/// anything.
#[test]
fn remove_contact_confirmation_dispatches_and_the_outcome_drops_the_entry() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert_titled(SAVED_JID, "Saved Sarah")).unwrap();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(SAVED_JID, "Saved Sarah", &["111111111111111@lid"])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = app.chatlist.chats.iter().find(|c| c.title == "Saved Sarah").unwrap().id;
    assert!(
        crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "control: the contact stands saved"
    );
    app.shell.ui_confirm =
        Some(crate::state::UiConfirm::RemoveContact { chat_id, name: "Saved Sarah".to_owned() });
    // The harness's drain leaves unrelated fixture
    // commands queued; only what the confirm sends
    // counts from here.
    while cmd_rx.try_recv().is_ok() {}
    app.execute_ui_confirm(&ctx);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::RemoveContact { phone, request_id }) => {
            assert_eq!(phone, "6281111111111");
            assert_eq!(request_id, 1, "the session's first removal carries id 1");
        }
        other => panic!("expected a RemoveContact, got {other:?}"),
    }
    assert!(app.conversation.pending_contact_remove.is_some(), "the removal is in flight");
    // A stale outcome for another removal changes nothing.
    tx.send(BackendEvent::ContactRemoved { phone: "6281111111111".to_owned(), request_id: 99 })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "a stale outcome drops nothing"
    );
    // The matching failure is spoken and drops nothing.
    tx.send(BackendEvent::ContactRemoveFailed {
        phone: "6281111111111".to_owned(),
        message: "That contact is not saved.".to_owned(),
        request_id: 1,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.conversation.pending_contact_remove.is_none(), "the wait settles");
    assert!(
        crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "a failed removal keeps the entry"
    );
    assert!(app.shell.notice.is_some(), "the failure is spoken");
    // A fresh confirmation whose outcome lands drops the
    // entry from the session copy at once.
    crate::profile::remove_contact::remove_contact_confirmed(&mut app, chat_id);
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        sent.iter().any(|c| matches!(c, BackendCommand::RemoveContact { request_id: 2, .. })),
        "the second removal leaves with id 2: {sent:?}"
    );
    tx.send(BackendEvent::ContactRemoved { phone: "6281111111111".to_owned(), request_id: 2 })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "the landed removal drops the entry"
    );
    assert!(
        app.session.live.as_ref().unwrap().saved_contacts.is_empty(),
        "the session copy no longer carries the contact"
    );
}

/// The same removal when the saved report keyed the
/// contact by its LID (the phone JID stands as the
/// alternate form): the confirmed removal names the
/// phone number, and the landed outcome drops the
/// LID-keyed entry from the session copy, not only an
/// entry under the phone form.
#[test]
fn remove_contact_drops_a_lid_keyed_saved_entry() {
    const SAVED_LID: &str = "111111111111111@lid";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert_titled(SAVED_JID, "Saved Sarah")).unwrap();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(SAVED_LID, "Saved Sarah", &[SAVED_JID])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = *app
        .session
        .live
        .as_ref()
        .unwrap()
        .jids
        .iter()
        .find(|(_, jid)| *jid == SAVED_JID)
        .map(|(id, _)| id)
        .unwrap();
    assert!(
        crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "control: the LID-keyed contact stands saved"
    );
    // The harness's drain leaves unrelated fixture
    // commands queued; only what the confirm sends
    // counts from here.
    while cmd_rx.try_recv().is_ok() {}
    crate::profile::remove_contact::remove_contact_confirmed(&mut app, chat_id);
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            BackendCommand::RemoveContact { phone, request_id: 1 } if phone == "6281111111111"
        )),
        "the removal names the phone number: {sent:?} (notice: {:?})",
        app.shell.notice.as_ref().map(|n| n.text.clone())
    );
    tx.send(BackendEvent::ContactRemoved { phone: "6281111111111".to_owned(), request_id: 1 })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live.as_ref().unwrap().saved_contacts.is_empty(),
        "the LID-keyed entry leaves the session copy"
    );
    assert!(
        !crate::profile::remove_contact::is_saved_contact(&app, chat_id),
        "the contact no longer stands saved"
    );
}
