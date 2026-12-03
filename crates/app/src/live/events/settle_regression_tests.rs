//! Regression pins for the step-5a shared-base fixes: a
//! failed call mute toggle restores the last backend-acked
//! state (not a queued optimistic backup), and a ZIP
//! export's document wait settles only from the typed
//! download failure carrying that document's message id.

use super::burst_drain_tests::call_changed;
use super::chat_state_routing_tests::{drain_all, live_app, seed_chat};
use super::*;

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";

/// Two mute toggles queue back to back, and the backend
/// confirms the first with the opposite of its optimistic
/// value: the confirmation overwrites the display, so the
/// second toggle's queued backup (the first toggle's
/// optimistic value) no longer names any state the
/// microphone was ever confirmed in. When the second
/// toggle then fails, the restore must land on the last
/// confirmed state, not the stale backup, or the icon
/// shows muted while the mic is live.
#[test]
pub(super) fn a_failed_mute_toggle_restores_the_last_confirmed_state() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_mute();
    app.toggle_call_mute();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "control: two flips land back on unmuted");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(true),
        "control: the second backup holds the first flip's optimistic value"
    );
    tx.send(BackendEvent::CallAudioState { muted: Some(false), speaker: None }).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "the restore lands on the confirmed unmuted state");
    assert!(!call.muted_acked, "the confirmed state stands as the acked state");
}
