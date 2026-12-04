//! Own-presence publication and recording chat-state tests:
//! the foreground/privacy discipline of `sync_own_presence`
//! and the per-chat discipline of `set_recording`, driven
//! through the burst tests' live harness.

use super::burst_drain_tests::live_app;
use super::*;

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";

/// Own presence: available is published once when the
/// linked, privacy-allowing app is in the foreground, and
/// unavailable once when it leaves; repeats send nothing.
#[test]
pub(super) fn own_presence_follows_the_foreground() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.session.privacy_state.insert("online".to_owned(), "all".to_owned());
    app.sync_own_presence_foreground(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetOwnPresence { available: true }),
        "foreground + linked + privacy allows publishes available"
    );
    app.sync_own_presence_foreground(true);
    assert!(cmd_rx.try_recv().is_err(), "no re-send while the state stands");
    app.sync_own_presence_foreground(false);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetOwnPresence { available: false }),
        "leaving the foreground publishes unavailable"
    );
    app.sync_own_presence_foreground(false);
    assert!(cmd_rx.try_recv().is_err(), "unavailable is not re-sent either");
}

/// With the account's `online` privacy set to `none`, the
/// app never publishes available, whatever the window does:
/// a stored privacy choice is not contradicted.
#[test]
pub(super) fn own_presence_never_available_when_online_privacy_is_none() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.session.privacy_state.insert("online".to_owned(), "none".to_owned());
    app.sync_own_presence_foreground(true);
    assert!(cmd_rx.try_recv().is_err(), "available is never sent under online=none");
    app.sync_own_presence_foreground(true);
    assert!(cmd_rx.try_recv().is_err(), "and nothing else is published either");
    // Tightening the setting mid-session also withdraws a
    // standing available.
    app.session.privacy_state.insert("online".to_owned(), "all".to_owned());
    app.sync_own_presence_foreground(true);
    assert_eq!(cmd_rx.try_recv(), Ok(BackendCommand::SetOwnPresence { available: true }));
    app.session.privacy_state.insert("online".to_owned(), "none".to_owned());
    app.sync_own_presence_foreground(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetOwnPresence { available: false }),
        "switching online to none withdraws availability at once"
    );
}

/// Before the account's privacy state has been fetched, the
/// app announces nothing at all: an unknown `online` value
/// is not read as permission to be seen.
#[test]
pub(super) fn own_presence_waits_for_the_privacy_fetch() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    assert!(app.session.privacy_state.is_empty());
    app.sync_own_presence_foreground(true);
    assert!(cmd_rx.try_recv().is_err(), "no available before the privacy state lands");
    app.session.privacy_state.insert("online".to_owned(), "contacts".to_owned());
    app.sync_own_presence_foreground(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetOwnPresence { available: true }),
        "once fetched, a permitting value earns available"
    );
}

/// The recording chat state follows the voice-note
/// lifecycle: recording on start, paused on stop, nothing
/// for a repeated start, and a chat switch pauses the chat
/// the state was sent to before starting the new one.
#[test]
pub(super) fn recording_state_follows_start_stop_and_chat_switch() {
    const OTHER_JID: &str = "6289999999999@s.whatsapp.net";
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    let first = jid_id(CHAT_JID);
    let second = jid_id(OTHER_JID);
    app.session.live.as_mut().unwrap().jids.insert(first, CHAT_JID.to_owned());
    app.session.live.as_mut().unwrap().jids.insert(second, OTHER_JID.to_owned());
    app.chatlist.selected_chat = first;
    app.set_recording(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetRecording { chat_jid: CHAT_JID.to_owned(), recording: true }),
        "starting a recording sends the recording chat state"
    );
    app.set_recording(true);
    assert!(cmd_rx.try_recv().is_err(), "a repeated start sends nothing");
    app.set_recording(false);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetRecording { chat_jid: CHAT_JID.to_owned(), recording: false }),
        "stopping (send or cancel) pauses the chat state"
    );
    app.set_recording(false);
    assert!(cmd_rx.try_recv().is_err(), "a repeated stop sends nothing");

    app.set_recording(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetRecording { chat_jid: CHAT_JID.to_owned(), recording: true })
    );
    app.chatlist.selected_chat = second;
    app.set_recording(true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetRecording { chat_jid: CHAT_JID.to_owned(), recording: false }),
        "switching chats pauses the chat left recording"
    );
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetRecording { chat_jid: OTHER_JID.to_owned(), recording: true }),
        "and starts the recording state on the new chat"
    );
}
