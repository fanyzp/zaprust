//! The fake backend's remove-contact contract, in its own
//! suite because `fake.rs` is at its fence ceiling. The
//! harness helpers are the fake suite's own, copied; the
//! test body is the ported PR's, unchanged.

use std::sync::Arc;
use std::time::Duration;

use backend::{
    spawn_backend, Backend, BackendChannels, BackendCommand, BackendConfig, BackendEvent,
    FakeBackend, WakeFn,
};

fn start(fake: FakeBackend) -> BackendChannels {
    let wake: WakeFn = Arc::new(|| {});
    spawn_backend(
        move || Box::new(fake.clone()) as Box<dyn Backend>,
        BackendConfig {
            data_dir: std::path::PathBuf::from("test-data"),
            account_id: "default".to_owned(),
            db_key: [0; 32],
        },
        wake,
    )
}

/// Sends one RemoveContact command naming `phone`.
fn remove(ch: &BackendChannels, phone: &str, request_id: u64) {
    ch.commands
        .send(BackendCommand::RemoveContact { phone: phone.to_owned(), request_id })
        .unwrap();
}

fn next(ch: &BackendChannels) -> BackendEvent {
    ch.events.recv_timeout(Duration::from_secs(5)).expect("event must arrive")
}

/// Connects the fake and drains the linked script, so a
/// test starts from a quiet channel.
fn linked(ch: &BackendChannels) {
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    // The script's last word is the scripted incoming call;
    // drain until it has been seen, then until the channel
    // is quiet.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut saw_call = false;
    while std::time::Instant::now() < deadline {
        match ch.events.recv_timeout(Duration::from_millis(300)) {
            Ok(BackendEvent::IncomingCall { .. }) => {
                saw_call = true;
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(saw_call, "the linked script ends with its scripted call");
    while ch.events.recv_timeout(Duration::from_millis(100)).is_ok() {}
}

#[test]
fn remove_contact_drops_the_saved_entry_and_refuses_what_is_not_saved() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    // Save a new contact, as the contract above proves.
    ch.commands
        .send(BackendCommand::SaveContact {
            phone: "10000000099".to_owned(),
            full_name: "Nadia Rahman".to_owned(),
            first_name: "Nadia".to_owned(),
            save_on_primary: true,
            request_id: 7,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::ContactSaved { request_id: 7, .. }));
    assert!(matches!(next(&ch), BackendEvent::SavedContacts { .. }));
    // Remove it: the outcome echoes the request id and
    // the saved-contacts report no longer carries it.
    remove(&ch, "+1 (000) 000-0099", 3);
    assert!(
        matches!(next(&ch), BackendEvent::ContactRemoved { request_id: 3, .. }),
        "the removal confirms and echoes the request id"
    );
    match next(&ch) {
        BackendEvent::SavedContacts { contacts } => {
            assert!(
                !contacts.iter().any(|c| c.jid == "10000000099@s.whatsapp.net"),
                "the removed contact leaves the report: {contacts:?}"
            );
        }
        other => panic!("expected a saved-contacts report, got {other:?}"),
    }
    // Removing it again fails: it is not a saved contact
    // any more, and nothing is removed by the attempt.
    remove(&ch, "10000000099", 4);
    match next(&ch) {
        BackendEvent::ContactRemoveFailed { request_id: 4, message, .. } => {
            assert!(message.contains("not saved"), "the failure says why: {message}");
        }
        other => panic!("expected a not-saved failure, got {other:?}"),
    }
    // A scripted saved contact can be removed too, and
    // stays out of the reports afterwards.
    remove(&ch, "10000000001", 5);
    assert!(matches!(next(&ch), BackendEvent::ContactRemoved { request_id: 5, .. }));
    match next(&ch) {
        BackendEvent::SavedContacts { contacts } => {
            assert!(
                !contacts.iter().any(|c| c.jid == backend::fake::FAKE_DM_JID),
                "the scripted contact leaves the report: {contacts:?}"
            );
        }
        other => panic!("expected a saved-contacts report, got {other:?}"),
    }
    // A number nobody ever saved fails the same way.
    remove(&ch, "10000000077", 6);
    assert!(
        matches!(next(&ch), BackendEvent::ContactRemoveFailed { request_id: 6, .. }),
        "an unknown number is not a saved contact"
    );
    // A malformed number fails the removal, never a
    // silent success.
    remove(&ch, "123", 7);
    assert!(
        matches!(next(&ch), BackendEvent::ContactRemoveFailed { request_id: 7, .. }),
        "a malformed number fails the removal"
    );
    // Saving the removed number again stands it back up:
    // the removal mark does not outlive a new save.
    ch.commands
        .send(BackendCommand::SaveContact {
            phone: "10000000099".to_owned(),
            full_name: "Nadia Rahman".to_owned(),
            first_name: "Nadia".to_owned(),
            save_on_primary: false,
            request_id: 8,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::ContactSaved { request_id: 8, .. }));
    match next(&ch) {
        BackendEvent::SavedContacts { contacts } => {
            assert!(
                contacts.iter().any(|c| c.jid == "10000000099@s.whatsapp.net"),
                "the re-saved contact stands in the report again: {contacts:?}"
            );
        }
        other => panic!("expected a saved-contacts report, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}
