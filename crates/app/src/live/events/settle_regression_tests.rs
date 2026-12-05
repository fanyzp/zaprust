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
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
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

/// Section 25: a generic backend error that merely
/// arrives while a ZIP gather waits on a document must
/// not settle that document: the error names no message,
/// so blaming the waiting document puts the wrong reason
/// in the manifest and drops an item whose download may
/// still land. The wait stands until the typed download
/// failure carrying the document's own id arrives.
#[test]
pub(super) fn zip_document_wait_ignores_a_generic_error() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let doc_mid = message_id(CHAT_JID, "dc-1");
    app.session.live.as_mut().unwrap().jids.insert(chat_id, CHAT_JID.to_owned());
    app.session.protocol_ids.insert(doc_mid, "dc-1".to_owned());
    app.session.zip_gather = Some(ZipGather {
        chat_id,
        chat_title: "Ana".to_owned(),
        file_base: "whatsheaven-chat-ana.md".to_owned(),
        transcript: "# Ana\n".to_owned(),
        message_count: 1,
        items: vec![ZipItem {
            msg_id: doc_mid,
            kind: ZipKind::Document,
            file_name: "001-document.pdf".to_owned(),
            stamp: "14 November 2026 · 10:00".to_owned(),
            sender: "Ana".to_owned(),
            caption: String::new(),
            state: ZipItemState::Pending,
        }],
        waiting: None,
        wait_started: 0.0,
    });
    app.zip_gather_advance(0.0);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::DownloadMedia { .. })));
    assert_eq!(app.session.zip_gather.as_ref().unwrap().waiting, Some(doc_mid));
    // An unrelated backend error lands mid-wait: the
    // gather keeps waiting and the item stays pending.
    tx.send(BackendEvent::Error { message: "a rename failed elsewhere".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let gather = app.session.zip_gather.as_ref().expect("the gather still stands");
    assert_eq!(gather.waiting, Some(doc_mid), "the generic error settled nothing");
    assert!(
        matches!(gather.items[0].state, ZipItemState::Pending),
        "the document is still pending, not blamed for the foreign error"
    );
    // The typed failure carrying the document's own id
    // settles it, and the export completes.
    tx.send(BackendEvent::MediaDownloadFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "dc-1".to_owned(),
        message: "media not found".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.zip_gather_advance(1.0);
    assert!(app.session.zip_gather.is_none(), "the typed failure finished the gather");
    let rx = app.session.zip_export_rx.take().expect("the writer was armed");
    let path = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the writer answered")
        .expect("the write succeeded");
    let file = std::fs::File::open(&path).unwrap();
    let mut archive = ::zip::ZipArchive::new(file).unwrap();
    let mut manifest = String::new();
    {
        use std::io::Read as _;
        archive.by_name("manifest.txt").unwrap().read_to_string(&mut manifest).unwrap();
    }
    assert!(manifest.contains("media not found"), "{manifest}");
    assert!(!manifest.contains("a rename failed elsewhere"), "{manifest}");
    let _ = std::fs::remove_file(&path);
}
