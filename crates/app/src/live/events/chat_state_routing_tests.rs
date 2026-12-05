use super::burst_drain_tests::{
    call_changed, dm_upsert, make_real, photo_message, sticker_message, video_message,
    viewed_status, voice_message,
};
use super::*;
use crate::state::{App, Args};
use backend::ChatAction;

pub(super) const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
const BASE_TS: i64 = 1_700_000_000;

/// One fresh data home per harness app, minted from a
/// process-wide counter so parallel tests never share a
/// settings file.
static TEST_HOME_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The same live-mode harness as the burst tests: an app
/// whose backend channels the test feeds and reads by hand,
/// with an in-memory archive attached.
pub(super) fn live_app() -> (
    App,
    std::sync::mpsc::Sender<BackendEvent>,
    egui::Context,
    std::sync::mpsc::Receiver<BackendCommand>,
    backend::DataDirGuard,
) {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    // The fixture builds against a throwaway data home
    // that belongs to this harness app alone, never the
    // machine's real profile (the shell fixtures'
    // hermetic-home pattern) and never another harness
    // app's: App::new loads the persisted settings from
    // the data dir, so the machine's real settings.json
    // would seed this harness's controls (the default
    // timer, the composer drafts) with whatever that
    // profile holds. The home is minted fresh per call
    // (process id plus a counter, so two processes
    // running this suite cannot collide either): a
    // shared home let one test's save land in another
    // fixture's settings and a second app start from
    // the first test's settings instead of the built-in
    // defaults. The override stays process-wide, last
    // call wins, so the fixture also holds the data-dir
    // lock for the whole test (the returned guard keeps
    // it until the test ends): while this test runs no
    // other fixture can pin, so the settings load, the
    // persist and the media cleanup all resolve this
    // app's home. The home is minted under the lock, so
    // the counter cannot advance between tests.
    let mut guard = backend::acquire_data_dir_lock();
    let temp_home = std::env::temp_dir().join(format!(
        "whatsheaven-chat-state-routing-test-home-{}-{}",
        std::process::id(),
        TEST_HOME_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    // A home an earlier process with this pid left behind
    // (the counter restarts at zero per process) is
    // emptied first: a reused pid must not seed this app
    // from the earlier process's saved settings.
    let _ = std::fs::remove_dir_all(&temp_home);
    let _ = std::fs::create_dir_all(&temp_home);
    guard.set_home(temp_home.clone());
    backend::set_data_dir_override(Some(temp_home));
    let mut app = App::new(Args::parse(), &ctx);
    // App::new starts a real live session against this
    // machine's data dir (Args defaults to live), and that
    // start kicks off the deferred archive load on a worker
    // thread. The harness installs its own session below, so
    // the startup session is dropped first and the load is
    // settled here, while it can only land on no session and
    // be discarded: keyed on the load's own completion state
    // (the pending load clearing), never a frame count. After
    // this the load can never land mid-test and swap the
    // harness session's store, chat list and mirror for the
    // machine archive's contents, whatever the timing.
    app.session.live = None;
    app.session.archive_reopen = None;
    for _ in 0..30_000 {
        if app.session.archive_load.is_none() {
            break;
        }
        app.poll_archive_load();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(app.session.archive_load.is_none(), "the startup archive load did not settle");
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
    let (evt_tx, evt_rx) = std::sync::mpsc::channel::<BackendEvent>();
    app.session.live = Some(LiveSession {
        saved_contacts: std::collections::HashMap::new(),
        saved_contact_forms: std::collections::HashMap::new(),
        retired_contact_forms: std::collections::HashMap::new(),
        saved_contacts_report_step: 0,
        orphaned_contact_forms: std::collections::HashSet::new(),
        pending_archive: None,
        channels: BackendChannels { commands: cmd_tx, events: evt_rx },
        status: LinkStatus::Linked,
        qr: None,
        qr_expires_at: None,
        pair_code: None,
        pair_code_at: None,
        passkey: None,
        passkey_ceremony: Default::default(),
        account: "Test account".to_owned(),
        meta_ai_jid: None,
        connected_at: None,
        syncing: false,
        sync_last_activity: None,
        synced_once: false,
        sync_percent: None,
        sync_completed_at: None,
        sync_finishing: false,
        seeded_unread: std::collections::HashSet::new(),
        msg_index: HashMap::new(),
        msg_index_complete: std::collections::HashSet::new(),
        chat_positions: HashMap::new(),
        roster_generation: 0,
        archive_starred_generation: 0,
        ephemeral_index: std::collections::BTreeMap::new(),
        store: Some(store::Store::open_in_memory().unwrap()),
        jids: HashMap::new(),
        messages: HashMap::new(),
        times: HashMap::new(),
        fake: true,
        logout_requested: false,
        app_state_resyncing: false,
        flags: HashMap::new(),
        engaged_chats: std::collections::HashSet::new(),
        photo_refs: HashMap::new(),
        voice_refs: HashMap::new(),
        video_refs: HashMap::new(),
        video_thumbs: HashMap::new(),
        poster_refs: HashMap::new(),
        video_dims: HashMap::new(),
        document_refs: HashMap::new(),
        gif_videos: std::collections::HashSet::new(),
        sticker_anim: HashMap::new(),
        sticker_thumbs: HashMap::new(),
        document_thumbs: HashMap::new(),
        location_thumbs: HashMap::new(),
        preview_thumbs: HashMap::new(),
        view_once_ids: std::collections::HashSet::new(),
        verified_names: HashMap::new(),
        verified_levels: HashMap::new(),
        verified_checked: std::collections::HashSet::new(),
        sticker_refs: HashMap::new(),
        photo_thumbs: HashMap::new(),
        message_mentions: HashMap::new(),
        names: HashMap::new(),
        avatar_bytes: HashMap::new(),
        media_thumb_budget: crate::live::ByteBudget::default(),
        avatar_byte_budget: crate::live::ByteBudget::default(),
        avatar_missing: HashMap::new(),
        avatar_requested: std::collections::HashSet::new(),
        history: HashMap::new(),
        channel_meta: HashMap::new(),
        channel_infos: HashMap::new(),
        server_ids: HashMap::new(),
        channel_history: HashMap::new(),
        pending_channel_votes: HashMap::new(),
        channels_list_requested: false,
        channel_info_requested: std::collections::HashSet::new(),
        history_armed: std::collections::HashSet::new(),
        paged_chats: std::collections::HashSet::new(),
        paged_to_start: std::collections::HashSet::new(),
        history_boundary: std::collections::HashSet::new(),
        poll_ballots: HashMap::new(),
        event_ballots: HashMap::new(),
    });
    app.session.live_mode = true;
    (app, evt_tx, ctx, cmd_rx, guard)
}

pub(super) fn drain_all(app: &mut App, ctx: &egui::Context) {
    for _ in 0..512 {
        app.poll_backend(ctx);
        // Quiescent means the queue is empty AND no budgeted
        // flush is still pending: a flush that deferred on
        // its frame budget holds unapplied work (including
        // the deferred conversation rebuild) even when every event has left the queue.
        // Quiescent also requires no deferred archive load in
        // flight or staging: its landing swaps the session's
        // store and chat list and seeds the mirror, so a drain
        // that returned earlier would let assertions race it.
        if app.session.archive_load.is_none()
            && app.session.live.as_ref().is_none_or(|s| s.pending_archive.is_none())
            && app.session.event_queue.is_empty()
            && !app.session.event_batch.flush_pending
        {
            return;
        }
        // Yield between polls: the deferred archive load
        // settles on a worker thread, and a tight spin can
        // starve it past the iteration cap on a slow or throttled machine.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the event queue did not drain");
}

/// Section 25: the ZIP gather issues one fetch at a time on the item's own rail, settles the item when the
/// answering event lands, and hands the completed collection to the writer, whose ZIP holds the transcript, the gathered media, and a manifest that accounts for the item that failed.
#[test]
pub(super) fn zip_gather_fetches_settles_and_writes() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let photo_mid = message_id(CHAT_JID, "ph-1");
    let doc_mid = message_id(CHAT_JID, "dc-1");
    app.session.live.as_mut().unwrap().jids.insert(chat_id, CHAT_JID.to_owned());
    app.session.protocol_ids.insert(photo_mid, "ph-1".to_owned());
    app.session.protocol_ids.insert(doc_mid, "dc-1".to_owned());
    let item = |msg_id: u64, kind: ZipKind, file_name: &str| ZipItem {
        msg_id,
        kind,
        file_name: file_name.to_owned(),
        stamp: "14 November 2026 · 10:00".to_owned(),
        sender: "Ana".to_owned(),
        caption: String::new(),
        state: ZipItemState::Pending,
    };
    app.session.zip_gather = Some(ZipGather {
        chat_id,
        chat_title: "Ana".to_owned(),
        file_base: "whatsheaven-chat-ana.md".to_owned(),
        transcript: "# Ana\n".to_owned(),
        message_count: 2,
        items: vec![
            item(photo_mid, ZipKind::Photo, "001-photo.jpg"),
            item(doc_mid, ZipKind::Document, "002-document.pdf"),
        ],
        waiting: None,
        wait_started: 0.0,
    });
    // One fetch at a time: the photo goes first.
    app.zip_gather_advance(0.0);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::FetchPhoto { .. })));
    assert_eq!(app.session.zip_gather.as_ref().unwrap().waiting, Some(photo_mid));
    // Its bytes settle it; the document's download follows.
    tx.send(BackendEvent::PhotoBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-1".to_owned(),
        bytes: vec![1, 2, 3],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.zip_gather_advance(1.0);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::DownloadMedia { .. })));
    // The document's download fails with the typed
    // failure carrying its message id: the item settles as
    // missing, the export still completes, and no error notice hijacks the export's own arc.
    tx.send(BackendEvent::MediaDownloadFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "dc-1".to_owned(),
        message: "media not found".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.zip_gather_advance(2.0);
    assert!(app.session.zip_gather.is_none(), "every item settled, the gather finished");
    let rx = app.session.zip_export_rx.take().expect("the writer was armed");
    let path = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the writer answered")
        .expect("the write succeeded");
    let file = std::fs::File::open(&path).unwrap();
    let mut archive = ::zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    assert!(names.contains(&"chat.md".to_owned()), "{names:?}");
    assert!(names.contains(&"media/001-photo.jpg".to_owned()), "{names:?}");
    assert!(names.contains(&"manifest.txt".to_owned()), "{names:?}");
    let mut manifest = String::new();
    {
        use std::io::Read as _;
        archive.by_name("manifest.txt").unwrap().read_to_string(&mut manifest).unwrap();
    }
    assert!(manifest.contains("media/001-photo.jpg"), "{manifest}");
    assert!(manifest.contains("Not included:"), "{manifest}");
    assert!(manifest.contains("media not found"), "{manifest}");
    let _ = std::fs::remove_file(&path);
}

/// Section 25: a fetch that never answers is settled by
/// the watchdog instead of stalling the export forever.
#[test]
pub(super) fn zip_gather_watchdog_settles_a_silent_fetch() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "ph-9");
    app.session.live.as_mut().unwrap().jids.insert(chat_id, CHAT_JID.to_owned());
    app.session.protocol_ids.insert(mid, "ph-9".to_owned());
    app.session.zip_gather = Some(ZipGather {
        chat_id,
        chat_title: "Ana".to_owned(),
        file_base: "whatsheaven-chat-ana.md".to_owned(),
        transcript: "# Ana\n".to_owned(),
        message_count: 1,
        items: vec![ZipItem {
            msg_id: mid,
            kind: ZipKind::Photo,
            file_name: "001-photo.jpg".to_owned(),
            stamp: "14 November 2026 · 10:00".to_owned(),
            sender: "Ana".to_owned(),
            caption: String::new(),
            state: ZipItemState::Pending,
        }],
        waiting: None,
        wait_started: 0.0,
    });
    app.zip_gather_advance(0.0);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::FetchPhoto { .. })));
    // Twenty-one seconds of silence: the item settles as
    // missing and the export completes without the photo.
    app.zip_gather_advance(21.0);
    assert!(app.session.zip_gather.is_none());
    let rx = app.session.zip_export_rx.take().expect("the writer was armed");
    let path = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the writer answered")
        .expect("the write succeeded");
    let _ = std::fs::remove_file(&path);
}

/// A ZIP fetch whose dispatch fails on a dead command channel must settle
/// its item Missing at once.
#[test]
pub(super) fn zip_fetch_on_a_dead_channel_settles_missing_at_once() {
    let gather = |chat_id: u64, mid: u64| ZipGather {
        chat_id,
        chat_title: "Ana".to_owned(),
        file_base: "whatsheaven-chat-ana.md".to_owned(),
        transcript: "# Ana\n".to_owned(),
        message_count: 1,
        items: vec![ZipItem {
            msg_id: mid,
            kind: ZipKind::Photo,
            file_name: "001-photo.jpg".to_owned(),
            stamp: "14 November 2026 · 10:00".to_owned(),
            sender: "Ana".to_owned(),
            caption: String::new(),
            state: ZipItemState::Pending,
        }],
        waiting: None,
        wait_started: 0.0,
    };
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "ph-9");
    // Control: on a live channel the same staging issues
    // the fetch and arms the wait, exactly as the shipped
    // watchdog test constructs it.
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.live.as_mut().unwrap().jids.insert(chat_id, CHAT_JID.to_owned());
    app.session.protocol_ids.insert(mid, "ph-9".to_owned());
    app.session.zip_gather = Some(gather(chat_id, mid));
    app.zip_gather_advance(0.0);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::FetchPhoto { .. })));
    assert_eq!(app.session.zip_gather.as_ref().unwrap().waiting, Some(mid));
    // Discriminating: the command channel is dead, so the
    // fetch never leaves. The item must settle Missing
    // immediately and the gather must finish (the writer
    // armed) with no clock advance at all.
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.live.as_mut().unwrap().jids.insert(chat_id, CHAT_JID.to_owned());
    app.session.protocol_ids.insert(mid, "ph-9".to_owned());
    app.session.zip_gather = Some(gather(chat_id, mid));
    drop(cmd_rx);
    app.zip_gather_advance(0.0);
    assert!(
        app.session.zip_gather.is_none(),
        "a fetch that never left must not arm the gather's wait"
    );
    let rx = app.session.zip_export_rx.take().expect("the writer was armed");
    let path = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the writer answered")
        .expect("the write succeeded");
    // The manifest accounts for the item as not included,
    // and it must not blame the phone for a dispatch that
    // failed locally.
    let file = std::fs::File::open(&path).unwrap();
    let mut archive = ::zip::ZipArchive::new(file).unwrap();
    let mut manifest = String::new();
    {
        use std::io::Read as _;
        archive.by_name("manifest.txt").unwrap().read_to_string(&mut manifest).unwrap();
    }
    assert!(manifest.contains("Not included:"), "{manifest}");
    assert!(!manifest.contains("the phone did not answer"), "{manifest}");
    let _ = std::fs::remove_file(&path);
}

/// A participant add whose
/// follow-up member refresh fails to dispatch must not
/// strand the state armed around that refresh. The op's
/// main command is outcome-gated, but the
/// refresh goes through the discarding `send_backend` and
/// the Busy notice is set after it, so when the backend
/// dies between the two sends, the dispatch error is
/// overwritten by a Busy nothing can clear, the
/// add-awaiting flag settles only in a GroupMembers event
/// arm the failed dispatch can never produce, the cached
/// member list is already dropped, and the dock never
/// re-asks because `members_requested` still holds the
/// chat.
#[test]
pub(super) fn participant_add_refresh_dispatch_failure_strands_nothing() {
    const GROUP_JID: &str = "120363000000000002@g.us";
    const ADDR: &str = "+62000";
    let chat_id = jid_id(GROUP_JID);
    // Control: with a live channel the op dispatches the
    // participant command and then the refresh, in that
    // order, and arms the awaiting state and the Busy
    // notice the GroupMembers answer will settle.
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.live.as_mut().unwrap().jids.insert(chat_id, GROUP_JID.to_owned());
    app.panels.groups.share_history = false;
    app.group_participant_op(chat_id, Some(ADDR.to_owned()), backend::ParticipantOp::Add);
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::GroupParticipants { .. })));
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::FetchGroupMembers { .. })));
    assert_eq!(
        app.panels.groups.participant_add_awaiting,
        Some((chat_id, ADDR.to_owned())),
        "control: a dispatched add arms the awaiting state"
    );
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.text.as_str()),
        Some(crate::i18n::t("notice.updating_members").as_str()),
        "control: a dispatched add shows the Busy notice"
    );
    // Discriminating: the backend dies between the op's
    // two sends, so the participant command leaves and the
    // refresh dispatch fails. The failure is injected
    // deterministically at the refresh's own send (see
    // `fail_backend_send_after` in live::session): the
    // command channel is a plain std mpsc channel, so no
    // outside thread can drop the receiver between two
    // back-to-back sends on the op's thread (the previous
    // construction raced a spinning consumer against a 1
    // microsecond window and could not be produced on a
    // loaded machine in 200 attempts). The injected send
    // fails through send_backend_outcome's real error path
    // and the op's real outcome gating decides what
    // settles, on the first attempt, every run.
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.live.as_mut().unwrap().jids.insert(chat_id, GROUP_JID.to_owned());
    app.panels.groups.share_history = false;
    app.panels.groups.live_members.insert(
        chat_id,
        vec![crate::state::MemberRow {
            address: "6281111111111@s.whatsapp.net".to_owned(),
            label: "Alice Johnson".to_owned(),
            detail: None,
            admin: false,
            member_label: None,
        }],
    );
    app.panels.groups.members_requested.insert(chat_id);
    crate::live::session::fail_backend_send_after(1);
    app.group_participant_op(chat_id, Some(ADDR.to_owned()), backend::ParticipantOp::Add);
    // The participant command itself left; the refresh
    // never did.
    assert!(
        matches!(cmd_rx.try_recv(), Ok(BackendCommand::GroupParticipants { .. })),
        "the participant op's own command is dispatched before the failure"
    );
    assert!(cmd_rx.try_recv().is_err(), "the refresh command never leaves when its dispatch fails");
    let app = app;
    // The dispatch error the failed refresh surfaced must
    // stand: no Busy notice may overwrite it.
    let notice = app.shell.notice.as_ref().expect("a notice stands");
    assert_eq!(
        notice.text,
        crate::i18n::t("notice.dispatch_failed"),
        "the refresh's dispatch error is not replaced by a Busy notice"
    );
    assert_ne!(notice.kind, crate::state::NoticeKind::Busy);
    // The awaiting flag must not be stranded against a
    // fetch that never left.
    assert_eq!(
        app.panels.groups.participant_add_awaiting, None,
        "the add-awaiting state settles when the refresh dispatch fails"
    );
    // The member cache must not be dropped for a refresh
    // that never left, unless the dock's fetch-once mark
    // is released so the panel re-asks.
    assert!(
        app.panels.groups.live_members.contains_key(&chat_id)
            || !app.panels.groups.members_requested.contains(&chat_id),
        "the member list is kept, or the dock is free to re-ask for it"
    );
}

/// A per-participant refusal is spoken: the notice names
/// the participant, the operation and the refusal words,
/// as an error (the change did not fully land). Before the
/// backend reported refusals at all, this event did not
/// exist and a refused add settled exactly like a landed
/// one.
#[test]
pub(super) fn a_participant_refusal_is_named_in_the_notice() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.apply_event(
        &ctx,
        BackendEvent::ParticipantsRefused {
            chat_jid: "120363000000000002@g.us".to_owned(),
            op: backend::ParticipantOp::Add,
            refused: vec![(
                "628000111222@s.whatsapp.net".to_owned(),
                "their privacy settings do not allow adding them directly".to_owned(),
            )],
        },
    );
    let notice = app.shell.notice.as_ref().expect("the refusal is spoken");
    assert_eq!(notice.kind, crate::state::NoticeKind::Error);
    assert_eq!(
        notice.text,
        "628000111222@s.whatsapp.net could not be added: \
             their privacy settings do not allow adding them directly."
    );
}

/// An arrival-style chat upsert: it carries no chat-action
/// state (mute least of all), exactly like the real
/// backend's message-arrival upserts.
pub(super) fn arrival_upsert() -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    })
}

/// An informed chat upsert: it carries a real unread
/// count, the way the fake's initial chat list does.
pub(super) fn counted_upsert(unread: u32) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread,
        unread_reported: true,
        archived: false,
        locked: false,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    })
}

/// A history-sync chat upsert: it carries the server's
/// own per-conversation unread count, authoritative in
/// both directions.
pub(super) fn history_upsert(unread: u32) -> BackendEvent {
    history_upsert_varied(unread, BASE_TS, true)
}

/// A history-sync chat upsert with a chosen activity
/// stamp and count provenance: `reported: false` models
/// a payload whose conversation omitted its unread
/// count (an on-demand page), which reports 0 without
/// knowing it.
pub(super) fn history_upsert_varied(unread: u32, timestamp: i64, reported: bool) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp,
        unread,
        unread_reported: reported,
        archived: false,
        locked: false,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: true,
    })
}

pub(super) fn seed_chat(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) {
    tx.send(arrival_upsert()).unwrap();
    drain_all(app, ctx);
    assert!(
        app.chatlist.chats.iter().any(|c| c.id == jid_id(CHAT_JID)),
        "the upsert seeds the chat"
    );
}

pub(super) fn chat_muted(app: &App) -> bool {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").muted
}

pub(super) fn chat_favorite(app: &App) -> bool {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").favorite
}

pub(super) fn archived_favorites(app: &App) -> Vec<String> {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store.chat_favorites().unwrap()
}

/// An arrival-style upsert for a second chat, so the
/// favorites filter test can tell flagged and unflagged
/// chats apart.
pub(super) fn arrival_upsert_for(jid: &str) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: jid.to_owned(),
        title: "Other".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    })
}

pub(super) fn archived_muted(app: &App) -> bool {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store
        .chats()
        .unwrap()
        .iter()
        .find(|c| c.jid == CHAT_JID)
        .expect("the chat reached the archive")
        .muted
}

pub(super) fn chat_pinned(app: &App) -> bool {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").pinned
}

pub(super) fn chat_archived(app: &App) -> bool {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").archived
}

pub(super) fn store_row(app: &App) -> LiveChat {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == CHAT_JID)
        .expect("the chat reached the archive")
}

pub(super) fn archived_pinned(app: &App) -> bool {
    store_row(app).pinned
}

pub(super) fn archived_archived(app: &App) -> bool {
    store_row(app).archived
}

/// An informed chat upsert: it carries real chat-action
/// state, the way the fake's chat-action and LeaveGroup
/// echoes do (they clone the fake's full chat state).
pub(super) fn state_upsert(archived: bool, pinned: bool) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 0,
        unread_reported: false,
        archived,
        locked: false,
        pinned,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    })
}

/// The header-menu / profile-panel toggle path: both call
/// apply_chat_action with the flipped value. In live mode
/// that must put the matching ChatAction command on the
/// backend channel, flip the local mirror at once, and
/// write the state through to the archive.
#[test]
pub(super) fn mute_toggle_sends_the_backend_command() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    app.apply_chat_action(chat_id, false, false, true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::ChatAction { chat_jid: CHAT_JID.to_owned(), action: ChatAction::Mute }),
        "muting in live mode must reach the backend"
    );
    assert!(chat_muted(&app), "the local flip applies at once");
    assert!(archived_muted(&app), "the archive write-through carries the mute");

    app.apply_chat_action(chat_id, false, false, false);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::ChatAction {
            chat_jid: CHAT_JID.to_owned(),
            action: ChatAction::Unmute
        }),
        "unmuting in live mode must reach the backend"
    );
    assert!(!chat_muted(&app));
    assert!(!archived_muted(&app));
}

pub(super) fn chat_locked(app: &App) -> bool {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").locked
}

/// Row 103: locking a chat sends the Lock command, flips
/// the mirror and the archive row at once, and the
/// LockChanged report settles the pending entry.
#[test]
pub(super) fn lock_toggle_sends_applies_and_confirms() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.apply_lock_chat(chat_id, true);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::ChatAction { chat_jid: CHAT_JID.to_owned(), action: ChatAction::Lock }),
        "locking in live mode must reach the backend"
    );
    assert!(chat_locked(&app), "the local flip applies at once");
    assert!(store_row(&app).locked, "the archive write-through carries the lock");
    assert!(app.conversation.pending_lock_actions.contains_key(&chat_id));
    tx.send(BackendEvent::LockChanged { chat_jid: CHAT_JID.to_owned(), locked: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.conversation.pending_lock_actions.is_empty(), "the report settles the lock");
    assert!(chat_locked(&app));
}

/// Row 103: a failed lock restores the exact previous
/// state in the mirror and the archive.
#[test]
pub(super) fn failed_lock_rolls_back() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.apply_lock_chat(chat_id, true);
    assert!(chat_locked(&app));
    tx.send(BackendEvent::ChatActionFailed {
        chat_jid: CHAT_JID.to_owned(),
        action: ChatAction::Lock,
        message: "Changing the chat failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!chat_locked(&app), "the failed lock rolls back");
    assert!(!store_row(&app).locked, "the archive row rolls back with it");
    assert!(app.conversation.pending_lock_actions.is_empty());
}

/// Row 103: a lock made on another device (a LockChanged
/// with no local pending entry) lands in the mirror and
/// the archive, and an uninformed upsert does not clear
/// the known lock afterwards.
#[test]
pub(super) fn lock_changed_from_elsewhere_lands() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::LockChanged { chat_jid: CHAT_JID.to_owned(), locked: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_locked(&app));
    assert!(store_row(&app).locked);
    tx.send(state_upsert(false, false)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_locked(&app), "an uninformed upsert keeps the known lock");
}

/// A chat-list re-sync must not wipe a favorite.
/// The arrival upsert knows nothing about favorites (the
/// wire has no such field) and the merge leaves the mirror
/// flag alone; the archive flag sits in a column the sync
/// write never names, so it survives there by construction
/// too.
#[test]
pub(super) fn arrival_upsert_keeps_the_known_favorite() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.apply_favorite(chat_id, true);

    tx.send(arrival_upsert()).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_favorite(&app), "an arrival upsert must not unfavorite");
    assert_eq!(archived_favorites(&app), vec![CHAT_JID.to_owned()]);
}

/// The Favorites filter chip reads the live
/// flags: over two live chats it lists exactly the flagged
/// one.
#[test]
pub(super) fn favorites_filter_lists_only_flagged_live_chats() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    const OTHER_JID: &str = "628999888777@s.whatsapp.net";
    tx.send(arrival_upsert_for(OTHER_JID)).unwrap();
    drain_all(&mut app, &ctx);
    app.apply_favorite(jid_id(CHAT_JID), true);

    let out =
        core::filter::filter_chats(&app.chatlist.chats, core::filter::ChatFilter::Favorites, "");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, jid_id(CHAT_JID));
    let all = core::filter::filter_chats(&app.chatlist.chats, core::filter::ChatFilter::All, "");
    assert_eq!(all.len(), 2, "the unfiltered list still shows both chats");
}

/// The flags are durable across sessions: a new
/// session loading the same archive (the conversion plus
/// overlay start_live performs) renders the favorite the
/// previous session recorded.
#[test]
pub(super) fn favorite_survives_into_a_new_session_from_the_same_archive() {
    let dir = std::env::temp_dir()
        .join(format!("whatsheaven-app-favorites-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("archive.db");
    let _ = std::fs::remove_file(&path);
    let key = [3u8; 32];
    {
        let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
        app.session.live.as_mut().unwrap().store = Some(store::Store::open(&path, &key).unwrap());
        seed_chat(&mut app, &tx, &ctx);
        app.apply_favorite(jid_id(CHAT_JID), true);
        assert!(chat_favorite(&app));
    }
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.live.as_mut().unwrap().store = Some(store::Store::open(&path, &key).unwrap());
    // The start_live load: convert the archived rows, then
    // overlay the archive's favorite flags.
    let stored = app.session.live.as_ref().unwrap().store.as_ref().unwrap().chats().unwrap();
    app.chatlist.chats = stored.iter().map(to_chat).collect();
    assert!(!chat_favorite(&app), "the conversion alone carries no favorite");
    app.apply_stored_favorites();
    assert!(chat_favorite(&app), "the overlay restores the recorded favorite");
    let _ = std::fs::remove_file(&path);
}

/// Mode gating. A live session's archive starts
/// with no favorites, whatever the demo fixtures carry
/// (some demo chats are favorited); and in demo mode, with
/// no session and no archive behind it, the toggle is the
/// in-memory fixture flip only.
#[test]
pub(super) fn favorite_toggle_in_demo_mode_stays_in_memory() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    assert!(
        archived_favorites(&app).is_empty(),
        "a fresh archive has no favorites, whatever the demo fixtures carry"
    );
    app.session.live = None;
    app.session.live_mode = false;
    app.apply_favorite(jid_id(CHAT_JID), true);
    assert!(chat_favorite(&app), "the in-memory flip still lands for the demo session");
}

/// A mute change the server reports (another device, or a
/// full sync) adopts unconditionally, even over a local
/// optimistic toggle: the server value is the truth the
/// local mirror reconciles to.
#[test]
pub(super) fn server_mute_changed_overrides_local_state() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    tx.send(BackendEvent::MuteChanged {
        chat_jid: CHAT_JID.to_owned(),
        muted: true,
        mute_until: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_muted(&app), "a server mute lands in the mirror");
    assert!(archived_muted(&app), "and in the archive");

    // The user unmutes here (optimistic local flip plus the
    // backend command), then the server re-asserts the mute,
    // as it would if that command failed or another device
    // muted again: the server value wins.
    app.apply_chat_action(chat_id, false, false, false);
    assert!(!chat_muted(&app));
    tx.send(BackendEvent::MuteChanged {
        chat_jid: CHAT_JID.to_owned(),
        muted: true,
        mute_until: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_muted(&app), "the server value overrides the local toggle");
    assert!(archived_muted(&app));
}

/// The counterpart rule: an arrival upsert knows nothing
/// about mute, so it must not unmute a chat the mirror
/// knows is muted (the merge protection stays).
#[test]
pub(super) fn arrival_upsert_keeps_the_known_mute() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);

    tx.send(BackendEvent::MuteChanged {
        chat_jid: CHAT_JID.to_owned(),
        muted: true,
        mute_until: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_muted(&app));

    tx.send(arrival_upsert()).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_muted(&app), "an arrival upsert must not unmute");
    assert!(archived_muted(&app), "nor rewrite the archive row as unmuted");
}

/// The connect-time blocklist adopts wholesale: the
/// server's set replaces the locally persisted copy, so a
/// block made on another device (or before a restart)
/// shows correctly, and an unblock elsewhere clears it
#[test]
pub(super) fn server_blocklist_replaces_the_local_set() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    // A stale local entry the server does not report.
    app.session.blocked_chats.insert(424_242);
    tx.send(BackendEvent::Blocklist(vec![CHAT_JID.to_owned()])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.session.blocked_chats, std::collections::HashSet::from([chat_id]));

    tx.send(BackendEvent::Blocklist(Vec::new())).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.blocked_chats.is_empty(), "an empty server list clears the set");
}

pub(super) fn own_profile(name: &str, about: &str) -> BackendEvent {
    BackendEvent::OwnProfile(backend::OwnProfile {
        name: name.to_owned(),
        about: about.to_owned(),
        photo: None,
        jid: String::new(),
        lid: String::new(),
    })
}

/// The connect-time profile read-back populates the editor:
/// the account becomes the editor's truth and the buffers
/// take its values, so the panel opens on the account's real
/// name and About, not on the settings cache.
#[test]
pub(super) fn own_profile_read_back_populates_the_editor() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Real Name", "Real about")).unwrap();
    drain_all(&mut app, &ctx);
    let account = app.panels.my_profile.account.as_ref().expect("the account is adopted");
    assert_eq!(account.name, "Real Name");
    assert_eq!(app.panels.my_profile.name, "Real Name");
    assert_eq!(app.panels.my_profile.about, "Real about");
    assert!(!app.panels.my_profile.live_dirty());
    assert!(cmd_rx.try_recv().is_err(), "adopting a read-back sends nothing back");
}

/// A read-back landing mid-edit updates the account truth
/// but never the buffers: what the user typed stays theirs.
#[test]
pub(super) fn own_profile_read_back_does_not_clobber_a_dirty_editor() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    app.panels.my_profile.name = "Typed Name".to_owned();
    tx.send(own_profile("Changed Elsewhere", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.my_profile.name, "Typed Name", "the edit buffer is untouched");
    assert_eq!(
        app.panels.my_profile.account.as_ref().unwrap().name,
        "Changed Elsewhere",
        "the account truth still advances"
    );
    assert!(app.panels.my_profile.live_dirty(), "the buffer now differs from the account");
}

/// Opening the editor asks the backend for a fresh read-back.
#[test]
pub(super) fn open_my_profile_requests_a_fresh_read_back() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.open_my_profile();
    assert!(app.panels.my_profile_open);
    assert_eq!(cmd_rx.try_recv().unwrap(), BackendCommand::FetchOwnProfile);
}

/// A save sends exactly the changed fields, marks the save
/// in flight, and resolves when the backend's re-read lands:
/// the phase clears, the saved notice shows, and the buffers
/// adopt the re-read values.
#[test]
pub(super) fn own_profile_save_sends_changed_fields_and_resolves_on_the_read_back() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);

    app.panels.my_profile.name = "New Name".to_owned();
    app.save_my_profile_in_place();
    assert_eq!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Saving);
    assert_eq!(
        cmd_rx.try_recv().unwrap(),
        BackendCommand::UpdateOwnProfile {
            name: Some("New Name".to_owned()),
            about: None,
            photo: None,
        },
        "only the changed field is sent"
    );

    tx.send(own_profile("New Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Idle);
    assert_eq!(app.panels.my_profile.name, "New Name");
    assert_eq!(app.notice_str(), Some(crate::i18n::t("profile.my_saved").as_str()));
}

/// A profile save whose dispatch fails must
/// not strand the Saving phase: it clears only in the
/// read-back and save-failed event arms, which a
/// command that never left cannot produce.
#[test]
pub(super) fn an_own_profile_save_on_a_dead_channel_does_not_strand_saving() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    app.panels.my_profile.name = "New Name".to_owned();
    drop(cmd_rx);
    app.save_my_profile_in_place();
    assert_ne!(
        app.panels.my_profile.save_phase,
        crate::profile::SavePhase::Saving,
        "the phase must settle on a dispatch failure"
    );
}

/// At the 320x480 minimum window the profile
/// panel fits: the title and the back button stay on
/// screen, and the form's Phone section is reachable by
/// scrolling the form.
#[test]
pub(super) fn the_my_profile_panel_fits_the_minimum_window() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    let tokens = app.tokens();
    let mode = app.my_profile_mode();
    let screen = eframe::egui::Rect::from_min_size(
        eframe::egui::Pos2::ZERO,
        eframe::egui::Vec2::new(320.0, 480.0),
    );
    let mut frame = 0u32;
    let mut run = |events: Vec<eframe::egui::Event>| {
        frame += 1;
        let input = eframe::egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.05),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            eframe::egui::CentralPanel::default().show(ui, |ui| {
                crate::profile::draw_my_profile_body(
                    ui,
                    tokens,
                    &mut app.panels.my_profile,
                    mode,
                    crate::profile::MyProfileRows { username: None, phone: Some("+10000000000") },
                );
            });
        });
        out.textures_delta.clear();
        out
    };
    let mut out = run(Vec::new());
    for _ in 0..2 {
        out = run(Vec::new());
    }
    let text_rect = |out: &eframe::egui::FullOutput, needle: &str| {
        out.shapes.iter().find_map(|clipped| match &clipped.shape {
            eframe::egui::Shape::Text(t) if t.galley.job.text.contains(needle) => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
    };
    let title = text_rect(&out, "Profile").expect("the title paints");
    assert!(
        title.top() >= 0.0 && title.bottom() <= 480.0,
        "the title {title:?} escapes the 320x480 window"
    );
    let close = text_rect(&out, "\u{e5c4}").expect("the back glyph paints");
    assert!(
        close.top() >= 0.0 && close.bottom() <= 480.0,
        "the back button {close:?} escapes the 320x480 window"
    );
    run(vec![eframe::egui::Event::PointerMoved(eframe::egui::pos2(160.0, 240.0))]);
    for _ in 0..8 {
        out = run(vec![
            eframe::egui::Event::PointerMoved(eframe::egui::pos2(160.0, 240.0)),
            eframe::egui::Event::MouseWheel {
                unit: eframe::egui::MouseWheelUnit::Line,
                delta: eframe::egui::vec2(0.0, -10.0),
                phase: eframe::egui::TouchPhase::Move,
                source: eframe::egui::MouseWheelSource::Unknown,
                modifiers: eframe::egui::Modifiers::NONE,
            },
        ]);
    }
    let phone = text_rect(&out, "+10000000000").expect("the Phone row paints");
    assert!(
        phone.top() >= 0.0 && phone.bottom() <= 480.0,
        "the Phone row {phone:?} is not reachable inside the 320x480 window"
    );
}

/// A failed save reports the server's reason in the panel
/// state and reverts the buffers to the account values the
/// server kept; the reconciling re-read that follows the
/// failure changes nothing.
#[test]
pub(super) fn own_profile_save_failure_reverts_and_reports() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);

    app.panels.my_profile.name = "Rejected Name".to_owned();
    app.save_my_profile_in_place();
    tx.send(BackendEvent::OwnProfileSaveFailed {
        message: "Profile change failed: the name cannot be empty.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.my_profile.save_phase,
        crate::profile::SavePhase::Failed(
            "Profile change failed: the name cannot be empty.".to_owned()
        )
    );
    assert_eq!(app.panels.my_profile.name, "Account Name", "buffers revert to the account");

    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.my_profile.name, "Account Name");
    assert!(
        matches!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Failed(_)),
        "the failure stays visible until the next attempt"
    );
}

/// Before the device is linked there is no account to save
/// to: the editor reports the not-linked mode and a save
/// sends nothing.
#[test]
pub(super) fn own_profile_save_is_refused_until_linked() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    app.session.live.as_mut().unwrap().status = LinkStatus::WaitingQr;
    assert_eq!(app.my_profile_mode(), crate::profile::MyProfileMode::NotLinked);
    app.panels.my_profile.name = "New Name".to_owned();
    app.save_my_profile_in_place();
    assert!(cmd_rx.try_recv().is_err(), "no command leaves while unlinked");
    assert_eq!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Idle);
}

/// The blocked set no longer persists in the plaintext
/// settings document (privacy audit A6): its ids are FNV-1a
/// hashes of phone-number JIDs, and the phone-number space
/// is small enough to dictionary-reverse, so the set's home
/// is the encrypted archive store (covered by the store
/// round-trip test). The settings JSON must not carry the
/// field at all, which also scrubs the legacy copy older
/// builds wrote on the next settings save.
#[test]
pub(super) fn settings_json_never_carries_the_blocked_set() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.blocked_chats.insert(424_242);
    let json = app.settings_json();
    assert!(
        json.get("blocked_chats").is_none(),
        "the settings document must not hold the blocked set: {json}"
    );
    assert!(
        !json.to_string().contains("424242"),
        "no blocked id leaks into any other settings field"
    );
}

/// Each harness app gets a data home of its own: a
/// setting the first app persists must not seed the
/// second app, and the two homes must differ (the
/// shared home used to resolve both to the same
/// directory, so the second app could start from the
/// first app's saved settings). The homes compared are
/// the ones the harness gave each app, not the live
/// override: another fixture pinning between the build
/// and the read would make the override report its own
/// home for both.
#[test]
pub(super) fn each_harness_app_gets_its_own_data_home() {
    let (mut app, _tx, _ctx, _cmd_rx, first_guard) = live_app();
    app.settings.read_receipts = false;
    app.persist_settings();
    let (app2, _tx, _ctx, _cmd_rx, second_guard) = live_app();
    assert_ne!(
        first_guard.pinned_home(),
        second_guard.pinned_home(),
        "each harness app gets its own home"
    );
    assert!(
        app2.settings.read_receipts,
        "the second app starts from the built-in defaults, not the first app's saved setting"
    );
}

/// A chat clear removes the cleared rows' media files
/// even while another harness app pins its own home:
/// this test holds the data-dir lock from its own app
/// build to its last assertion, so the parallel app's
/// pin waits until the clear has resolved this test's
/// home. Without the lock the clear resolves the other
/// app's home and the seeded files survive.
#[test]
pub(super) fn parallel_harness_app_pinning_does_not_retarget_a_clear() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "u1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "plain",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let (download, cache) = seed_media_files(CHAT_JID, "u1");
    assert!(download.exists() && cache.exists(), "the seeded files start out present");
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_flag = std::sync::Arc::clone(&done);
    let pinner = std::thread::spawn(move || {
        while !done_flag.load(std::sync::atomic::Ordering::SeqCst) {
            let _harness = live_app();
        }
    });
    std::thread::sleep(std::time::Duration::from_secs(1));
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: true,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    drop(_data_dir_guard);
    pinner.join().expect("the pinner thread finishes");
    assert!(!download.exists(), "the download of the cleared row is removed");
    assert!(!cache.exists(), "the cached playback file of the cleared row is removed");
}

/// A home an earlier process with this pid left behind
/// does not seed the app: the harness empties the minted
/// home before the app loads, so the app starts from the
/// built-in defaults even when the earlier process saved
/// settings there. The lock is held from the counter read
/// to the app build, so no other test can advance the
/// counter between the two and the seeded path is the one
/// the harness mints.
#[test]
pub(super) fn a_home_left_by_an_earlier_process_starts_from_defaults() {
    let _data_dir_guard = backend::acquire_data_dir_lock();
    let counter = TEST_HOME_COUNTER.load(std::sync::atomic::Ordering::SeqCst);
    let stale_home = std::env::temp_dir().join(format!(
        "whatsheaven-chat-state-routing-test-home-{}-{}",
        std::process::id(),
        counter
    ));
    let _ = std::fs::remove_dir_all(&stale_home);
    std::fs::create_dir_all(&stale_home).unwrap();
    std::fs::write(stale_home.join("settings.json"), r#"{"read_receipts":false}"#).unwrap();
    let (app, _tx, _ctx, _cmd_rx, _app_guard) = live_app();
    assert!(
        app.settings.read_receipts,
        "a home left by an earlier process must not seed the settings of the app"
    );
}

/// The font-size preference persists in the settings
/// document: what the Appearance chips set is what
/// persist_settings writes, at every offered step, so a
/// restart reopens at the chosen size (the loader reads
/// the same key back, clamped to the offered range).
#[test]
pub(super) fn settings_json_carries_the_font_size_preference() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    for percent in [85_u32, 100, 115] {
        app.settings.zoom_percent = percent;
        assert_eq!(
            app.settings_json()["zoom_percent"],
            serde_json::json!(percent),
            "the {percent}% step must reach the settings document"
        );
    }
}

/// The removed Custom title bar toggle leaves no trace in
/// the settings document: its field was never persisted
/// (nothing read it back either), and the field itself is
/// gone, so no key may appear here.
#[test]
pub(super) fn settings_json_has_no_custom_title_bar_key() {
    let (app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    assert!(app.settings_json().get("custom_title_bar").is_none());
}

/// The connect-time privacy fetch reconciles the local
/// read-receipts toggle with the account's setting (audit
/// finding D3): the server value is adopted into the flag
/// that gates receipt sending and into the settings document
/// persist_settings writes, in both directions. Adopting
/// sends nothing back beyond the one-time status-audience
/// ask: a state that lands without the audience
/// keys asks for them once per session.
#[test]
pub(super) fn server_read_receipts_setting_is_adopted() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    // Set the starting flag explicitly: adoption persists,
    // and a parallel test's write must not leak into this
    // one's starting state through the settings file.
    app.settings.read_receipts = true;

    // The account has receipts off (changed on the phone):
    // the fetch adopts that.
    let mut state = std::collections::BTreeMap::new();
    state.insert("last".to_owned(), "contacts".to_owned());
    state.insert("readreceipts".to_owned(), "none".to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.settings.read_receipts, "the server value drives the toggle");
    assert_eq!(
        app.settings_json()["read_receipts"],
        serde_json::json!(false),
        "the adopted value is what persist_settings writes"
    );
    assert_eq!(app.session.privacy_state.get("last").map(String::as_str), Some("contacts"));
    // The one legitimate command: the state carried no
    // status-audience keys, so adoption asks for the
    // audience once (the ask is guarded to once per
    // session). Nothing else may be sent back.
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchStatusPrivacy) => {}
        other => panic!("the first adoption asks for the status audience once, got {other:?}"),
    }
    assert!(cmd_rx.try_recv().is_err(), "adopting a fetched state sends nothing else back");

    // And back on, the same way.
    let mut state = std::collections::BTreeMap::new();
    state.insert("readreceipts".to_owned(), "all".to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.settings.read_receipts);
    assert_eq!(app.settings_json()["read_receipts"], serde_json::json!(true));
}

/// A fetched readreceipts value the toggle cannot represent
/// (and a state that does not carry the category at all)
/// leaves the local flag alone.
#[test]
pub(super) fn unrecognized_server_read_receipts_value_is_not_adopted() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.settings.read_receipts = true;

    let mut state = std::collections::BTreeMap::new();
    state.insert("readreceipts".to_owned(), "contact_blacklist".to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.settings.read_receipts, "an unrepresentable value changes nothing");

    let mut state = std::collections::BTreeMap::new();
    state.insert("last".to_owned(), "none".to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.settings.read_receipts, "a missing category changes nothing");
}

/// The Privacy page toggle path: flipping the switch flips
/// the local gate at once and puts the matching SetPrivacy
/// command on the backend channel, so the account setting
/// follows the toggle.
#[test]
pub(super) fn read_receipts_toggle_sends_set_privacy() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();

    app.set_read_receipts(false);
    assert!(!app.settings.read_receipts, "the local gate flips at once");
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy {
            category: "readreceipts".to_owned(),
            value: "none".to_owned(),
        }),
        "turning receipts off must reach the account setting"
    );

    app.set_read_receipts(true);
    assert!(app.settings.read_receipts);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy {
            category: "readreceipts".to_owned(),
            value: "all".to_owned(),
        }),
        "turning receipts on must reach the account setting"
    );
}

/// The categories the Privacy page has no row for still
/// survive into app state: the fetched
/// map is stored whole, so the account's call-add, messages
/// and defense-mode settings are there for anything that
/// needs the account's actual state.
#[test]
pub(super) fn rowless_privacy_categories_survive_into_app_state() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let mut state = std::collections::BTreeMap::new();
    state.insert("calladd".to_owned(), "known".to_owned());
    state.insert("messages".to_owned(), "contacts".to_owned());
    state.insert("defense".to_owned(), "on_standard".to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.session.privacy_state.get("calladd").map(String::as_str), Some("known"));
    assert_eq!(app.session.privacy_state.get("messages").map(String::as_str), Some("contacts"));
    assert_eq!(app.session.privacy_state.get("defense").map(String::as_str), Some("on_standard"));
}

/// The server-pushed account default timer is adopted into
/// the local control and persisted, the
/// same server-wins rule as read receipts, and adopting it
/// sends nothing back.
#[test]
pub(super) fn server_default_timer_is_adopted() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.settings.default_ephemeral_secs = 0;
    tx.send(BackendEvent::DefaultDisappearingTimerChanged { duration_secs: 86_400 }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.settings.default_ephemeral_secs, 86_400);
    assert_eq!(
        app.settings_json()["default_ephemeral_secs"],
        serde_json::json!(86_400),
        "the adopted value is what persist_settings writes"
    );
    assert!(cmd_rx.try_recv().is_err(), "adopting a pushed value sends nothing back");
}

/// Setting a category away from `contact_blacklist` asks
/// first (audit finding D7): the value names an exception
/// list configured on the phone, and replacing it discards
/// the association with that list, which this client cannot
/// restore. The confirmation names the picked audience, and
/// confirming sends exactly that pick. Any other current
/// value sets at once, without asking.
#[test]
pub(super) fn leaving_contact_blacklist_asks_first() {
    let (mut app, _tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.privacy_state.insert("last".to_owned(), "contact_blacklist".to_owned());
    app.request_set_privacy("last", "none", "Last seen");
    assert!(
        matches!(
            app.shell.ui_confirm,
            Some(crate::state::UiConfirm::ReplaceExceptionList { target: Some(ref v), .. }) if v == "none"
        ),
        "leaving the exception list parks a confirmation naming the pick"
    );
    assert!(cmd_rx.try_recv().is_err(), "nothing is sent before the user confirms");
    app.execute_ui_confirm(&ctx);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy { category: "last".to_owned(), value: "none".to_owned() }),
        "confirming sends the picked audience"
    );

    app.session.privacy_state.insert("last".to_owned(), "contacts".to_owned());
    app.request_set_privacy("last", "none", "Last seen");
    assert!(app.shell.ui_confirm.is_none(), "an ordinary value sets without asking");
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy { category: "last".to_owned(), value: "none".to_owned() })
    );
}

/// The Online row's cycle is exactly the set the category
/// accepts: `all` and `match_last_seen`, wrapping. The values
/// `contacts` and `none` are not in the set, and the sibling
/// rows keep their own set.
#[test]
pub(super) fn online_cycle_visits_exactly_its_valid_set_and_wraps() {
    assert_eq!(privacy_audiences("online"), ["all", "match_last_seen"]);
    assert_eq!(next_privacy_audience("online", "all"), Some("match_last_seen"));
    assert_eq!(next_privacy_audience("online", "match_last_seen"), Some("all"));

    for category in ["last", "profile", "status", "groupadd"] {
        assert_eq!(privacy_audiences(category), ["all", "contacts", "none"], "{category}");
        assert_eq!(next_privacy_audience(category, "all"), Some("contacts"));
        assert_eq!(next_privacy_audience(category, "contacts"), Some("none"));
        assert_eq!(next_privacy_audience(category, "none"), Some("all"));
    }

    // `contact_blacklist` is a real fetched value for the
    // four list categories, but it is never a cycle stop:
    // sending it bare would discard the exception list it
    // names.
    for category in ["online", "last", "profile", "status", "groupadd"] {
        assert!(
            !privacy_audiences(category).contains(&"contact_blacklist"),
            "{category} must not offer contact_blacklist"
        );
    }
    // Categories the page does not show have no cycle.
    assert_eq!(next_privacy_audience("readreceipts", "all"), None);
}

/// A fetched value the page cannot represent is shown as
/// itself and never silently presented as a neighbor, and
/// cycling away from it lands somewhere valid and predictable:
/// an exception list advances past "contacts", anything else
/// unknown restarts the cycle at its first audience.
#[test]
pub(super) fn unrecognized_privacy_value_is_not_coerced() {
    assert_eq!(privacy_value_label("all"), "Everyone");
    assert_eq!(privacy_value_label("contacts"), "My contacts");
    assert_eq!(privacy_value_label("none"), "Nobody");
    assert_eq!(privacy_value_label("match_last_seen"), "Same as last seen");
    assert_eq!(privacy_value_label("contact_blacklist"), "My contacts except…");
    // "known" is a real audience for the Call adds row
    // and labels as such; genuinely unknown
    // spellings display verbatim: the page does not pretend
    // they are an audience it knows.
    assert_eq!(privacy_value_label("known"), "Known contacts");
    assert_eq!(privacy_value_label("some_future_value"), "some_future_value");

    assert_eq!(next_privacy_audience("last", "contact_blacklist"), Some("none"));
    assert_eq!(next_privacy_audience("profile", "contact_blacklist"), Some("none"));
    assert_eq!(next_privacy_audience("online", "some_future_value"), Some("all"));
    assert_eq!(next_privacy_audience("last", "some_future_value"), Some("all"));
}

/// The Privacy page's Online row: cycling sends SetPrivacy
/// with the server's exact spelling for "same as last seen".
#[test]
pub(super) fn cycling_online_sends_match_last_seen_with_exact_spelling() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.privacy_state.insert("online".to_owned(), "all".to_owned());

    app.cycle_privacy("online");
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy {
            category: "online".to_owned(),
            value: "match_last_seen".to_owned(),
        }),
        "cycling Online from Everyone must offer same-as-last-seen"
    );
    // The displayed value does not move on its own: only the
    // backend's answering PrivacyState moves it.
    assert_eq!(app.session.privacy_state.get("online").map(String::as_str), Some("all"));

    app.session.privacy_state.insert("online".to_owned(), "match_last_seen".to_owned());
    app.cycle_privacy("online");
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPrivacy { category: "online".to_owned(), value: "all".to_owned() }),
        "the cycle wraps back to Everyone"
    );
}

/// A pin change the server reports (another device, or a
/// full sync) adopts unconditionally, even over a local
/// optimistic toggle: the server value is the truth the
/// local mirror reconciles to.
#[test]
pub(super) fn server_pin_changed_overrides_local_state() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_pinned(&app), "a server pin lands in the mirror");
    assert!(archived_pinned(&app), "and in the archive");

    // The user unpins here (optimistic local flip plus the
    // backend command), then the server re-asserts the pin,
    // as it would if that command failed or another device
    // pinned again: the server value wins.
    app.apply_chat_action(chat_id, false, false, false);
    assert!(!chat_pinned(&app));
    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_pinned(&app), "the server value overrides the local toggle");
    assert!(archived_pinned(&app));

    // And an unpin from another device unpins here too.
    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: false }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!chat_pinned(&app), "a server unpin lands in the mirror");
    assert!(!archived_pinned(&app), "and in the archive");
}

/// An archive change the server reports adopts
/// unconditionally, in both directions, exactly like pin.
#[test]
pub(super) fn server_archive_changed_overrides_local_state() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);

    tx.send(BackendEvent::ArchiveChanged { chat_jid: CHAT_JID.to_owned(), archived: true })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_archived(&app), "a server archive lands in the mirror");
    assert!(archived_archived(&app), "and in the archive");

    // The user unarchives here, then the server re-asserts
    // the archive: the server value wins.
    app.apply_chat_action(chat_id, false, false, false);
    assert!(!chat_archived(&app));
    tx.send(BackendEvent::ArchiveChanged { chat_jid: CHAT_JID.to_owned(), archived: true })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_archived(&app), "the server value overrides the local toggle");
    assert!(archived_archived(&app));

    // And an unarchive from another device restores the
    // chat to the main list here too.
    tx.send(BackendEvent::ArchiveChanged { chat_jid: CHAT_JID.to_owned(), archived: false })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!chat_archived(&app), "a server unarchive lands in the mirror");
    assert!(!archived_archived(&app), "and in the archive");
}

/// The counterpart rule for pin and archive: an arrival
/// upsert knows nothing about either, so it must not unpin
/// or unarchive a chat the mirror knows is pinned and
/// archived (the merge protection).
#[test]
pub(super) fn arrival_upsert_keeps_the_known_pin_and_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);

    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true }).unwrap();
    tx.send(BackendEvent::ArchiveChanged { chat_jid: CHAT_JID.to_owned(), archived: true })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_pinned(&app) && chat_archived(&app));

    tx.send(arrival_upsert()).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_pinned(&app), "an arrival upsert must not unpin");
    assert!(chat_archived(&app), "an arrival upsert must not unarchive");
    assert!(archived_pinned(&app), "nor rewrite the archive row as unpinned");
    assert!(archived_archived(&app), "nor rewrite the archive row as unarchived");
}

const OTHER_JID: &str = "6281987654321@s.whatsapp.net";

/// An arrival-style chat upsert for an arbitrary JID, the
/// `arrival_upsert` shape with a different identity.
pub(super) fn arrival_upsert_jid(jid: &str) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: jid.to_owned(),
        title: "Other".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    })
}

pub(super) fn chat_unread(app: &App) -> u32 {
    app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).expect("chat exists").unread
}

pub(super) fn mirror_starred(app: &App, chat_id: u64, msg_id: u64) -> bool {
    app.session
        .live
        .as_ref()
        .unwrap()
        .messages
        .get(&chat_id)
        .and_then(|msgs| msgs.iter().find(|(_, m)| m.id == msg_id))
        .expect("message exists")
        .1
        .starred
}

pub(super) fn archived_flags(app: &App, protocol_id: &str) -> i64 {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store
        .messages(CHAT_JID)
        .unwrap()
        .into_iter()
        .find(|(m, _)| m.id == protocol_id)
        .expect("the message reached the archive")
        .1
}

pub(super) fn mirror_bodies(app: &App, chat_id: u64) -> Vec<String> {
    app.session
        .live
        .as_ref()
        .unwrap()
        .messages
        .get(&chat_id)
        .map(|msgs| msgs.iter().map(|(_, m)| m.body.clone()).collect())
        .unwrap_or_default()
}

pub(super) fn archived_bodies(app: &App) -> Vec<String> {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store.messages(CHAT_JID).unwrap().into_iter().map(|(m, _)| m.body).collect()
}

/// A star change the server reports (another device, or a
/// full sync) adopts unconditionally in both directions:
/// the session mirror flips and the archive flags follow,
/// and the adoption sends no command back (the change is
/// already on the server).
#[test]
pub(super) fn server_star_changed_overrides_local_state() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "s1");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "star me",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!mirror_starred(&app, chat_id, mid));
    assert_eq!(archived_flags(&app, "s1"), 0);

    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(mirror_starred(&app, chat_id, mid), "a server star lands in the mirror");
    assert_eq!(archived_flags(&app, "s1"), store::FLAG_STARRED, "and in the archive flags");
    assert!(cmd_rx.try_recv().is_err(), "adopting a server star sends nothing back");

    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!mirror_starred(&app, chat_id, mid), "a server unstar lands in the mirror");
    assert_eq!(archived_flags(&app, "s1"), 0, "and the archive flags clear");
}

/// The counterpart rule for star: an arrival upsert reports
/// `starred: false` without knowing better, so it must not
/// unstar a message the session flag map knows is starred
/// (the upsert resolves its flags from that map).
#[test]
pub(super) fn arrival_upsert_keeps_the_known_star() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "s1");
    let upsert = || {
        BackendEvent::MessageUpsert(LiveMessage::text(
            "s1",
            CHAT_JID,
            Some("Sender".to_owned()),
            "star me",
            BASE_TS,
            false,
        ))
    };
    tx.send(upsert()).unwrap();
    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(mirror_starred(&app, chat_id, mid));

    tx.send(upsert()).unwrap();
    drain_all(&mut app, &ctx);
    assert!(mirror_starred(&app, chat_id, mid), "an arrival upsert must not unstar");
    assert_eq!(archived_flags(&app, "s1"), store::FLAG_STARRED);
}

/// A chat read on another device adopts as read here: the
/// badge clears in the mirror and the archive, the pending
/// receipt queue is dropped rather than flushed, and no
/// MarkAsRead command ever goes out for it (the other
/// device already sent the receipts).
#[test]
pub(super) fn server_chat_read_changed_clears_unread_without_sending_receipts() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::len),
        Some(2),
        "both receipts are pending locally"
    );

    tx.send(BackendEvent::ChatReadChanged {
        chat_jid: CHAT_JID.to_owned(),
        read: true,
        unread_count: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "the remote read clears the badge");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");
    assert!(
        !app.session.unread_live.contains_key(&chat_id),
        "the pending receipts are dropped, not kept for a later flush"
    );
    assert!(cmd_rx.try_recv().is_err(), "adopting a remote read sends nothing back");

    // Even a genuine local read action afterwards finds
    // nothing to mark: the receipts are gone for good.
    app.chatlist.selected_chat = chat_id;
    app.note_read_engagement();
    assert!(cmd_rx.try_recv().is_err(), "no receipts go out after the remote read");
}

/// A chat marked unread on another device adopts the
/// reported count (floored at one: the chat IS unread, so a
/// zero badge would hide the asserted state), in the mirror
/// and the archive.
#[test]
pub(super) fn server_chat_read_changed_marks_unread_with_the_reported_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);

    tx.send(BackendEvent::ChatReadChanged {
        chat_jid: CHAT_JID.to_owned(),
        read: false,
        unread_count: 3,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3, "the reported count lands in the mirror");
    assert_eq!(store_row(&app).unread, 3, "and in the archive");

    tx.send(BackendEvent::ChatReadChanged {
        chat_jid: CHAT_JID.to_owned(),
        read: false,
        unread_count: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "a count of zero still shows the chat as unread");
    assert_eq!(store_row(&app).unread, 1);
}

/// A chat read on another device also reports as a self
/// receipt naming the messages it covered (the live
/// counterpart of the app-state path above, and the only
/// signal an ordinary read on the phone or WhatsApp Web
/// sends): the badge clears in the mirror and the
/// archive, the pending receipt queue drains, and no
/// command ever goes out for it.
#[test]
pub(super) fn self_read_receipt_clears_unread_without_sending_receipts() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::len),
        Some(2),
        "both receipts are pending locally"
    );

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r1".to_owned(), "r2".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 120,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "the self receipt clears the badge");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");
    assert!(
        !app.session.unread_live.contains_key(&chat_id),
        "the pending receipts are dropped, not kept for a later flush"
    );
    assert!(cmd_rx.try_recv().is_err(), "adopting a remote read sends nothing back");

    // A genuine local read action afterwards finds
    // nothing left to mark.
    app.chatlist.selected_chat = chat_id;
    app.note_read_engagement();
    assert!(cmd_rx.try_recv().is_err(), "no receipts go out after the remote read");
}

/// A redelivered self receipt (offline receipts are
/// replayed on reconnect) must not subtract the same
/// messages twice: after the first delivery clears the
/// badge, a new unread arrives, and replaying the old
/// receipt leaves the new unread's badge and queue slot
/// untouched.
#[test]
pub(super) fn self_read_receipt_replay_does_not_steal_a_newer_badge() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let receipt = || BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r1".to_owned(), "r2".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 120,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    };
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");
    tx.send(receipt()).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "the first delivery clears the badge");

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "r3",
        CHAT_JID,
        Some("Sender".to_owned()),
        "unread",
        BASE_TS + 180,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "a new arrival raises the badge again");

    tx.send(receipt()).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "the replay subtracts nothing twice");
    assert_eq!(store_row(&app).unread, 1, "and the archive row keeps the true count");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::as_slice),
        Some(&["r3".to_owned()][..]),
        "the newer message stays queued for its own read"
    );
}

/// A self receipt covers the read up to its newest named
/// message: a message that arrived after that read is a
/// new unread and keeps its badge and its queue slot.
#[test]
pub(super) fn self_read_receipt_keeps_unread_that_arrived_after_the_read() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r1".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 90,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "only the covered message clears");
    assert_eq!(store_row(&app).unread, 1, "and the archive row follows");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::as_slice),
        Some(&["r2".to_owned()][..]),
        "the later arrival stays queued for its own read"
    );
}

/// WhatsApp reads are a prefix: a self receipt naming
/// only the newest unread message still adopts the
/// earlier ones it was read together with.
#[test]
pub(super) fn self_read_receipt_adopts_the_prefix_up_to_the_newest_named() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60), ("r3", BASE_TS + 120)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3, "three arrivals raise the badge");

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r3".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 180,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "the whole prefix clears");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");
    assert!(
        !app.session.unread_live.contains_key(&chat_id),
        "the whole queue was read on the other device"
    );
}

/// The badge can stand with an empty receipt queue (it
/// was seeded before this session and restored from the
/// archive): a self receipt naming those mirrored
/// messages still clears it, because the adoption counts
/// named messages, not just queued ones.
#[test]
pub(super) fn self_read_receipt_clears_a_seeded_badge_with_an_empty_queue() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");
    // Stage the post-restart shape directly: the badge
    // stands, this session's queue is gone.
    app.session.unread_live.remove(&chat_id);

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r1".to_owned(), "r2".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 120,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "the seeded badge clears by name");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");
}

/// A chat never opened this session holds its unread
/// messages only in the archive: the adoption resolves
/// the named messages there and still clears the badge.
#[test]
pub(super) fn self_read_receipt_resolves_against_the_archive_when_unmirrored() {
    // A JID of this test's own: the harness archive file
    // is shared across the suite's runs in one process.
    const SEED_JID: &str = "556@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(SEED_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(SEED_JID);
    for (pid, ts) in [("s1", BASE_TS), ("s2", BASE_TS + 60)] {
        let msg = LiveMessage::text(pid, SEED_JID, Some("Sender".to_owned()), "seeded", ts, false);
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.upsert_message(&msg, 0).unwrap();
    }
    // The badge stands at two in the mirror and the
    // archive, with no mirrored rows and no queue.
    if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
        chat.unread = 2;
    }
    app.persist_chat_row(chat_id);
    if let Some(session) = app.session.live.as_mut() {
        session.messages.remove(&chat_id);
    }

    tx.send(BackendEvent::Receipt {
        chat_jid: SEED_JID.to_owned(),
        message_ids: vec!["s1".to_owned(), "s2".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 120,
        actor: Some(backend::fake::FAKE_OWN_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.unread, 0, "the archive-resolved read clears the badge");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let row = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == SEED_JID)
        .expect("the chat reached the archive");
    assert_eq!(row.unread, 0, "and the archive row follows");
}

/// A partner's read receipt reports on my outgoing
/// messages; it is not a read of the chat by me and must
/// never move the unread badge, even when it names
/// incoming messages.
#[test]
pub(super) fn partner_read_receipt_does_not_clear_unread() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, ts) in [("r1", BASE_TS), ("r2", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "two arrivals raise the badge");

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["r1".to_owned(), "r2".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 120,
        actor: Some(CHAT_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "a partner receipt leaves the badge alone");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::len),
        Some(2),
        "and the queue stays pending"
    );
}

/// An upsert that reports a real count (the fake's initial
/// chat list is the informed form) is adopted as reported,
/// in the mirror and the archive, even over a known count:
/// adoption is not a max rule. Only a reported 0 is treated
/// as "not carried" (see the next test).
#[test]
pub(super) fn informed_upsert_adopts_the_reported_unread_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(counted_upsert(4)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "the reported count lands in the mirror");
    assert_eq!(store_row(&app).unread, 4, "and in the archive");

    tx.send(counted_upsert(2)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "a later informed count replaces the known one");
    assert_eq!(store_row(&app).unread, 2);
}

/// The real backend pairs every incoming message with an
/// arrival chat upsert that reports unread 0 (the wire
/// carries no count there). Those upserts must not reset
/// the badge: a burst accumulates the full count on top of
/// the count the chat already had, in the mirror and in the
/// archive row, and a ChatReadChanged afterwards still
/// overrides the accumulated count outright, in both
/// directions.
#[test]
pub(super) fn arrival_upserts_do_not_reset_the_unread_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    // Initial load: an informed upsert reports 2 unread.
    tx.send(counted_upsert(2)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2);
    assert_eq!(store_row(&app).unread, 2);

    // Three arrivals, each preceded by its arrival upsert,
    // exactly the real backend's pairing.
    for (pid, ts) in [("b1", BASE_TS), ("b2", BASE_TS + 60), ("b3", BASE_TS + 120)] {
        tx.send(arrival_upsert()).unwrap();
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "burst",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 5, "the burst accumulates on top of the known count");
    assert_eq!(store_row(&app).unread, 5, "the archive row carries the same count");

    // The authoritative read path still wins outright.
    tx.send(BackendEvent::ChatReadChanged {
        chat_jid: CHAT_JID.to_owned(),
        read: true,
        unread_count: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "a remote read clears the accumulated badge");
    assert_eq!(store_row(&app).unread, 0);

    tx.send(BackendEvent::ChatReadChanged {
        chat_jid: CHAT_JID.to_owned(),
        read: false,
        unread_count: 3,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3, "a remote mark-unread sets its count");
    assert_eq!(store_row(&app).unread, 3);
}

/// The first-link double count: a history
/// payload seeds the badge from its own unread count and
/// then delivers the very messages that count describes.
/// The badge must end at the seed, not the seed plus the
/// messages, in the mirror and the archive; the messages
/// still queue for receipts, and a later live arrival still
/// increments on top of the seed.
#[test]
pub(super) fn history_seed_and_its_messages_count_unread_once() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let history_upsert = |unread: u32| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: "hello".to_owned(),
            preview_sender: None,
            timestamp: BASE_TS,
            unread,
            unread_reported: true,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: true,
        })
    };
    let history_msg = |pid: &str, ts: i64| {
        let mut msg =
            LiveMessage::text(pid, CHAT_JID, Some("Sender".to_owned()), "old unread", ts, false);
        msg.from_history = true;
        BackendEvent::MessageUpsert(msg)
    };
    tx.send(history_upsert(2)).unwrap();
    tx.send(history_msg("h1", BASE_TS)).unwrap();
    tx.send(history_msg("h2", BASE_TS + 60)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "the seed is the count, not the seed plus its messages");
    assert_eq!(store_row(&app).unread, 2, "the archive row carries the seed, not double");
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::len),
        Some(2),
        "the history messages still queue for receipts"
    );

    // A live arrival after the payload increments normally.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "live1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "fresh",
        BASE_TS + 120,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3, "a live arrival increments on top of the seed");
    assert_eq!(store_row(&app).unread, 3);
}

/// The unread merge is two-way for
/// history upserts only. A chat read on the phone while
/// this client was closed arrives at the next link as a
/// history upsert carrying an authoritative 0, and that 0
/// must clear a mirrored nonzero count; an arrival
/// upsert's uninformed 0 must still never clear one; and
/// a history nonzero is adopted outright, not maxed.
#[test]
pub(super) fn history_unread_zero_clears_a_mirrored_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    // The mirror holds a nonzero count, as seeded from
    // the archive at startup.
    tx.send(counted_upsert(4)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4);
    assert_eq!(store_row(&app).unread, 4);

    // The authoritative history 0 clears it, in the
    // mirror and the archive.
    tx.send(history_upsert(0)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0, "a history 0 clears the mirrored count");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");

    // A known count again, then an arrival upsert's
    // uninformed 0: the protection still holds.
    tx.send(counted_upsert(3)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3);
    tx.send(arrival_upsert()).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 3, "an arrival 0 does not clear a known count");
    assert_eq!(store_row(&app).unread, 3);

    // A history nonzero is adopted outright: 1 replaces
    // the known 3, so adoption is not a max rule.
    tx.send(history_upsert(1)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "a history count replaces the known one");
    assert_eq!(store_row(&app).unread, 1);
}

/// A history 0
/// clears a mirrored count only when the payload actually
/// carried a count and the upsert is not older than the
/// chat's known activity stamp. A conversation that
/// omitted its count (an on-demand page) reports 0
/// without knowing it and must not clear; an older
/// snapshot must not clear either, because the archive
/// keeps its newer row and the count would return at
/// the next restart.
#[test]
pub(super) fn history_unread_zero_needs_a_carried_fresh_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(counted_upsert(4)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4);
    assert_eq!(store_row(&app).unread, 4);

    // The payload omitted the count: its 0 is
    // uninformed, so the protection holds.
    tx.send(history_upsert_varied(0, BASE_TS, false)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "an omitted history count does not clear");
    assert_eq!(store_row(&app).unread, 4);

    // A carried 0 on an older snapshot: the mirror must
    // not clear alone, or the archive's newer row would
    // resurrect the count at the next restart.
    tx.send(history_upsert_varied(0, BASE_TS - 100, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "a stale history 0 does not clear the mirror");
    assert_eq!(store_row(&app).unread, 4, "and the archive row agrees");

    // The stale upsert must not drag the chat's activity
    // stamp down with it: a second carried 0 stamped
    // between the stale snapshot and the known stamp is
    // still stale against the archive, so it must not
    // clear either. (With a regressing stamp this leg
    // cleared the mirror alone and the count returned
    // at restart.)
    tx.send(history_upsert_varied(0, BASE_TS - 50, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "a between-stamps history 0 does not clear the mirror");
    assert_eq!(store_row(&app).unread, 4, "and the archive row still agrees");

    // Filing an older history message must not drag
    // the stamp down either: the same between-stamps
    // carried 0 after it still does not clear.
    let chat_id = jid_id(CHAT_JID);
    let mut old_msg = LiveMessage::text(
        "old1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "old unread",
        BASE_TS - 80,
        false,
    );
    old_msg.from_history = true;
    tx.send(BackendEvent::MessageUpsert(old_msg)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.unread_live.get(&chat_id).map(Vec::len),
        Some(1),
        "the older message filed (and queued for receipts)"
    );
    assert_eq!(chat_unread(&app), 4, "the seed-covered message does not move the count");
    tx.send(history_upsert_varied(0, BASE_TS - 50, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "the stamp did not regress with the old message");
    assert_eq!(store_row(&app).unread, 4);

    // A carried 0 at the known stamp still clears, in
    // both layers: the guards do not wedge the chat.
    tx.send(history_upsert(0)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 0);
    assert_eq!(store_row(&app).unread, 0);
}

/// the nonzero leg of the freshness
/// rule: a stale history upsert carrying a nonzero
/// count must not replace the known count in the
/// mirror. The archive's gate rejects the stale row,
/// so a mirror that took the count would split the
/// layers, and the next live arrival, whose archive
/// write is stamped with the chat's current activity
/// stamp, would cement the stale count into the
/// archive.
#[test]
pub(super) fn stale_history_count_does_not_replace_a_known_one() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(counted_upsert(4)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4);
    assert_eq!(store_row(&app).unread, 4);

    // A stale snapshot's carried 3 is not adopted.
    tx.send(history_upsert_varied(3, BASE_TS - 100, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "a stale carried count does not replace the known one");
    assert_eq!(store_row(&app).unread, 4);

    // A live arrival increments the known count, and
    // its archive write carries the true count, not
    // the stale one.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "live1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "fresh",
        BASE_TS + 60,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 5, "the arrival increments the known count");
    assert_eq!(store_row(&app).unread, 5, "and the archive never saw the stale count");

    // A fresh carried count still replaces outright.
    tx.send(history_upsert_varied(2, BASE_TS + 120, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "a fresh carried count replaces the known one");
    assert_eq!(store_row(&app).unread, 2);
}

/// The preview names the chat's newest activity, in the
/// mirror and the archive alike: a genuinely new but
/// older message filing late (a replayed history chunk,
/// an on-demand page) must not move it, and neither may
/// a stale chat upsert. The archive's write adopts a
/// preview only from a row at least as new as the stored
/// one, but the write-through that follows a message is
/// stamped with the chat's current activity stamp, so a
/// mirror that took the old preview would cement it
/// into the archive past that gate.
#[test]
pub(super) fn stale_activity_does_not_move_the_chat_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let preview_of = |app: &App| {
        app.chatlist
            .chats
            .iter()
            .find(|c| c.id == jid_id(CHAT_JID))
            .expect("chat exists")
            .preview
            .clone()
    };
    let upsert_with_preview = |preview: &str, timestamp: i64| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: preview.to_owned(),
            preview_sender: None,
            timestamp,
            unread: 0,
            unread_reported: true,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: true,
        })
    };

    // The newest message sets the preview in both layers.
    tx.send(counted_upsert(0)).unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "m1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "the latest",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "the latest");
    assert_eq!(store_row(&app).preview, "the latest");

    // An older message filing late moves neither layer,
    // even though it is genuinely new to this client.
    let mut old_msg = LiveMessage::text(
        "old1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "an old one",
        BASE_TS - 80,
        false,
    );
    old_msg.from_history = true;
    tx.send(BackendEvent::MessageUpsert(old_msg)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "the latest", "a stale message keeps the mirror preview");
    assert_eq!(store_row(&app).preview, "the latest", "and the archive preview");

    // A stale chat upsert's preview is not adopted either.
    tx.send(upsert_with_preview("a stale preview", BASE_TS - 100)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "the latest", "a stale upsert keeps the mirror preview");
    assert_eq!(store_row(&app).preview, "the latest", "and the archive preview");

    // Fresher activity still moves the preview, by
    // message and by chat upsert alike: the guards do
    // not wedge the row.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "m2",
        CHAT_JID,
        Some("Sender".to_owned()),
        "a newer one",
        BASE_TS + 60,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "a newer one");
    assert_eq!(store_row(&app).preview, "a newer one");
    tx.send(upsert_with_preview("from a fresh upsert", BASE_TS + 120)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "from a fresh upsert");
    assert_eq!(store_row(&app).preview, "from a fresh upsert");
}

/// The batched form of the same rule: a history burst
/// applies several upserts of one chat in a single batch,
/// and the batch flush collapses the queued rows to the
/// last one per chat. When that last row is a stale
/// upsert, its own preview must not reach the archive:
/// the flush resolves the preview from the mirror (as it
/// already does the title) and stamps the row with the
/// chat's current activity stamp, so the archive ends
/// with the preview the mirror shows, in both orders.
#[test]
pub(super) fn batched_stale_upsert_does_not_split_the_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let preview_of = |app: &App| {
        app.chatlist
            .chats
            .iter()
            .find(|c| c.id == jid_id(CHAT_JID))
            .expect("chat exists")
            .preview
            .clone()
    };
    let upsert_with_preview = |preview: &str, timestamp: i64| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: preview.to_owned(),
            preview_sender: None,
            timestamp,
            unread: 0,
            unread_reported: true,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: true,
        })
    };

    tx.send(upsert_with_preview("P1000", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "P1000");
    assert_eq!(store_row(&app).preview, "P1000");

    // One batch: a fresh upsert, then a stale one whose
    // stamp still clears the archive's older row. The
    // collapse keeps the stale row; the archive must
    // still end with the fresh preview.
    tx.send(upsert_with_preview("P1100", BASE_TS + 100)).unwrap();
    tx.send(upsert_with_preview("P1050", BASE_TS + 50)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "P1100");
    assert_eq!(
        store_row(&app).preview,
        "P1100",
        "the stale queued row does not cement its preview"
    );

    // One batch: a fresh upsert, then a stale one the
    // archive's stamp gate would reject outright. The
    // fresh preview must still reach the archive.
    tx.send(upsert_with_preview("P1200", BASE_TS + 200)).unwrap();
    tx.send(upsert_with_preview("P900", BASE_TS - 100)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "P1200");
    assert_eq!(
        store_row(&app).preview,
        "P1200",
        "the fresh preview is not lost with its collapsed row"
    );
}

/// The direct-write form of the same rule: the stored
/// row's stamp can lag the session's whenever the
/// mirror preview moved ahead of the stored row, so a
/// stale chat upsert can pass the archive's stamp gate
/// on its own stamp. The protection therefore lives in
/// the merged row itself, before the direct store
/// write: the archive must keep the sent message's
/// preview, not the stale upsert's. (The send below
/// persists its own chat row, so the stored row here
/// carries the sent preview at the session stamp; the
/// merged-row protection is what guarantees the same
/// outcome for any stored row that does lag.)
#[test]
pub(super) fn stale_upsert_cannot_regress_the_archive_preview_behind_a_send() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let preview_of = |app: &App| {
        app.chatlist
            .chats
            .iter()
            .find(|c| c.id == jid_id(CHAT_JID))
            .expect("chat exists")
            .preview
            .clone()
    };
    let upsert = |preview: &str, timestamp: i64| LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: preview.to_owned(),
        preview_sender: None,
        timestamp,
        unread: 0,
        unread_reported: true,
        archived: false,
        locked: false,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: true,
    };

    tx.send(BackendEvent::ChatUpsert(upsert("P0", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "P0");
    assert_eq!(store_row(&app).preview, "P0");

    // The user sends a message: the mirror preview and
    // the activity stamp move, and the send persists
    // its chat row, so the archive carries both.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "out1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "the sent text",
        BASE_TS + 200,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "the sent text");
    assert_eq!(
        store_row(&app).preview,
        "the sent text",
        "an outgoing message persists the chat row"
    );

    // A stale upsert, stamped behind the session stamp,
    // applied outside a batch so its merged row is
    // written directly: neither layer may take its
    // preview.
    app.apply_chat_upsert(&upsert("P1", BASE_TS + 100));
    assert_eq!(preview_of(&app), "the sent text", "the mirror keeps the sent preview");
    assert_eq!(
        store_row(&app).preview,
        "the sent text",
        "and the direct write cannot regress the archive"
    );

    // A fresh upsert still lands in both layers.
    tx.send(BackendEvent::ChatUpsert(upsert("P3", BASE_TS + 300))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(preview_of(&app), "P3");
    assert_eq!(store_row(&app).preview, "P3");
}

/// A chat deleted in the same batch as a queued upsert
/// stays deleted: the delete applies at once (its archive
/// write included), so the batch flush must not write the
/// queued row back into the archive behind it. A chat
/// re-created by an upsert after the delete in the same
/// batch is a different story and must land normally.
#[test]
pub(super) fn batched_delete_is_not_undone_by_a_queued_upsert() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let archived = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.chats().unwrap().iter().any(|c| c.jid == CHAT_JID)
    };
    tx.send(counted_upsert(4)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id));
    assert!(archived(&app));

    // One batch: an upsert (queued for the flush), then
    // the delete. The flush runs after both.
    tx.send(counted_upsert(4)).unwrap();
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.chatlist.chats.iter().all(|c| c.id != chat_id), "the chat leaves the list");
    assert!(!archived(&app), "and the queued upsert does not resurrect its archive row");

    // Delete first, then an upsert, in one batch: the
    // chat is re-created and lands in both layers.
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    tx.send(counted_upsert(2)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "the re-created chat is listed");
    assert!(archived(&app), "and archived");
    assert_eq!(chat_unread(&app), 2);
    assert_eq!(store_row(&app).unread, 2);
}

/// The message-side sibling of the queued-upsert
/// guard: a message filed in the same batch as the
/// chat's deletion sits in the flush's message queue,
/// and the flush inserts by JID with no chat-row
/// check, so without a purge at the deletion the row
/// would be archived after its chat was deleted.
#[test]
pub(super) fn batched_delete_is_not_undone_by_a_queued_message() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let stored = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap().len()
    };
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "d1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "doomed",
        BASE_TS,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 0, "the queued message is not archived after the delete");
}

/// The same-batch rule for the other two removals: a
/// message queued in the batch a clear or a
/// delete-for-me lands in does not come back at the
/// flush.
#[test]
pub(super) fn batched_removals_are_not_undone_by_queued_messages() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let stored = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap().len()
    };
    let filed = |pid: &str| {
        BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "doomed",
            BASE_TS,
            false,
        ))
    };
    tx.send(filed("c1")).unwrap();
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: true,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 0, "the clear takes the queued message too");
    assert!(
        app.chatlist.chats.iter().any(|c| c.id == jid_id(CHAT_JID)),
        "the chat itself stays after a clear"
    );

    tx.send(filed("x1")).unwrap();
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "x1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 0, "the delete-for-me takes the queued message too");
}

/// A chat action taken while the batch flush is
/// deferred writes the mirror and the archive at
/// once; the resumed flush resolves the flag fields
/// from the mirror, so it cannot revert the action
/// from its queued snapshot.
#[test]
pub(super) fn a_flag_change_during_a_deferred_flush_survives_it() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    // A queued upsert whose snapshot predates the
    // action, with the flush deferred at the step
    // that would write it.
    app.session.event_batch.chat_upserts.push(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS + 10,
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
    });
    app.session.event_batch.flush_step = FlushStep::ChatUpserts;
    app.session.event_batch.flush_pending = true;
    // The user archives the chat.
    app.apply_chat_action(chat_id, true, false, false);
    assert!(store_row(&app).archived, "the action wrote the archive directly");
    app.finish_event_batch();
    assert!(store_row(&app).archived, "the resumed flush keeps the archive flag");
}

/// A read-state change made while a chat upsert sits
/// queued behind a deferred flush survives the resumed
/// flush: the flush resolves the unread count from the
/// mirror like every other chat field, instead of
/// writing the queued snapshot's frozen count over the
/// direct archive write the action already made.
#[test]
pub(super) fn a_mark_unread_during_a_deferred_flush_survives_it() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.session.event_batch.chat_upserts.push(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS + 10,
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
    });
    app.session.event_batch.flush_step = FlushStep::ChatUpserts;
    app.session.event_batch.flush_pending = true;
    // The user marks the chat unread.
    app.apply_chat_read_changed(chat_id, false, 1);
    assert_eq!(store_row(&app).unread, 1, "the action wrote the archive directly");
    app.finish_event_batch();
    assert_eq!(store_row(&app).unread, 1, "the resumed flush keeps the unread mark");
}

/// An expired message whose archive row is still
/// queued behind a deferred flush leaves the queue
/// with the expiry pass, so the resumed flush cannot
/// archive it after all.
#[test]
pub(super) fn an_expired_message_is_not_archived_by_a_deferred_flush() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mut msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    msg.expires_at = 1;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    app.session.event_batch.active = false;
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "the row waits in the queue");
    app.expire_disappearing_messages(BASE_TS as u64);
    assert!(app.session.event_batch.store_writes.is_empty(), "the expiry pass purged the queue");
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.session.event_batch.flush_pending = true;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    assert!(
        store.messages(CHAT_JID).unwrap().iter().all(|(m, _)| m.body != "secret"),
        "the resumed flush archived nothing"
    );
}

/// The same expiry purge covers a queued row the
/// flush's own trim drained: the trim drops the row's
/// ephemeral registration with its mirror row, so the
/// pass cannot see it in any index or scan, and without
/// the purge the resumed flush archives a message whose
/// timer already fired.
#[test]
pub(super) fn an_expired_message_trimmed_by_the_flush_is_not_archived_by_it() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    msg.expires_at = 1;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "the row waits in the queue");
    // Grow the mirror past retention and trim exactly
    // as the flush's SortMessages step does.
    let mut trimmed_flags = std::mem::take(&mut app.session.event_batch.trimmed_flags);
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..250 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(message_id(CHAT_JID, &format!("f{i}")), "Sender", "filler", ".."),
            ));
        }
        session.trim_chat_window(chat_id, Some(&mut trimmed_flags));
    }
    app.session.event_batch.trimmed_flags = trimmed_flags;
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            session.messages[&chat_id].iter().all(|(_, m)| m.body != "secret"),
            "the trim drained the expired row from the mirror"
        );
    }
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "its archive write is still queued");
    app.session.event_batch.active = false;
    app.expire_disappearing_messages(BASE_TS as u64);
    assert!(app.session.event_batch.store_writes.is_empty(), "the expiry pass purged the queue");
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.session.event_batch.flush_pending = true;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    assert!(
        store.messages(CHAT_JID).unwrap().iter().all(|(m, _)| m.body != "secret"),
        "the resumed flush archived nothing"
    );
}

/// The clear purge follows the mirror's current star
/// state, not the queued row's frozen copy: a star
/// that lands or lifts inside the same batch decides
/// whether the clear spares the message, in the
/// archive as in the mirror.
#[test]
pub(super) fn a_star_flip_in_the_clear_batch_decides_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let bodies = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap().iter().map(|(m, _)| m.body.clone()).collect::<Vec<_>>()
    };
    let clear = || BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: false,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    };
    // Filed unstarred, starred in the same batch, then
    // a keep-starred clear: the mirror spares it, and
    // the archive must hold it too.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "k1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "keepme",
        BASE_TS,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "k1".to_owned(),
        starred: true,
    })
    .unwrap();
    tx.send(clear()).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(bodies(&app), ["keepme"], "the spared star is archived");

    // Filed starred, unstarred in the same batch, then
    // the same clear: the mirror drops it, and the
    // archive must not take it back at the flush.
    let mut msg =
        LiveMessage::text("d1", CHAT_JID, Some("Sender".to_owned()), "dropme", BASE_TS, false);
    msg.starred = true;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "d1".to_owned(),
        starred: false,
    })
    .unwrap();
    tx.send(clear()).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(bodies(&app), ["keepme"], "the unstarred message stays cleared");
}

/// An own message moves the mirror preview, and the
/// archive row must move with it: the message row is
/// archived either way, but without a chat-row write
/// for the send a restart would reload the preview
/// the chat had before it.
#[test]
pub(super) fn an_own_message_moves_the_archive_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    assert_eq!(store_row(&app).preview, "hello");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "s1",
        CHAT_JID,
        None,
        "my new sent message",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(store_row(&app).preview, "my new sent message");
    assert_eq!(store_row(&app).timestamp, BASE_TS + 100);
}

/// A channel row resolves its picture through the
/// same pipeline as a chat row: bytes staged for the
/// channel's JID decode into the texture the panel
/// paints; a chat with no JID staged resolves to no
/// picture and the row keeps its default avatar.
#[test]
pub(super) fn a_channel_row_resolves_a_staged_picture() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([200, 30, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(7, "123@newsletter".to_owned());
        session.put_avatar_bytes("123@newsletter".to_owned(), png);
    }
    assert!(app.channel_row_photo(&ctx, 7).is_some(), "the staged picture resolves");
    assert!(app.channel_row_photo(&ctx, 8).is_none(), "no JID, no picture");
}

/// The same write outside a batch (the local echo
/// path applies the upsert directly): no drain is
/// involved, so the persist has to happen in the
/// apply itself, not at a flush.
#[test]
pub(super) fn an_own_message_outside_a_batch_persists_the_chat_row() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    assert_eq!(store_row(&app).preview, "hello");
    let msg = LiveMessage::text("s9", CHAT_JID, None, "sent outside a batch", BASE_TS + 50, true);
    app.apply_message_upsert(&msg);
    assert_eq!(store_row(&app).preview, "sent outside a batch");
}

/// The incoming sibling of the own-message case: a
/// re-upsert of a known incoming message (an edit of
/// the newest one) moves the mirror preview, and the
/// archive row must move with it, or a restart reloads
/// the pre-edit preview for an idle chat. The message
/// files in an earlier burst, so the edit is the second
/// burst's only event.
#[test]
pub(super) fn an_incoming_reupsert_moves_the_archive_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "m1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "first version",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(store_row(&app).preview, "first version");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "m1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "edited version",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(store_row(&app).preview, "edited version");
}

/// The same write outside a batch: the re-upsert
/// applies directly, so the persist has to happen in
/// the apply itself, not at a flush.
#[test]
pub(super) fn an_incoming_reupsert_outside_a_batch_persists_the_chat_row() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let first = LiveMessage::text(
        "m9",
        CHAT_JID,
        Some("Sender".to_owned()),
        "first version",
        BASE_TS + 50,
        false,
    );
    app.apply_message_upsert(&first);
    assert_eq!(store_row(&app).preview, "first version");
    let edit = LiveMessage::text(
        "m9",
        CHAT_JID,
        Some("Sender".to_owned()),
        "edited version",
        BASE_TS + 50,
        false,
    );
    app.apply_message_upsert(&edit);
    assert_eq!(store_row(&app).preview, "edited version");
}

/// A delete-for-me of the newest message inside one
/// batch whose arrivals came newest-first still falls
/// the preview back to the survivor: inside a batch the
/// mirror vec is in arrival order, so the removal must
/// judge "newest" by stamp, not by position, in mirror
/// and archive alike.
#[test]
pub(super) fn a_batched_delete_of_the_newest_falls_the_preview_back() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "n1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "newest text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "o1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older text",
        BASE_TS + 10,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "n1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mirror =
        app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap().preview.clone();
    assert_eq!(mirror, "older text", "mirror preview after the batched delete");
    assert_eq!(store_row(&app).preview, "older text", "archive preview after the delete");
}

/// Deleting the newest message restores the survivor's
/// snippet anatomy with its text: the row must not keep
/// the deleted message's Read ticks or media label next
/// to the survivor's words.
#[test]
pub(super) fn a_delete_of_the_newest_restores_the_survivors_preview_anatomy() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "o1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older text",
        BASE_TS + 10,
        false,
    )))
    .unwrap();
    let mut photo =
        LiveMessage::text("p1", CHAT_JID, None, "my photo caption", BASE_TS + 100, true);
    photo.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Photo,
        caption: "my photo caption".to_owned(),
        seconds: 0,
        size_bytes: 42_000,
    };
    photo.delivery = Some(backend::DeliveryState::Read);
    tx.send(BackendEvent::MessageUpsert(photo)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
        assert_eq!(chat.preview, "my photo caption");
        assert!(chat.preview_mine, "control: the photo is mine");
        assert_eq!(chat.preview_delivery, Some(core::model::Delivery::Read));
        assert_eq!(chat.preview_media, Some(core::model::PreviewMedia::Photo));
    }
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "p1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "older text");
    assert!(!chat.preview_mine, "the survivor is not mine: no ticks may paint");
    assert_eq!(chat.preview_delivery, None);
    assert_eq!(chat.preview_media, None);
}

/// A revoke of the newest message moves the chat row's
/// preview to the placeholder the revoked message itself
/// carries, in the mirror and the archive: the revoked
/// text must not stay on the chat list.
#[test]
pub(super) fn a_revoke_of_the_newest_message_moves_the_preview_to_the_placeholder() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "r1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "secret text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(store_row(&app).preview, "secret text");
    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mirror =
        app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap().preview.clone();
    assert_eq!(mirror, "This message was deleted", "mirror preview after the revoke");
    assert_eq!(
        store_row(&app).preview,
        "This message was deleted",
        "archive preview after the revoke"
    );
}

/// After a restart the seed rebuilds a revoked row with
/// the deleted flag set and its ORIGINAL body (the flag
/// is the tombstone; the archive body column is never
/// rewritten). A later refresh that falls the preview
/// back to that survivor must still render the
/// placeholder, in the mirror and the archive, or the
/// revoked text resurfaces in the chat list.
#[test]
pub(super) fn a_refresh_after_a_restart_keeps_the_revoked_placeholder() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "r1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "secret text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Simulate exactly what a restart seeds for this
    // row: deleted=true, body back to the archived
    // original.
    {
        let session = app.session.live.as_mut().unwrap();
        let msgs = session.messages.get_mut(&chat_id).unwrap();
        let mid = crate::live::message_id(CHAT_JID, "r1");
        let m = &mut msgs.iter_mut().find(|(_, m)| m.id == mid).unwrap().1;
        assert!(m.deleted);
        m.body = "secret text".to_owned();
    }
    // A newer message arrives and becomes the preview.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "n1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "newer text",
        BASE_TS + 200,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview,
        "newer text",
        "control: the newer message is the preview"
    );
    // Delete the newer one: the preview falls back to
    // the revoked survivor.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "n1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        preview, "This message was deleted",
        "mirror preview after the fallback must stay the placeholder"
    );
    assert_eq!(
        store_row(&app).preview,
        "This message was deleted",
        "archive preview after the fallback must stay the placeholder"
    );
}

/// The archive recompute reads its
/// survivor through the store: a revoked survivor's
/// archived body is its original text under the
/// deleted flag, so the recompute must render the
/// placeholder from the flag, never the body.
#[test]
pub(super) fn a_delete_for_me_beyond_the_mirror_keeps_the_revoked_placeholder() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_ref().unwrap();
        let st = session.store.as_ref().unwrap();
        let survivor = LiveMessage::text(
            "revoked-id",
            CHAT_JID,
            Some("Sender".to_owned()),
            "secret text",
            BASE_TS + 10,
            false,
        );
        st.upsert_message(&survivor, store::FLAG_DELETED).unwrap();
        let newest = LiveMessage::text(
            "newest-id",
            CHAT_JID,
            Some("Sender".to_owned()),
            "deleted newest",
            BASE_TS + 100,
            false,
        );
        st.upsert_message(&newest, 0).unwrap();
        let mut row = store_row(&app);
        row.preview = "deleted newest".to_string();
        st.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "deleted newest".to_string();
    let msg_id = crate::live::message_id(CHAT_JID, "newest-id");
    app.apply_message_deleted_for_me(chat_id, CHAT_JID, msg_id, "newest-id");
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        preview, "This message was deleted",
        "the archive fallback must keep the revoked placeholder"
    );
    assert_eq!(
        store_row(&app).preview,
        "This message was deleted",
        "the archive preview must keep the revoked placeholder"
    );
}

/// An edit of a message beyond the mirror still moves
/// the chat row's preview: the archive write lands, and
/// a chat the mirror holds no row for takes its preview
/// from the archive's newest row instead of keeping the
/// pre-edit text through a restart.
#[test]
pub(super) fn an_edit_beyond_the_mirror_moves_the_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let only = LiveMessage::text(
            "arch-only",
            CHAT_JID,
            Some("Sender".to_owned()),
            "pre edit",
            BASE_TS + 100,
            false,
        );
        store.upsert_message(&only, 0).unwrap();
        let mut row = store_row(&app);
        row.preview = "pre edit".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "pre edit".to_string();
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "arch-only".to_owned(),
        new_body: "post edit".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let archived_body = {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap()[0].0.body.clone()
    };
    assert_eq!(archived_body, "post edit", "the archive message row takes the edit");
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "post edit", "the mirror preview follows an unmirrored edit");
    assert_eq!(store_row(&app).preview, "post edit", "the archive preview follows too");
}

/// A group removal refresh restores the survivor's
/// sender prefix with its text: the row must not paint
/// the removed sender's name over the survivor's words.
#[test]
pub(super) fn a_group_delete_restores_the_survivors_preview_sender() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.apply_message_upsert(&LiveMessage::text(
        "g1",
        CHAT_JID,
        Some("Bob".to_owned()),
        "bob text",
        BASE_TS + 100,
        false,
    ));
    app.apply_message_upsert(&LiveMessage::text(
        "g2",
        CHAT_JID,
        Some("Alice".to_owned()),
        "alice text",
        BASE_TS + 200,
        false,
    ));
    {
        let chat = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap();
        chat.kind = core::model::ChatKind::Group;
        chat.preview_sender = Some("Alice".to_owned());
    }
    app.apply_message_deleted_for_me(chat_id, CHAT_JID, message_id(CHAT_JID, "g2"), "g2");
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "bob text", "the preview falls back to the survivor");
    assert_eq!(
        chat.preview_sender.as_deref(),
        Some("Bob"),
        "the sender prefix names the survivor, not the deleted message"
    );
    assert_eq!(
        crate::chat_list::chat_preview_line(chat),
        "Bob: bob text",
        "the painted line pairs the survivor's name with the survivor's text"
    );
}

/// An edit of the newest message moves the chat row's
/// preview with it, in the mirror and the archive: the
/// preview is the newest message's body, so leaving the
/// pre-edit text in the row shows a body the conversation
/// no longer has, and a restart reloads it.
#[test]
pub(super) fn an_edit_of_the_newest_message_moves_the_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "edit-prev",
        CHAT_JID,
        Some("Sender".to_owned()),
        "first version",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(store_row(&app).preview, "first version");
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "edit-prev".to_owned(),
        new_body: "edited version".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mirror =
        app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap().preview.clone();
    assert_eq!(mirror, "edited version", "mirror preview after the edit");
    assert_eq!(store_row(&app).preview, "edited version", "archive preview after the edit");
}

#[test]
pub(super) fn an_edit_of_a_tied_message_the_preview_does_not_name_keeps_the_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    for (id, body) in [("tie-a", "A body"), ("tie-b", "B body")] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            id,
            CHAT_JID,
            Some("Sender".to_owned()),
            body,
            BASE_TS + 100,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "B body", "the later tied message is the preview");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "tie-a",
        CHAT_JID,
        Some("Sender".to_owned()),
        "A edited",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        preview, "B body",
        "an edit of the tied message the preview does not name must not steal it"
    );
    assert_eq!(store_row(&app).preview, "B body", "the archive preview agrees");
}

#[test]
pub(super) fn an_echo_tied_with_the_newest_keeps_the_preview_after_its_confirmation() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "b-id",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    // An own echo filed under its protocol ID at the
    // same second, the way the send paths file it;
    // the send itself names the chat preview, as every
    // send path does (push_message files the row only).
    let echo_id = crate::live::message_id(CHAT_JID, "proto-e");
    let mut echo = Message::mine(echo_id, "my reply".to_owned(), "…");
    echo.delivery = Some(Delivery::Sending);
    app.session.live.as_mut().unwrap().push_message(chat_id, BASE_TS + 100, echo, None);
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "my reply".to_string();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-e",
        CHAT_JID,
        None,
        "my reply",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "b-id",
        CHAT_JID,
        Some("Sender".to_owned()),
        "edited older text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        preview, "my reply",
        "the tied non-source edit must not steal the preview from the confirmed echo"
    );
}

/// A non-history upsert carrying a stale
/// UNREPORTED nonzero count must not adopt it: an
/// unreported count is one the source does not know,
/// exactly like an arrival upsert's 0. The fake backend's
/// chat-state echoes carry stale scripted counts in this
/// shape and would regress the badge, split the mirror
/// from the archive, and cement the loss on the next
/// arrival's persist.
#[test]
pub(super) fn unreported_nonzero_upsert_keeps_the_known_unread_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(history_upsert(2)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 2, "the history seed lands in the mirror");
    assert_eq!(store_row(&app).unread, 2, "and in the archive");

    for (pid, ts) in [("u59-a", BASE_TS + 60), ("u59-b", BASE_TS + 120)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "burst",
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "two arrivals raise the badge");
    assert_eq!(store_row(&app).unread, 4, "and the archive agrees");

    // The fake's chat-state echo, verbatim shape: a stale
    // scripted count, unreported, not from history, at the
    // scripted (older) stamp.
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 2,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "the unreported echo must not regress the badge");
    assert_eq!(store_row(&app).unread, 4, "and the archive must not split from it");

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "u59-c",
        CHAT_JID,
        Some("Sender".to_owned()),
        "burst",
        BASE_TS + 180,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 5, "the next arrival counts on the true badge");
    assert_eq!(store_row(&app).unread, 5, "and the archive never saw the stale count");
}

/// The echo at an
/// EQUAL stamp: same-second arrivals do not advance
/// the known stamp past the echo's snapshot stamp,
/// so the stale unreported carry must still restore.
#[test]
pub(super) fn equal_stamp_unreported_upsert_keeps_the_known_unread_count() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(history_upsert(2)).unwrap();
    drain_all(&mut app, &ctx);
    for pid in ["u59x-a", "u59x-b"] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "burst",
            BASE_TS,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "two same-second arrivals raise the badge");
    assert_eq!(store_row(&app).unread, 4, "and the archive agrees");
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 2,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 4, "the equal-stamp unreported echo must not regress the badge");
    assert_eq!(store_row(&app).unread, 4, "and the archive must not split from it");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "u59x-c",
        CHAT_JID,
        Some("Sender".to_owned()),
        "burst",
        BASE_TS + 180,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 5, "the next arrival counts on the true badge");
    assert_eq!(store_row(&app).unread, 5, "and the archive never saw the stale count");
}

/// A re-upsert of a revoked
/// newest message keeps the deleted placeholder in
/// the preview, in mirror and archive.
#[test]
pub(super) fn a_reupsert_of_a_revoked_newest_message_keeps_the_deleted_placeholder() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let upsert = || {
        BackendEvent::MessageUpsert(LiveMessage::text(
            "r1",
            CHAT_JID,
            Some("Sender".to_owned()),
            "secret text",
            BASE_TS + 100,
            false,
        ))
    };
    tx.send(upsert()).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mirror =
        app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap().preview.clone();
    assert_eq!(mirror, "This message was deleted", "control: the revoke placeholder");
    tx.send(upsert()).unwrap();
    drain_all(&mut app, &ctx);
    let mirror =
        app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap().preview.clone();
    assert_eq!(mirror, "This message was deleted", "the re-upsert must not resurrect the body");
    assert_eq!(store_row(&app).preview, "This message was deleted", "nor in the archive");
}

/// A favorite toggle made during
/// a deferred flush must not be reverted by the
/// flush's queued FavoritesSync write.
#[test]
pub(super) fn a_favorite_toggle_during_a_deferred_flush_survives_it() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.session.event_batch.favorite_writes.push((CHAT_JID.to_owned(), false));
    app.session.event_batch.flush_step = FlushStep::Favorites;
    app.session.event_batch.flush_pending = true;
    app.apply_favorite(chat_id, true);
    assert!(
        archived_favorites(&app).contains(&CHAT_JID.to_owned()),
        "the toggle's direct write landed"
    );
    app.finish_event_batch();
    assert!(
        archived_favorites(&app).contains(&CHAT_JID.to_owned()),
        "the resumed flush must not revert the toggle in the archive"
    );
    assert!(chat_favorite(&app), "and the mirror agrees");
}

/// The shape on the one
/// path did not fix: a LOCAL favorite toggle on
/// a chat whose archive row is still only queued in a
/// deferred flush. Unlike the test the chat is
/// NOT seeded, so the toggle's direct UPDATE lands on
/// zero archive rows and nothing queues a re-write; the
/// resumed flush then archives the chat with the
/// column default (not favorite) and the toggle is
/// lost. The queued row is the same LiveChat literal
/// a_flag_change_during_a_deferred_flush_survives_it
/// queues, applied through apply_chat_upsert so it also
/// lands in the roster and session.jids.
#[test]
pub(super) fn a_favorite_toggle_on_a_not_yet_archived_chat_survives_the_deferred_flush() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    app.session.event_batch.active = true;
    app.apply_chat_upsert(&LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS + 10,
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
    });
    assert!(archived_favorites(&app).is_empty(), "control: no favorite is archived yet");
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        assert!(
            store.chats().unwrap().iter().all(|c| c.jid != CHAT_JID),
            "control: the store has no row for the chat yet"
        );
    }
    app.session.event_batch.flush_step = FlushStep::ChatUpserts;
    app.session.event_batch.flush_pending = true;
    app.apply_favorite(chat_id, true);
    assert!(chat_favorite(&app), "the mirror took the toggle");
    app.finish_event_batch();
    assert!(
        archived_favorites(&app).contains(&CHAT_JID.to_owned()),
        "the resumed flush must archive the toggle, not lose it"
    );
    assert!(chat_favorite(&app), "and the mirror agrees");
}

/// When a confirming upsert
/// retires the echo that sourced the preview at a
/// LOWER stamp, the memo follows the confirmed row.
#[test]
pub(super) fn a_retired_echo_that_sourced_the_preview_keeps_the_confirmed_rows_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let confirmed_id = crate::live::message_id(CHAT_JID, "proto-P");
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_021, "v1".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 220, echo));
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview = "v1".to_owned();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "older-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 220, 9_000_021, None)),
        "the memo names the echo before its retirement"
    );
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v1",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 100, confirmed_id, None)),
        "the memo follows the confirmed row after the retirement"
    );
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v2",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "v2", "the confirmed row's edit moves the preview");
    assert_eq!(store_row(&app).preview, "v2", "and the archive agrees");
}

/// A confirmed send gains its clock time at the
/// bind, and the chat row advances to the sent
/// message: before the fix the echo kept the
/// placeholder time forever (only a receipt filled
/// it) and the row stayed on the previous message
/// until some later upsert moved it.
#[test]
pub(super) fn a_confirmed_send_gains_its_time_and_advances_the_chat_row() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "b-id",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older text",
        BASE_TS + 100,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let echo_id = crate::live::message_id(CHAT_JID, "proto-e");
    let mut echo = Message::mine(echo_id, "my reply".to_owned(), "\u{2026}");
    echo.delivery = Some(Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    tx.send(BackendEvent::MessageSent {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "proto-e".to_owned(),
        echo_id: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    let row = session
        .messages
        .get(&chat_id)
        .and_then(|rows| rows.iter().find(|(_, m)| m.id == echo_id))
        .expect("the bound echo is still in the mirror");
    assert_eq!(
        row.1.time,
        crate::live::fmt_time(BASE_TS + 300),
        "the confirmed echo shows the time it was sent"
    );
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "my reply", "the row preview advances to the sent message");
    assert_eq!(
        chat.time,
        crate::live::fmt_time(BASE_TS + 300),
        "the row time advances to the sent message"
    );
    assert_eq!(chat.preview_delivery, Some(Delivery::Sent));
    assert!(chat.preview_mine);
}

/// A MessageSent fallback bind
/// that renames the memo's source echo retargets the
/// memo to the new id.
#[test]
pub(super) fn a_message_sent_bind_of_the_memo_source_keeps_the_rows_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let confirmed_id = crate::live::message_id(CHAT_JID, "proto-P");
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_021, "v1".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 220, echo));
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview = "v1".to_owned();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "older-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 220, 9_000_021, None)),
        "the memo names the echo before the bind"
    );
    tx.send(BackendEvent::MessageSent {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "proto-P".to_owned(),
        echo_id: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 220, confirmed_id, None)),
        "the memo follows the renamed row"
    );
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v2",
        BASE_TS + 220,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "v2", "the renamed row's edit moves the preview");
    assert_eq!(store_row(&app).preview, "v2", "and the archive agrees");
}

/// A kept message drained by
/// a local echo push during a deferred flush keeps
/// its queued write through the expiry purge.
#[test]
pub(super) fn a_kept_message_drained_by_an_echo_push_keeps_its_queued_write() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    msg.expires_at = BASE_TS + 100;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "the row waits in the queue");
    let mid = crate::live::message_id(CHAT_JID, "x1");
    app.apply_keep_changed(chat_id, mid, "x1", true);
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            session.messages[&chat_id].iter().all(|(_, m)| m.body != "secret"),
            "the echo push drained the kept row from the mirror"
        );
    }
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "its archive write is still queued");
    app.expire_disappearing_messages(BASE_TS as u64 + 200);
    assert_eq!(
        app.session.event_batch.store_writes.len(),
        1,
        "the expiry pass must spare the kept row's queued write"
    );
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let kept = rows.iter().find(|(m, _)| m.body == "secret");
    assert!(kept.is_some(), "the kept row is archived");
    assert!(kept.unwrap().1 & store::FLAG_KEPT != 0, "and it is archived as kept");
}

/// A keep landing AFTER the echo push drained
/// the queued row must still protect its queued write in
/// the expiry pass: the drain snapshot predates the
/// keep, so the purge takes the bit from the live word.
#[test]
pub(super) fn a_keep_after_the_drain_keeps_the_queued_write() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    msg.expires_at = BASE_TS + 100;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    assert_eq!(app.session.event_batch.store_writes.len(), 1, "the row waits in the queue");
    let mid = crate::live::message_id(CHAT_JID, "x1");
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    app.apply_keep_changed(chat_id, mid, "x1", true);
    {
        let session = app.session.live.as_ref().unwrap();
        assert_eq!(
            session.flags.get(&mid).copied().unwrap_or(0) & store::FLAG_KEPT,
            store::FLAG_KEPT,
            "control: the session word carries the keep"
        );
    }
    app.expire_disappearing_messages(BASE_TS as u64 + 200);
    assert_eq!(
        app.session.event_batch.store_writes.len(),
        1,
        "the expiry pass must spare the kept row's queued write"
    );
}

/// The same late keep must land on the
/// archived row at the deferred flush.
#[test]
pub(super) fn a_keep_after_the_drain_keeps_the_archived_flag() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    msg.expires_at = BASE_TS + 100;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    let mid = crate::live::message_id(CHAT_JID, "x1");
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    app.apply_keep_changed(chat_id, mid, "x1", true);
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let kept = rows.iter().find(|(m, _)| m.body == "secret");
    assert!(kept.is_some(), "the row is archived");
    assert!(kept.unwrap().1 & store::FLAG_KEPT != 0, "and it is archived as kept");
}

/// A star landing AFTER the trim drained a
/// queued row reaches the archive at the flush: the
/// change writes through to the drain snapshot the
/// flush resolves from.
#[test]
pub(super) fn a_star_after_the_drain_reaches_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let msg = LiveMessage::text(
        "post-drain-star",
        CHAT_JID,
        Some("Sender".to_owned()),
        "post drain star",
        BASE_TS,
        false,
    );
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    let mid = crate::live::message_id(CHAT_JID, "post-drain-star");
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    assert!(
        !app.session.live.as_ref().unwrap().messages[&chat_id].iter().any(|(_, m)| m.id == mid),
        "control: the trim drained the row"
    );
    app.apply_star_changed(chat_id, mid, "post-drain-star", true);
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let row = rows.iter().find(|(m, _)| m.body == "post drain star");
    assert!(row.is_some(), "the drained row is archived");
    assert!(row.unwrap().1 & store::FLAG_STARRED != 0, "and it is archived as starred");
}

/// A star CLEARED after the drain is not
/// resurrected from the frozen snapshot at the flush.
#[test]
pub(super) fn an_unstar_after_the_drain_does_not_resurrect_the_star() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let msg = LiveMessage::text(
        "post-drain-unstar",
        CHAT_JID,
        Some("Sender".to_owned()),
        "post drain unstar",
        BASE_TS,
        false,
    );
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    let mid = crate::live::message_id(CHAT_JID, "post-drain-unstar");
    app.apply_star_changed(chat_id, mid, "post-drain-unstar", true);
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    assert!(
        !app.session.live.as_ref().unwrap().messages[&chat_id].iter().any(|(_, m)| m.id == mid),
        "control: the trim drained the row"
    );
    app.apply_star_changed(chat_id, mid, "post-drain-unstar", false);
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let row = rows.iter().find(|(m, _)| m.body == "post drain unstar");
    assert!(row.is_some(), "the drained row is archived");
    assert!(row.unwrap().1 & store::FLAG_STARRED == 0, "and the cleared star stays cleared");
}

/// An unkeep landing after the drain is
/// honored at the flush instead of archiving the keep
/// bit from the frozen snapshot.
#[test]
pub(super) fn an_unkeep_after_the_drain_does_not_archive_the_keep_bit() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut msg = LiveMessage::text(
        "post-drain-unkeep",
        CHAT_JID,
        Some("Sender".to_owned()),
        "post drain unkeep",
        BASE_TS,
        false,
    );
    msg.expires_at = BASE_TS + 100;
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    let mid = crate::live::message_id(CHAT_JID, "post-drain-unkeep");
    app.apply_keep_changed(chat_id, mid, "post-drain-unkeep", true);
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    assert!(
        !app.session.live.as_ref().unwrap().messages[&chat_id].iter().any(|(_, m)| m.id == mid),
        "control: the trim drained the row"
    );
    app.apply_keep_changed(chat_id, mid, "post-drain-unkeep", false);
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let row = rows.iter().find(|(m, _)| m.body == "post drain unkeep");
    assert!(row.is_some(), "the drained row is archived");
    assert!(row.unwrap().1 & store::FLAG_KEPT == 0, "and the unkeep is honored");
}

/// A re-upsert of a message revoked in a
/// previous session keeps the deleted placeholder: the
/// placement folds the archive's FLAG_DELETED into the
/// resolved word, so the mirror and the preview never
/// quote the revoked body again.
#[test]
pub(super) fn a_reupsert_of_a_previously_revoked_message_keeps_the_placeholder() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let msg = LiveMessage::text(
        "revoked-before-restart",
        CHAT_JID,
        Some("Sender".to_owned()),
        "revoked secret",
        BASE_TS + 100,
        false,
    );
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.upsert_message(&msg, store::FLAG_DELETED).unwrap();
        assert_eq!(
            store.message_flags(CHAT_JID, "revoked-before-restart").unwrap() & store::FLAG_DELETED,
            store::FLAG_DELETED,
            "control: the archive carries the tombstone"
        );
    }
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    let mid = crate::live::message_id(CHAT_JID, "revoked-before-restart");
    let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
    let row = mirror.iter().find(|(_, m)| m.id == mid).expect("the row is mirrored");
    assert!(row.1.deleted, "the re-upserted row stays deleted in the mirror");
    let preview = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.preview.clone())
        .unwrap_or_default();
    assert_ne!(preview, "revoked secret", "the preview never quotes the revoked body");
}

/// A retention trim during a deferred flush
/// that drains the preview memo's source retargets the
/// memo, so the surviving newest message's later edits
/// keep moving the preview in the mirror and the
/// archive.
#[test]
pub(super) fn a_trim_during_a_deferred_flush_keeps_survivor_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.session.event_batch.active = true;
    // The drained message stamps BELOW the surviving newest
    // filler (BASE_TS + 258): the trim drops it from the mirror
    // only, never from the archive, so a stamp above the
    // survivor's would keep it the chat's newest message and
    // the flush's preview recheck would rightly restore its
    // preview over the survivor's edit (the archive-only newer
    // row owns the preview; see
    // a_lone_older_upsert_keeps_the_archive_only_newer_preview).
    app.apply_message_upsert(&LiveMessage::text(
        "trim-memo-newest",
        CHAT_JID,
        Some("Sender".to_owned()),
        "newest body",
        BASE_TS + 100,
        false,
    ));
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    // The echo stamps below the surviving newest filler
    // (BASE_TS + 258): stamped above it, the echo itself
    // would be the legitimate preview source and the
    // survivor's edit could not move the preview.
    app.push_local_message(chat_id, BASE_TS + 200, echo);
    let newest_mid = crate::live::message_id(CHAT_JID, "trim-memo-newest");
    assert!(
        !app.session.live.as_ref().unwrap().messages[&chat_id]
            .iter()
            .any(|(_, m)| m.id == newest_mid),
        "control: the trim drained the memo's source"
    );
    // The memo itself must already name the surviving newest
    // filler here: the f248 upsert below would repair a stale
    // memo on its own through the normal upsert preview path,
    // so only this check catches a trim that never retargeted.
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id).map(|(ts, id, _)| (*ts, *id)),
        Some((BASE_TS + 258, crate::live::message_id(CHAT_JID, "f248"))),
        "the trim retargeted the preview memo to the surviving newest filler"
    );
    app.finish_event_batch();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "f248",
        CHAT_JID,
        Some("Sender".to_owned()),
        "survivor edited",
        BASE_TS + 258,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.preview.clone())
        .unwrap_or_default();
    assert_eq!(preview, "survivor edited", "the surviving newest edit moves the preview");
}

/// A history fetch whose dispatch fails arms
/// no Fetching latch, in the chat path and the channel
/// path alike: the latch clears only in the fetch's
/// event arms, which a dead channel can never produce.
#[test]
pub(super) fn history_latches_release_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .upsert_message(
                &LiveMessage::text(
                    "history-anchor",
                    CHAT_JID,
                    Some("Sender".to_owned()),
                    "old",
                    BASE_TS,
                    false,
                ),
                0,
            )
            .unwrap();
    }
    drop(cmd_rx);
    app.request_older_page(chat_id);
    assert_ne!(
        app.session.live.as_ref().unwrap().history.get(&chat_id),
        Some(&crate::live::HistoryFetch::Fetching),
        "a failed chat history dispatch releases the latch"
    );
    app.fetch_channel_page(CHAT_JID, None);
    assert_ne!(
        app.session.live.as_ref().unwrap().channel_history.get(&chat_id),
        Some(&crate::live::HistoryFetch::Fetching),
        "a failed channel history dispatch releases the latch"
    );
}

/// Opening a channel on a dead channel strands
/// neither the list mark nor the per-channel info mark.
#[test]
pub(super) fn channel_requests_release_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.open_channel(chat_id);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.channels_list_requested, "the list mark releases on dispatch failure");
    assert!(
        !session.channel_info_requested.contains(CHAT_JID),
        "the info mark releases on dispatch failure"
    );
}

/// A media fetch whose dispatch fails records
/// Failed, never a stranded Loading (photo leg; the
/// sticker, voice and video legs share the shape and
/// are covered by media_fetches_release below).
#[test]
pub(super) fn photo_fetch_releases_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("fetch-fail-photo", BASE_TS, false)))
        .unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "fetch-fail-photo");
    drop(cmd_rx);
    app.ensure_photo_fetch(mid);
    assert_eq!(
        app.media.photo_fetch.get(&mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a failed dispatch records Failed, not a stranded Loading"
    );
}

/// The sticker, voice and video fetch states
/// settle the same way on a failed dispatch.
#[test]
pub(super) fn media_fetches_release_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(sticker_message("fetch-fail-sticker", false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(voice_message("fetch-fail-voice", BASE_TS))).unwrap();
    tx.send(BackendEvent::MessageUpsert(video_message("fetch-fail-video", BASE_TS, false, false)))
        .unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    drop(cmd_rx);
    let sticker_mid = message_id(CHAT_JID, "fetch-fail-sticker");
    app.ensure_sticker_fetch(sticker_mid);
    assert_eq!(
        app.media.sticker_fetch.get(&sticker_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a failed sticker dispatch records Failed"
    );
    let voice_mid = message_id(CHAT_JID, "fetch-fail-voice");
    app.begin_voice(voice_mid, None);
    assert_eq!(
        app.media.voice_fetch.get(&voice_mid),
        Some(&crate::state::VoiceFetchState::Failed),
        "a failed voice dispatch records Failed"
    );
    let video_mid = message_id(CHAT_JID, "fetch-fail-video");
    app.ensure_video_fetch(video_mid, false);
    assert_eq!(
        app.media.video_fetch.get(&video_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a failed video dispatch records Failed"
    );
}

/// A fetch-once avatar mark armed for a
/// dispatch that never leaves is released, so a later
/// frame can ask again.
#[test]
pub(super) fn avatar_request_releases_when_the_dispatch_fails() {
    let (mut app, _tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    drop(cmd_rx);
    app.ensure_avatar(&ctx, CHAT_JID);
    assert!(
        !app.session.live.as_ref().unwrap().avatar_requested.contains(CHAT_JID),
        "a failed avatar dispatch releases the fetch-once mark"
    );
}

/// Seeds one text message into the open conversation
/// of the seeded chat (the sends-batch tests' helper).
pub(super) fn seed_open_message(app: &mut App, from_me: bool) -> u64 {
    app.session.event_batch.active = false;
    app.apply_message_upsert(&LiveMessage::text(
        "m1",
        CHAT_JID,
        if from_me { None } else { Some("Sender".to_owned()) },
        "hello body",
        BASE_TS,
        from_me,
    ));
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.sync_conversation();
    message_id(CHAT_JID, "m1")
}

/// A media download whose dispatch fails
/// strands neither the in-flight entry nor the Busy
/// notice.
#[test]
pub(super) fn download_releases_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(photo_message("dl-1", BASE_TS, false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.sync_conversation();
    let mid = message_id(CHAT_JID, "dl-1");
    drop(cmd_rx);
    app.download_media(mid);
    assert!(!app.media.downloads.contains(&mid), "no in-flight entry survives a failed dispatch");
    assert!(
        app.shell.notice.as_ref().is_none_or(|n| n.kind != crate::state::NoticeKind::Busy),
        "the Busy notice must not stand for a download that never left"
    );
}

/// Delete-for-me on a dead channel does not
/// destroy the archive row: the local apply waits for
/// the dispatch (the clear_chat discipline).
#[test]
pub(super) fn delete_for_me_waits_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, false);
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        assert!(
            store.messages(CHAT_JID).unwrap().iter().any(|(m, _)| m.body == "hello body"),
            "control: the row is archived"
        );
    }
    drop(cmd_rx);
    app.delete_for_me(mid);
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    assert!(
        store.messages(CHAT_JID).unwrap().iter().any(|(m, _)| m.body == "hello body"),
        "the archive row survives a delete whose dispatch failed"
    );
}

/// A revoke whose dispatch fails does not
/// tombstone the local row.
#[test]
pub(super) fn delete_for_everyone_waits_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, false);
    drop(cmd_rx);
    app.delete_for_everyone(mid);
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert!(!row.deleted, "no tombstone lands when the revoke never left");
}

/// A star toggle whose dispatch fails
/// persists no flag to the archive and flips no mirror.
#[test]
pub(super) fn star_toggle_waits_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, false);
    drop(cmd_rx);
    app.toggle_star_message(mid);
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert!(!row.starred, "the mirror star waits for the dispatch");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archived = store.messages(CHAT_JID).unwrap();
    let flags = archived.iter().find(|(m, _)| m.body == "hello body").map(|(_, f)| *f).unwrap_or(0);
    assert!(flags & store::FLAG_STARRED == 0, "the archive star waits for the dispatch");
}

/// The pin and keep toggles wait the same
/// way.
#[test]
pub(super) fn pin_and_keep_toggles_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, false);
    drop(cmd_rx);
    app.toggle_pin_message(mid, backend::PinDuration::Days7);
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert!(!row.pinned, "the mirror pin waits for the dispatch");
    let (mut app2, tx2, ctx2, cmd_rx2, _data_dir_guard) = live_app();
    seed_chat(&mut app2, &tx2, &ctx2);
    let chat_id = jid_id(CHAT_JID);
    let mut msg =
        LiveMessage::text("k1", CHAT_JID, Some("Sender".to_owned()), "fleeting", BASE_TS, false);
    msg.expires_at = BASE_TS + 100;
    app2.apply_message_upsert(&msg);
    app2.chatlist.selected_chat = chat_id;
    app2.sync_conversation();
    let kmid = message_id(CHAT_JID, "k1");
    drop(cmd_rx2);
    app2.toggle_keep_message(kmid);
    let row = app2.conversation.conversation.iter().find(|m| m.id == kmid).expect("the row stays");
    assert!(!row.kept, "the mirror keep waits for the dispatch");
}

/// A reaction and an edit whose dispatches
/// fail do not apply locally.
#[test]
pub(super) fn reaction_and_edit_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, true);
    drop(cmd_rx);
    app.apply_reaction(mid, "\u{1f44d}");
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert!(row.reactions.is_empty(), "the reaction waits for the dispatch");
    assert!(
        !app.conversation.my_reactions.contains_key(&mid),
        "my reaction waits for the dispatch"
    );
    app.apply_edit(mid, "edited body");
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert_eq!(row.body, "hello body", "the edit waits for the dispatch");
}

/// An edit on an echo whose send never settled
/// has nothing to edit on the server, and the composer's
/// local apply is view-only, so the next conversation
/// rebuild would silently restore the original body. The
/// composer path therefore never arms the edit: no
/// EditMessage leaves and the original body stands.
#[test]
pub(super) fn editing_an_unsettled_echo_is_refused() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, true);
    let chat_id = jid_id(CHAT_JID);
    // The echo's send failed: it never landed.
    {
        let session = app.session.live.as_mut().unwrap();
        let row = session
            .messages
            .get_mut(&chat_id)
            .unwrap()
            .iter_mut()
            .find(|(_, m)| m.id == mid)
            .unwrap();
        row.1.delivery = Some(Delivery::Failed);
    }
    app.sync_conversation();
    app.start_edit(mid);
    assert_eq!(
        app.conversation.composer.editing_id, None,
        "an unsettled echo cannot be armed for editing"
    );
    // The composer send path applies an edit only for an
    // armed target; unarmed, nothing is dispatched.
    if let Some(edit_id) = app.conversation.composer.editing_id {
        app.apply_edit(edit_id, "edited body");
    }
    let dispatched_edit = std::iter::from_fn(|| cmd_rx.try_recv().ok())
        .any(|command| matches!(command, BackendCommand::EditMessage { .. }));
    assert!(!dispatched_edit, "no edit leaves for a message that never landed");
    app.sync_conversation();
    let row = app.conversation.conversation.iter().find(|m| m.id == mid).expect("the row stays");
    assert_eq!(row.body, "hello body", "the original body stands");
}

/// The text-message edit
/// rollback snapshot is session-scoped, so an edit
/// dispatched in a session that ends before its outcome
/// arrives must not leave its pending_edits entry behind
/// for the next session to spend. On this tree the entry
/// survives end_live_session, keyed by the message's
/// deterministic id, so a later EditMessageFailed in the
/// next session would roll the message back to the ended
/// session's pre-edit body.
#[test]
pub(super) fn a_text_edit_snapshot_from_an_ended_session_is_not_spent_by_the_next_session() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, true);
    // Session 1: the edit leaves and parks its rollback
    // snapshot; no outcome ever arrives for it.
    app.apply_edit(mid, "a corrected body");
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditMessage { new_body, .. } => Some(new_body),
        _ => None,
    });
    assert_eq!(left, Some("a corrected body".to_owned()), "control: the edit left");
    assert_eq!(
        app.conversation.pending_edits.get(&mid),
        Some(&("hello body".to_owned(), false)),
        "control: the snapshot holds the pre-edit body"
    );
    // The session ends with the edit unsettled: its
    // event channel drops with the session, so no
    // outcome for it can ever land.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating assert: the snapshot is gone at
    // the boundary, not spent by the next session.
    assert!(
        !app.conversation.pending_edits.contains_key(&mid),
        "the ended session's edit snapshot does not survive the boundary"
    );
}

/// The
/// text-message edit rollback snapshot is run-scoped,
/// so an edit dispatched in a run that crashes before
/// its outcome arrives must not leave its pending_edits
/// entry behind for the restarted run to spend. On this
/// tree the entry survives the Crashed arm, keyed by the
/// message's deterministic id, so a later
/// EditMessageFailed in the restarted run would roll
/// the message back to the crashed run's pre-edit body.
#[test]
pub(super) fn a_text_edit_snapshot_from_a_crashed_run_is_not_spent_by_the_restarted_run() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mid = seed_open_message(&mut app, true);
    // Run 1: the edit leaves and parks its rollback
    // snapshot; no outcome ever arrives for it.
    app.apply_edit(mid, "a corrected body");
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditMessage { new_body, .. } => Some(new_body),
        _ => None,
    });
    assert_eq!(left, Some("a corrected body".to_owned()), "control: the edit left");
    assert_eq!(
        app.conversation.pending_edits.get(&mid),
        Some(&("hello body".to_owned(), false)),
        "control: the snapshot holds the pre-edit body"
    );
    // The backend crashes and restarts on the same
    // session object: the dead run's outcome for the
    // edit can never land.
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    // Discriminating assert: the snapshot is gone at
    // the crash boundary, not spent by the restarted run.
    assert!(
        !app.conversation.pending_edits.contains_key(&mid),
        "the crashed run's edit snapshot does not survive the crash boundary"
    );
}

/// The crash boundary releases every in-flight
/// rollback snapshot and adoption latch, not only
/// the first family that was swept: each map below
/// is documented as settled by its run's report or
/// restored by its run's failure event, and message
/// ids are deterministic across sessions, so a
/// survivor is consumed by the restarted run as if
/// it were its own (the next send's snapshot insert
/// is first-wins, so the dead run's snapshot is even
/// the one a failure restores). On the tree before
/// this sweep every release assert below fails: the
/// maps and flags cross the crash untouched.
#[test]
fn a_crash_releases_every_in_flight_snapshot_and_latch() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    // One entry in each snapshot or latch whose
    // settling event belonged to the crashed run.
    app.conversation.pending_reactions.insert(42, Some("👍".to_owned()));
    app.conversation.pending_channel_reactions.insert(42, vec![("👍".to_owned(), 1)]);
    app.conversation.pending_stars.insert(42, true);
    app.conversation.pending_pins.insert(42, true);
    app.conversation.pending_keeps.insert(42, true);
    app.conversation.pending_chat_actions.insert((42, "archive"), (false, false, false, 0));
    app.conversation.pending_lock_actions.insert(42, true);
    app.conversation.pending_blocks.insert(42, false);
    app.conversation.pending_leave.insert(42, false);
    app.conversation.pending_timers.insert(42, 3_600);
    app.conversation.pending_revokes.insert(42, false);
    app.conversation
        .pending_delete_for_me
        .insert(42, (7, photo_message("m-del", BASE_TS, false), BASE_TS));
    app.conversation.pending_clears.insert(42, true);
    app.conversation.pending_chat_deletes.insert(42);
    app.panels.business.pending_label_saves.insert("l1".to_owned(), None);
    app.panels.business.pending_chat_labels.insert(("l1".to_owned(), CHAT_JID.to_owned()), true);
    app.panels
        .business
        .pending_message_labels
        .insert(("l1".to_owned(), CHAT_JID.to_owned(), "m1".to_owned()), false);
    app.panels.business.pending_quick_saves.insert("q1".to_owned(), None);
    app.panels.business.order_dialog = Some(crate::state::OrderDialog {
        chat_jid: CHAT_JID.to_owned(),
        order_id: "o1".to_owned(),
        item_count: 1,
        total_amount_1000: 1_000,
        currency: "IDR".to_owned(),
        status: "paid".to_owned(),
        state: crate::state::OrderDialogState::Loading,
    });
    app.panels.groups.create_pending = true;
    app.panels.groups.participant_add_awaiting = Some((42, CHAT_JID.to_owned()));
    app.calls.outgoing_video = true;
    app.calls.outgoing_link = true;
    app.media.downloads.insert(42);
    app.panels.updates.reaction_pending.insert("st1".to_owned(), None);
    app.panels.updates.status_privacy_synced = true;
    app.session.contact_about_requested.insert(CHAT_JID.to_owned());
    app.panels.new_chat.checking = Some("+62".to_owned());
    // Preservation control: a recorded profile fetch
    // failure is the retry latch, not in-flight
    // state, and the boundary deliberately keeps it.
    app.panels.business.profiles_failed.insert(CHAT_JID.to_owned(), "boom".to_owned());

    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);

    assert!(app.session.live.is_some(), "control: the session restarts in place");
    assert!(app.conversation.pending_reactions.is_empty(), "reaction snapshot released");
    assert!(
        app.conversation.pending_channel_reactions.is_empty(),
        "channel reaction snapshot released"
    );
    assert!(app.conversation.pending_stars.is_empty(), "star snapshot released");
    assert!(app.conversation.pending_pins.is_empty(), "pin snapshot released");
    assert!(app.conversation.pending_keeps.is_empty(), "keep snapshot released");
    assert!(app.conversation.pending_chat_actions.is_empty(), "chat action snapshot released");
    assert!(app.conversation.pending_lock_actions.is_empty(), "lock action snapshot released");
    assert!(app.conversation.pending_blocks.is_empty(), "block snapshot released");
    assert!(app.conversation.pending_leave.is_empty(), "leave snapshot released");
    assert!(app.conversation.pending_timers.is_empty(), "timer snapshot released");
    assert!(app.conversation.pending_revokes.is_empty(), "revoke snapshot released");
    assert!(app.conversation.pending_delete_for_me.is_empty(), "delete-for-me snapshot released");
    assert!(app.conversation.pending_clears.is_empty(), "clear snapshot released");
    assert!(app.conversation.pending_chat_deletes.is_empty(), "chat delete snapshot released");
    assert!(app.panels.business.pending_label_saves.is_empty(), "label save snapshot released");
    assert!(app.panels.business.pending_chat_labels.is_empty(), "chat label snapshot released");
    assert!(
        app.panels.business.pending_message_labels.is_empty(),
        "message label snapshot released"
    );
    assert!(app.panels.business.pending_quick_saves.is_empty(), "quick reply snapshot released");
    assert!(
        app.panels.business.order_dialog.is_none(),
        "the order dialog's Loading state released"
    );
    assert!(!app.panels.groups.create_pending, "the group create claim released");
    assert!(
        app.panels.groups.participant_add_awaiting.is_none(),
        "the participant add wait released"
    );
    assert!(!app.calls.outgoing_video, "the outgoing video adoption flag released");
    assert!(!app.calls.outgoing_link, "the outgoing link adoption flag released");
    assert!(app.media.downloads.is_empty(), "the in-flight download set released");
    assert!(app.panels.updates.reaction_pending.is_empty(), "status reaction snapshot released");
    assert!(
        !app.panels.updates.status_privacy_synced,
        "the status privacy adoption latch released"
    );
    assert!(app.session.contact_about_requested.is_empty(), "about fetch marks released");
    assert!(app.panels.new_chat.checking.is_none(), "the number lookup in flight released");
    assert_eq!(
        app.panels.business.profiles_failed.get(CHAT_JID).map(String::as_str),
        Some("boom"),
        "the failure latch is kept on purpose"
    );
}

/// Logout drops the mirrors that belong to the
/// account that just unlinked: the Updates state is
/// documented as session-scoped, the about and
/// privacy mirrors describe the unlinked account,
/// and the account's own business profile must not
/// stand as the next account's own (its fetch is
/// skipped while a profile is held). On the tree
/// before this fix every clear assert below fails.
#[test]
fn logout_clears_the_unlinked_accounts_mirrors() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.apply_status_received(viewed_status("st1", CHAT_JID));
    let mut mine = viewed_status("st2", CHAT_JID);
    mine.from_me = true;
    mine.author_name = None;
    app.apply_status_received(mine);
    app.panels.updates.viewed.insert("st1".to_owned());
    app.panels.updates.status_muted.insert(CHAT_JID.to_owned());
    app.panels.updates.reaction_actors.insert("st1".to_owned(), std::collections::HashMap::new());
    app.panels.updates.viewer = Some(crate::state::StatusViewer {
        author_jid: CHAT_JID.to_owned(),
        mine: false,
        index: 0,
        reply: String::new(),
        error: None,
        deleting: false,
        dispatched: None,
        show_viewers: false,
    });
    app.panels
        .updates
        .status_viewers
        .insert("st1".to_owned(), vec![(CHAT_JID.to_owned(), BASE_TS)]);
    app.session.contact_about.insert(CHAT_JID.to_owned(), "busy".to_owned());
    app.session.privacy_state.insert("lastseen".to_owned(), "none".to_owned());
    app.session.privacy_exception_lists.insert("lastseen".to_owned(), vec![CHAT_JID.to_owned()]);
    app.panels.business.own_profile = Some(None);
    app.panels.business.own_profile_failed = Some("boom".to_owned());
    app.conversation.pending_stars.insert(42, true);
    app.panels.groups.create_pending = true;
    // Preservation control: the other contacts'
    // profile failure latch is kept (see above).
    app.panels.business.profiles_failed.insert(CHAT_JID.to_owned(), "boom".to_owned());
    assert!(!app.panels.updates.feed.is_empty(), "control: the feed was seeded");
    assert!(!app.panels.updates.mine.is_empty(), "control: my statuses were seeded");

    app.end_live_session();

    assert!(app.session.live.is_none(), "control: the session is gone");
    assert!(app.panels.updates.feed.is_empty(), "the unlinked account's statuses leave with it");
    assert!(
        app.panels.updates.mine.is_empty(),
        "the unlinked account's own statuses leave with it"
    );
    assert!(app.panels.updates.viewed.is_empty(), "viewed marks cleared");
    assert!(app.panels.updates.status_muted.is_empty(), "status mutes cleared");
    assert!(app.panels.updates.reaction_actors.is_empty(), "reaction viewers cleared");
    assert!(app.panels.updates.status_viewers.is_empty(), "status viewer lists cleared");
    assert!(app.panels.updates.viewer.is_none(), "the open status viewer cleared");
    assert!(app.session.contact_about.is_empty(), "about mirrors cleared");
    assert!(app.session.privacy_state.is_empty(), "privacy values cleared");
    assert!(app.session.privacy_exception_lists.is_empty(), "privacy exception lists cleared");
    assert!(app.panels.business.own_profile.is_none(), "the own business profile cleared");
    assert!(app.panels.business.own_profile_failed.is_none(), "the own profile failure cleared");
    assert!(app.conversation.pending_stars.is_empty(), "logout releases in-flight state too");
    assert!(!app.panels.groups.create_pending, "logout releases the group create claim too");
    assert!(
        app.panels.business.profiles_failed.contains_key(CHAT_JID),
        "the failure latch is kept on purpose"
    );
}

/// The archive flip and the mark-unread badge
/// wait for their dispatches.
#[test]
pub(super) fn chat_actions_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.apply_chat_action(chat_id, true, false, false);
    assert!(
        !app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().archived,
        "the archive flip waits for the dispatch"
    );
    app.mark_chat_unread(chat_id);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().unread,
        0,
        "the unread mark waits for the dispatch"
    );
}

/// Mute, lock, the disappearing timer, leave
/// and block wait the same way.
#[test]
pub(super) fn more_chat_actions_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.apply_mute_for(chat_id, crate::live::MuteChoice::Always);
    assert!(
        !app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().muted,
        "the mute waits for the dispatch"
    );
    app.apply_lock_chat(chat_id, true);
    assert!(
        !app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().locked,
        "the lock waits for the dispatch"
    );
    app.set_disappearing_timer(chat_id, 86_400);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().ephemeral_secs,
        0,
        "the timer waits for the dispatch"
    );
    app.leave_group(chat_id);
    assert!(
        !app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().archived,
        "the leave archive waits for the dispatch"
    );
    app.toggle_block_contact(chat_id);
    assert!(!app.session.blocked_chats.contains(&chat_id), "the block waits for the dispatch");
}

/// The member-label pending flag armed for a
/// dispatch that never leaves is released, so the
/// editor's Save is not disabled for the session.
#[test]
pub(super) fn member_label_pending_releases_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.panels.groups.member_label_draft = "Crew".to_owned();
    drop(cmd_rx);
    app.set_own_member_label(chat_id);
    assert!(app.panels.groups.member_label_pending.is_none(), "the pending flag releases");
}

/// A group-picture dispatch failure keeps the
/// dispatch error standing; no Busy notice overwrites
/// it, because only the outcome events can replace a
/// Busy and a failed dispatch produces none.
#[test]
pub(super) fn a_group_picture_dispatch_failure_keeps_the_error() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.set_group_picture(chat_id, Some(vec![1, 2, 3]));
    let notice = app.shell.notice.as_ref().expect("the dispatch error stands");
    assert_eq!(
        notice.text,
        "That action could not be sent: the session is not running. Reconnect and try again."
    );
    assert_ne!(notice.kind, crate::state::NoticeKind::Busy);
}

/// Call Accept and Decline whose dispatches
/// fail arm no pending latch and mark nothing declined.
#[test]
pub(super) fn call_actions_release_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.on_incoming_call("call-1", chat_id, false, false);
    drop(cmd_rx);
    app.accept_active_call();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.action_pending, "a failed Accept dispatch arms no pending latch");
    app.on_incoming_call("call-2", chat_id, false, false);
    app.reject_active_call();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.action_pending, "a failed Decline dispatch arms no pending latch");
    assert!(!call.declined, "a failed Decline dispatch marks nothing declined");
}

/// A phase report for a different call must not release
/// this call's action latch: the latch means "my action
/// on THIS call is unconfirmed", and a foreign call's
/// events confirm nothing about it. A second call ringing
/// behind this one is exactly the foreign event that
/// occurs in practice.
#[test]
pub(super) fn a_foreign_call_changed_keeps_the_action_latch() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.on_incoming_call("call-1", chat_id, false, false);
    app.accept_active_call();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.action_pending, "control: the accept arms the latch");
    tx.send(call_changed("call-2", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.call_id, "call-1", "the foreign event does not touch the call");
    assert!(call.action_pending, "a foreign call's phase report releases nothing");
    // Control: this call's own phase report releases it.
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.action_pending, "the call's own phase report releases the latch");
}

/// A second call ringing while a call is active is
/// presented when the active call's card clears: the
/// backend held its offer, so the ring the user never saw
/// still gets its chance instead of vanishing with the
/// first call's card.
#[test]
pub(super) fn a_second_call_is_presented_when_the_active_card_clears() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.on_incoming_call("call-1", chat_id, false, false);
    app.accept_active_call();
    tx.send(call_changed("call-1", backend::CallPhase::Active, 12, None)).unwrap();
    drain_all(&mut app, &ctx);
    // The second call rings behind the active one.
    app.on_incoming_call("call-2", chat_id, true, false);
    let call = app.calls.active.as_ref().expect("the first call stands");
    assert_eq!(call.call_id, "call-1", "the active call is not displaced");
    // The first call ends; its summary card shows.
    tx.send(call_changed("call-1", backend::CallPhase::Ended, 12, Some("Call ended"))).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the summary stands");
    assert_eq!(call.phase, crate::call_ui::CallUiPhase::Ended);
    // The summary's auto-dismiss backstop fires (its
    // twenty seconds are long past): the waiting call's
    // ring takes the cleared card's place.
    if let Some(call) = &mut app.calls.active {
        call.ended_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(21));
    }
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1200.0, 800.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
    out.textures_delta.clear();
    let call = app.calls.active.as_ref().expect("the waiting call is presented");
    assert_eq!(call.call_id, "call-2");
    assert_eq!(call.phase, crate::call_ui::CallUiPhase::Incoming);
    assert!(call.video, "the waiting call keeps its kind");
}

/// A call that is live when the backend crashes leaves
/// its history entry: the crash is the only end this call
/// gets, so the boundary writes the record from the
/// call's tracked state at its last reported duration.
/// The harness archive starts seeded with other calls'
/// records (one of them also named call-1), so the live
/// call gets an id of its own and the assertions filter
/// to it.
#[test]
pub(super) fn a_call_live_at_a_crash_is_recorded() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.on_incoming_call("call-crash-1", chat_id, false, false);
    app.accept_active_call();
    tx.send(call_changed("call-crash-1", backend::CallPhase::Active, 65, None)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        super::burst_drain_tests::archived_calls(&app).iter().all(|r| r.call_id != "call-crash-1"),
        "control: the live call is not recorded mid-call"
    );
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: false }).unwrap();
    drain_all(&mut app, &ctx);
    let records: Vec<_> = super::burst_drain_tests::archived_calls(&app)
        .into_iter()
        .filter(|r| r.call_id == "call-crash-1")
        .collect();
    assert_eq!(records.len(), 1, "the crashed call leaves exactly one record: {records:?}");
    assert_eq!(records[0].duration_secs, 65, "at its last reported duration");
    assert!(!records[0].missed, "a connected call is not a missed one");
    assert!(app.calls.active.is_none(), "the dead call's card still clears");
}

/// Logging out mid-call records the call in the archive
/// before the session goes: the archive on disk is what
/// survives a logout, and no end event can arrive after
/// teardown.
#[test]
pub(super) fn a_call_live_at_logout_is_recorded_in_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let dir =
        std::env::temp_dir().join(format!("whatsheaven-call-logout-record-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("archive.db");
    let _ = std::fs::remove_file(&path);
    let key = [7u8; 32];
    app.session.live.as_mut().unwrap().store = Some(store::Store::open(&path, &key).unwrap());
    // An id of its own: the harness seed already recorded
    // a call-1, and the dedup set would (rightly) refuse a
    // second record under the same id.
    app.on_incoming_call("call-logout-1", chat_id, false, false);
    app.accept_active_call();
    tx.send(call_changed("call-logout-1", backend::CallPhase::Active, 30, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.end_live_session();
    let reopened = store::Store::open(&path, &key).unwrap();
    let records = reopened.call_history().unwrap();
    assert_eq!(records.len(), 1, "the archive holds the call after logout: {records:?}");
    assert_eq!(records[0].call_id, "call-logout-1");
    assert_eq!(records[0].duration_secs, 30);
    assert!(!records[0].missed, "a connected call is not a missed one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stages a group call whose waiting room holds one
/// guest, for the cycle-18 waiting-room legs: the chat
/// is seeded, the call stands on it, and the backend's
/// waiting-room snapshot has landed.
pub(super) fn seed_waiting_call(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) {
    seed_chat(app, tx, ctx);
    let chat_id = jid_id(CHAT_JID);
    app.on_incoming_call("call-1", chat_id, false, true);
    app.on_call_waiting_room(crate::call_ui::WaitingRoomUi {
        is_admin: true,
        approval_required: true,
        users: vec![backend::CallWaitingUser {
            jid: "guest@s.whatsapp.net".to_owned(),
            phone: None,
        }],
    });
}

/// A waiting-room admit or deny
/// releases the waiting latch on failure. The latch clears
/// only on a fresh waiting-room snapshot, and neither
/// failure leg produces one: a dispatch that never left
/// produces no events at all, and the backend's
/// CallControlFailed answer restores only the video and
/// hand backup. While the latch stands, the draw paints
/// no Admit or Deny button for that user.
#[test]
pub(super) fn call_waiting_pending_releases_on_failure() {
    // Leg A: the Admit dispatch never leaves.
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    drop(cmd_rx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.waiting_queue.is_empty(), "a failed Admit dispatch releases the latch");
    // Leg A, the Deny twin: the dispatch never leaves.
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    drop(cmd_rx);
    app.deny_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.waiting_queue.is_empty(), "a failed Deny dispatch releases the latch");
    // Leg B: the backend answers the Admit with
    // CallControlFailed.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("guest@s.whatsapp.net"),
        "control: the admit arms the latch"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::WaitingAdmit,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.waiting_queue.is_empty(), "a backend-rejected Admit releases the latch");
    // Leg B, the Deny twin.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.deny_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("guest@s.whatsapp.net"),
        "control: the deny arms the latch"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::WaitingAdmit,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.waiting_queue.is_empty(), "a backend-rejected Deny releases the latch");
}

/// An in-call reaction the
/// backend never saw does not stick. my_reaction is set
/// optimistically around a discarded dispatch and no
/// event arm settles it: a dispatch failure produces no
/// event, and CallControlFailed restores only the video
/// and hand backup, so the reaction row would paint the
/// emoji as chosen for the rest of the call.
#[test]
pub(super) fn a_call_reaction_the_backend_rejects_does_not_stick() {
    // Leg A: the dispatch never leaves.
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    drop(cmd_rx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.my_reaction.is_none(), "a reaction that never left does not read as chosen");
    // Leg B: the backend answers CallControlFailed.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.my_reaction.is_none(), "a backend-rejected reaction does not stick");
}

/// The backend answers reaction sends in send order,
/// so with two sends unsettled the first failure is
/// the first send's. It restores nothing while the
/// second send is still unanswered (its backup
/// splices forward), and the second send's own
/// failure then restores the original reaction, not
/// the rejected first one. The cycle-19 reading (the
/// single failure belongs to the second send) cannot
/// hold under in-order answers.
#[test]
pub(super) fn two_call_reaction_failures_restore_the_original_reaction() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the first reaction stands");
    app.send_call_reaction("❤️");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("❤️"), "control: the second reaction stands");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("❤️"),
        "the first send's failure restores nothing while the second is unanswered"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(
        call.my_reaction.is_none(),
        "both reaction sends were rejected, so the original empty reaction restores"
    );
}
/// One control's failure
/// does not release a waiting latch that is still in
/// flight. The failure event is tagged with the control
/// that failed, and the handler spends it on
/// that kind only, so a rejected reaction leaves the
/// unanswered admit's latch standing instead of
/// repainting its Admit and Deny buttons.
#[test]
pub(super) fn an_unrelated_call_control_failure_keeps_an_accepted_reaction_and_the_waiting_latch() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("guest@s.whatsapp.net"),
        "control: the admit arms the latch"
    );
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("guest@s.whatsapp.net"),
        "the reaction failure leaves the unanswered admit latched"
    );
}
/// An unrelated control's
/// failure does not roll back a reaction the backend
/// already accepted. The approval toggle's rejection
/// reaches the same handler, which takes the reaction backup
/// and restores the pre-reaction value even though the
/// reaction itself never failed.
#[test]
pub(super) fn an_unrelated_call_control_failure_keeps_an_accepted_reaction() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    app.toggle_call_approval();
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Approval,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("👍"),
        "an unrelated control failure keeps the accepted reaction"
    );
}
/// A roster snapshot does not
/// settle an unconfirmed hand flip. on_call_participants
/// rewrites the backup's hand half from the current
/// optimistic value on every snapshot, so after any
/// snapshot the failure restore puts back the very value
/// the backend rejected.
#[test]
pub(super) fn a_roster_snapshot_does_not_settle_an_unconfirmed_hand_flip() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    app.on_call_participants(Vec::new());
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "the rejected hand flip reverts");
}
/// Paints one frame of the call overlay at the minimum
/// window size and returns the action discs' centers
/// (radius 28, sorted top to bottom then left to right),
/// the call_ui paint harness's disc measure.
pub(super) fn paint_call_discs(
    app: &mut App,
    ctx: &egui::Context,
    time: &mut f64,
) -> Vec<(f32, f32)> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    // Three frames, like the call_ui paint harness: the
    // last frame's shapes are the settled card.
    let mut out = None;
    for _ in 0..3 {
        *time += 0.05;
        let input =
            egui::RawInput { screen_rect: Some(screen), time: Some(*time), ..Default::default() };
        let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
        frame_out.textures_delta.clear();
        out = Some(frame_out);
    }
    let out = out.unwrap();
    let mut discs = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Circle(circle) = &clipped.shape {
            if (circle.radius - 28.0).abs() < 0.5 {
                discs.push((circle.center.x, circle.center.y));
            }
        }
    }
    discs.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    discs
}

/// A full click on a call disc (press in one frame,
/// release in the next): egui reports `clicked()` on
/// the release frame, the split the shell tests use.
pub(super) fn click_call_disc(app: &mut App, ctx: &egui::Context, at: egui::Pos2, time: &mut f64) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    *time += 0.05;
    let press = egui::RawInput {
        screen_rect: Some(screen),
        time: Some(*time),
        events: vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut out = ctx.run_pass(press, |ctx| app.draw_call_overlay(ctx));
    out.textures_delta.clear();
    *time += 0.05;
    let release = egui::RawInput {
        screen_rect: Some(screen),
        time: Some(*time),
        events: vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut out = ctx.run_pass(release, |ctx| app.draw_call_overlay(ctx));
    out.textures_delta.clear();
}

/// A mute failure after a
/// speaker toggle restores mute off. Each audio toggle
/// overwrites the pair backup with the current pair, so the
/// speaker click replaces the mute backup with one
/// holding the optimistic muted value; the mute
/// rejection then restores muted on, and the speaker
/// confirmation that follows carries muted: None and
/// cannot correct it.
#[test]
pub(super) fn a_mute_failure_after_a_speaker_toggle_restores_mute_off() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the action row still paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[1].0, discs[1].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the mute flip stands");
    assert!(call.speaker, "control: the speaker flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(false),
        "control: the mute backup holds the pre-mute value"
    );
    assert_eq!(
        call.speaker_queue.last().copied(),
        Some(false),
        "control: the speaker backup holds the pre-speaker value"
    );
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallAudioState { muted: None, speaker: Some(true) }).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "the rejected mute is off");
    assert!(call.speaker, "the confirmed speaker stays on");
}

/// Failure attribution pops the
/// newest pending kind, but the backend answers
/// failures in send order. The hand toggle sent first
/// and the reaction second; the one failure event is
/// the hand's, so the hand reverts and the still
/// unanswered reaction stands.
#[test]
pub(super) fn a_first_failed_call_control_reverts_itself_not_the_newest_send() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-216", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-216", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "the first-sent, first-failed control reverts");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("👍"),
        "the still-unanswered newest send is not rolled back"
    );
}

/// Snapshot leg: video and
/// hand share the VideoHand pending entry, and a roster
/// snapshot settles it from the hand half alone. With
/// only a video toggle in flight the hand never moved,
/// so any snapshot carrying the self participant
/// settles the entry and drops the backup; the video
/// send's later rejection then restores nothing.
#[test]
pub(super) fn a_roster_snapshot_does_not_settle_a_pending_video_toggle() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-217a", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-217a", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the video flip stands");
    assert_eq!(
        call.video_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::VideoHand],
        "control: the video flip registers the shared pending entry"
    );
    app.on_call_participants(vec![backend::CallParticipant {
        jid: backend::fake::FAKE_OWN_JID.to_owned(),
        state: "connected".to_owned(),
        hand_raised: false,
        sharing: false,
    }]);
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Video,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "the rejected camera flip reverts");
}

/// Video-state leg: a CallVideoState settles the shared VideoHand entry
/// from the video half alone. With only a hand toggle
/// in flight the local video value never moved, so any
/// video-state event matches it and drops the backup;
/// the hand send's later rejection then restores
/// nothing.
#[test]
pub(super) fn a_video_state_event_does_not_settle_a_pending_hand_flip() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-217b", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-217b", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    tx.send(BackendEvent::CallVideoState { local_on: false, remote_on: true, local_note: None })
        .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "the rejected hand flip reverts");
}

/// Failure leg: one CallControlFailed for the shared
/// VideoHand entry restores both halves from the pair
/// backup, rolling back a hand raise whose send
/// succeeded. No later event re-assigns hand_raised
/// from authoritative data, so the rollback strands.
#[test]
pub(super) fn a_video_failure_with_a_hand_raise_in_flight_keeps_the_hand_raised() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-217c", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-217c", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the video flip stands");
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::VideoHand],
        "control: both flips share the single pending entry"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Video,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "control: the failed video flip reverts");
    assert!(call.hand_raised, "the successful hand raise stands");
    app.on_call_participants(vec![backend::CallParticipant {
        jid: backend::fake::FAKE_OWN_JID.to_owned(),
        state: "connected".to_owned(),
        hand_raised: true,
        sharing: false,
    }]);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "a roster snapshot does not restore a rolled-back hand either");
}

/// Any waiting-room snapshot
/// settles WaitingAdmit regardless of its content. A
/// snapshot still listing the guest as waiting answers
/// nothing, yet it spends the admit's settlement, so
/// the admit's later rejection is attributed to the
/// reaction sent after it.
#[test]
pub(super) fn a_stale_waiting_snapshot_does_not_spend_the_admits_failure() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("guest@s.whatsapp.net"),
        "control: the admit arms the latch"
    );
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    app.on_call_waiting_room(crate::call_ui::WaitingRoomUi {
        is_admin: true,
        approval_required: true,
        users: vec![backend::CallWaitingUser {
            jid: "guest@s.whatsapp.net".to_owned(),
            phone: None,
        }],
    });
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::WaitingAdmit,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("👍"),
        "the admit's failure is not attributed to the reaction"
    );
}

/// Speaker-rejected ordering: an audio failure restores the
/// whole (muted, speaker) pair from a backup that
/// still covers the mute half after a CallAudioState
/// already confirmed it, so the speaker's rejection
/// rolls back a mute the backend holds.
#[test]
pub(super) fn an_audio_failure_does_not_roll_back_a_confirmed_mute() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-219a", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-219a", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the action row still paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[1].0, discs[1].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the mute flip stands");
    assert!(call.speaker, "control: the speaker flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(false),
        "control: the mute backup holds the pre-mute value"
    );
    assert_eq!(
        call.speaker_queue.last().copied(),
        Some(false),
        "control: the speaker backup holds the pre-mute speaker value"
    );
    tx.send(BackendEvent::CallAudioState { muted: Some(true), speaker: None }).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the mute confirmation applies");
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Speaker,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "the confirmed mute stands");
    assert!(!call.speaker, "the rejected speaker reverts");
}

/// Mute-rejected ordering: the same pair restore, one
/// ordering over. A CallAudioState confirms the
/// speaker half first; the mute's later failure then
/// restores the stale speaker value from the pair
/// backup, and no later event corrects it.
#[test]
pub(super) fn a_mute_failure_after_a_speaker_confirmation_keeps_the_confirmed_speaker() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-219b", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-219b", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the action row still paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[1].0, discs[1].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the mute flip stands");
    assert!(call.speaker, "control: the speaker flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(false),
        "control: the mute backup holds the pre-mute value"
    );
    assert_eq!(
        call.speaker_queue.last().copied(),
        Some(false),
        "control: the speaker backup holds the pre-mute speaker value"
    );
    tx.send(BackendEvent::CallAudioState { muted: None, speaker: Some(true) }).unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.speaker, "control: the speaker confirmation applies");
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.speaker, "the confirmed speaker stays on");
    assert!(!call.muted, "the rejected mute reverts");
}

/// InviteCallParticipant registers
/// no pending kind, yet its backend rejection emits
/// the shared CallControlFailed, which the handler
/// attributes to the newest unrelated pending kind:
/// an accepted in-flight reaction is rolled back by an
/// invite it had nothing to do with.
#[test]
pub(super) fn a_rejected_call_invite_does_not_roll_back_an_accepted_reaction() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-220", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-220", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::Reaction],
        "control: the reaction is the only pending kind"
    );
    app.invite_call_participant("guest@s.whatsapp.net");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Invite,
        message: "Inviting them failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("👍"),
        "the invite's failure is not attributed to the reaction"
    );
}

/// The invite closes
/// the picker before its outcome-discarding dispatch,
/// so on a dead channel the picker closes on a command
/// that never left.
#[test]
pub(super) fn a_call_invite_that_never_left_keeps_the_picker_open() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-220b", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-220b", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.calls.invite_open = true;
    drop(cmd_rx);
    app.invite_call_participant("guest@s.whatsapp.net");
    assert!(app.calls.invite_open, "the picker stays open when the invite never left");
}

/// A mute or speaker toggle
/// clicked on a dead channel does not flip. The overlay's
/// action match flips muted / speaker and arms a
/// backup before a discarded dispatch; only
/// CallAudioState or CallAudioFailed settles the flip,
/// and a dispatch failure produces neither, so the card
/// would claim the mic is muted (or the speaker on) for
/// the rest of the call.
#[test]
pub(super) fn a_mute_toggle_on_a_dead_channel_does_not_flip() {
    // The Mute disc: the action row's first disc.
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    drop(cmd_rx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "the mute flip waits for the dispatch");
    assert!(call.mute_queue.is_empty(), "no mute backup arms when nothing left");
    // The Speaker disc: the action row's second disc, on
    // a fresh app.
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    drop(cmd_rx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[1].0, discs[1].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.speaker, "the speaker flip waits for the dispatch");
    assert!(call.speaker_queue.is_empty(), "no speaker backup arms when nothing left");
}

/// The camera and hand-raise
/// toggles wait for the dispatch. toggle_call_video and
/// toggle_call_hand take a backup and flip before
/// a discarded dispatch; the flips settle only on
/// backend events (CallVideoState, the roster snapshot,
/// CallControlFailed), which a dispatch failure cannot
/// produce.
#[test]
pub(super) fn call_video_and_hand_toggles_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    drop(cmd_rx);
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "the camera flip waits for the dispatch");
    assert!(call.video_queue.is_empty(), "no video backup arms when nothing left");
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "the hand flip waits for the dispatch");
    assert!(call.hand_queue.is_empty(), "no hand backup arms when nothing left");
}

/// A member fetch for the call
/// invite picker whose dispatch fails leaves no
/// fetch-once mark behind. ensure_call_members inserts
/// the chat into members_requested before a discarded
/// dispatch, and the mark is removed only by the
/// GroupMembers event a command that never left cannot
/// produce, so every later ensure call (the picker
/// re-runs it each time it opens) would be refused and
/// the picker would stay empty for the session.
#[test]
pub(super) fn a_failed_member_fetch_for_a_call_can_be_retried() {
    const GROUP_JID: &str = "120363412811529147@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP_JID.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(GROUP_JID);
    app.session.live.as_mut().unwrap().jids.insert(chat_id, GROUP_JID.to_owned());
    app.on_incoming_call("call-1", chat_id, false, true);
    drop(cmd_rx);
    app.ensure_call_members();
    assert!(
        !app.panels.groups.members_requested.contains(&chat_id),
        "the fetch-once mark releases when the dispatch fails"
    );
    app.ensure_call_members();
    assert!(
        !app.panels.groups.members_requested.contains(&chat_id),
        "a retry is not refused by a stranded mark"
    );
}

/// A mute
/// double toggle whose two sends both fail ends
/// unmuted. note_control_send keeps one AudioMute entry
/// for both sends and the second click overwrites
/// the mute backup with the intermediate optimistic value,
/// so the first CallAudioFailed restores muted on and
/// the second finds nothing to pop or restore.
#[test]
pub(super) fn double_mute_toggle_rejected_twice_keeps_the_call_unmuted() {
    // Control: one toggle, one failure, the flip reverts.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the mute flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "control: the single rejected mute reverts");
    assert!(call.mute_queue.is_empty(), "control: the single failure spends the backup");
    // The double toggle: two sends, no answer in between.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    let mut time = 0.0;
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the 1:1 action row paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.muted, "control: the first mute flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(false),
        "control: the first backup holds the pre-first-toggle value"
    );
    let discs = paint_call_discs(&mut app, &ctx, &mut time);
    assert_eq!(discs.len(), 4, "control: the action row still paints four discs");
    click_call_disc(&mut app, &ctx, egui::Pos2::new(discs[0].0, discs[0].1), &mut time);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "control: the second mute flip stands");
    assert_eq!(
        call.mute_queue.last().copied(),
        Some(true),
        "control: the second send overwrote the backup with the intermediate value"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::AudioMute],
        "control: two sends collapse into the single AudioMute entry"
    );
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallAudioFailed {
        control: backend::CallAudioControl::Mute,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.muted, "both mute sends were rejected, so the call stays unmuted");
}

/// A video double toggle whose two
/// sends both fail ends with the camera off. The second
/// toggle overwrites the video backup with the intermediate
/// optimistic value over the shared VideoHand entry, so
/// the first CallControlFailed restores video on and the
/// second restores nothing.
#[test]
pub(super) fn double_video_toggle_rejected_twice_keeps_video_off() {
    // Control: one toggle, one failure, the flip reverts.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), true, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the video flip stands");
    assert_eq!(
        call.video_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Video,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "control: the single rejected video flip reverts");
    // The double toggle: two sends, no answer in between.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), true, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the first video flip stands");
    assert_eq!(
        call.video_queue.last().copied(),
        Some(false),
        "control: the first backup holds the pre-first-toggle value"
    );
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "control: the second video flip stands");
    assert_eq!(
        call.video_queue.last().copied(),
        Some(true),
        "control: the second send overwrote the backup with the intermediate value"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::VideoHand],
        "control: two sends collapse into the single VideoHand entry"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Video,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Video,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "both video sends were rejected, so the camera stays off");
}

/// A hand double toggle whose two
/// sends both fail ends with the hand down. The second
/// toggle overwrites the hand backup with the intermediate
/// optimistic value over the shared VideoHand entry, so
/// the first CallControlFailed restores the hand up and
/// the second restores nothing, and no roster event ever
/// re-assigns the local hand field.
#[test]
pub(super) fn double_hand_toggle_rejected_twice_keeps_the_hand_down() {
    // Control: one toggle, one failure, the flip reverts.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, true);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the backup holds the pre-flip value"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "control: the single rejected hand flip reverts");
    // The double toggle: two sends, no answer in between.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, true);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.hand_raised, "control: the first hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(false),
        "control: the first backup holds the pre-first-toggle value"
    );
    app.toggle_call_hand();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "control: the second hand flip stands");
    assert_eq!(
        call.hand_queue.last().copied(),
        Some(true),
        "control: the second send overwrote the backup with the intermediate value"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::VideoHand],
        "control: two sends collapse into the single VideoHand entry"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Hand,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.hand_raised, "both hand sends were rejected, so the hand stays down");
}

/// A failed first reaction send does not roll
/// back the reaction that replaced it. The second send
/// overwrites the reaction backup with the first reaction
/// over the single Reaction entry, so the first send's
/// CallControlFailed restores the rejected first
/// reaction, and no backend event confirms a reaction,
/// so nothing ever re-applies the replacement.
#[test]
pub(super) fn failed_first_reaction_does_not_roll_back_its_replacement() {
    // Control: one send, one failure, the reaction clears.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("👍"), "control: the reaction stands");
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.my_reaction.is_none(), "control: the single rejected reaction clears");
    // The superseded send: a second reaction lands before
    // the first send's answer.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.send_call_reaction("👍");
    app.send_call_reaction("❤️");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(call.my_reaction.as_deref(), Some("❤️"), "control: the replacement stands");
    assert_eq!(
        call.reaction_queue.last().cloned(),
        Some(Some("👍".to_owned())),
        "control: the second send overwrote the backup with the first reaction"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::Reaction],
        "control: two sends collapse into the single Reaction entry"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::Reaction,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.my_reaction.as_deref(),
        Some("❤️"),
        "the failed first send restores nothing; the still-unanswered replacement stands"
    );
}

/// The backend confirmations
/// for two video toggles settle the video half. Each
/// CallVideoState is equality-gated against the current
/// optimistic value but applied unconditionally, so the
/// first confirmation clobbers video_local back on, the
/// second compares against the clobbered value, and
/// neither settles: the video backup stays armed and the
/// VideoHand entry stays pending although both sends
/// were confirmed.
#[test]
pub(super) fn video_confirmations_for_two_toggles_settle_the_video_half() {
    // Control: one toggle, its matching confirmation
    // settles the video half.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), true, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the video flip stands");
    tx.send(BackendEvent::CallVideoState { local_on: true, remote_on: false, local_note: None })
        .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.video_local, "control: the confirmed video stays on");
    assert!(call.video_queue.is_empty(), "control: the single confirmation spends the backup");
    assert!(
        !call.control_pending.contains(&crate::call_ui::CallControlKind::VideoHand),
        "control: the single confirmation settles the VideoHand entry"
    );
    // Two toggles in flight, confirmations in send order.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), true, false);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.toggle_call_video();
    app.toggle_call_video();
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "control: the second video flip stands");
    assert_eq!(
        call.video_queue.last().copied(),
        Some(true),
        "control: the second send overwrote the backup with the intermediate value"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::VideoHand],
        "control: the two flips share the single VideoHand entry"
    );
    tx.send(BackendEvent::CallVideoState { local_on: true, remote_on: false, local_note: None })
        .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallVideoState { local_on: false, remote_on: false, local_note: None })
        .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(!call.video_local, "the displayed value ends where the second toggle left it");
    assert!(call.video_queue.is_empty(), "both confirmations landed, so the video backup settles");
    assert!(
        !call.control_pending.contains(&crate::call_ui::CallControlKind::VideoHand),
        "both confirmations landed, so the VideoHand entry settles"
    );
}

/// A failed admit for one user
/// keeps another user's in-flight admit latched. Two
/// admits share the single waiting latch and the
/// single WaitingAdmit entry, so the first user's
/// CallControlFailed pops the entry and clears the
/// second user's latch outright, reopening a
/// duplicate-send window on the second user's row while
/// its send is still unanswered.
#[test]
pub(super) fn failed_admit_for_one_user_keeps_another_users_admit_latched() {
    // Control: one admit, its failure releases its latch.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.admit_waiting_user("a@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("a@s.whatsapp.net"),
        "control: the admit arms the latch"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::WaitingAdmit,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert!(call.waiting_queue.is_empty(), "control: the single rejected admit releases");
    assert!(
        !call.control_pending.contains(&crate::call_ui::CallControlKind::WaitingAdmit),
        "control: the single failure spends the WaitingAdmit entry"
    );
    // Two users in flight: the second admit overwrites
    // the latch while the first is unanswered.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_waiting_call(&mut app, &tx, &ctx);
    app.admit_waiting_user("a@s.whatsapp.net");
    app.admit_waiting_user("b@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("b@s.whatsapp.net"),
        "control: the second admit holds the latch"
    );
    assert_eq!(
        call.control_pending,
        vec![crate::call_ui::CallControlKind::WaitingAdmit],
        "control: two sends collapse into the single WaitingAdmit entry"
    );
    tx.send(BackendEvent::CallControlFailed {
        control: backend::CallControl::WaitingAdmit,
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue.last().map(String::as_str),
        Some("b@s.whatsapp.net"),
        "the first user's failure leaves the second user's in-flight admit latched"
    );
    assert!(
        call.control_pending.contains(&crate::call_ui::CallControlKind::WaitingAdmit),
        "the first user's failure does not spend the second user's pending entry"
    );
}

/// A live call with unsettled
/// per-send control queues is never torn down when its
/// session ends. end_live_session clears only the call
/// history mirrors, never calls.active, and start_live
/// does not reset it either, so the dead session's call
/// survives into the next session with its waiting queue
/// and pending kind intact, and while it stands every
/// later call is refused: on_incoming_call returns early
/// when calls.active is some, and on_call_changed's
/// live-call branch returns on a call-id mismatch.
#[test]
pub(super) fn a_call_with_unsettled_controls_does_not_survive_session_end() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, true);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue,
        vec!["guest@s.whatsapp.net".to_owned()],
        "control: the admit queues the waiting user"
    );
    assert!(
        call.control_pending.contains(&crate::call_ui::CallControlKind::WaitingAdmit),
        "control: the admit holds the WaitingAdmit entry"
    );
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    assert!(
        app.calls.active.is_none(),
        "the ended session's call is torn down, not left standing with its unsettled controls"
    );
    // The next call is adopted instead of being refused
    // by the dead session's surviving call.
    app.on_incoming_call("call-2", jid_id(CHAT_JID), false, true);
    let call = app.calls.active.as_ref().expect("the next call stands");
    assert_eq!(call.call_id, "call-2", "the next call is adopted as the active call");
    assert_eq!(
        call.phase,
        crate::call_ui::CallUiPhase::Incoming,
        "the next call stands as incoming, not the dead session's call-1"
    );
}

/// A live call with unsettled
/// per-send control queues is never torn down when its
/// backend crashes. The Crashed arm fails the pending
/// echoes but never touches calls.active, so the dead
/// backend's call survives the crash with its waiting
/// queue and pending kind intact and blocks every later
/// call the same way the session-end leg does.
#[test]
pub(super) fn a_call_with_unsettled_controls_does_not_survive_a_backend_crash() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.on_incoming_call("call-1", jid_id(CHAT_JID), false, true);
    tx.send(call_changed("call-1", backend::CallPhase::Active, 0, None)).unwrap();
    drain_all(&mut app, &ctx);
    app.admit_waiting_user("guest@s.whatsapp.net");
    let call = app.calls.active.as_ref().expect("the call stands");
    assert_eq!(
        call.waiting_queue,
        vec!["guest@s.whatsapp.net".to_owned()],
        "control: the admit queues the waiting user"
    );
    assert!(
        call.control_pending.contains(&crate::call_ui::CallControlKind::WaitingAdmit),
        "control: the admit holds the WaitingAdmit entry"
    );
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: false }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.calls.active.is_none(),
        "the crashed backend's call is torn down, not left standing with its unsettled controls"
    );
}

#[test]
pub(super) fn a_call_link_create_in_flight_at_session_end_releases_the_busy_flag() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.start_call_link_create();
    assert!(app.calls.link_busy, "control: the dispatch left");
    app.end_live_session();
    assert!(!app.calls.link_busy);
}

#[test]
pub(super) fn a_call_link_create_in_flight_at_a_crash_releases_the_busy_flag() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    app.start_call_link_create();
    assert!(app.calls.link_busy, "control: the dispatch left");
    let _cmd_rx = &cmd_rx;
    tx.send(BackendEvent::Crashed { summary: "worker died".into(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.calls.link_busy);
}

/// Label toggles whose dispatches fail apply
/// no association, on a chat or on a message.
#[test]
pub(super) fn label_toggles_wait_for_the_dispatch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mid = seed_open_message(&mut app, false);
    drop(cmd_rx);
    app.set_chat_label("lbl-1", chat_id, true);
    assert!(
        !app.panels.business.chat_labels.get(CHAT_JID).is_some_and(|set| set.contains("lbl-1")),
        "the chat label association waits for the dispatch"
    );
    app.set_message_label("lbl-1", chat_id, mid, true);
    assert!(
        app.panels.business.message_labels.values().all(|set| !set.contains("lbl-1")),
        "the message label association waits for the dispatch"
    );
}

/// A failed business-profile fetch is not
/// re-dispatched by the next ensure call, for a contact
/// profile or the account's own profile: the ensure
/// callers run every frame while their surfaces paint.
#[test]
pub(super) fn a_failed_business_profile_fetch_is_not_redispatched() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    app.ensure_business_profile(CHAT_JID);
    assert!(cmd_rx.try_recv().is_ok(), "control: the first ensure dispatches");
    app.apply_business_profile_fetch_failed(CHAT_JID.to_owned(), "boom".to_owned());
    app.ensure_business_profile(CHAT_JID);
    assert!(cmd_rx.try_recv().is_err(), "a failed fetch is not re-dispatched per frame");
    app.ensure_own_business_profile();
    assert!(cmd_rx.try_recv().is_ok(), "control: the own ensure dispatches");
    app.apply_own_business_fetch_failed("boom".to_owned());
    app.ensure_own_business_profile();
    assert!(cmd_rx.try_recv().is_err(), "a failed own fetch is not re-dispatched per frame");
}

/// A first catalog page answered twice does
/// not duplicate its products.
#[test]
pub(super) fn a_duplicate_first_catalog_page_does_not_duplicate_products() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    let product = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![product.clone()], None);
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![product], None);
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert_eq!(state.products.len(), 1, "one first page lands once");
}

/// A later page's failure on a visibly empty
/// catalog (a hidden-only first page) keeps the
/// load-more row painted: it is that page's retry.
#[test]
pub(super) fn a_failed_second_page_on_an_empty_catalog_keeps_its_load_more() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let hidden = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Hidden".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: true,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![hidden], Some("page-2".to_owned()));
    app.apply_catalog_fetch_failed(CHAT_JID.to_owned(), "boom".to_owned());
    assert!(
        app.panels.business.catalogs.get(CHAT_JID).is_some_and(|s| s.offers_next_page()),
        "control: the cursor survives"
    );
    let tokens = app.tokens();
    let mut commands: Vec<BackendCommand> = Vec::new();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("catalog-158-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        crate::profile::business::catalog_body(
            &mut root,
            tokens,
            &mut app.panels.business,
            CHAT_JID,
            &mut commands,
        );
    });
    out.textures_delta.clear();
    let load_more = out.shapes.iter().any(|clipped| match &clipped.shape {
        egui::Shape::Text(t) => t.galley.job.text.contains("Load more"),
        _ => false,
    });
    assert!(load_more, "the load-more retry paints for the stranded cursor");
}

/// A catalog fetch whose dispatch fails
/// releases the loading flag the click armed, and the
/// failure lands as the catalog's failure text.
#[test]
pub(super) fn a_catalog_dispatch_failure_releases_the_loading_flag() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], Some("page-2".to_owned()));
    if let Some(state) = app.panels.business.catalogs.get_mut(CHAT_JID) {
        state.loading = true;
    }
    drop(cmd_rx);
    app.dispatch_dock_commands(vec![BackendCommand::FetchCatalog {
        chat_jid: CHAT_JID.to_owned(),
        after: Some("page-2".to_owned()),
    }]);
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert!(!state.loading, "the loading flag releases on dispatch failure");
    assert!(state.failed.is_some(), "the failure lands as the catalog's failure text");
}

/// Photo, sticker,
/// voice, video and poster fetches are armed Loading only
/// on dispatch and settled only by the session's outcome
/// events, so a fetch in flight when the session ends can
/// never settle, and every ensure_*_fetch early-returns on
/// the stranded entry. The Loading entries must go with
/// the session; a Failed entry is the retry gestures'
/// latch and stays.
#[test]
pub(super) fn media_fetches_in_flight_at_session_end_are_released_and_refetchable() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-2", BASE_TS + 1, false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(sticker_message("stk-1", false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(voice_message("vn-1", BASE_TS + 2))).unwrap();
    tx.send(BackendEvent::MessageUpsert(video_message("vid-1", BASE_TS + 3, false, false)))
        .unwrap();
    let mut poster = video_message("vid-p", BASE_TS + 4, false, false);
    poster.poster_ref = Some(backend::PosterRef {
        direct_path: "/v/t62.7118-24/poster.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![11u8; 32],
        file_enc_sha256: vec![12u8; 32],
    });
    tx.send(BackendEvent::MessageUpsert(poster)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let photo_mid = message_id(CHAT_JID, "ph-1");
    let failed_mid = message_id(CHAT_JID, "ph-2");
    let sticker_mid = message_id(CHAT_JID, "stk-1");
    let voice_mid = message_id(CHAT_JID, "vn-1");
    let video_mid = message_id(CHAT_JID, "vid-1");
    let poster_mid = message_id(CHAT_JID, "vid-p");
    // Session 1: one fetch of each kind leaves and stays
    // in flight; a second photo's fetch settles Failed.
    app.ensure_photo_fetch(photo_mid);
    app.ensure_sticker_fetch(sticker_mid);
    app.toggle_voice(voice_mid);
    app.ensure_video_fetch(video_mid, false);
    app.ensure_poster_fetch(poster_mid);
    app.ensure_photo_fetch(failed_mid);
    tx.send(BackendEvent::PhotoFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-2".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.media.photo_fetch.get(&photo_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the photo fetch is in flight"
    );
    assert_eq!(
        app.media.sticker_fetch.get(&sticker_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the sticker fetch is in flight"
    );
    assert_eq!(
        app.media.voice_fetch.get(&voice_mid),
        Some(&crate::state::VoiceFetchState::Loading),
        "control: the voice fetch is in flight"
    );
    assert_eq!(
        app.media.video_fetch.get(&video_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the video fetch is in flight"
    );
    assert_eq!(
        app.media.poster_fetch.get(&poster_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the poster fetch is in flight"
    );
    assert_eq!(
        app.media.photo_fetch.get(&failed_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "control: the second photo's fetch failed"
    );
    // The session ends with the five fetches unsettled:
    // their outcome events can never arrive now.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating asserts: no Loading entry survives
    // in any of the five maps, and the Failed latch is
    // untouched.
    assert!(
        !app.media.photo_fetch.contains_key(&photo_mid),
        "the ended session's photo Loading entry is released"
    );
    assert!(
        !app.media.sticker_fetch.contains_key(&sticker_mid),
        "the ended session's sticker Loading entry is released"
    );
    assert!(
        !app.media.voice_fetch.contains_key(&voice_mid),
        "the ended session's voice Loading entry is released"
    );
    assert!(
        !app.media.video_fetch.contains_key(&video_mid),
        "the ended session's video Loading entry is released"
    );
    assert!(
        !app.media.poster_fetch.contains_key(&poster_mid),
        "the ended session's poster Loading entry is released"
    );
    assert_eq!(
        app.media.photo_fetch.get(&failed_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a Failed entry is a retry latch and survives the boundary"
    );
    // Session 2 in the same app run: a fresh harness
    // session on the same app, the photo re-seeded under
    // its deterministic message id, and the fetch asks
    // again instead of early-returning on the stranded
    // entry.
    let (mut app2, tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    make_real(&mut app);
    tx2.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.ensure_photo_fetch(photo_mid);
    assert_eq!(
        app.media.photo_fetch.get(&photo_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "the next session's fetch arms Loading again"
    );
    let refetched = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchPhoto { ref message_id, .. } if message_id.as_str() == "ph-1")
    });
    assert!(refetched, "the next session re-dispatches the photo fetch");
}

/// Crash twin of the
/// session-end test above. A crash restart never
/// traverses end_live_session, so the five Loading
/// entries must be released at the crash boundary too;
/// a Failed entry stays.
#[test]
pub(super) fn media_fetches_in_flight_at_a_crash_are_released_and_refetchable() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-2", BASE_TS + 1, false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(sticker_message("stk-1", false))).unwrap();
    tx.send(BackendEvent::MessageUpsert(voice_message("vn-1", BASE_TS + 2))).unwrap();
    tx.send(BackendEvent::MessageUpsert(video_message("vid-1", BASE_TS + 3, false, false)))
        .unwrap();
    let mut poster = video_message("vid-p", BASE_TS + 4, false, false);
    poster.poster_ref = Some(backend::PosterRef {
        direct_path: "/v/t62.7118-24/poster.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![11u8; 32],
        file_enc_sha256: vec![12u8; 32],
    });
    tx.send(BackendEvent::MessageUpsert(poster)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let photo_mid = message_id(CHAT_JID, "ph-1");
    let failed_mid = message_id(CHAT_JID, "ph-2");
    let sticker_mid = message_id(CHAT_JID, "stk-1");
    let voice_mid = message_id(CHAT_JID, "vn-1");
    let video_mid = message_id(CHAT_JID, "vid-1");
    let poster_mid = message_id(CHAT_JID, "vid-p");
    app.ensure_photo_fetch(photo_mid);
    app.ensure_sticker_fetch(sticker_mid);
    app.toggle_voice(voice_mid);
    app.ensure_video_fetch(video_mid, false);
    app.ensure_poster_fetch(poster_mid);
    app.ensure_photo_fetch(failed_mid);
    tx.send(BackendEvent::PhotoFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-2".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.media.photo_fetch.get(&photo_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the photo fetch is in flight"
    );
    assert_eq!(
        app.media.sticker_fetch.get(&sticker_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the sticker fetch is in flight"
    );
    assert_eq!(
        app.media.voice_fetch.get(&voice_mid),
        Some(&crate::state::VoiceFetchState::Loading),
        "control: the voice fetch is in flight"
    );
    assert_eq!(
        app.media.video_fetch.get(&video_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the video fetch is in flight"
    );
    assert_eq!(
        app.media.poster_fetch.get(&poster_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "control: the poster fetch is in flight"
    );
    assert_eq!(
        app.media.photo_fetch.get(&failed_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "control: the second photo's fetch failed"
    );
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    assert!(
        !app.media.photo_fetch.contains_key(&photo_mid),
        "the crashed run's photo Loading entry is released"
    );
    assert!(
        !app.media.sticker_fetch.contains_key(&sticker_mid),
        "the crashed run's sticker Loading entry is released"
    );
    assert!(
        !app.media.voice_fetch.contains_key(&voice_mid),
        "the crashed run's voice Loading entry is released"
    );
    assert!(
        !app.media.video_fetch.contains_key(&video_mid),
        "the crashed run's video Loading entry is released"
    );
    assert!(
        !app.media.poster_fetch.contains_key(&poster_mid),
        "the crashed run's poster Loading entry is released"
    );
    assert_eq!(
        app.media.photo_fetch.get(&failed_mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a Failed entry is a retry latch and survives the boundary"
    );
    while cmd_rx.try_recv().is_ok() {}
    app.ensure_photo_fetch(photo_mid);
    assert_eq!(
        app.media.photo_fetch.get(&photo_mid),
        Some(&crate::state::PhotoFetchState::Loading),
        "the restarted run's fetch arms Loading again"
    );
    let refetched = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchPhoto { ref message_id, .. } if message_id.as_str() == "ph-1")
    });
    assert!(refetched, "the restarted run re-dispatches the photo fetch");
}

/// A synced sticker's
/// by-reference fetch is armed in the picker's in-flight
/// set on dispatch and removed only by the ended
/// session's StickerRefBytes / StickerRefFetchFailed
/// arms, and the picker's row queues a fetch only for a
/// hash outside that set. Unlike the five media fetch
/// maps released, end_live_session never clears
/// this set, so a hash in flight at logout is never
/// re-asked in the next session.
#[test]
pub(super) fn a_synced_sticker_fetch_in_flight_at_session_end_is_reasked_in_the_next_session() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    // Session 1: the fetch leaves and stays in flight,
    // staged exactly as the picker stages it after a
    // successful FetchStickerByRef dispatch: the hash
    // sits in the in-flight set with no texture, no
    // bytes and no failure entry.
    app.conversation.picker.synced_sticker_fetching.insert("a22-sticker-hash".to_owned());
    assert!(
        app.conversation.picker.synced_sticker_fetching.contains("a22-sticker-hash"),
        "control: the set contains the hash"
    );
    // The session ends with the fetch unsettled: its
    // outcome events can never arrive now.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating assert: the in-flight set goes with
    // the session, as the five media fetch maps do.
    assert!(
        app.conversation.picker.synced_sticker_fetching.is_empty(),
        "the ended session's synced sticker fetch mark is released"
    );
    // Session 2 in the same app run: a fresh harness
    // session on the same app, and the picker's fetch
    // guard passes for the hash again (no texture, no
    // bytes, not in flight, not failed), so its tile
    // re-asks instead of resting on the stranded mark.
    let (mut app2, _tx2, _ctx2, _cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    assert!(
        app.conversation.picker.synced_sticker_textures.get("a22-sticker-hash").is_none()
            && !app.conversation.picker.synced_sticker_bytes.contains_key("a22-sticker-hash")
            && !app.conversation.picker.synced_sticker_fetching.contains("a22-sticker-hash")
            && !app.conversation.picker.synced_sticker_failed.contains("a22-sticker-hash"),
        "the next session's picker guard re-asks for the hash"
    );
}

/// Crash twin of the
/// session-end test above.
#[test]
pub(super) fn a_synced_sticker_fetch_in_flight_at_a_crash_is_reasked_in_the_restarted_run() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    app.conversation.picker.synced_sticker_fetching.insert("a22-sticker-hash".to_owned());
    assert!(
        app.conversation.picker.synced_sticker_fetching.contains("a22-sticker-hash"),
        "control: the set contains the hash"
    );
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    assert!(
        app.conversation.picker.synced_sticker_fetching.is_empty(),
        "the crashed run's synced sticker fetch mark is released"
    );
    assert!(
        app.conversation.picker.synced_sticker_textures.get("a22-sticker-hash").is_none()
            && !app.conversation.picker.synced_sticker_bytes.contains_key("a22-sticker-hash")
            && !app.conversation.picker.synced_sticker_fetching.contains("a22-sticker-hash")
            && !app.conversation.picker.synced_sticker_failed.contains("a22-sticker-hash"),
        "the restarted run's picker guard re-asks for the hash"
    );
}

/// The
/// profile fetching marks are armed only on a dispatched
/// FetchBusinessProfile / FetchOwnBusinessProfile and
/// removed only in the fetched and failed arms, and both
/// ensure fns gate on them every frame. A mark stranded
/// by a session that ends mid-fetch must release at the
/// boundary; the failure latches are not touched here.
#[test]
pub(super) fn business_profile_fetches_in_flight_at_session_end_are_released_and_refetchable() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    // Session 1: both profile fetches leave and stay in
    // flight; another chat's recorded failure latched
    // earlier and is staged as the preservation control.
    app.ensure_business_profile(CHAT_JID);
    app.ensure_own_business_profile();
    app.panels
        .business
        .profiles_failed
        .insert("other@s.whatsapp.net".to_owned(), "boom".to_owned());
    let mut saw_profile = false;
    let mut saw_own = false;
    while let Ok(command) = cmd_rx.try_recv() {
        match command {
            BackendCommand::FetchBusinessProfile { .. } => saw_profile = true,
            BackendCommand::FetchOwnBusinessProfile => saw_own = true,
            _ => {}
        }
    }
    assert!(saw_profile, "control: the profile fetch left");
    assert!(saw_own, "control: the own profile fetch left");
    assert!(
        app.panels.business.profile_fetching.contains(CHAT_JID),
        "control: the dispatched fetch arms the fetching mark"
    );
    assert!(app.panels.business.own_profile_fetching, "control: the own fetching flag is armed");
    // The session ends with both fetches unsettled.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating asserts: both marks are released,
    // and the unrelated failure latch is untouched.
    assert!(
        app.panels.business.profile_fetching.is_empty(),
        "the ended session's fetching marks are released"
    );
    assert!(
        !app.panels.business.own_profile_fetching,
        "the ended session's own fetching flag clears"
    );
    assert_eq!(
        app.panels.business.profiles_failed.get("other@s.whatsapp.net").map(String::as_str),
        Some("boom"),
        "a recorded failure latch survives the boundary"
    );
    // Session 2 in the same app run: both ensures ask
    // again instead of gating on the stranded marks.
    let (mut app2, _tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    app.ensure_business_profile(CHAT_JID);
    app.ensure_own_business_profile();
    let mut saw_profile = false;
    let mut saw_own = false;
    while let Ok(command) = cmd_rx2.try_recv() {
        match command {
            BackendCommand::FetchBusinessProfile { .. } => saw_profile = true,
            BackendCommand::FetchOwnBusinessProfile => saw_own = true,
            _ => {}
        }
    }
    assert!(saw_profile, "the next session re-dispatches the profile fetch");
    assert!(saw_own, "the next session re-dispatches the own profile fetch");
}

/// Crash twin of the
/// session-end test above.
#[test]
pub(super) fn business_profile_fetches_in_flight_at_a_crash_are_released_and_refetchable() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.ensure_business_profile(CHAT_JID);
    app.ensure_own_business_profile();
    app.panels
        .business
        .profiles_failed
        .insert("other@s.whatsapp.net".to_owned(), "boom".to_owned());
    let mut saw_profile = false;
    let mut saw_own = false;
    while let Ok(command) = cmd_rx.try_recv() {
        match command {
            BackendCommand::FetchBusinessProfile { .. } => saw_profile = true,
            BackendCommand::FetchOwnBusinessProfile => saw_own = true,
            _ => {}
        }
    }
    assert!(saw_profile, "control: the profile fetch left");
    assert!(saw_own, "control: the own profile fetch left");
    assert!(
        app.panels.business.profile_fetching.contains(CHAT_JID),
        "control: the dispatched fetch arms the fetching mark"
    );
    assert!(app.panels.business.own_profile_fetching, "control: the own fetching flag is armed");
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    assert!(
        app.panels.business.profile_fetching.is_empty(),
        "the crashed run's fetching marks are released"
    );
    assert!(
        !app.panels.business.own_profile_fetching,
        "the crashed run's own fetching flag clears"
    );
    assert_eq!(
        app.panels.business.profiles_failed.get("other@s.whatsapp.net").map(String::as_str),
        Some("boom"),
        "a recorded failure latch survives the boundary"
    );
    app.ensure_business_profile(CHAT_JID);
    app.ensure_own_business_profile();
    let mut saw_profile = false;
    let mut saw_own = false;
    while let Ok(command) = cmd_rx.try_recv() {
        match command {
            BackendCommand::FetchBusinessProfile { .. } => saw_profile = true,
            BackendCommand::FetchOwnBusinessProfile => saw_own = true,
            _ => {}
        }
    }
    assert!(saw_profile, "the restarted run re-dispatches the profile fetch");
    assert!(saw_own, "the restarted run re-dispatches the own profile fetch");
}

/// A catalog page
/// fetch in flight when the session ends can never land
/// its fetched or failed arm, so the loading flag must
/// release at the boundary, leaving the loaded pages, the
/// cursor and any recorded failure as they were: a
/// surviving cursor then offers its page again through
/// the load-more row, which gates on the flag. A product
/// image in flight gets the media rule: its Loading entry
/// goes so the catalog paint can ask again, and a Failed
/// entry stays.
#[test]
pub(super) fn catalog_and_product_image_loads_in_flight_at_session_end_are_released() {
    const OTHER_JID: &str = "555@s.whatsapp.net";
    const IMAGE_URL: &str = "https://example.test/p1.jpg";
    const FAILED_URL: &str = "https://example.test/p2.jpg";
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: Some(IMAGE_URL.to_owned()),
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], Some("page-2".to_owned()));
    // The catalog paint arms the product image's Loading
    // state and queues its fetch, which never leaves in
    // this test: the fetch is in flight at the boundary.
    let tokens = app.tokens();
    let mut commands: Vec<BackendCommand> = Vec::new();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("catalog-session-end-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        crate::profile::business::catalog_body(
            &mut root,
            tokens,
            &mut app.panels.business,
            CHAT_JID,
            &mut commands,
        );
    });
    out.textures_delta.clear();
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::FetchProductImage { url } if url == IMAGE_URL
        )),
        "control: the paint queues the product image fetch"
    );
    assert!(
        matches!(
            app.panels.business.product_images.get(IMAGE_URL),
            Some(crate::state::ProductImageState::Loading)
        ),
        "control: the paint arms the image's Loading state"
    );
    // A second image's fetch settles Failed through its
    // real outcome arm: the preservation control.
    app.apply_product_image_fetch_failed(FAILED_URL.to_owned());
    // The next page's fetch leaves and stays in flight
    // (the load-more row's own staging, as in the
    // dispatch-failure test above), and another business's
    // first page is in flight in the opener's entry shape.
    if let Some(state) = app.panels.business.catalogs.get_mut(CHAT_JID) {
        state.loading = true;
    }
    app.panels.business.catalogs.insert(
        OTHER_JID.to_owned(),
        crate::state::CatalogState {
            products: Vec::new(),
            after: None,
            loading: true,
            failed: None,
            collections: None,
            collections_loading: false,
            landed: false,
        },
    );
    // The session ends with both page fetches and the
    // product image fetch unsettled.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating asserts: both loading flags release,
    // the landed page and its cursor survive, and the
    // image's Loading entry is gone while Failed stays.
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert!(!state.loading, "the ended session's catalog loading flag is released");
    assert_eq!(state.products.len(), 1, "the loaded page survives the boundary");
    assert_eq!(state.after.as_deref(), Some("page-2"), "the cursor survives the boundary");
    assert!(state.offers_next_page(), "the surviving cursor offers its page again");
    let other = app.panels.business.catalogs.get(OTHER_JID).expect("the other catalog exists");
    assert!(!other.loading, "the other catalog's loading flag is released too");
    assert!(
        other.fetch_plan().0,
        "the other catalog's first page never landed, so a reopen asks for it again \
             instead of reading the entry as a landed empty catalog"
    );
    assert!(
        !app.panels.business.product_images.contains_key(IMAGE_URL),
        "the ended session's product image Loading entry is released"
    );
    assert!(
        matches!(
            app.panels.business.product_images.get(FAILED_URL),
            Some(crate::state::ProductImageState::Failed)
        ),
        "a Failed product image entry survives the boundary"
    );
    // Session 2 in the same app run: the catalog paint
    // asks for the released image again instead of
    // early-returning on the stranded entry.
    let (mut app2, _tx2, _ctx2, _cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let tokens = app.tokens();
    let mut commands: Vec<BackendCommand> = Vec::new();
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("catalog-session-end-root-2"),
            egui::UiBuilder::new().max_rect(screen),
        );
        crate::profile::business::catalog_body(
            &mut root,
            tokens,
            &mut app.panels.business,
            CHAT_JID,
            &mut commands,
        );
    });
    out.textures_delta.clear();
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::FetchProductImage { url } if url == IMAGE_URL
        )),
        "the next session's paint re-queues the product image fetch"
    );
    assert!(
        matches!(
            app.panels.business.product_images.get(IMAGE_URL),
            Some(crate::state::ProductImageState::Loading)
        ),
        "the re-queued fetch arms Loading again"
    );
}

/// A collections fetch in flight
/// at session end strands collections forever when the
/// catalog page itself landed. fetch_plan gates the
/// collections leg on a recorded failure and there is no
/// in-flight flag for collections, so a state whose page
/// landed while its collections answer was still in
/// flight (collections None while collections_loading is set)
/// is left by end_live_session planning (false, false)
/// on reopen, and the leg is never re-asked.
#[test]
pub(super) fn a_collections_fetch_in_flight_at_session_end_is_reasked_on_reopen() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    // Session 1: opening the catalog for a chat with no
    // entry dispatches the page and collections fetches
    // together (the opener's missing-entry plan, in its
    // own order), through the dock dispatch machinery.
    app.dispatch_dock_commands(vec![
        BackendCommand::FetchCollections { chat_jid: CHAT_JID.to_owned() },
        BackendCommand::FetchCatalog { chat_jid: CHAT_JID.to_owned(), after: None },
    ]);
    let saw_collections = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchCollections { ref chat_jid } if chat_jid == CHAT_JID)
    });
    assert!(saw_collections, "control: the collections fetch left");
    // Only the catalog page lands, with one visible
    // product; no collections answer is ever delivered,
    // so the dispatched collections fetch is still in
    // flight when the session ends.
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], None);
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert_eq!(state.products.len(), 1, "control: the catalog page landed");
    assert!(state.collections.is_none(), "control: no collections answer landed");
    assert!(state.collections_loading, "control: the collections fetch is still in flight");
    // The session ends with the collections fetch
    // unsettled: its answer can never arrive now.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Session 2 in the same app run: a fresh harness
    // session on the same app, exactly as the shipped
    // session-end tests install it.
    let (mut app2, _tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    // Reopen leg: the opener follows the state's fetch
    // plan, queueing a collections command only when the
    // plan's collections leg is set.
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    let plan = state.fetch_plan();
    let (fetch_catalog, fetch_collections) = plan;
    let mut commands: Vec<BackendCommand> = Vec::new();
    if fetch_collections {
        commands.push(BackendCommand::FetchCollections { chat_jid: CHAT_JID.to_owned() });
    }
    if fetch_catalog {
        commands.push(BackendCommand::FetchCatalog { chat_jid: CHAT_JID.to_owned(), after: None });
    }
    app.dispatch_dock_commands(commands);
    let reasked = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchCollections { ref chat_jid } if chat_jid == CHAT_JID)
    });
    assert!(
        plan == (false, true) || reasked,
        "a collections fetch in flight at session end is re-asked on reopen: fetch_plan is {:?} and no FetchCollections command was queued",
        plan
    );
}

/// Crash twin of the
/// session-end test above.
#[test]
pub(super) fn a_collections_fetch_in_flight_at_a_crash_is_reasked_in_the_restarted_run() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.dispatch_dock_commands(vec![
        BackendCommand::FetchCollections { chat_jid: CHAT_JID.to_owned() },
        BackendCommand::FetchCatalog { chat_jid: CHAT_JID.to_owned(), after: None },
    ]);
    let saw_collections = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchCollections { ref chat_jid } if chat_jid == CHAT_JID)
    });
    assert!(saw_collections, "control: the collections fetch left");
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], None);
    // A page fetch is also in flight at the crash, staged
    // as the load-more row stages it in the shipped
    // catalog test.
    if let Some(state) = app.panels.business.catalogs.get_mut(CHAT_JID) {
        state.loading = true;
    }
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert_eq!(state.products.len(), 1, "control: the catalog page landed");
    assert!(state.collections.is_none(), "control: no collections answer landed");
    assert!(state.collections_loading, "control: the collections fetch is in flight");
    assert!(state.loading, "control: the catalog page fetch is in flight");
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert!(!state.loading, "the crashed run's catalog loading flag is released");
    assert!(!state.collections_loading, "the crashed run's collections loading flag is released");
    let plan = state.fetch_plan();
    assert_eq!(plan, (false, true), "the restarted run's plan re-asks the collections fetch");
    let (fetch_catalog, fetch_collections) = plan;
    let mut commands: Vec<BackendCommand> = Vec::new();
    if fetch_collections {
        commands.push(BackendCommand::FetchCollections { chat_jid: CHAT_JID.to_owned() });
    }
    if fetch_catalog {
        commands.push(BackendCommand::FetchCatalog { chat_jid: CHAT_JID.to_owned(), after: None });
    }
    app.dispatch_dock_commands(commands);
    let reasked = std::iter::from_fn(|| cmd_rx.try_recv().ok()).any(|command| {
        matches!(command, BackendCommand::FetchCollections { ref chat_jid } if chat_jid == CHAT_JID)
    });
    assert!(reasked, "the restarted run re-dispatches the collections fetch");
}

/// A completed link resets pair_code_shown,
/// so a later session's code mode can reach the number
/// form again.
#[test]
pub(super) fn pair_code_shown_resets_when_the_link_completes() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_code_shown = true;
    tx.send(BackendEvent::PairCode { code: "12345678".to_owned() }).unwrap();
    tx.send(BackendEvent::Connected { account: "Ada".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.pair_code_shown, "the shown latch resets when the link completes");
}

/// A pair-code request the
/// backend refuses returns the panel to the number form:
/// the failure settles the status, and pair_code_shown
/// resets with it, on the Error leg.
#[test]
pub(super) fn a_failed_pair_code_request_returns_the_panel_to_the_number_form() {
    // Error leg: the backend refused the dispatched request.
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::WaitingQr;
        session.pair_code = None;
        session.pair_code_at = None;
    }
    tx.send(BackendEvent::Error { message: "Pairing code request failed: rejected".to_owned() })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        matches!(app.session.live.as_ref().unwrap().status, crate::live::LinkStatus::Failed(_)),
        "control: the refusal lands as the failed status"
    );
    assert!(
        !app.session.pair_code_shown,
        "a refused pair-code request returns the panel to the number form"
    );
}

/// At the 320x480 minimum window the connect
/// column's pairing-mode switch stays reachable: the
/// column scrolls, and after scrolling it paints inside
/// the window.
#[test]
pub(super) fn connect_column_fits_the_minimum_window() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::WaitingQr;
        session.qr = Some(backend::qr_matrix("2@qc1665,deadbeef").unwrap());
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut frame = 0u32;
    let mut switch_rect = None;
    for _ in 0..12 {
        frame += 1;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.05),
            events: vec![
                egui::Event::PointerMoved(egui::pos2(160.0, 240.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("connect-153-root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_connect(&mut root);
        });
        out.textures_delta.clear();
        switch_rect = out.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) if t.galley.job.text.contains("Log in with phone number") => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        });
        if switch_rect.is_some_and(|r| r.top() >= 0.0 && r.bottom() <= 480.0) {
            break;
        }
    }
    let switch = switch_rect.expect("the mode switch paints");
    assert!(
        switch.top() >= 0.0 && switch.bottom() <= 480.0,
        "the mode switch {switch:?} escapes the 320x480 window"
    );
}

/// A starred message drained by
/// a local echo push during a deferred flush keeps
/// its star at the flush.
#[test]
pub(super) fn a_starred_message_drained_by_an_echo_push_keeps_its_star_at_the_flush() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let msg =
        LiveMessage::text("x1", CHAT_JID, Some("Sender".to_owned()), "secret", BASE_TS, false);
    app.session.event_batch.active = true;
    app.apply_message_upsert(&msg);
    let mid = crate::live::message_id(CHAT_JID, "x1");
    app.apply_star_changed(chat_id, mid, "x1", true);
    {
        let session = app.session.live.as_mut().unwrap();
        let entry = session.messages.entry(chat_id).or_default();
        for i in 0..249 {
            entry.push((
                BASE_TS + 10 + i64::from(i),
                Message::theirs(
                    crate::live::message_id(CHAT_JID, &format!("f{i}")),
                    "Sender",
                    "filler",
                    "..",
                ),
            ));
        }
    }
    app.session.event_batch.flush_pending = true;
    app.session.event_batch.flush_step = FlushStep::SortMessages;
    let mut echo = Message::mine(
        crate::live::message_id(CHAT_JID, "echo-1"),
        "echo".to_owned(),
        String::new(),
    );
    echo.delivery = Some(core::model::Delivery::Sending);
    app.push_local_message(chat_id, BASE_TS + 300, echo);
    app.session.event_batch.flush_step = FlushStep::StoreWrites;
    app.finish_event_batch();
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    let row = rows.iter().find(|(m, _)| m.body == "secret");
    assert!(row.is_some(), "the drained row is archived");
    assert!(row.unwrap().1 & store::FLAG_STARRED != 0, "and it keeps its star");
}

/// A fresh history upsert adopts a wire count
/// verbatim, u32::MAX included; one live arrival must not
/// overflow the badge increment (a debug panic, a silent
/// wrap to 0 in release).
#[test]
pub(super) fn an_arrival_at_a_max_unread_count_saturates_the_badge() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(history_upsert_varied(u32::MAX, BASE_TS, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), u32::MAX, "the wire count is adopted verbatim");

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "u60-a",
        CHAT_JID,
        Some("Sender".to_owned()),
        "ping",
        BASE_TS + 60,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), u32::MAX, "the badge saturates instead of wrapping");
}

/// The duplicate collapse removes the Failed
/// echo the preview memo names when the echo's send-time
/// stamp is strictly greater than the confirmed row's
/// server stamp, leaving a dead memo entry; the confirmed
/// row's later edits must still move the preview.
#[test]
pub(super) fn a_duplicate_collapse_of_the_memo_source_keeps_the_confirmed_rows_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let confirmed_id = message_id(CHAT_JID, "proto-P");
    {
        let session = app.session.live.as_mut().unwrap();
        let confirmed = Message {
            delivery: Some(Delivery::Sent),
            ..Message::mine(confirmed_id, "v1".to_owned(), "10:00")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 100, confirmed));
        let echo = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_021, "v1".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 220, echo));
    }
    app.session.protocol_ids.insert(9_000_021, "proto-P".to_owned());
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview = "v1".to_owned();

    // An older peer upsert drives the placement judgment:
    // the cold compute names the echo, the unique newest.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "older-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 220, 9_000_021, None)),
        "the memo names the echo before the collapse"
    );

    // The collapsing edit: the confirmed row's own upsert.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v2",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(
        rows.iter().filter(|(_, m)| m.id == confirmed_id).count(),
        1,
        "the echo collapsed into the confirmed row"
    );
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "v2", "the confirmed row's edit moves the preview");
    assert_eq!(store_row(&app).preview, "v2", "and the archive preview follows");
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 100, confirmed_id, None)),
        "the memo names the surviving row after the collapse"
    );

    // A second identical re-upsert must also move it.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v3",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "v3", "a later re-upsert still moves the preview");
}

/// With the echo
/// stamped at the confirmed row's own stamp (a tie), item
/// 52's tie leg adopts the confirmed row and the preview
/// moves correctly even on the unmodified tree.
#[test]
pub(super) fn a_duplicate_collapse_at_a_tied_stamp_keeps_the_confirmed_rows_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let confirmed_id = message_id(CHAT_JID, "proto-P");
    {
        let session = app.session.live.as_mut().unwrap();
        let confirmed = Message {
            delivery: Some(Delivery::Sent),
            ..Message::mine(confirmed_id, "v1".to_owned(), "10:00")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 100, confirmed));
        let echo = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_021, "v1".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 100, echo));
    }
    app.session.protocol_ids.insert(9_000_021, "proto-P".to_owned());
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview = "v1".to_owned();

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v2",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.iter().filter(|(_, m)| m.id == confirmed_id).count(), 1);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "v2", "the tied collapse keeps the preview fresh");
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 100, confirmed_id, None)),
        "the memo names the surviving row after the tied collapse"
    );
}

/// The same dead
/// memo via collapse_failed_echo on the receipt path,
/// which runs no freshness judgment at all; the confirmed
/// row's next upsert must still move the preview.
#[test]
pub(super) fn a_receipt_collapse_of_the_memo_source_keeps_the_confirmed_rows_edits_fresh() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let confirmed_id = message_id(CHAT_JID, "proto-P");
    {
        let session = app.session.live.as_mut().unwrap();
        let confirmed = Message {
            delivery: Some(Delivery::Sent),
            ..Message::mine(confirmed_id, "v1".to_owned(), "10:00")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 100, confirmed));
        let echo = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_021, "v1".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 220, echo));
    }
    app.session.protocol_ids.insert(9_000_021, "proto-P".to_owned());
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview = "v1".to_owned();

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "older-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "older",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 220, 9_000_021, None)),
        "the memo names the echo before the collapse"
    );

    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["proto-P".to_owned()],
        kind: ReceiptKind::Delivered,
        at: BASE_TS + 240,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(
        rows.iter().filter(|(_, m)| m.id == confirmed_id).count(),
        1,
        "the receipt collapsed the echo into the confirmed row"
    );

    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-P",
        CHAT_JID,
        None,
        "v2",
        BASE_TS + 100,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "v2", "the confirmed row's edit moves the preview");
    assert_eq!(store_row(&app).preview, "v2", "and the archive preview follows");
    assert_eq!(
        app.chatlist.preview_sources.get(&chat_id),
        Some(&(BASE_TS + 100, confirmed_id, None)),
        "the memo names the surviving row after the collapse"
    );
}

/// A revoked media message's preview is the placeholder
/// alone: the tombstone contributes no media label, in
/// the mirror refresh and the archive refresh alike, or
/// the row paints "Photo This message was deleted".
#[test]
pub(super) fn a_revoked_media_message_drops_its_preview_media_label() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mut live = LiveMessage::text(
        "p1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "sunset",
        BASE_TS + 100,
        false,
    );
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Photo,
        caption: "sunset".to_owned(),
        seconds: 0,
        size_bytes: 42_000,
    };
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(
        chat.preview_media,
        Some(core::model::PreviewMedia::Photo),
        "control: the photo names its media kind in the preview"
    );
    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "p1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "This message was deleted");
    assert_eq!(chat.preview_media, None, "a tombstone contributes no media label (mirror refresh)");
    assert_eq!(
        crate::chat_list::chat_preview_display(chat),
        "This message was deleted",
        "the painted line is the placeholder alone"
    );
    // Archive leg: with the mirror empty, the archive
    // recompute must reach the same anatomy.
    app.session.live.as_mut().unwrap().messages.remove(&chat_id);
    app.refresh_preview_from_archive(chat_id);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(
        chat.preview_media, None,
        "a tombstone contributes no media label (archive refresh)"
    );
}

#[test]
pub(super) fn a_paged_chat_keeps_the_preview_rules_past_the_retention_window() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    // A paged chat's mirror retains its whole history:
    // the retention trim exempts it for the session, so
    // the preview rules must hold on a vec far past the
    // 250-row window (and the freshness judgment must
    // not need to scan it per upsert).
    app.session.live.as_mut().unwrap().paged_chats.insert(chat_id);
    for i in 0..260_i64 {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            format!("p{i}"),
            CHAT_JID,
            Some("Sender".to_owned()),
            format!("page body {i}"),
            BASE_TS + i,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let held = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap().len();
    assert_eq!(held, 260, "the paged mirror retains the whole history");
    for (id, body) in [("tie-a", "A body"), ("tie-b", "B body")] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            id,
            CHAT_JID,
            Some("Sender".to_owned()),
            body,
            BASE_TS + 300,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "B body", "the later tied message is the preview");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "tie-a",
        CHAT_JID,
        Some("Sender".to_owned()),
        "A edited",
        BASE_TS + 300,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "B body", "the tied non-source edit does not steal it");
    let b_id = crate::live::message_id(CHAT_JID, "tie-b");
    app.apply_message_deleted_for_me(chat_id, CHAT_JID, b_id, "tie-b");
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "A edited", "deleting the source falls back to the survivor");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "tie-a",
        CHAT_JID,
        Some("Sender".to_owned()),
        "A edited twice",
        BASE_TS + 300,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "A edited twice", "the survivor's edit moves the preview");
    assert_eq!(store_row(&app).preview, "A edited twice", "the archive preview agrees");
}

#[test]
pub(super) fn a_delete_for_me_beyond_the_mirror_falls_the_preview_back_to_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let survivor = LiveMessage::text(
            "survivor-id",
            CHAT_JID,
            Some("Sender".to_owned()),
            "survivor text",
            BASE_TS + 10,
            false,
        );
        let newest = LiveMessage::text(
            "newest-id",
            CHAT_JID,
            Some("Sender".to_owned()),
            "deleted newest",
            BASE_TS + 100,
            false,
        );
        store.upsert_message(&survivor, 0).unwrap();
        store.upsert_message(&newest, 0).unwrap();
        let mut row = store_row(&app);
        row.preview = "deleted newest".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "deleted newest".to_string();
    let msg_id = crate::live::message_id(CHAT_JID, "newest-id");
    app.apply_message_deleted_for_me(chat_id, CHAT_JID, msg_id, "newest-id");
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        preview, "survivor text",
        "the mirror preview falls back to the archive's newest survivor"
    );
    assert_eq!(store_row(&app).preview, "survivor text", "the archive preview follows");
}

#[test]
pub(super) fn a_clear_beyond_the_mirror_empties_the_preview() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let only = LiveMessage::text(
            "cleared-id",
            CHAT_JID,
            Some("Sender".to_owned()),
            "cleared text",
            BASE_TS + 10,
            false,
        );
        store.upsert_message(&only, 0).unwrap();
        let mut row = store_row(&app);
        row.preview = "cleared text".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "cleared text".to_string();
    app.apply_chat_cleared(chat_id, CHAT_JID, true, None);
    let preview = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(preview, "", "the mirror preview empties with the archive");
    assert_eq!(store_row(&app).preview, "", "the archive preview empties too");
}
/// An edit re-upsert of the surviving newest message
/// still moves the preview after a newer message was
/// deleted: the session's activity stamp is monotonic
/// and keeps naming the deleted message, so freshness
/// is judged against the newest message the mirror
/// still holds, not against the stamp.
#[test]
pub(super) fn an_edit_of_the_surviving_newest_moves_the_preview_after_a_delete() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.apply_message_upsert(&LiveMessage::text(
        "e1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "first version",
        BASE_TS + 100,
        false,
    ));
    app.apply_message_upsert(&LiveMessage::text(
        "e2",
        CHAT_JID,
        Some("Sender".to_owned()),
        "temporary newest",
        BASE_TS + 200,
        false,
    ));
    app.apply_message_deleted_for_me(chat_id, CHAT_JID, message_id(CHAT_JID, "e2"), "e2");
    let mirror = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(mirror, "first version", "the delete falls the preview back");
    app.apply_message_upsert(&LiveMessage::text(
        "e1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "edited version",
        BASE_TS + 100,
        false,
    ));
    let mirror = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(mirror, "edited version", "mirror preview after the edit");
    assert_eq!(store_row(&app).preview, "edited version", "archive preview after the edit");
}

/// The seed rule is scoped to seeded chats: a history
/// message in a chat the payload never seeded (it was
/// created by live traffic) still increments, because no
/// count ever covered it.
#[test]
pub(super) fn history_message_in_an_unseeded_chat_still_increments() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mut msg =
        LiveMessage::text("h1", CHAT_JID, Some("Sender".to_owned()), "backfilled", BASE_TS, false);
    msg.from_history = true;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "no seed ever covered this chat's messages");
    assert_eq!(store_row(&app).unread, 1);
}

/// Reading a chat sends the app-state read patch
/// (MarkChatRead) whether or not the read-receipts toggle
/// allows the per-message receipts: the patch syncs state
/// between the user's own devices, the toggle governs ticks
/// shown to other people. With the toggle on, both go out.
#[test]
pub(super) fn engagement_sends_the_read_patch_with_or_without_receipts() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let arrival = |pid: &str, ts: i64| {
        BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            "unread",
            ts,
            false,
        ))
    };
    tx.send(arrival("u1", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1);

    app.settings.read_receipts = false;
    app.chatlist.selected_chat = chat_id;
    assert_eq!(app.note_read_engagement(), 1, "the queued message is marked");
    // Other commands (a presence subscription for the open
    // chat) may share the channel; the claim is about which
    // read commands are among them.
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        sent.contains(&BackendCommand::MarkChatRead { chat_jid: CHAT_JID.to_owned() }),
        "the read patch goes out even with receipts off: {sent:?}"
    );
    // Since the receipts go out too: the library
    // downgrades them to read-self for the user's own
    // devices when the toggle is off, exactly like
    // WhatsApp, so the app no longer suppresses them.
    assert!(
        sent.contains(&BackendCommand::MarkAsRead {
            chat_jid: CHAT_JID.to_owned(),
            sender_jid: None,
            message_ids: vec!["u1".to_owned()],
        }),
        "the receipts follow even with the toggle off: {sent:?}"
    );
    // The conversation caller adopts the read locally, as
    // it does on the real engagement path.
    app.apply_chat_read_changed(chat_id, true, 0);
    assert_eq!(chat_unread(&app), 0, "the local badge clears with the mark");

    tx.send(arrival("u2", BASE_TS + 60)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1);
    app.settings.read_receipts = true;
    assert_eq!(app.note_read_engagement(), 1);
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    let patch_at = sent
        .iter()
        .position(|c| *c == BackendCommand::MarkChatRead { chat_jid: CHAT_JID.to_owned() });
    let receipts_at = sent.iter().position(|c| {
        *c == BackendCommand::MarkAsRead {
            chat_jid: CHAT_JID.to_owned(),
            sender_jid: None,
            message_ids: vec!["u2".to_owned()],
        }
    });
    assert!(patch_at.is_some(), "the read patch goes out with receipts on too: {sent:?}");
    assert!(receipts_at.is_some(), "and the receipts follow when allowed: {sent:?}");
    assert!(
        patch_at < receipts_at,
        "the patch is sent before the receipts it accompanies: {sent:?}"
    );
}

/// The badge stands at
/// a seeded count whose messages are not in this session's
/// receipt queue (the queue starts empty on every start).
/// A genuine read action must still clear the badge in the
/// mirror and the archive, send exactly one MarkChatRead
/// patch, and send no MarkAsRead at all.
#[test]
pub(super) fn engagement_clears_a_seeded_badge_with_an_empty_receipt_queue() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(counted_upsert(281)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    assert_eq!(chat_unread(&app), 281, "the seeded count stands");
    assert!(
        app.session.unread_live.get(&chat_id).is_none_or(Vec::is_empty),
        "nothing is queued for receipts in this session"
    );
    app.chatlist.selected_chat = chat_id;
    assert_eq!(
        app.note_read_engagement(),
        0,
        "no per-message receipts are marked, because none are queued"
    );
    assert_eq!(chat_unread(&app), 0, "the engagement itself clears the badge");
    assert_eq!(store_row(&app).unread, 0, "and the archive row follows");
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    let patches = sent
        .iter()
        .filter(|c| **c == BackendCommand::MarkChatRead { chat_jid: CHAT_JID.to_owned() })
        .count();
    assert_eq!(patches, 1, "exactly one read patch goes out: {sent:?}");
    assert!(
        !sent.iter().any(|c| matches!(c, BackendCommand::MarkAsRead { .. })),
        "no receipts go out for an empty queue: {sent:?}"
    );
}

/// the group shape of the same
/// manifestation (the owner's report was group-heavy): a
/// group chat's seeded badge with an empty receipt queue
/// clears on engagement exactly like a direct chat's, in
/// the mirror and the archive, with one read patch and no
/// per-message receipts.
#[test]
pub(super) fn engagement_clears_a_seeded_group_badge_with_an_empty_receipt_queue() {
    const GROUP_JID: &str = "120363412811529147@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP_JID.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 16,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(GROUP_JID);
    let unread_of = |app: &App| {
        app.chatlist.chats.iter().find(|c| c.id == chat_id).expect("group exists").unread
    };
    assert_eq!(unread_of(&app), 16, "the seeded group count stands");
    app.chatlist.selected_chat = chat_id;
    assert_eq!(app.note_read_engagement(), 0, "no receipts are queued to mark");
    assert_eq!(unread_of(&app), 0, "the engagement clears the group badge");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let row = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .expect("the group reached the archive");
    assert_eq!(row.unread, 0, "and the archive row follows");
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    let patches = sent
        .iter()
        .filter(|c| **c == BackendCommand::MarkChatRead { chat_jid: GROUP_JID.to_owned() })
        .count();
    assert_eq!(patches, 1, "exactly one read patch goes out: {sent:?}");
    assert!(
        !sent.iter().any(|c| matches!(c, BackendCommand::MarkAsRead { .. })),
        "no receipts go out for an empty queue: {sent:?}"
    );
}

/// A chat deleted on the phone leaves everywhere it exists
/// locally: the chat list, the session mirror and helper
/// maps, and the archive rows; the open selection moves to
/// a surviving chat, other chats are untouched, and the
/// adoption itself sends nothing back (the presence watch
/// following the moved selection aside).
#[test]
pub(super) fn server_chat_deleted_removes_the_chat_everywhere() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    tx.send(arrival_upsert_jid(OTHER_JID)).unwrap();
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "d1");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "d1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "delete me",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(app.conversation.conversation.len(), 1, "the doomed chat is open");

    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    assert!(app.chatlist.chats.iter().all(|c| c.id != chat_id), "the chat leaves the list");
    assert_eq!(app.chatlist.chats.len(), 1, "the other chat stays");
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.messages.contains_key(&chat_id), "the mirror drops its messages");
    assert!(!session.jids.contains_key(&chat_id), "and its JID mapping");
    assert!(!session.times.contains_key(&chat_id), "and its activity stamp");
    assert!(!session.flags.contains_key(&mid), "and its message flags");
    assert!(!app.session.protocol_ids.contains_key(&mid), "and its protocol-id entry");
    assert!(!app.session.unread_live.contains_key(&chat_id), "and its pending receipts");
    let store = session.store.as_ref().unwrap();
    assert!(
        store.chats().unwrap().iter().all(|c| c.jid != CHAT_JID),
        "the archive chat row is gone"
    );
    assert!(store.messages(CHAT_JID).unwrap().is_empty(), "and its archive messages");
    assert_eq!(store.chats().unwrap().len(), 1, "the other archive row stays");
    assert_eq!(app.chatlist.selected_chat, jid_id(OTHER_JID), "the selection moves to a survivor");
    assert!(
        app.conversation.conversation.is_empty(),
        "the open conversation follows the selection"
    );
    // The adoption itself sends nothing back. The only
    // commands on the channel are the presence watch
    // following the moved selection: it subscribes to the
    // survivor now open in the deleted chat's place.
    while let Ok(command) = cmd_rx.try_recv() {
        assert!(
            matches!(command, BackendCommand::SetPresenceSubscription { .. }),
            "adopting a deletion sent a command beyond the presence watch"
        );
    }
}

/// A chat cleared on the phone empties here too, on the
/// clear's own terms: messages past the bound survive,
/// starred messages survive a keep-starred clear, and the
/// chat itself (row, settings, list position) is exactly
/// as it was. A second, unbounded delete-starred clear
/// takes the rest. Nothing is sent back at any point.
#[test]
pub(super) fn server_chat_cleared_empties_messages_but_keeps_the_chat() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    // Settings the clear must not disturb, set the way the
    // server reports them.
    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true }).unwrap();
    tx.send(BackendEvent::MuteChanged {
        chat_jid: CHAT_JID.to_owned(),
        muted: true,
        mute_until: 0,
    })
    .unwrap();
    for (pid, body, ts) in
        [("c1", "first", BASE_TS), ("c2", "starred", BASE_TS + 60), ("c3", "newest", BASE_TS + 120)]
    {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            body,
            ts,
            false,
        )))
        .unwrap();
    }
    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "c2".to_owned(),
        starred: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(app.conversation.conversation.len(), 3, "the chat is open with all three messages");
    // One settle frame: opening the conversation starts
    // its presence watch (a subscription command), which
    // belongs to the opening, not to the server events
    // measured below.
    app.poll_backend(&ctx);
    while cmd_rx.try_recv().is_ok() {}

    // Keep-starred clear bounded at the starred message:
    // the plain message at the bound goes, the starred one
    // at the bound stays, the newer one is out of reach.
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: false,
        last_message_timestamp: Some(BASE_TS + 60),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_bodies(&app, chat_id), ["starred", "newest"]);
    assert_eq!(archived_bodies(&app), ["starred", "newest"], "the archive clears with the mirror");
    assert_eq!(
        app.conversation.conversation.len(),
        2,
        "the open conversation rebuilds without the cleared message"
    );
    assert!(
        !app.session.protocol_ids.contains_key(&message_id(CHAT_JID, "c1")),
        "the cleared message's helper entries go with it"
    );
    let chat =
        app.chatlist.chats.iter().find(|c| c.id == chat_id).expect("the chat stays in the list");
    assert!(chat.pinned && chat.muted, "its settings are untouched");
    assert_eq!(chat.preview, "newest", "the preview follows the newest survivor");
    let row = store_row(&app);
    assert!(row.pinned && row.muted, "the archive row keeps its settings");
    assert_eq!(row.preview, "newest", "and its preview follows too");
    assert_eq!(
        row.timestamp,
        BASE_TS + 120,
        "its list position input is the activity stamp the session already held"
    );
    assert!(cmd_rx.try_recv().is_err(), "adopting a clear sends nothing back");

    // An unbounded delete-starred clear takes the rest;
    // the chat still stays.
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: true,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(mirror_bodies(&app, chat_id).is_empty(), "the mirror empties");
    assert!(archived_bodies(&app).is_empty(), "and so does the archive");
    assert!(app.conversation.conversation.is_empty(), "the open conversation empties with it");
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).expect("the chat still stays");
    assert_eq!(chat.preview, "", "with nothing left, the preview empties");
    assert!(chat.pinned && chat.muted, "and its settings still survive");
    assert!(cmd_rx.try_recv().is_err(), "adopting a clear sends nothing back");
}

/// Seeds a saved download and a cached playback file for
/// one message in the real data dir, under the stem the
/// removal helpers match, and returns their paths. Any
/// leftover from an earlier run is removed first.
fn seed_media_files(chat_jid: &str, message_id: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let data_dir = backend::data_dir();
    backend::remove_download_for_message(&data_dir, chat_jid, message_id);
    let stem = backend::downloaded_media_stem(chat_jid, message_id);
    let download = data_dir.join("downloads").join(format!("{stem}.bin"));
    let cache = data_dir.join("video-cache").join(format!("{stem}.mp4"));
    std::fs::create_dir_all(download.parent().expect("the downloads dir")).unwrap();
    std::fs::create_dir_all(cache.parent().expect("the cache dir")).unwrap();
    std::fs::write(&download, b"media").unwrap();
    std::fs::write(&cache, b"media").unwrap();
    (download, cache)
}

/// A chat clear removes archive rows the
/// mirror never held (the deletion is keyed by the
/// event's JID); those rows' saved downloads and cached
/// playback files go with them (privacy audit A3), as
/// the mirrored rows' files already did. Before the
/// fix the download removal iterated only the mirrored
/// doomed set, so an unmirrored cleared message's
/// plaintext files stayed for the life of the install.
/// A starred row a keep-starred clear spares keeps its
/// files, like its row.
#[test]
pub(super) fn server_chat_cleared_removes_unmirrored_rows_media_files() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, body, ts) in [("u1", "plain", BASE_TS), ("u2", "starred", BASE_TS + 60)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            body,
            ts,
            false,
        )))
        .unwrap();
    }
    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "u2".to_owned(),
        starred: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Unmirror both rows: the archive holds them, the
    // mirror and the flag map hold nothing for them.
    let mids: Vec<u64> = ["u1", "u2"].iter().map(|pid| message_id(CHAT_JID, pid)).collect();
    {
        let session = app.session.live.as_mut().unwrap();
        for mid in &mids {
            session.flags.remove(mid);
        }
        if let Some(msgs) = session.messages.get_mut(&chat_id) {
            msgs.retain(|(_, m)| !mids.contains(&m.id));
        }
    }
    app.chatlist.selected_chat = 0;
    app.conversation.conversation.clear();
    assert_eq!(archived_bodies(&app), ["plain", "starred"], "the archive holds both rows");
    let (u1_download, u1_cache) = seed_media_files(CHAT_JID, "u1");
    let (u2_download, u2_cache) = seed_media_files(CHAT_JID, "u2");

    // A keep-starred clear takes the plain unmirrored
    // row and its files; the starred row and its files
    // are spared.
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: false,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(archived_bodies(&app), ["starred"], "the clear took the plain row");
    assert!(!u1_download.exists(), "the cleared row's saved download is removed");
    assert!(!u1_cache.exists(), "the cleared row's cached playback file is removed");
    assert!(u2_download.exists() && u2_cache.exists(), "the spared row's files survive");

    // A delete-starred clear takes the rest, files too.
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: true,
        last_message_timestamp: None,
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(archived_bodies(&app).is_empty(), "the archive empties");
    assert!(!u2_download.exists() && !u2_cache.exists(), "the starred row's files go too");
}

/// A message deleted for the account on the phone is
/// removed here too: exactly that message, from the
/// mirror, its helper entries, and the archive; its
/// neighbours and the chat are untouched, the open
/// conversation rebuilds, and deleting the newest message
/// moves the preview to the new newest. Nothing is sent
/// back.
#[test]
pub(super) fn server_message_deleted_for_me_removes_exactly_that_message() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    for (pid, body, ts) in
        [("m1", "one", BASE_TS), ("m2", "two", BASE_TS + 60), ("m3", "three", BASE_TS + 120)]
    {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            body,
            ts,
            false,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(app.conversation.conversation.len(), 3);
    // One settle frame: opening the conversation starts
    // its presence watch (a subscription command), which
    // belongs to the opening, not to the server events
    // measured below.
    app.poll_backend(&ctx);
    while cmd_rx.try_recv().is_ok() {}

    // The middle message goes; its neighbours stay.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "m2".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_bodies(&app, chat_id), ["one", "three"]);
    assert_eq!(archived_bodies(&app), ["one", "three"], "the archive removes it too");
    assert_eq!(app.conversation.conversation.len(), 2, "the open conversation rebuilds without it");
    assert!(
        !app.session.protocol_ids.contains_key(&message_id(CHAT_JID, "m2")),
        "its helper entries go with it"
    );
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview,
        "three",
        "the preview still shows the newest message"
    );
    assert!(cmd_rx.try_recv().is_err(), "adopting a delete-for-me sends nothing back");

    // Deleting the newest moves the preview back.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "m3".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_bodies(&app, chat_id), ["one"]);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview,
        "one",
        "the preview follows the new newest message"
    );
    assert_eq!(store_row(&app).preview, "one", "and the archive row follows");

    // A delete for a message that is not here changes
    // nothing and does not panic.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "nope".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_bodies(&app, chat_id), ["one"]);
    assert_eq!(archived_bodies(&app), ["one"]);
    assert!(cmd_rx.try_recv().is_err());
}

/// The other half of the merge rule: an upsert that does
/// carry the state (the fake's chat-action and LeaveGroup
/// echoes) still lands, so demo-mode flows that report
/// archive/pin through upserts keep working.
#[test]
pub(super) fn informed_upsert_still_lands() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);

    tx.send(state_upsert(true, true)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_archived(&app), "an informed upsert archives the mirror");
    assert!(chat_pinned(&app), "an informed upsert pins the mirror");
    assert!(archived_archived(&app), "and the archive row follows");
    assert!(archived_pinned(&app));
}

/// A call-link join whose
/// dispatch fails arms no outgoing-link flag, and a later
/// Connecting phase for a real chat is not adopted as a
/// link call.
#[test]
pub(super) fn a_call_link_join_on_a_dead_channel_arms_no_outgoing_link() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    drop(cmd_rx);
    app.join_call_link("https://call.whatsapp.com/dead-channel", false);
    assert!(!app.calls.outgoing_link, "a join that never left arms no outgoing-link flag");
    tx.send(BackendEvent::CallChanged {
        call_id: "call-c18-7".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        phase: backend::CallPhase::Connecting,
        seconds: 0,
        reason: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.calls.active.is_none(),
        "no link-shaped call is adopted for a real chat: {:?}",
        app.calls.active.as_ref().map(|c| (c.chat_id, c.link))
    );
}
/// A collections fetch whose
/// dispatch fails releases its collections loading flag,
/// and the released flag puts the collections leg back
/// in the reopen fetch plan.
#[test]
pub(super) fn a_collections_dispatch_failure_is_recorded_and_retried_on_reopen() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: None,
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], None);
    if let Some(state) = app.panels.business.catalogs.get_mut(CHAT_JID) {
        state.collections_loading = true;
    }
    drop(cmd_rx);
    app.dispatch_dock_commands(vec![BackendCommand::FetchCollections {
        chat_jid: CHAT_JID.to_owned(),
    }]);
    let state = app.panels.business.catalogs.get(CHAT_JID).expect("the catalog state exists");
    assert!(
        !state.collections_loading,
        "the dispatch failure releases the collections loading flag"
    );
    assert!(state.collections.is_none(), "the dispatch failure landed no collections answer");
    assert!(state.fetch_plan().1, "the released flag puts collections back in the reopen plan");
}

/// A
/// product image fetch queued by a catalog paint whose
/// dispatch fails releases the Loading state the paint
/// armed, the way the catalog leg does.
#[test]
pub(super) fn a_product_image_dispatch_failure_releases_the_loading_state() {
    let (mut app, _tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    const IMAGE_URL: &str = "https://example.test/p1.jpg";
    let visible = backend::LiveProduct {
        id: "p1".to_owned(),
        name: Some("Thing".to_owned()),
        description: None,
        price_amount_1000: None,
        sale_amount_1000: None,
        price_currency: None,
        availability: None,
        hidden: false,
        image_url: Some(IMAGE_URL.to_owned()),
    };
    app.apply_catalog_fetched(CHAT_JID.to_owned(), vec![visible], None);
    let tokens = app.tokens();
    let mut commands: Vec<BackendCommand> = Vec::new();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("catalog-adj18-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        crate::profile::business::catalog_body(
            &mut root,
            tokens,
            &mut app.panels.business,
            CHAT_JID,
            &mut commands,
        );
    });
    out.textures_delta.clear();
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::FetchProductImage { url } if url == IMAGE_URL
        )),
        "control: the paint queues the product image fetch"
    );
    assert!(
        matches!(
            app.panels.business.product_images.get(IMAGE_URL),
            Some(crate::state::ProductImageState::Loading)
        ),
        "control: the paint arms the image's Loading state"
    );
    drop(cmd_rx);
    app.dispatch_dock_commands(commands);
    assert!(
        matches!(
            app.panels.business.product_images.get(IMAGE_URL),
            Some(crate::state::ProductImageState::Failed)
        ),
        "a failed dispatch releases the image state to Failed, not stranded Loading"
    );
}

/// An order details fetch whose
/// dispatch fails does not strand the open dialog on
/// Loading: the dialog settles to Failed.
#[test]
pub(super) fn an_order_details_dispatch_failure_does_not_strand_the_dialog_loading() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let mut order =
        LiveMessage::text("ord-1", CHAT_JID, Some("Sender".to_owned()), "", BASE_TS, false);
    order.kind = backend::LiveMessageKind::Order {
        order_id: "order-1".to_owned(),
        token: "tok-1".to_owned(),
        item_count: 2,
        total_amount_1000: 5_000,
        currency: "IDR".to_owned(),
        status: "INQUIRY".to_owned(),
    };
    tx.send(BackendEvent::MessageUpsert(order)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(CHAT_JID, "ord-1");
    drop(cmd_rx);
    app.open_order_dialog(chat_id, mid);
    let dialog = app.panels.business.order_dialog.as_ref().expect("the order dialog opens");
    assert!(
        matches!(dialog.state, crate::state::OrderDialogState::Failed(_)),
        "a failed dispatch settles the dialog to Failed, not stranded Loading"
    );
}

/// A video
/// poster fetch whose dispatch fails records Failed, the
/// state the retry gestures re-run, never a stranded
/// Loading.
#[test]
pub(super) fn poster_fetch_releases_when_the_dispatch_fails() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    let mut live = video_message("vid-p", BASE_TS, false, false);
    live.poster_ref = Some(backend::PosterRef {
        direct_path: "/v/t62.7118-24/poster.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![11u8; 32],
        file_enc_sha256: vec![12u8; 32],
    });
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-p");
    drop(cmd_rx);
    app.ensure_poster_fetch(mid);
    assert_eq!(
        app.media.poster_fetch.get(&mid),
        Some(&crate::state::PhotoFetchState::Failed),
        "a failed poster dispatch records Failed, not a stranded Loading"
    );
}

/// A verified-name fetch whose
/// direct channel send fails keeps the identity
/// unchecked, so a later frame can ask again. The session
/// is made real first: a fake session never fetches.
#[test]
pub(super) fn a_verified_name_fetch_on_a_dead_channel_keeps_the_identity_unchecked() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    make_real(&mut app);
    drop(cmd_rx);
    app.ensure_verified_name(CHAT_JID);
    assert!(
        !app.session.live.as_ref().unwrap().verified_checked.contains(CHAT_JID),
        "a fetch that never left keeps the identity unchecked"
    );
}

/// The profile dock's reported
/// messages fetch must not spend its fetch-once mark on
/// a dispatch that never left. The fetch block lives
/// only in the dock paint path, so the dock is painted
/// the way the / 158 run_pass tests paint their
/// surfaces, with the chat staged as an own-admin group.
#[test]
pub(super) fn a_reported_messages_fetch_on_a_dead_channel_keeps_the_chat_unrequested() {
    const GROUP_JID: &str = "120363001234567892@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.groups.own_admin.insert(chat_id, true);
    app.chatlist.selected_chat = chat_id;
    drop(cmd_rx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(480.0, 800.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("reported-c18-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        app.draw_profile_dock(&mut root, false);
    });
    out.textures_delta.clear();
    assert!(
        !app.panels.groups.reported_requested.contains(&chat_id),
        "a reported-messages fetch that never left keeps the chat unrequested"
    );
}

/// A group
/// info save whose dispatch fails files no pending
/// snapshot, and cannot poison the next save: after a
/// live channel is re-seeded, a "Beta" save confirmed by
/// GroupInfoSaved lands "Beta" in the roster and the
/// archive, never the failed attempt's "Alpha".
#[test]
pub(super) fn a_group_info_save_on_a_dead_channel_files_no_pending_snapshot_and_cannot_poison_the_next_save(
) {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    drop(cmd_rx);
    app.save_group_info(chat_id);
    assert!(
        app.conversation.pending_group_info.is_empty(),
        "a save that never left files no snapshot"
    );
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.kind),
        Some(crate::state::NoticeKind::Error),
        "the notice kind is the dispatch error"
    );
    // Poisoning leg: a live command channel again, a new
    // subject, and the backend's confirmation.
    let (cmd_tx, _cmd_rx2) = std::sync::mpsc::channel::<BackendCommand>();
    app.session.live.as_mut().unwrap().channels.commands = cmd_tx;
    app.panels.group_subject_edit = "Beta".to_owned();
    app.save_group_info(chat_id);
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Beta", "the roster takes the confirmed save's subject");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Beta", "the archive takes the confirmed save's subject");
}

/// Seeds a live group chat
/// titled "Group" through a chat upsert and returns its
/// chat id.
pub(super) fn seed_group_chat_c18(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
    group_jid: &str,
) -> u64 {
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: group_jid.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
        preview: "hello".to_owned(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(app, ctx);
    let chat_id = jid_id(group_jid);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "the upsert seeds the group");
    chat_id
}

/// A clear whose dispatch fails
/// arms no pending clear. The entry is removed only by
/// the ChatCleared / ClearChatFailed arms, which a
/// command that never left can never produce.
#[test]
pub(super) fn a_clear_chat_on_a_dead_channel_arms_no_pending_clear() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.clear_chat(chat_id, true);
    assert!(
        app.conversation.pending_clears.is_empty(),
        "a clear that never left arms no pending clear"
    );
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.kind),
        Some(crate::state::NoticeKind::Error),
        "the notice is the dispatch error"
    );
}

/// A delete whose dispatch fails
/// arms no pending chat delete, for the same reason as
/// the clear above.
#[test]
pub(super) fn a_delete_chat_on_a_dead_channel_arms_no_pending_delete() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    drop(cmd_rx);
    app.delete_chat(chat_id);
    assert!(
        app.conversation.pending_chat_deletes.is_empty(),
        "a delete that never left arms no pending delete"
    );
}

/// A read-receipts toggle whose
/// dispatch fails keeps the known value; no PrivacyState
/// or failure answer can reconcile a command that never
/// left.
#[test]
pub(super) fn a_read_receipts_toggle_on_a_dead_channel_keeps_the_known_value() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    assert!(app.settings.read_receipts, "control: receipts start on");
    drop(cmd_rx);
    app.set_read_receipts(false);
    assert!(app.settings.read_receipts, "a toggle that never left keeps the known value");
}

/// The link-previews handover
/// in poll_workers must not mark the preference synced
/// when its dispatch fails, or no later frame re-issues
/// it. poll_workers takes the egui context the harness
/// already holds, so it is driven directly.
#[test]
pub(super) fn a_link_previews_handover_on_a_dead_channel_stays_unsynced() {
    let (mut app, _tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.settings.link_previews = true;
    assert_eq!(app.settings.link_previews_synced, None, "control: the session is untold");
    drop(cmd_rx);
    app.poll_workers(&ctx);
    assert_eq!(
        app.settings.link_previews_synced, None,
        "a handover that never left stays unsynced, so a later frame retries"
    );
}

/// The frame loop's group
/// member sync (sync_presence_watch) must not spend its
/// fetch-once mark on a dispatch that never left, on
/// either of two calls.
#[test]
pub(super) fn a_group_member_fetch_on_a_dead_channel_keeps_the_chat_unrequested() {
    const GROUP_JID: &str = "120363001234567891@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.chatlist.selected_chat = chat_id;
    drop(cmd_rx);
    app.sync_presence_watch();
    app.sync_presence_watch();
    assert!(
        !app.panels.groups.members_requested.contains(&chat_id),
        "a member fetch that never left keeps the chat unrequested"
    );
}

/// The fetched group member
/// state is session-scoped, so a member list fetched in
/// a session that ends must not ride into the next
/// session. On this tree live_members and the
/// fetch-once members_requested mark both survive
/// end_live_session, so the next session never refetches
/// the group and paints the ended session's roster.
#[test]
pub(super) fn a_member_fetch_from_an_ended_session_does_not_suppress_the_next_sessions_fetch() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.chatlist.selected_chat = chat_id;
    app.sync_presence_watch();
    tx.send(BackendEvent::GroupMembers {
        chat_jid: GROUP_JID.to_owned(),
        members: vec![(
            "6281111111111@s.whatsapp.net".to_owned(),
            "Alice Johnson".to_owned(),
            true,
            None,
        )],
        own_admin: true,
        own_label: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.panels.groups.live_members.contains_key(&chat_id),
        "control: the fetched member rows are stored"
    );
    assert_eq!(
        app.panels.groups.own_admin.get(&chat_id),
        Some(&true),
        "control: the fetched own-admin flag is stored"
    );
    assert!(
        app.panels.groups.members_requested.contains(&chat_id),
        "control: the member fetch is marked requested"
    );
    // The session ends: its event channel drops with it,
    // so the fetched state belongs to a dead session.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating asserts: nothing from the ended
    // session's fetch survives the boundary, so the next
    // session asks for the member list again.
    assert!(
        !app.panels.groups.live_members.contains_key(&chat_id),
        "the ended session's member rows do not survive the boundary"
    );
    assert!(
        !app.panels.groups.members_requested.contains(&chat_id),
        "the ended session's fetch-once mark does not suppress the next session's fetch"
    );
}

/// Crash twin of the
/// session-end test above.
#[test]
pub(super) fn a_member_fetch_from_a_crashed_run_does_not_suppress_the_restarted_runs_fetch() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.chatlist.selected_chat = chat_id;
    app.sync_presence_watch();
    tx.send(BackendEvent::GroupMembers {
        chat_jid: GROUP_JID.to_owned(),
        members: vec![(
            "6281111111111@s.whatsapp.net".to_owned(),
            "Alice Johnson".to_owned(),
            true,
            None,
        )],
        own_admin: true,
        own_label: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.panels.groups.live_members.contains_key(&chat_id),
        "control: the fetched member rows are stored"
    );
    assert_eq!(
        app.panels.groups.own_admin.get(&chat_id),
        Some(&true),
        "control: the fetched own-admin flag is stored"
    );
    assert!(
        app.panels.groups.members_requested.contains(&chat_id),
        "control: the member fetch is marked requested"
    );
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    assert!(
        !app.panels.groups.live_members.contains_key(&chat_id),
        "the crashed run's member rows do not survive the boundary"
    );
    assert!(
        !app.panels.groups.own_admin.contains_key(&chat_id),
        "the crashed run's own-admin flag does not survive the boundary"
    );
    assert!(
        !app.panels.groups.own_member_labels.contains_key(&chat_id),
        "the crashed run's own member labels do not survive the boundary"
    );
    assert!(
        !app.panels.groups.members_requested.contains(&chat_id),
        "the crashed run's fetch-once mark does not suppress the restarted run's fetch"
    );
}

/// A PrivacyState without the
/// statusprivacy keys must not spend the session's one
/// status-privacy ask on a dispatch that never left.
#[test]
pub(super) fn a_status_privacy_ask_on_a_dead_channel_stays_unasked() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    drop(cmd_rx);
    let mut map = std::collections::BTreeMap::new();
    map.insert("profilephoto".to_owned(), "all".to_owned());
    tx.send(BackendEvent::PrivacyState(map)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.panels.updates.status_privacy_synced,
        "an ask that never left stays unasked, so the next PrivacyState re-asks"
    );
}

#[test]
pub(super) fn a_qr_expiry_while_a_pair_code_is_on_screen_keeps_the_code_panel() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::CodeReady;
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at = Some(std::time::Instant::now());
    }
    tx.send(BackendEvent::QrExpired).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(
        matches!(session.status, crate::live::LinkStatus::CodeReady),
        "control: the held code's status survives the expiry"
    );
    assert_eq!(
        session.pair_code.as_deref(),
        Some("12345678"),
        "control: the held code survives the expiry"
    );
    assert!(app.session.pair_code_shown, "a pairing code still on screen keeps the code panel");
}

#[test]
pub(super) fn a_ban_while_a_pair_code_is_on_screen_clears_the_code_panel() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::CodeReady;
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at = Some(std::time::Instant::now());
    }
    tx.send(BackendEvent::TemporaryBan { code: 401 }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(
        matches!(session.status, crate::live::LinkStatus::Banned(401)),
        "control: the ban lands as the banned status"
    );
    assert!(!app.session.pair_code_shown, "a ban resets the shown latch");
    assert!(session.pair_code.is_none(), "a ban clears the held code");
}

#[test]
pub(super) fn a_logout_while_a_pair_code_is_on_screen_resets_the_latch_for_the_next_session() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::CodeReady;
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at = Some(std::time::Instant::now());
    }
    tx.send(BackendEvent::LoggedOut).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.pair_code_shown, "a logout resets the shown latch");
    app.start_live(&ctx, true, false);
    assert!(
        !app.session.pair_code_shown,
        "the next session starts on the number form, not the empty tiles"
    );
}

#[test]
pub(super) fn a_presence_subscribe_on_a_dead_channel_does_not_arm_the_watch() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    // The drain can legitimately arm the watch on its own:
    // the app selects the first chat as the session links
    // and syncs the watch as events land, all while the
    // channel is alive. Move the selection away first so
    // the watch is provably unarmed before the channel dies.
    app.chatlist.selected_chat = 0;
    app.sync_presence_watch();
    assert!(app.session.presence_watch.is_none(), "control: the watch is unarmed");
    drop(cmd_rx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.sync_presence_watch();
    assert!(
        app.session.presence_watch.is_none(),
        "no subscription left, so the watch stays unarmed"
    );
}

/// A second group info save
/// filed while the first is unsettled replaces the
/// pending subject, so the two confirmations land the
/// second save's subject, the one the server holds.
#[test]
pub(super) fn a_second_group_info_save_before_the_first_confirms_applies_the_second_subject() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    app.panels.group_subject_edit = "Beta".to_owned();
    app.save_group_info(chat_id);
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Beta", "the roster takes the second save's subject");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Beta", "the archive takes the second save's subject");
}

/// When the first
/// of two in-flight saves fails and the second succeeds,
/// the success still applies the second subject instead
/// of being stranded by the failure's pending removal.
#[test]
pub(super) fn a_group_info_failure_for_the_first_of_two_saves_does_not_strand_the_second() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    app.panels.group_subject_edit = "Beta".to_owned();
    app.save_group_info(chat_id);
    tx.send(BackendEvent::GroupInfoFailed {
        chat_jid: GROUP_JID.to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Beta", "the roster takes the surviving save's subject");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Beta", "the archive takes the surviving save's subject");
}

/// The group-info FIFO queue is session-scoped
/// state, so a save dispatched in a session that ends
/// before its outcome arrives must not ride into the next
/// session. On this tree the queue survives
/// end_live_session: session 2's "Beta" save queues behind
/// the stale "Alpha", and session 2's first GroupInfoSaved
/// pops and applies "Alpha" to the roster and the archive
/// while "Beta" stays queued.
#[test]
pub(super) fn a_group_info_save_from_an_ended_session_cannot_rename_the_next_session() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // Session 1: the "Alpha" save leaves and its subject
    // queues; no outcome ever arrives for it.
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetGroupInfo { subject, .. } => Some(subject),
        _ => None,
    });
    assert_eq!(left, Some(Some("Alpha".to_owned())), "control: the session 1 save left");
    assert_eq!(
        app.conversation.pending_group_info.get(&chat_id).map(|(_, queue)| queue.len()),
        Some(1),
        "control: the dispatched subject is queued"
    );
    // The session ends with the save unsettled: its event
    // channel drops with the session, so no outcome for
    // "Alpha" can ever be applied.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Session 2 in the same app run: a fresh harness
    // session on the same app (the pending queue lives on
    // the app, not the session), the group re-seeded under
    // its deterministic chat id, and a new subject saved
    // and confirmed.
    let (mut app2, tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let chat_id2 = seed_group_chat_c18(&mut app, &tx2, &ctx, GROUP_JID);
    assert_eq!(chat_id2, chat_id, "control: the re-seeded group keeps its chat id");
    app.panels.group_subject_edit = "Beta".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    let left = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetGroupInfo { subject, .. } => Some(subject),
        _ => None,
    });
    assert_eq!(left, Some(Some("Beta".to_owned())), "control: the session 2 save left");
    tx2.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: nothing from the ended
    // session survives into this one, and the one
    // confirmed save applies its own subject.
    assert!(
        app.conversation.pending_group_info.is_empty(),
        "the ended session's queued save is gone, not spent on the next session"
    );
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Beta", "the roster takes the session 2 save's subject");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Beta", "the archive takes the session 2 save's subject");
}

/// The member-label pending flag clears only in the
/// MemberLabelSet / MemberLabelFailed outcome events, so
/// a label set in a session that ends before its outcome
/// arrives must be released at the boundary. On this tree
/// the flag survives end_live_session, and after a relink
/// in the same app run it still equals the chat's
/// deterministic id, which is exactly the condition that
/// disables the editor's Save (panel.rs: the Save is the
/// only path that dispatches SetOwnMemberLabel, so no
/// outcome that could clear the flag can ever be produced
/// for that chat until the app restarts).
#[test]
pub(super) fn a_member_label_pending_from_an_ended_session_does_not_disable_save() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // Session 1: the label set leaves and arms the
    // pending flag; no outcome ever arrives for it.
    app.panels.groups.member_label_draft = "Crew".to_owned();
    app.set_own_member_label(chat_id);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetOwnMemberLabel { label, .. } => Some(label),
        _ => None,
    });
    assert_eq!(left, Some("Crew".to_owned()), "control: the label set left");
    assert_eq!(
        app.panels.groups.member_label_pending,
        Some(chat_id),
        "control: the dispatched set arms the pending flag"
    );
    // The session ends with the set unsettled: its event
    // channel drops with the session, so no outcome for it
    // can ever land.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Session 2 in the same app run: a fresh harness
    // session on the same app, the group re-seeded under
    // the same deterministic chat id the flag is keyed by.
    let (mut app2, tx2, _ctx2, _cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let chat_id2 = seed_group_chat_c18(&mut app, &tx2, &ctx, GROUP_JID);
    assert_eq!(chat_id2, chat_id, "control: the re-seeded group keeps its chat id");
    // Discriminating assert: the flag is released at the
    // boundary, so it no longer equals the relinked chat's
    // id and the editor's Save is enabled again.
    assert!(
        app.panels.groups.member_label_pending.is_none(),
        "the ended session's pending flag is released at the boundary"
    );
}

/// A backend crash is a second session boundary,
/// because the Crashed arm
/// restarts by re-issuing ConnectQr on the same session
/// object and never traverses end_live_session, so the
/// group-info FIFO queue is never cleared there. The new
/// run can never emit an outcome for the dead run's save,
/// so its first GroupInfoSaved pops and applies the stale
/// queued subject instead of the new run's own save.
#[test]
pub(super) fn a_group_info_save_from_a_crashed_run_cannot_rename_the_relinked_group() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // Run 1: the "Alpha" save leaves and its subject
    // queues; no outcome ever arrives for it.
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetGroupInfo { subject, .. } => Some(subject),
        _ => None,
    });
    assert_eq!(left, Some(Some("Alpha".to_owned())), "control: the run 1 save left");
    assert_eq!(
        app.conversation.pending_group_info.get(&chat_id).map(|(_, queue)| queue.len()),
        Some(1),
        "control: the dispatched subject is queued"
    );
    // The backend crashes and restarts on the same
    // session object: the dead run's save can never
    // settle, because the new run emits outcomes only for
    // its own commands.
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    // Run 2 on the same session: a new subject is saved
    // and confirmed by the run's first GroupInfoSaved.
    app.panels.group_subject_edit = "Beta".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetGroupInfo { subject, .. } => Some(subject),
        _ => None,
    });
    assert_eq!(left, Some(Some("Beta".to_owned())), "control: the run 2 save left");
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: nothing from the crashed
    // run survives into this one, and the one confirmed
    // save applies its own subject.
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Beta", "the roster takes the relinked run's save subject");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Beta", "the archive takes the relinked run's save subject");
    assert_eq!(
        app.conversation
            .pending_group_info
            .get(&chat_id)
            .map(|(_, queue)| queue.len())
            .unwrap_or(0),
        0,
        "the crashed run's queued save is gone, not spent on the relinked run"
    );
}

/// The member-label pending flag is cleared
/// only by end_live_session and by the MemberLabelSet /
/// MemberLabelFailed outcomes, and a crash restart on the
/// same session object reaches neither, so the dead run's
/// flag survives the Crashed arm. The new run can never
/// emit an outcome for the dead run's label set, so the
/// stale flag keeps disabling that group's member-label
/// Save for the rest of the run.
#[test]
pub(super) fn a_member_label_pending_from_a_crashed_run_does_not_disable_save() {
    const GROUP_JID: &str = "120363001234567893@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // Run 1: the label set leaves and arms the pending
    // flag; no outcome ever arrives for it.
    app.panels.groups.member_label_draft = "Crew".to_owned();
    app.set_own_member_label(chat_id);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::SetOwnMemberLabel { label, .. } => Some(label),
        _ => None,
    });
    assert_eq!(left, Some("Crew".to_owned()), "control: the label set left");
    assert_eq!(
        app.panels.groups.member_label_pending,
        Some(chat_id),
        "control: the dispatched set arms the pending flag"
    );
    // The backend crashes and restarts on the same
    // session object instead of ending the session: the
    // dead run's set can never settle, so no outcome can
    // ever release the flag.
    tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating assert: the flag is released at the
    // crash boundary, so the relinked group's Save is
    // enabled again.
    assert!(
        app.panels.groups.member_label_pending.is_none(),
        "the crashed run's pending flag is released at the crash boundary"
    );
}

/// The
/// mark-unread snapshot in `pending_unread` is
/// session-scoped state, because it is consumed only by
/// the ended session's ChatReadChanged / MarkUnreadFailed
/// outcomes, so a snapshot filed in a session that ends
/// must not ride into the next session. On this tree the
/// snapshot survives end_live_session: session 2's fresh
/// mark-unread keeps the stale session 1 snapshot via
/// `or_insert`, and its MarkUnreadFailed then rolls the
/// badge back to session 1's count instead of session
/// 2's true pre-mark count.
#[test]
pub(super) fn a_mark_unread_snapshot_from_an_ended_session_cannot_roll_back_the_next_session() {
    const DM_JID: &str = "6287771234567@s.whatsapp.net";
    // A history-sync DM upsert carrying a reported unread
    // count, in the shape of `history_upsert` above but
    // keyed by this test's own JID.
    let counted_history_upsert = |unread: u32| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: DM_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: "hello".to_owned(),
            preview_sender: None,
            timestamp: BASE_TS,
            unread,
            unread_reported: true,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: true,
        })
    };
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(DM_JID);
    // Session 1: the chat arrives with a badge of 3, and
    // the mark-unread (which the keyboard shortcut calls
    // unconditionally) snapshots that count.
    tx.send(counted_history_upsert(3)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        3,
        "control: the reported count seeds the badge"
    );
    app.mark_chat_unread(chat_id);
    assert_eq!(
        app.conversation.pending_unread.get(&chat_id),
        Some(&3),
        "control: the session 1 mark snapshots the current count"
    );
    // The session ends with the mark unsettled: its event
    // channel drops with the session, so no outcome for it
    // can ever consume the snapshot.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    assert!(
        app.conversation.pending_unread.is_empty(),
        "the ended session's mark-unread snapshot is gone at the boundary"
    );
    // Session 2 in the same app run: a fresh harness
    // session on the same app (the snapshot lives on the
    // app, not the session), the chat re-seeded under its
    // deterministic chat id with a badge of 0, and a fresh
    // mark-unread dispatched from there.
    let (mut app2, tx2, _ctx2, _cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    tx2.send(counted_history_upsert(0)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        0,
        "control: the re-seeded chat starts read in session 2"
    );
    app.mark_chat_unread(chat_id);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        1,
        "control: the session 2 mark raises the badge"
    );
    tx2.send(BackendEvent::MarkUnreadFailed {
        chat_jid: DM_JID.to_owned(),
        message: "Marking the chat unread failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: the failure rolls back to
    // session 2's true pre-mark count (0), in the mirror
    // and the archive, not to the stale session 1 count.
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        0,
        "the failed session 2 mark rolls back to 0, not the stale session 1 count"
    );
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_unread =
        store.chats().unwrap().into_iter().find(|c| c.jid == DM_JID).map_or(9, |c| c.unread);
    assert_eq!(archive_unread, 0, "the archive row rolls back to 0 too");
}

/// The
/// mark-unread snapshot in `pending_unread` is
/// run-scoped state, because it is consumed only by the
/// crashed run's ChatReadChanged / MarkUnreadFailed
/// outcomes, so a snapshot filed in a run that crashes
/// must not ride into the restarted run. On this tree
/// the snapshot survives the Crashed arm: the restarted
/// run's fresh mark-unread keeps the stale crashed-run
/// snapshot via `or_insert`, and its MarkUnreadFailed
/// then rolls the badge back to the crashed run's count
/// instead of the restarted run's true pre-mark count.
#[test]
pub(super) fn a_mark_unread_snapshot_from_a_crashed_run_cannot_roll_back_the_restarted_run() {
    const DM_JID: &str = "6287771234567@s.whatsapp.net";
    // A history-sync DM upsert carrying a reported unread
    // count, in the shape of `history_upsert` above but
    // keyed by this test's own JID.
    let counted_history_upsert = |unread: u32| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: DM_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: "hello".to_owned(),
            preview_sender: None,
            timestamp: BASE_TS,
            unread,
            unread_reported: true,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: true,
        })
    };
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(DM_JID);
    // Run 1: the chat arrives with a badge of 3, and
    // the mark-unread (which the keyboard shortcut calls
    // unconditionally) snapshots that count.
    tx.send(counted_history_upsert(3)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        3,
        "control: the reported count seeds the badge"
    );
    app.mark_chat_unread(chat_id);
    assert_eq!(
        app.conversation.pending_unread.get(&chat_id),
        Some(&3),
        "control: the run 1 mark snapshots the current count"
    );
    // The backend crashes and restarts on the same
    // session object: the dead run's outcome for the
    // mark can never consume the snapshot.
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    assert!(
        app.conversation.pending_unread.is_empty(),
        "the crashed run's mark-unread snapshot is gone at the crash boundary"
    );
    // The restarted run on the same session object: the
    // post-crash resync reports the chat read, and a
    // fresh mark-unread is dispatched from there.
    tx.send(counted_history_upsert(0)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        0,
        "control: the resynced chat starts read in the restarted run"
    );
    app.mark_chat_unread(chat_id);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        1,
        "control: the restarted run's mark raises the badge"
    );
    tx.send(BackendEvent::MarkUnreadFailed {
        chat_jid: DM_JID.to_owned(),
        message: "Marking the chat unread failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: the failure rolls back to
    // the restarted run's true pre-mark count (0), in the
    // mirror and the archive, not to the stale crashed
    // run's count.
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
        0,
        "the failed restarted run mark rolls back to 0, not the stale crashed run count"
    );
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_unread =
        store.chats().unwrap().into_iter().find(|c| c.jid == DM_JID).map_or(9, |c| c.unread);
    assert_eq!(archive_unread, 0, "the archive row rolls back to 0 too");
}

/// The order dialog's line
/// total must not overflow on wire-maximum price and
/// quantity. On this tree the paint panics with
/// "attempt to multiply with overflow" at
/// crates/app/src/business.rs:109.
#[test]
pub(super) fn an_order_line_total_from_wire_maximum_price_and_quantity_does_not_overflow() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.panels.business.order_dialog = Some(crate::state::OrderDialog {
        chat_jid: CHAT_JID.to_owned(),
        order_id: "o1".to_owned(),
        item_count: 1,
        total_amount_1000: 0,
        currency: "USD".to_owned(),
        status: "ACCEPTED".to_owned(),
        state: crate::state::OrderDialogState::Loaded(backend::LiveOrder {
            items: vec![backend::LiveOrderItem {
                name: Some("x".to_owned()),
                price_amount_1000: Some(i64::MAX),
                price_currency: Some("USD".to_owned()),
                quantity: Some(2),
                variant: Vec::new(),
            }],
            subtotal_amount_1000: None,
            total_amount_1000: None,
            currency: Some("USD".to_owned()),
        }),
    });
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(480.0, 800.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| app.draw_order_dialog(ctx));
    out.textures_delta.clear();
}

/// A read mark whose
/// dispatches never leave keeps the receipt queue and
/// the badge, so the mark can be earned again.
#[test]
pub(super) fn a_read_mark_on_a_dead_channel_keeps_the_queue_and_the_badge() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "r1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "unread",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_unread(&app), 1, "control: the arrival raises the badge");
    app.session.unread_live.insert(chat_id, vec!["r1".to_owned()]);
    app.session.live.as_mut().unwrap().engaged_chats.insert(chat_id);
    app.chatlist.selected_chat = chat_id;
    drop(cmd_rx);
    app.mark_selected_chat_read();
    assert_eq!(
        app.session.unread_live.get(&chat_id),
        Some(&vec!["r1".to_owned()]),
        "a mark that never left keeps the queued protocol id"
    );
    assert_eq!(chat_unread(&app), 1, "a mark that never left keeps the badge");
}

/// Picking
/// the 24 hours default timer on a dead channel flips
/// and persists nothing.
#[test]
pub(super) fn a_default_timer_pick_on_a_dead_channel_does_not_flip_or_persist() {
    fn paint(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        time: f64,
    ) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1180.0, 760.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("timer-c19-root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_settings(&mut root);
        });
        out.textures_delta.clear();
        out
    }
    let (mut app, _tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.settings.settings_tab = "Privacy & Security";
    // The state the row clicks leave behind: the picked
    // page open in the panel and the Privacy page drilled
    // into its default-timer sub-page, where the duration
    // radios live in the current settings anatomy.
    app.shell.settings_dest_open = true;
    app.panels.privacy_subpage = Some("timer");
    assert_eq!(app.settings.default_ephemeral_secs, 0, "control: the default timer starts off");
    let mut out = paint(&mut app, &ctx, Vec::new(), 0.05);
    for frame in 1..3 {
        out = paint(&mut app, &ctx, Vec::new(), 0.05 * f64::from(frame + 1));
    }
    let row = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) if t.galley.job.text.contains("24 hours") => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("the 24 hours radio row paints");
    let at = row.center();
    drop(cmd_rx);
    paint(
        &mut app,
        &ctx,
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        0.20,
    );
    paint(
        &mut app,
        &ctx,
        vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        0.25,
    );
    assert_eq!(
        app.settings.default_ephemeral_secs, 0,
        "a pick that never left keeps the known default"
    );
    assert_eq!(
        app.settings_json()["default_ephemeral_secs"],
        serde_json::json!(0),
        "a pick that never left persists nothing"
    );
}

/// A status privacy change on
/// a dead channel leaves the audience mirror alone.
#[test]
pub(super) fn a_status_privacy_change_on_a_dead_channel_leaves_the_mirror_alone() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    assert_eq!(app.panels.updates.status_privacy_mode, "contacts", "control: the known mode");
    assert!(app.panels.updates.status_privacy_list.is_empty(), "control: the known list is empty");
    drop(cmd_rx);
    app.set_status_privacy("except", vec![CHAT_JID.to_owned()]);
    assert_eq!(
        app.panels.updates.status_privacy_mode, "contacts",
        "a change that never left keeps the known mode"
    );
    assert!(
        app.panels.updates.status_privacy_list.is_empty(),
        "a change that never left keeps the known list"
    );
}

/// A privacy exception edit on
/// a dead channel leaves the exception mirror alone.
#[test]
pub(super) fn a_privacy_exception_edit_on_a_dead_channel_leaves_the_mirror_alone() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    assert!(!app.session.privacy_exception_lists.contains_key("last"), "control: no entry yet");
    drop(cmd_rx);
    app.set_privacy_exceptions("last", vec![CHAT_JID.to_owned()]);
    assert!(
        !app.session.privacy_exception_lists.contains_key("last"),
        "an edit that never left records no exception list"
    );
}

/// A status mute on a dead
/// channel does not flip the session mirror.
#[test]
pub(super) fn a_status_mute_on_a_dead_channel_does_not_flip_the_mirror() {
    let (mut app, _tx, _ctx, cmd_rx, _data_dir_guard) = live_app();
    assert!(!app.panels.updates.status_muted.contains(CHAT_JID), "control: the author is unmuted");
    drop(cmd_rx);
    app.set_status_muted(CHAT_JID, true);
    assert!(
        !app.panels.updates.status_muted.contains(CHAT_JID),
        "a mute that never left does not flip the mirror"
    );
}

#[test]
pub(super) fn the_encryption_notice_fits_the_dock_at_the_minimum_window() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let fill = crate::theme::rgb(app.tokens().bg_panel);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("adj19-dock-en"),
            egui::UiBuilder::new().max_rect(screen),
        );
        egui::Panel::right("profile_dock")
            .exact_size(320.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(16, 12)))
            .show(&mut root, |ui| {
                app.draw_profile_dock(ui, false);
            });
    });
    out.textures_delta.clear();
    let notice = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text)
                if text.galley.job.text
                    == "Messages are end-to-end encrypted. Click to verify." =>
            {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("the encryption notice paints");
    assert!(
        notice.right() <= 304.5,
        "the encryption notice ends at {:.1}, past the dock's right edge (304)",
        notice.right()
    );
}

/// Two group info
/// saves are in flight, the first lands and the second is
/// rejected. The first confirmation must apply only the
/// first save's subject: the rejected second subject must
/// not strand in the roster or the archive.
#[test]
pub(super) fn a_group_info_success_for_the_first_of_two_saves_does_not_apply_the_second_subject_when_the_second_fails(
) {
    const GROUP_JID: &str = "120363001234567921@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.group_subject_edit = "Alpha".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    app.panels.group_subject_edit = "Beta".to_owned();
    app.panels.group_desc_edit = String::new();
    app.save_group_info(chat_id);
    assert_eq!(
        app.conversation.pending_group_info.get(&chat_id).map(|(_, q)| q.len()),
        Some(2),
        "control: both saves are queued in flight"
    );
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Group", "control: no title applies before any outcome");
    tx.send(BackendEvent::GroupInfoSaved { chat_jid: GROUP_JID.to_owned() }).unwrap();
    tx.send(BackendEvent::GroupInfoFailed {
        chat_jid: GROUP_JID.to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let roster_title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    assert_eq!(roster_title, "Alpha", "the roster keeps the subject of the save that landed");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archive_title = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .map(|c| c.title)
        .unwrap_or_default();
    assert_eq!(archive_title, "Alpha", "the archive keeps the subject of the save that landed");
}

/// A QR rotation
/// landing while a pair code is held must not regress the
/// session out of CodeReady, and the later QrExpired must
/// then leave the held code and its panel alone, per item
/// 192's contract.
#[test]
pub(super) fn a_qr_rotation_during_a_pair_code_flow_keeps_the_code_panel() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PairCode { code: "12345678".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::CodeReady),
            "control: the landed pair code puts the session in CodeReady"
        );
        assert_eq!(
            session.pair_code.as_deref(),
            Some("12345678"),
            "control: the pair code is held"
        );
    }
    assert!(app.session.pair_code_shown, "control: the code panel is shown");
    tx.send(BackendEvent::QrCode {
        payload: "2@qc1665,deadbeef".to_owned(),
        valid_for: std::time::Duration::from_secs(20),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::CodeReady),
            "a QR rotation must not regress a held pair code out of CodeReady"
        );
        assert_eq!(
            session.pair_code.as_deref(),
            Some("12345678"),
            "the rotation leaves the held code in place"
        );
    }
    tx.send(BackendEvent::QrExpired).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(
        matches!(session.status, crate::live::LinkStatus::CodeReady),
        "the expiry must not fail a session whose pair code is still live"
    );
    assert!(app.session.pair_code_shown, "the code panel stays up after the expiry");
    assert_eq!(session.pair_code.as_deref(), Some("12345678"), "the held code survives the expiry");
}

/// The Error arm never clears a
/// held pair code, unlike TemporaryBan, Crashed and
/// Connected, so the QrCode guard then leaves the
/// session Failed with a fresh QR unpresentable until the
/// TTL sweep.
#[test]
pub(super) fn an_error_while_a_pair_code_is_held_does_not_block_the_next_qr_rotation() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PairCode { code: "12345678".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::CodeReady),
            "control: the landed pair code puts the session in CodeReady"
        );
        assert_eq!(
            session.pair_code.as_deref(),
            Some("12345678"),
            "control: the pair code is held"
        );
    }
    assert!(app.session.pair_code_shown, "control: the code panel is shown");
    tx.send(BackendEvent::Error { message: "Pairing code request failed: boom".to_owned() })
        .unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            session.pair_code.is_none(),
            "the Error arm must clear the held pair code like its sibling arms"
        );
        assert!(
            session.pair_code_at.is_none(),
            "the Error arm must clear the held pair code stamp"
        );
    }
    tx.send(BackendEvent::QrCode {
        payload: "2@qc1665,deadbeef".to_owned(),
        valid_for: std::time::Duration::from_secs(20),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.qr.is_some(), "control: the fresh rotation is stored");
    assert!(
        matches!(session.status, crate::live::LinkStatus::WaitingQr),
        "the fresh rotation must restore the waiting state after the error"
    );
    assert!(
        matches!(app.connect_qr(), crate::live::ConnectQr::Live(_)),
        "the fresh QR must be presentable instead of staying blocked"
    );
}

/// The per-frame
/// pair-code TTL sweep is the expiry teardown, so after it
/// runs the status must no longer name the dead code's
/// state.
#[test]
pub(super) fn a_pair_code_ttl_expiry_does_not_leave_the_status_code_ready() {
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::CodeReady;
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(181));
    }
    app.poll_backend(&ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.pair_code.is_none(), "control: the sweep clears the held code");
    assert!(session.pair_code_at.is_none(), "control: the sweep clears the code stamp");
    assert!(!app.session.pair_code_shown, "control: the sweep resets the shown latch");
    assert!(
        !matches!(session.status, crate::live::LinkStatus::CodeReady),
        "the status must not stay CodeReady after the code it names expired"
    );
}

/// A crash
/// during a pair-code flow clears the QR and resets the
/// shown latch but, unlike the TemporaryBan arm,
/// never clears the held pair code, so the QrCode
/// guard (which requires pair_code.is_none()) refuses to
/// restore WaitingQr for the recovery rotation the Crashed
/// arm itself re-issues, and the stored QR is never painted
/// until the TTL sweep clears the dead code.
#[test]
pub(super) fn a_crash_during_a_pair_code_flow_does_not_block_the_recovery_qr() {
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    app.session.live.as_mut().unwrap().status = crate::live::LinkStatus::WaitingQr;
    tx.send(BackendEvent::PairCode { code: "12345678".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::CodeReady),
            "control: the landed pair code puts the session in CodeReady"
        );
        assert_eq!(
            session.pair_code.as_deref(),
            Some("12345678"),
            "control: the pair code is held"
        );
    }
    assert!(app.session.pair_code_shown, "control: the code panel is shown");
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::Crashed(_)),
            "control: the crash lands as the crashed status"
        );
    }
    assert!(!app.session.pair_code_shown, "control: the crash resets the shown latch");
    let mut reissued = false;
    while let Ok(command) = cmd_rx.try_recv() {
        if matches!(command, BackendCommand::ConnectQr) {
            reissued = true;
        }
    }
    assert!(reissued, "control: the crash arm re-issues ConnectQr on a restart");
    tx.send(BackendEvent::QrCode {
        payload: "2@qc1665,recovery".to_owned(),
        valid_for: std::time::Duration::from_secs(20),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.qr.is_some(), "control: the recovery rotation is stored");
    assert!(
        matches!(session.status, crate::live::LinkStatus::WaitingQr),
        "the recovery rotation must restore the waiting state"
    );
    assert!(
        matches!(app.connect_qr(), crate::live::ConnectQr::Live(_)),
        "the recovery QR must be paintable"
    );
}

/// The
/// pair-code TTL sweep writes WaitingQr over any non-linked
/// status (its only guard is !is_linked(), not
/// status == CodeReady), so with a code held under
/// Crashed the sweep erases the crash state and its
/// summary instead of only tearing down the dead code.
#[test]
pub(super) fn a_pair_code_ttl_expiry_after_a_crash_keeps_the_crash_status() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::CodeReady;
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at = Some(std::time::Instant::now());
    }
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: false }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::Crashed(_)),
            "control: the crash lands as the crashed status"
        );
        assert!(
            session.pair_code.is_none(),
            "control: the crash arm clears the held code, like the ban arm"
        );
    }
    // Re-hold a code under the crash status directly: the
    // sweep's guard must hold for a code held under any
    // terminal status, not only for the crash arm's own
    // residue (which the crash fix above now clears).
    {
        let session = app.session.live.as_mut().unwrap();
        session.pair_code = Some("12345678".to_owned());
        session.pair_code_at = Some(std::time::Instant::now());
    }
    app.session.live.as_mut().unwrap().pair_code_at =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(181));
    app.poll_backend(&ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.pair_code.is_none(), "control: the sweep clears the held code");
    assert!(session.pair_code_at.is_none(), "control: the sweep clears the code stamp");
    assert!(
        matches!(session.status, crate::live::LinkStatus::Crashed(_)),
        "the expiry of a dead code must not rewrite the crash state"
    );
}

/// The
/// QrCode guard keys on the pair_code_shown latch, which is
/// armed at click time before any code exists, so when a
/// connection loss lands while a pair-code request is still
/// outstanding (latch armed, no code held) the fresh QrCode
/// payload the reconnect delivers is stored but never
/// restores WaitingQr, and the TTL sweep cannot rescue the
/// session because it fires only on a held code.
#[test]
pub(super) fn a_qr_rotation_after_a_connection_loss_revives_a_session_whose_pair_code_request_is_outstanding(
) {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::WaitingQr;
        session.pair_code = None;
        session.pair_code_at = None;
    }
    tx.send(BackendEvent::ConnectionLost { reason: "stream ended".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(
            matches!(session.status, crate::live::LinkStatus::Lost(_)),
            "control: the loss lands as the lost status"
        );
        assert!(
            session.pair_code.is_none(),
            "control: no pair code ever landed for the outstanding request"
        );
    }
    assert!(app.session.pair_code_shown, "control: the loss leaves the shown latch armed");
    tx.send(BackendEvent::QrCode {
        payload: "ref,noise,identity,adv,1".to_owned(),
        valid_for: std::time::Duration::from_secs(60),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.qr.is_some(), "control: the fresh payload is stored");
    assert!(
        matches!(session.status, crate::live::LinkStatus::WaitingQr),
        "the fresh rotation must revive the session to the waiting state"
    );
    assert!(
        matches!(app.connect_qr(), crate::live::ConnectQr::Live(_)),
        "the stored QR must be paintable after the reconnect"
    );
}

/// QrExpired
/// kills an in-flight pair-code flow, because its arm
/// exempts only a code that already landed (CodeReady),
/// not the waiting panel the contract describes:
/// with the latch armed and no code held yet, the expiry
/// tears down the panel and fails the status, and the
/// PairCode that then lands is held invisibly.
#[test]
pub(super) fn a_qr_expiry_while_a_pair_code_is_still_coming_keeps_the_waiting_panel() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.session.pair_mode = crate::state::PairMode::Code;
    app.session.pair_code_shown = true;
    {
        let session = app.session.live.as_mut().unwrap();
        session.status = crate::live::LinkStatus::WaitingQr;
        session.pair_code = None;
        session.pair_code_at = None;
    }
    tx.send(BackendEvent::QrExpired).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(session.pair_code.is_none(), "control: no pair code has landed yet");
        assert!(
            matches!(session.status, crate::live::LinkStatus::WaitingQr),
            "a pairing code is still on screen; the expiry leaves the flow alone"
        );
    }
    assert!(app.session.pair_code_shown, "the waiting panel survives the expiry");
    tx.send(BackendEvent::PairCode { code: "12345678".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(
        matches!(session.status, crate::live::LinkStatus::CodeReady),
        "control: the landed pair code puts the session in CodeReady"
    );
    assert_eq!(session.pair_code.as_deref(), Some("12345678"), "control: the pair code is held");
    assert!(app.session.pair_code_shown, "the landed code lands on a panel that is still shown");
}

/// An event edit of
/// the newest message moves the chat preview, in the
/// mirror and the archive, the way a text edit does (item
/// 23). Rename leg first, then the cancel leg.
#[test]
pub(super) fn an_event_edit_of_the_newest_message_moves_the_preview() {
    const GROUP_JID: &str = "120363001234567922@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    let mut msg = LiveMessage::text(
        "evt-c20-1",
        GROUP_JID,
        Some("Alice".to_owned()),
        "Sunday hike",
        BASE_TS + 100,
        false,
    );
    msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
    msg.kind = backend::LiveMessageKind::Event {
        name: "Sunday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == GROUP_JID)
            .expect("the chat reached the archive")
            .preview
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(GROUP_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "evt-c20-1")
            .expect("the event reached the archive")
            .0
            .body
    };
    let mirror_event = |app: &App| {
        let mid = message_id(GROUP_JID, "evt-c20-1");
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        match &entry.iter().find(|(_, m)| m.id == mid).unwrap().1.kind {
            core::model::MessageKind::Event { name, canceled, .. } => (name.clone(), *canceled),
            _ => panic!("not an event"),
        }
    };
    assert_eq!(mirror_preview(&app), "Sunday hike", "control: mirror preview before the edit");
    assert_eq!(archive_preview(&app), "Sunday hike", "control: archive preview before the edit");
    assert_eq!(archived_body(&app), "Sunday hike", "control: archived body before the edit");
    // Rename leg.
    tx.send(BackendEvent::EventEdited {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "evt-c20-1".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        mirror_event(&app),
        ("Monday hike".to_owned(), false),
        "control: the rename lands on the event itself"
    );
    assert_eq!(mirror_preview(&app), "Monday hike", "mirror preview after the rename");
    assert_eq!(archive_preview(&app), "Monday hike", "archive preview after the rename");
    assert_eq!(archived_body(&app), "Monday hike", "archived body after the rename");
    // Cancel leg: same edit shape, canceled set, name as renamed.
    tx.send(BackendEvent::EventEdited {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "evt-c20-1".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        mirror_event(&app),
        ("Monday hike".to_owned(), true),
        "control: the cancel lands on the event itself"
    );
    assert_eq!(mirror_preview(&app), "Event canceled", "mirror preview after the cancel");
    assert_eq!(archive_preview(&app), "Event canceled", "archive preview after the cancel");
    assert_eq!(archived_body(&app), "Event canceled", "archived body after the cancel");
}

/// A peer event
/// edit of a chat's newest message, in a chat the mirror
/// holds no row for, delivered through the real event
/// queue (so the batch is active when it applies and the
/// archive write is deferred to the flush), moves the
/// chat preview in the mirror and the archive, the way
/// an unmirrored text edit does. Rename leg
/// first, then the cancel leg.
#[test]
pub(super) fn an_event_edit_beyond_the_mirror_inside_a_batch_moves_the_preview() {
    const A21_JID: &str = "6281200002281@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(A21_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(A21_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    // Archive only: the event row lives in the store and
    // the store chat row's preview names it; the session
    // mirror holds no message row for this chat (item
    // 50's staging, on this chat's own JID so the shared
    // archive's CHAT_JID rows cannot collide).
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let mut msg = LiveMessage::text(
            "a21-arch-evt",
            A21_JID,
            Some("Sender".to_owned()),
            "Sunday hike",
            BASE_TS + 100,
            false,
        );
        msg.kind = backend::LiveMessageKind::Event {
            name: "Sunday hike".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        store.upsert_message(&msg, 0).unwrap();
        let mut row = store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A21_JID)
            .expect("the chat reached the archive");
        row.preview = "Sunday hike".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "Sunday hike".to_string();
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A21_JID)
            .expect("the chat reached the archive")
            .preview
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(A21_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a21-arch-evt")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .is_none_or(|msgs| msgs.is_empty()),
        "control: the mirror holds no row for this chat"
    );
    assert_eq!(archived_body(&app), "Sunday hike", "control: archived body before the edit");
    assert_eq!(mirror_preview(&app), "Sunday hike", "control: mirror preview before the edit");
    assert_eq!(archive_preview(&app), "Sunday hike", "control: archive preview before the edit");
    // Rename leg, delivered through tx + drain_all: the
    // edit applies inside poll_backend's drain with the
    // event batch active, and the batch flush (including
    // the deferred archive write) runs to completion.
    tx.send(BackendEvent::EventEdited {
        chat_jid: A21_JID.to_owned(),
        message_id: "a21-arch-evt".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_body(&app),
        "Monday hike",
        "control: the deferred archive write landed at flush"
    );
    assert_eq!(mirror_preview(&app), "Monday hike", "mirror preview after the rename");
    assert_eq!(archive_preview(&app), "Monday hike", "archive preview after the rename");
    // Cancel leg: same delivery, canceled set.
    tx.send(BackendEvent::EventEdited {
        chat_jid: A21_JID.to_owned(),
        message_id: "a21-arch-evt".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_body(&app),
        "Event canceled",
        "control: the deferred cancel write landed at flush"
    );
    assert_eq!(mirror_preview(&app), "Event canceled", "mirror preview after the cancel");
    assert_eq!(archive_preview(&app), "Event canceled", "archive preview after the cancel");
}

/// The fix refreshes an
/// edited event's chat preview from the archive in
/// finish_event_batch's DeferredWrites step only if the
/// session mirror holds no row at all for the chat at
/// flush time. An older MessageUpsert for the same chat
/// in the same batch puts a row in the mirror before the
/// flush, so the owed refresh is cancelled and both the
/// mirror preview and the archived chat-row preview keep
/// the older message's text, even though the archive's
/// newest message is the edited event.
#[test]
pub(super) fn an_event_edit_followed_in_the_same_batch_by_an_older_upsert_keeps_the_edited_preview()
{
    const A22_JID: &str = "6281200002282@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(A22_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(A22_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    // Archive only: the event row lives in the store and
    // the store chat row's preview names it; the session
    // mirror holds no message row for this chat (item
    // 50's staging, on this chat's own JID so the shared
    // archive's CHAT_JID rows cannot collide).
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let mut msg = LiveMessage::text(
            "a22-arch-evt",
            A22_JID,
            Some("Sender".to_owned()),
            "Sunday hike",
            BASE_TS + 100,
            false,
        );
        msg.kind = backend::LiveMessageKind::Event {
            name: "Sunday hike".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        store.upsert_message(&msg, 0).unwrap();
        let mut row = store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A22_JID)
            .expect("the chat reached the archive");
        row.preview = "Sunday hike".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "Sunday hike".to_string();
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A22_JID)
            .expect("the chat reached the archive")
            .preview
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(A22_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a22-arch-evt")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .is_none_or(|msgs| msgs.is_empty()),
        "control: the mirror holds no row for this chat"
    );
    assert_eq!(archived_body(&app), "Sunday hike", "control: archived body before the edit");
    assert_eq!(mirror_preview(&app), "Sunday hike", "control: mirror preview before the edit");
    assert_eq!(archive_preview(&app), "Sunday hike", "control: archive preview before the edit");
    // Both events are queued before one drain: the rename
    // applies first inside the batch, then the older
    // upsert lands a row for this chat in the mirror
    // before the batch flush evaluates the owed refresh.
    tx.send(BackendEvent::EventEdited {
        chat_jid: A22_JID.to_owned(),
        message_id: "a22-arch-evt".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
    })
    .unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "a22-older-note",
        A22_JID,
        Some("Sender".to_owned()),
        "older note",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_body(&app),
        "Monday hike",
        "control: the deferred archive write landed at flush"
    );
    assert_eq!(mirror_preview(&app), "Monday hike", "mirror preview after the rename");
    assert_eq!(archive_preview(&app), "Monday hike", "archive preview after the rename");
}

/// The flush gate is
/// defeated when the edited message itself enters the
/// mirror between apply and flush, because a same-batch
/// pre-edit upsert of that message makes it mirrored at
/// flush time even though it never received the edit
/// merge at apply time.
#[test]
pub(super) fn an_event_edit_followed_in_the_same_batch_by_an_upsert_of_the_edited_message_keeps_the_edited_preview(
) {
    const A22_JID: &str = "6281200002282@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(A22_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(A22_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let mut msg = LiveMessage::text(
            "a22-arch-evt",
            A22_JID,
            Some("Sender".to_owned()),
            "Sunday hike",
            BASE_TS + 100,
            false,
        );
        msg.kind = backend::LiveMessageKind::Event {
            name: "Sunday hike".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        store.upsert_message(&msg, 0).unwrap();
        let mut row = store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A22_JID)
            .expect("the chat reached the archive");
        row.preview = "Sunday hike".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "Sunday hike".to_string();
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == A22_JID)
            .expect("the chat reached the archive")
            .preview
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(A22_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a22-arch-evt")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .is_none_or(|msgs| msgs.is_empty()),
        "control: the mirror holds no row for this chat"
    );
    assert_eq!(archived_body(&app), "Sunday hike", "control: archived body before the edit");
    assert_eq!(mirror_preview(&app), "Sunday hike", "control: mirror preview before the edit");
    assert_eq!(archive_preview(&app), "Sunday hike", "control: archive preview before the edit");
    tx.send(BackendEvent::EventEdited {
        chat_jid: A22_JID.to_owned(),
        message_id: "a22-arch-evt".to_owned(),
        name: "Monday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
    })
    .unwrap();
    let mut pre_edit = LiveMessage::text(
        "a22-arch-evt",
        A22_JID,
        Some("Sender".to_owned()),
        "Sunday hike",
        BASE_TS + 100,
        false,
    );
    pre_edit.kind = backend::LiveMessageKind::Event {
        name: "Sunday hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    tx.send(BackendEvent::MessageUpsert(pre_edit)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_body(&app),
        "Monday hike",
        "control: the deferred archive write landed at flush"
    );
    assert_eq!(mirror_preview(&app), "Monday hike", "mirror preview after the rename");
    assert_eq!(archive_preview(&app), "Monday hike", "archive preview after the rename");
}

/// A text edit of an archive-only
/// newest message, followed in the same batch by an
/// older upsert, must keep the edited text as the chat
/// preview in the mirror and the archive.
#[test]
pub(super) fn a_text_edit_of_an_unmirrored_newest_message_restores_the_preview_after_an_older_upsert(
) {
    const C23_JID: &str = "6281200002301@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(C23_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(C23_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let msg = LiveMessage::text(
            "c23-arch-msg",
            C23_JID,
            Some("Sender".to_owned()),
            "pre edit",
            BASE_TS + 100,
            false,
        );
        store.upsert_message(&msg, 0).unwrap();
        let mut row = store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == C23_JID)
            .expect("the chat reached the archive");
        row.preview = "pre edit".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "pre edit".to_string();
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == C23_JID)
            .expect("the chat reached the archive")
            .preview
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(C23_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "c23-arch-msg")
            .expect("the message reached the archive")
            .0
            .body
    };
    assert!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .is_none_or(|msgs| msgs.is_empty()),
        "control: the mirror holds no row for this chat"
    );
    assert_eq!(archived_body(&app), "pre edit", "control: archived body before the edit");
    assert_eq!(mirror_preview(&app), "pre edit", "control: mirror preview before the edit");
    assert_eq!(archive_preview(&app), "pre edit", "control: archive preview before the edit");
    tx.send(BackendEvent::MessageEdited {
        chat_jid: C23_JID.to_owned(),
        message_id: "c23-arch-msg".to_owned(),
        new_body: "post edit".to_owned(),
    })
    .unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "c23-older-note",
        C23_JID,
        Some("Sender".to_owned()),
        "older note",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(archived_body(&app), "post edit", "control: the archive body takes the edit");
    assert_eq!(mirror_preview(&app), "post edit", "mirror preview after the edit and older upsert");
    assert_eq!(
        archive_preview(&app),
        "post edit",
        "archive preview after the edit and older upsert"
    );
}

/// A lone older upsert must not steal
/// the preview from an archive-only newer message.
#[test]
pub(super) fn a_lone_older_upsert_keeps_the_archive_only_newer_preview() {
    const C23B_JID: &str = "6281200002302@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(C23B_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(C23B_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        let msg = LiveMessage::text(
            "c23-arch-msg",
            C23B_JID,
            Some("Sender".to_owned()),
            "pre edit",
            BASE_TS + 100,
            false,
        );
        store.upsert_message(&msg, 0).unwrap();
        let mut row = store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == C23B_JID)
            .expect("the chat reached the archive");
        row.preview = "pre edit".to_string();
        store.upsert_chat(&row).unwrap();
    }
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().preview =
        "pre edit".to_string();
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let archive_preview = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == C23B_JID)
            .expect("the chat reached the archive")
            .preview
    };
    assert!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .is_none_or(|msgs| msgs.is_empty()),
        "control: the mirror holds no row for this chat"
    );
    assert_eq!(mirror_preview(&app), "pre edit", "control: mirror preview before the upsert");
    assert_eq!(archive_preview(&app), "pre edit", "control: archive preview before the upsert");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "c23-older-note",
        C23B_JID,
        Some("Sender".to_owned()),
        "older note",
        BASE_TS + 50,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_preview(&app), "pre edit", "mirror preview after the lone older upsert");
    assert_eq!(archive_preview(&app), "pre edit", "archive preview after the lone older upsert");
}

/// Two event edits in flight.
/// Edit 1 renames my event Alpha -> Bravo and edit 2
/// renames it Bravo -> Charlie before edit 1 confirms.
/// The EventEdited that confirms edit 1 must leave edit
/// 2's rollback snapshot (the Bravo kind) parked, so the
/// EventEditFailed that answers edit 2 rolls the event
/// back to Bravo in the conversation, the mirror and the
/// archive instead of leaving Charlie standing.
#[test]
pub(super) fn a_second_event_edit_whose_predecessor_confirmed_keeps_its_rollback() {
    const A21_GROUP_JID: &str = "120363001234567921@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, A21_GROUP_JID);
    let mut msg = LiveMessage::text(
        "a21-evt-1",
        A21_GROUP_JID,
        Some("Alice".to_owned()),
        "Alpha hike",
        BASE_TS + 100,
        true,
    );
    msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
    msg.kind = backend::LiveMessageKind::Event {
        name: "Alpha hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(A21_GROUP_JID, "a21-evt-1");
    assert_eq!(
        app.conversation.conversation.len(),
        1,
        "control: the event is open in the conversation"
    );
    let event_name = |kind: &core::model::MessageKind| -> String {
        match kind {
            core::model::MessageKind::Event { name, .. } => name.clone(),
            _ => panic!("not an event"),
        }
    };
    let view_event = |app: &App| {
        let m = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        (event_name(&m.kind), m.body.clone())
    };
    let mirror_event = |app: &App| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        let m = &entry.iter().find(|(_, m)| m.id == mid).unwrap().1;
        (event_name(&m.kind), m.body.clone())
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(A21_GROUP_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a21-evt-1")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert_eq!(
        view_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "control: the conversation holds the event before the edits"
    );
    assert_eq!(archived_body(&app), "Alpha hike", "control: archived body before the edits");
    // Edit 1 and edit 2, both through the edit form's
    // product path (open_event_edit + submit_event_edit,
    // the callers of apply_event_fields), with no backend
    // answer in between.
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Bravo hike".to_owned();
    app.submit_event_edit();
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Charlie hike".to_owned();
    app.submit_event_edit();
    assert_eq!(
        view_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: both optimistic edits applied in the view"
    );
    assert_eq!(
        mirror_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: both optimistic edits applied in the mirror"
    );
    assert_eq!(archived_body(&app), "Charlie hike", "control: both edits reached the archive");
    assert_eq!(
        app.conversation
            .pending_event_edits
            .get(&mid)
            .and_then(|queue| queue.front())
            .map(&event_name),
        Some("Alpha hike".to_owned()),
        "control: the parked snapshot is the first edit's Alpha kind, in the shared slot"
    );
    // Edit 1 confirms, carrying edit 1's fields.
    tx.send(BackendEvent::EventEdited {
        chat_jid: A21_GROUP_JID.to_owned(),
        message_id: "a21-evt-1".to_owned(),
        name: "Bravo hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.conversation
            .pending_event_edits
            .get(&mid)
            .and_then(|queue| queue.front())
            .map(event_name),
        Some("Bravo hike".to_owned()),
        "the second edit's rollback snapshot survives the first edit's confirmation"
    );
    // Edit 2 is refused: its failure must roll back to
    // the confirmed Bravo state, not leave Charlie.
    tx.send(BackendEvent::EventEditFailed {
        chat_jid: A21_GROUP_JID.to_owned(),
        message_id: "a21-evt-1".to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        view_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed second edit rolls the view back to the confirmed name"
    );
    assert_eq!(
        mirror_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed second edit rolls the mirror back to the confirmed name"
    );
    assert_eq!(
        archived_body(&app),
        "Bravo hike",
        "the failed second edit rolls the archive back to the confirmed name"
    );
}

/// The event-edit rollback queue is
/// session-scoped state, so an edit dispatched in a
/// session that ends before its outcome arrives must
/// not ride into the next session. On this tree
/// pending_event_edits survives end_live_session, which
/// clears the group-info queue and the member-label
/// Moving an event to another date moves its end with
/// it: the original end instant is retained only while
/// the draft still names the original date, so a
/// date-only edit can never apply an end that lands
/// before the new start.
#[test]
pub(super) fn an_event_edit_that_moves_the_date_moves_the_end_with_it() {
    const A23_GROUP_JID: &str = "120363001234567923@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, A23_GROUP_JID);
    let start = crate::live::unix_from_local_wall(
        core::rich::parse_event_datetime("2026-11-15", "10:00").unwrap(),
    );
    let mut msg = LiveMessage::text(
        "a23-evt-1",
        A23_GROUP_JID,
        Some("Alice".to_owned()),
        "Alpha hike",
        BASE_TS + 100,
        true,
    );
    msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
    msg.kind = backend::LiveMessageKind::Event {
        name: "Alpha hike".to_owned(),
        description: String::new(),
        start_time: start,
        end_time: start + 3_600,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(A23_GROUP_JID, "a23-evt-1");
    app.open_event_edit(mid);
    {
        let draft = &app.conversation.event_edit_draft.as_ref().unwrap().2;
        assert_eq!(draft.date, "2026-11-15", "control: the form opens on the event's date");
        assert_eq!(draft.end_time, "11:00", "control: the same-day end is pre-filled");
    }
    app.conversation.event_edit_draft.as_mut().unwrap().2.date = "2026-11-16".to_owned();
    app.submit_event_edit();
    assert!(app.conversation.event_edit_draft.is_none(), "the edit applies, it is not rejected");
    let m = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
    match &m.kind {
        core::model::MessageKind::Event { start_time, end_time, .. } => {
            let want_start = crate::live::unix_from_local_wall(
                core::rich::parse_event_datetime("2026-11-16", "10:00").unwrap(),
            );
            assert_eq!(*start_time, want_start, "the start moved to the new date");
            assert_eq!(
                *end_time,
                want_start + 3_600,
                "the end moved with it, one hour after the new start"
            );
        }
        _ => panic!("not an event"),
    }
}

/// pending flag but not this queue, and
/// message ids are deterministic hashes of the chat JID
/// and the protocol id, so session 2's re-seeded event
/// keys the same mid: its Bravo -> Charlie edit queues
/// behind the stale Alpha snapshot, and the
/// EventEditFailed that answers it pops the front and
/// writes Alpha into the view, the mirror and the
/// archive, reverting the confirmed Bravo event.
#[test]
pub(super) fn an_event_edit_snapshot_from_an_ended_session_cannot_roll_back_the_next_session() {
    const GROUP_JID: &str = "120363001234567922@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // The event seed, exactly as the test
    // builds it; session 2 re-seeds the same event under
    // the same protocol id at its confirmed name.
    let seed_event = |tx: &std::sync::mpsc::Sender<BackendEvent>, name: &str| {
        let mut msg = LiveMessage::text(
            "a22-evt-1",
            GROUP_JID,
            Some("Alice".to_owned()),
            name,
            BASE_TS + 100,
            true,
        );
        msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
        msg.kind = backend::LiveMessageKind::Event {
            name: name.to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    };
    seed_event(&tx, "Alpha hike");
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(GROUP_JID, "a22-evt-1");
    let event_name = |kind: &core::model::MessageKind| -> String {
        match kind {
            core::model::MessageKind::Event { name, .. } => name.clone(),
            _ => panic!("not an event"),
        }
    };
    let view_event = |app: &App| {
        let m = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        (event_name(&m.kind), m.body.clone())
    };
    let mirror_event = |app: &App| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        let m = &entry.iter().find(|(_, m)| m.id == mid).unwrap().1;
        (event_name(&m.kind), m.body.clone())
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(GROUP_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a22-evt-1")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert_eq!(
        view_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "control: the conversation holds the event before the edit"
    );
    assert_eq!(archived_body(&app), "Alpha hike", "control: archived body before the edit");
    // Session 1: the Alpha -> Bravo edit leaves through
    // the edit form's product path; no outcome ever
    // arrives for it.
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Bravo hike".to_owned();
    app.submit_event_edit();
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditEvent { name, .. } => Some(name),
        _ => None,
    });
    assert_eq!(left, Some("Bravo hike".to_owned()), "control: the session 1 edit left");
    assert_eq!(
        app.conversation.pending_event_edits.get(&mid).map(|queue| queue.len()),
        Some(1),
        "control: exactly one rollback snapshot is queued for the event"
    );
    assert_eq!(
        app.conversation
            .pending_event_edits
            .get(&mid)
            .and_then(|queue| queue.front())
            .map(&event_name),
        Some("Alpha hike".to_owned()),
        "control: the queued snapshot is the Alpha kind"
    );
    // The session ends with the edit unsettled: its
    // event channel drops with the session, so no outcome
    // for the Alpha -> Bravo edit can ever be applied.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Session 2 in the same app run: a fresh harness
    // session on the same app (the rollback queue lives
    // on the app, not the session), the group and the
    // event re-seeded under their deterministic ids, the
    // event at its confirmed "Bravo hike" state.
    let (mut app2, tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let chat_id2 = seed_group_chat_c18(&mut app, &tx2, &ctx, GROUP_JID);
    assert_eq!(chat_id2, chat_id, "control: the re-seeded group keeps its chat id");
    seed_event(&tx2, "Bravo hike");
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(
        view_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "control: the re-seeded event stands at its confirmed name"
    );
    assert_eq!(archived_body(&app), "Bravo hike", "control: archived body after the re-seed");
    // Session 2 edits the confirmed event Bravo ->
    // Charlie, again through the product path.
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Charlie hike".to_owned();
    app.submit_event_edit();
    let left = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditEvent { name, .. } => Some(name),
        _ => None,
    });
    assert_eq!(left, Some("Charlie hike".to_owned()), "control: the session 2 edit left");
    assert_eq!(
        view_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: the session 2 edit applied in the view"
    );
    // The session 2 edit is refused: its failure must
    // roll back to the confirmed Bravo state.
    tx2.send(BackendEvent::EventEditFailed {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "a22-evt-1".to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: nothing from the ended
    // session survives into this one, so the failure
    // spends the session 2 edit's own Bravo snapshot.
    assert_eq!(
        view_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed session 2 edit rolls the view back to the confirmed name"
    );
    assert_eq!(
        mirror_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed session 2 edit rolls the mirror back to the confirmed name"
    );
    assert_eq!(
        archived_body(&app),
        "Bravo hike",
        "the failed session 2 edit rolls the archive back to the confirmed name"
    );
    assert!(
        !app.conversation.pending_event_edits.contains_key(&mid),
        "the failure settles the session 2 edit's own snapshot, leaving nothing queued"
    );
}

/// The
/// event-edit rollback queue is run-scoped state, so an
/// edit dispatched in a run that crashes before its
/// outcome arrives must not ride into the restarted run.
/// On this tree pending_event_edits survives the Crashed
/// arm, and message ids are deterministic hashes of the
/// chat JID and the protocol id, so the restarted run's
/// event keys the same mid: its Bravo -> Charlie edit
/// queues behind the stale Alpha snapshot, and the
/// EventEditFailed that answers it pops the front and
/// writes Alpha into the view, the mirror and the
/// archive, reverting the confirmed Bravo event.
#[test]
pub(super) fn an_event_edit_snapshot_from_a_crashed_run_cannot_roll_back_the_restarted_run() {
    const GROUP_JID: &str = "120363001234567922@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // The event seed, exactly as the test
    // builds it.
    let seed_event = |tx: &std::sync::mpsc::Sender<BackendEvent>, name: &str| {
        let mut msg = LiveMessage::text(
            "a22-evt-1",
            GROUP_JID,
            Some("Alice".to_owned()),
            name,
            BASE_TS + 100,
            true,
        );
        msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
        msg.kind = backend::LiveMessageKind::Event {
            name: name.to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    };
    seed_event(&tx, "Alpha hike");
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(GROUP_JID, "a22-evt-1");
    let event_name = |kind: &core::model::MessageKind| -> String {
        match kind {
            core::model::MessageKind::Event { name, .. } => name.clone(),
            _ => panic!("not an event"),
        }
    };
    let view_event = |app: &App| {
        let m = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        (event_name(&m.kind), m.body.clone())
    };
    let mirror_event = |app: &App| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        let m = &entry.iter().find(|(_, m)| m.id == mid).unwrap().1;
        (event_name(&m.kind), m.body.clone())
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(GROUP_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a22-evt-1")
            .expect("the event reached the archive")
            .0
            .body
    };
    assert_eq!(
        view_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "control: the conversation holds the event before the edit"
    );
    assert_eq!(archived_body(&app), "Alpha hike", "control: archived body before the edit");
    // Run 1: the Alpha -> Bravo edit leaves through
    // the edit form's product path; no outcome ever
    // arrives for it.
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Bravo hike".to_owned();
    app.submit_event_edit();
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditEvent { name, .. } => Some(name),
        _ => None,
    });
    assert_eq!(left, Some("Bravo hike".to_owned()), "control: the run 1 edit left");
    assert_eq!(
        app.conversation.pending_event_edits.get(&mid).map(|queue| queue.len()),
        Some(1),
        "control: exactly one rollback snapshot is queued for the event"
    );
    assert_eq!(
        app.conversation
            .pending_event_edits
            .get(&mid)
            .and_then(|queue| queue.front())
            .map(&event_name),
        Some("Alpha hike".to_owned()),
        "control: the queued snapshot is the Alpha kind"
    );
    // The backend crashes and restarts on the same
    // session object: the dead run's outcome for the
    // Alpha -> Bravo edit can never be applied.
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    // Discriminating assert: the snapshot queue is gone
    // at the crash boundary, not spent by the restarted
    // run.
    assert!(
        app.conversation.pending_event_edits.is_empty(),
        "the crashed run's event-edit snapshot is gone at the crash boundary"
    );
    // The restarted run on the same session object: the
    // event stands at its Bravo state from the run 1
    // edit, and the restarted run edits it Bravo ->
    // Charlie, again through the product path.
    assert_eq!(
        view_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "control: the event stands at the Bravo name in the restarted run"
    );
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Charlie hike".to_owned();
    app.submit_event_edit();
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::EditEvent { name, .. } => Some(name),
        _ => None,
    });
    assert_eq!(left, Some("Charlie hike".to_owned()), "control: the restarted run edit left");
    assert_eq!(
        view_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: the restarted run edit applied in the view"
    );
    // The restarted run's edit is refused: its failure
    // must roll back to the Bravo state.
    tx.send(BackendEvent::EventEditFailed {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "a22-evt-1".to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: nothing from the crashed
    // run survives into this one, so the failure spends
    // the restarted run edit's own Bravo snapshot.
    assert_eq!(
        view_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed restarted run edit rolls the view back to the Bravo name"
    );
    assert_eq!(
        mirror_event(&app),
        ("Bravo hike".to_owned(), "Bravo hike".to_owned()),
        "the failed restarted run edit rolls the mirror back to the Bravo name"
    );
    assert_eq!(
        archived_body(&app),
        "Bravo hike",
        "the failed restarted run edit rolls the archive back to the Bravo name"
    );
    assert!(
        !app.conversation.pending_event_edits.contains_key(&mid),
        "the failure settles the restarted run edit's own snapshot, leaving nothing queued"
    );
}

/// The
/// poll vote rollback snapshot in `pending_poll_votes`
/// is session-scoped state, because it is consumed only
/// by the ended session's PollVoteFailed outcome, so a
/// snapshot filed in a session that ends must not ride
/// into the next session. On this tree the snapshot
/// survives end_live_session: session 2 re-seeds the
/// poll at the optimistic session 1 selection, its own
/// vote change keeps the stale snapshot via `or_insert`,
/// and its PollVoteFailed then rolls the ballot back to
/// the ended session's selection in the mirror and the
/// archive instead of session 2's own pre-vote state.
#[test]
pub(super) fn a_poll_vote_snapshot_from_an_ended_session_cannot_roll_back_the_next_session() {
    const GROUP_JID: &str = "120363001234567923@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // The poll seed: three options, the counts carrying
    // exactly my seeded ballot; session 2 re-seeds the
    // same poll under the same protocol id at its new
    // confirmed selection.
    let seed_poll = |tx: &std::sync::mpsc::Sender<BackendEvent>, my_votes: &[usize]| {
        let mut msg = LiveMessage::text(
            "a23-poll-1",
            GROUP_JID,
            Some("Alice".to_owned()),
            "Lunch?",
            BASE_TS + 100,
            false,
        );
        msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
        msg.kind = backend::LiveMessageKind::Poll {
            question: "Lunch?".to_owned(),
            options: ["Deli", "Sushi", "Delivery"]
                .iter()
                .enumerate()
                .map(|(i, name)| (name.to_string(), if my_votes.contains(&i) { 1 } else { 0 }))
                .collect(),
            multiple: false,
            my_votes: my_votes.to_vec(),
            correct: None,
        };
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    };
    let view_votes = |app: &App, mid: u64| match &app
        .conversation
        .conversation
        .iter()
        .find(|m| m.id == mid)
        .unwrap()
        .kind
    {
        core::model::MessageKind::Poll { ref my_votes, .. } => my_votes.clone(),
        _ => panic!("not a poll"),
    };
    let mirror_votes = |app: &App, mid: u64| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        match &entry.iter().find(|(_, m)| m.id == mid).unwrap().1.kind {
            core::model::MessageKind::Poll { ref my_votes, .. } => my_votes.clone(),
            _ => panic!("not a poll"),
        }
    };
    let archived_poll = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        let rows = store.messages(GROUP_JID).unwrap();
        let (msg, _) =
            rows.iter().find(|(m, _)| m.id == "a23-poll-1").expect("the poll reached the archive");
        match &msg.kind {
            backend::LiveMessageKind::Poll { options, my_votes, .. } => {
                (options.iter().map(|(_, c)| *c).collect::<Vec<u32>>(), my_votes.clone())
            }
            _ => panic!("not a poll"),
        }
    };
    seed_poll(&tx, &[1]);
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(GROUP_JID, "a23-poll-1");
    assert_eq!(view_votes(&app, mid), vec![1], "control: the poll seeds at my vote 1");
    assert_eq!(
        archived_poll(&app),
        (vec![0, 1, 0], vec![1]),
        "control: the archived tally seeds at my vote 1"
    );
    // Session 1: my confirmed selection [1] changes to
    // [2] through the vote path; no outcome ever arrives
    // for it.
    app.vote_poll(mid, 2);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::VotePoll { options, .. } => Some(options),
        _ => None,
    });
    assert_eq!(left, Some(vec![2]), "control: the session 1 vote left");
    assert_eq!(
        app.conversation.pending_poll_votes.get(&mid),
        Some(&vec![1]),
        "control: the session 1 vote parks its previous selection"
    );
    assert_eq!(view_votes(&app, mid), vec![2], "control: the session 1 vote applies");
    assert_eq!(
        archived_poll(&app),
        (vec![0, 0, 1], vec![2]),
        "control: the session 1 vote persists at once"
    );
    // The session ends with the vote unsettled: its event
    // channel drops with the session, so no outcome for it
    // can ever consume the snapshot.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    assert!(
        app.conversation.pending_poll_votes.is_empty(),
        "the ended session's poll vote snapshot is gone at the boundary"
    );
    // Session 2 in the same app run: a fresh harness
    // session on the same app (the snapshot lives on the
    // app, not the session), the group and the poll
    // re-seeded under their deterministic ids, the poll
    // at the selection session 1 persisted, [2].
    let (mut app2, tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let chat_id2 = seed_group_chat_c18(&mut app, &tx2, &ctx, GROUP_JID);
    assert_eq!(chat_id2, chat_id, "control: the re-seeded group keeps its chat id");
    seed_poll(&tx2, &[2]);
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(view_votes(&app, mid), vec![2], "control: the poll re-seeds at my vote 2");
    assert_eq!(
        archived_poll(&app),
        (vec![0, 0, 1], vec![2]),
        "control: the archived tally re-seeds at my vote 2"
    );
    // Session 2 changes my vote to [0] through the same
    // path.
    app.vote_poll(mid, 0);
    let left = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).find_map(|command| match command {
        BackendCommand::VotePoll { options, .. } => Some(options),
        _ => None,
    });
    assert_eq!(left, Some(vec![0]), "control: the session 2 vote left");
    assert_eq!(view_votes(&app, mid), vec![0], "control: the session 2 vote applies");
    // The session 2 vote is refused: its failure must
    // roll back to session 2's own pre-vote selection.
    tx2.send(BackendEvent::PollVoteFailed {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "a23-poll-1".to_owned(),
        message: "Voting failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: the failure rolls back to
    // session 2's true pre-vote selection [2], in the
    // view, the mirror and the archive, not to the stale
    // session 1 snapshot [1].
    assert_eq!(
        view_votes(&app, mid),
        vec![2],
        "the failed session 2 vote rolls the view back to 2, not the stale session 1 selection"
    );
    assert_eq!(
        mirror_votes(&app, mid),
        vec![2],
        "the failed session 2 vote rolls the mirror back to 2, not the stale session 1 selection"
    );
    assert_eq!(
        archived_poll(&app),
        (vec![0, 0, 1], vec![2]),
        "the failed session 2 vote rolls the archived tally back to 2, not the stale session 1 selection"
    );
}

/// The
/// event RSVP rollback snapshot in
/// `pending_event_rsvps` is session-scoped state,
/// because it is consumed only by the ended session's
/// EventRespondFailed outcome, so a snapshot filed in a
/// session that ends must not ride into the next
/// session. On this tree the snapshot survives
/// end_live_session: session 2 re-seeds the event at
/// the optimistic session 1 answer, its own answer
/// change keeps the stale snapshot via
/// `or_insert_with`, and its EventRespondFailed then
/// spends the stale None snapshot through the
/// retraction leg, clearing a confirmed Going answer
/// in the mirror and the archive instead of restoring
/// it.
#[test]
pub(super) fn an_event_rsvp_snapshot_from_an_ended_session_cannot_roll_back_the_next_session() {
    const GROUP_JID: &str = "120363001234567924@g.us";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    // The event seed: session 1 seeds it with my answer
    // None and an empty tally; session 2 re-seeds the
    // same event under the same protocol id at its
    // confirmed Going answer.
    let seed_event = |tx: &std::sync::mpsc::Sender<BackendEvent>,
                      my_rsvp: Option<backend::EventRsvp>| {
        let mut msg = LiveMessage::text(
            "a23-evt-1",
            GROUP_JID,
            Some("Alice".to_owned()),
            "Sunday hike",
            BASE_TS + 100,
            false,
        );
        msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
        msg.kind = backend::LiveMessageKind::Event {
            name: "Sunday hike".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 0,
            location: "Trailhead".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
            my_rsvp,
            going: if my_rsvp == Some(backend::EventRsvp::Going) { 1 } else { 0 },
            maybe: 0,
            not_going: 0,
        };
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    };
    let view_event = |app: &App, mid: u64| match &app
        .conversation
        .conversation
        .iter()
        .find(|m| m.id == mid)
        .unwrap()
        .kind
    {
        core::model::MessageKind::Event { my_rsvp, going, maybe, .. } => (*my_rsvp, *going, *maybe),
        _ => panic!("not an event"),
    };
    let mirror_event = |app: &App, mid: u64| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        match &entry.iter().find(|(_, m)| m.id == mid).unwrap().1.kind {
            core::model::MessageKind::Event { my_rsvp, going, maybe, .. } => {
                (*my_rsvp, *going, *maybe)
            }
            _ => panic!("not an event"),
        }
    };
    let archived_event = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        let rows = store.messages(GROUP_JID).unwrap();
        let (msg, _) =
            rows.iter().find(|(m, _)| m.id == "a23-evt-1").expect("the event reached the archive");
        match &msg.kind {
            backend::LiveMessageKind::Event { my_rsvp, going, maybe, .. } => {
                (*my_rsvp, *going, *maybe)
            }
            _ => panic!("not an event"),
        }
    };
    seed_event(&tx, None);
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(GROUP_JID, "a23-evt-1");
    assert_eq!(view_event(&app, mid), (None, 0, 0), "control: the event seeds unanswered");
    assert_eq!(archived_event(&app), (None, 0, 0), "control: the archived tally seeds unanswered");
    // Session 1: I answer Going through the event path;
    // no outcome ever arrives for it.
    app.respond_event(mid, core::model::EventRsvp::Going, None);
    let left = std::iter::from_fn(|| cmd_rx.try_recv().ok()).find_map(|command| match command {
        BackendCommand::RespondEvent { response, .. } => Some(response),
        _ => None,
    });
    assert_eq!(left, Some(backend::EventRsvp::Going), "control: the session 1 answer left");
    assert_eq!(
        app.conversation.pending_event_rsvps.get(&mid),
        Some(&None),
        "control: the session 1 answer parks its previous answer, none"
    );
    assert_eq!(
        view_event(&app, mid),
        (Some(core::model::EventRsvp::Going), 1, 0),
        "control: the session 1 answer applies"
    );
    assert_eq!(
        archived_event(&app),
        (Some(backend::EventRsvp::Going), 1, 0),
        "control: the session 1 answer persists at once"
    );
    // The session ends with the answer unsettled: its
    // event channel drops with the session, so no outcome
    // for it can ever consume the snapshot.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    assert!(
        app.conversation.pending_event_rsvps.is_empty(),
        "the ended session's event RSVP snapshot is gone at the boundary"
    );
    // Session 2 in the same app run: a fresh harness
    // session on the same app (the snapshot lives on the
    // app, not the session), the group and the event
    // re-seeded under their deterministic ids, the event
    // at the Going answer session 1 persisted.
    let (mut app2, tx2, _ctx2, cmd_rx2, _data_dir_guard) = live_app();
    app.session.live = app2.session.live.take();
    let chat_id2 = seed_group_chat_c18(&mut app, &tx2, &ctx, GROUP_JID);
    assert_eq!(chat_id2, chat_id, "control: the re-seeded group keeps its chat id");
    seed_event(&tx2, Some(backend::EventRsvp::Going));
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(
        view_event(&app, mid),
        (Some(core::model::EventRsvp::Going), 1, 0),
        "control: the event re-seeds at my confirmed Going"
    );
    assert_eq!(
        archived_event(&app),
        (Some(backend::EventRsvp::Going), 1, 0),
        "control: the archived tally re-seeds at my confirmed Going"
    );
    // Session 2 changes my answer to Maybe through the
    // same path.
    app.respond_event(mid, core::model::EventRsvp::Maybe, None);
    let left = std::iter::from_fn(|| cmd_rx2.try_recv().ok()).find_map(|command| match command {
        BackendCommand::RespondEvent { response, .. } => Some(response),
        _ => None,
    });
    assert_eq!(left, Some(backend::EventRsvp::Maybe), "control: the session 2 answer left");
    assert_eq!(
        view_event(&app, mid),
        (Some(core::model::EventRsvp::Maybe), 0, 1),
        "control: the session 2 answer applies"
    );
    // The session 2 answer is refused: its failure must
    // restore session 2's own pre-answer state, the
    // confirmed Going.
    tx2.send(BackendEvent::EventRespondFailed {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "a23-evt-1".to_owned(),
        message: "Answering failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Discriminating asserts: the failure restores the
    // confirmed Going, in the view, the mirror and the
    // archive, instead of spending the ended session's
    // None snapshot through the retraction leg.
    assert_eq!(
        view_event(&app, mid),
        (Some(core::model::EventRsvp::Going), 1, 0),
        "the failed session 2 answer restores Going in the view, not the stale retraction"
    );
    assert_eq!(
        mirror_event(&app, mid),
        (Some(core::model::EventRsvp::Going), 1, 0),
        "the failed session 2 answer restores Going in the mirror, not the stale retraction"
    );
    assert_eq!(
        archived_event(&app),
        (Some(backend::EventRsvp::Going), 1, 0),
        "the failed session 2 answer restores Going in the archived tally, not the stale retraction"
    );
}

/// Two event edits in
/// flight both fail. Edit 1 renames my event Alpha ->
/// Bravo and edit 2 renames it Bravo -> Charlie before
/// either is answered, and the EventEditFailed arm pops
/// the oldest parked snapshot and unconditionally
/// re-applies it, so the first failure restores Alpha
/// and the second failure then applies edit 2's Bravo
/// snapshot, a purely local optimistic state the server
/// never held. Both edits failed, so the only correct
/// final state is the original Alpha in the view, the
/// mirror, the archive and the chat preview.
#[test]
pub(super) fn two_failed_event_edits_restore_the_original_event_fields() {
    const A21_GROUP_JID: &str = "120363001234567921@g.us";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, A21_GROUP_JID);
    let mut msg = LiveMessage::text(
        "a21-evt-1",
        A21_GROUP_JID,
        Some("Alice".to_owned()),
        "Alpha hike",
        BASE_TS + 100,
        true,
    );
    msg.sender_jid = Some("6281111111999@s.whatsapp.net".to_owned());
    msg.kind = backend::LiveMessageKind::Event {
        name: "Alpha hike".to_owned(),
        description: String::new(),
        start_time: 1_700_086_400,
        end_time: 0,
        location: "Trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    let mid = message_id(A21_GROUP_JID, "a21-evt-1");
    assert_eq!(
        app.conversation.conversation.len(),
        1,
        "control: the event is open in the conversation"
    );
    let event_name = |kind: &core::model::MessageKind| -> String {
        match kind {
            core::model::MessageKind::Event { name, .. } => name.clone(),
            _ => panic!("not an event"),
        }
    };
    let view_event = |app: &App| {
        let m = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        (event_name(&m.kind), m.body.clone())
    };
    let mirror_event = |app: &App| {
        let entry = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        let m = &entry.iter().find(|(_, m)| m.id == mid).unwrap().1;
        (event_name(&m.kind), m.body.clone())
    };
    let archived_body = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store
            .messages(A21_GROUP_JID)
            .unwrap()
            .into_iter()
            .find(|(m, _)| m.id == "a21-evt-1")
            .expect("the event reached the archive")
            .0
            .body
    };
    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    assert_eq!(
        view_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "control: the conversation holds the event before the edits"
    );
    assert_eq!(archived_body(&app), "Alpha hike", "control: archived body before the edits");
    // Edit 1 and edit 2, both through the edit form's
    // product path (open_event_edit + submit_event_edit,
    // the callers of apply_event_fields), with no backend
    // answer in between.
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Bravo hike".to_owned();
    app.submit_event_edit();
    app.open_event_edit(mid);
    app.conversation.event_edit_draft.as_mut().unwrap().2.name = "Charlie hike".to_owned();
    app.submit_event_edit();
    assert_eq!(
        view_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: both optimistic edits applied in the view"
    );
    assert_eq!(
        mirror_event(&app),
        ("Charlie hike".to_owned(), "Charlie hike".to_owned()),
        "control: both optimistic edits applied in the mirror"
    );
    assert_eq!(archived_body(&app), "Charlie hike", "control: both edits reached the archive");
    assert_eq!(
        app.conversation
            .pending_event_edits
            .get(&mid)
            .and_then(|queue| queue.front())
            .map(&event_name),
        Some("Alpha hike".to_owned()),
        "control: the parked snapshot is the first edit's Alpha kind, in the shared slot"
    );
    // Edit 1 is refused: its failure pops the Alpha
    // snapshot and re-applies it.
    tx.send(BackendEvent::EventEditFailed {
        chat_jid: A21_GROUP_JID.to_owned(),
        message_id: "a21-evt-1".to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Edit 2 is refused too: its failure pops the Bravo
    // snapshot, but Bravo was never held by the server,
    // so it must not become the final state anywhere.
    tx.send(BackendEvent::EventEditFailed {
        chat_jid: A21_GROUP_JID.to_owned(),
        message_id: "a21-evt-1".to_owned(),
        message: "boom".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        view_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "two failed edits restore the original name in the view"
    );
    assert_eq!(
        mirror_event(&app),
        ("Alpha hike".to_owned(), "Alpha hike".to_owned()),
        "two failed edits restore the original name in the mirror"
    );
    assert_eq!(
        archived_body(&app),
        "Alpha hike",
        "two failed edits restore the original name in the archive"
    );
    assert_eq!(
        mirror_preview(&app),
        "Alpha hike",
        "two failed edits restore the original name in the chat preview"
    );
}

/// A call start
/// whose dispatch fails arms no outgoing-video flag, and
/// a later Ringing adoption is not painted as a video
/// call (the shape, on the sibling start path
/// the join_call_link fix did not touch).
#[test]
pub(super) fn a_call_start_on_a_dead_channel_arms_no_outgoing_video() {
    const CALL_JID: &str = "6281200002240@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(CALL_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CALL_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    app.chatlist.selected_chat = chat_id;
    assert!(!app.calls.outgoing_video, "control: no outgoing video is armed yet");
    assert!(app.calls.active.is_none(), "control: no call is active yet");
    drop(cmd_rx);
    app.start_call_kind(true);
    assert!(!app.calls.outgoing_video, "a video start that never left arms no outgoing-video flag");
    tx.send(BackendEvent::CallChanged {
        call_id: "call-c20-224".to_owned(),
        chat_jid: CALL_JID.to_owned(),
        phase: backend::CallPhase::Ringing,
        seconds: 0,
        reason: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let adopted = app.calls.active.as_ref().expect("the Ringing phase adopts the call");
    assert!(!adopted.video, "a voice call adoption is not painted as a video call");
}

/// A failed
/// business-profile fetch is retried when the profile
/// dock browses away to another chat and back, the way
/// it is retried when the dock closes and reopens. The
/// dock follows the selected chat without closing, so
/// the switch away ends the first visit.
#[test]
pub(super) fn a_failed_business_profile_fetch_is_retried_when_the_dock_returns_by_chat_switching() {
    const BIZ_A_JID: &str = "6281200002251@s.whatsapp.net";
    const BIZ_B_JID: &str = "6281200002252@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(BIZ_A_JID)).unwrap();
    tx.send(dm_upsert(BIZ_B_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let a_id = jid_id(BIZ_A_JID);
    let b_id = jid_id(BIZ_B_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == a_id), "control: chat A is seeded");
    assert!(app.chatlist.chats.iter().any(|c| c.id == b_id), "control: chat B is seeded");
    app.panels.profile_open = true;
    app.chatlist.selected_chat = a_id;
    app.ensure_business_profile(BIZ_A_JID);
    loop {
        match cmd_rx.try_recv() {
            Ok(BackendCommand::FetchBusinessProfile { chat_jid }) => {
                assert_eq!(chat_jid, BIZ_A_JID, "control: the first fetch targets A");
                break;
            }
            Ok(_) => continue,
            Err(e) => panic!("expected a FetchBusinessProfile command, queue emptied: {e:?}"),
        }
    }
    app.apply_business_profile_fetch_failed(BIZ_A_JID.to_owned(), "boom".to_owned());
    assert!(
        app.panels.business.profiles_failed.contains_key(BIZ_A_JID),
        "control: the failure latched"
    );
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(480.0, 800.0));
    app.chatlist.selected_chat = b_id;
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("biz-c20-away-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        app.draw_profile_dock(&mut root, false);
    });
    out.textures_delta.clear();
    while cmd_rx.try_recv().is_ok() {}
    app.chatlist.selected_chat = a_id;
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("biz-c20-back-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        app.draw_profile_dock(&mut root, false);
    });
    out.textures_delta.clear();
    let mut commands = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        commands.push(cmd);
    }
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::FetchBusinessProfile { chat_jid } if chat_jid == BIZ_A_JID
        )),
        "returning to A asks for its business profile again: {commands:?}"
    );
}

/// A contact About
/// fetch whose deferred dock dispatch fails releases
/// its fetch-once mark, so a later dock opening on a
/// live channel asks again (the shape, on the
/// dock command queue leg).
#[test]
pub(super) fn a_contact_about_fetch_whose_dispatch_fails_releases_its_requested_mark() {
    const ABOUT_JID: &str = "6281200002260@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx, _data_dir_guard) = live_app();
    tx.send(dm_upsert(ABOUT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(ABOUT_JID);
    assert!(app.chatlist.chats.iter().any(|c| c.id == chat_id), "control: the chat is seeded");
    app.chatlist.selected_chat = chat_id;
    app.panels.profile_open = true;
    assert!(
        !app.session.contact_about_requested.contains(ABOUT_JID),
        "control: the About fetch is unrequested yet"
    );
    drop(cmd_rx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(480.0, 800.0));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("about-c20-dead-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        app.draw_profile_dock(&mut root, false);
    });
    out.textures_delta.clear();
    assert!(
        !app.session.contact_about_requested.contains(ABOUT_JID),
        "an About fetch that never left releases its requested mark"
    );
    let (cmd_tx, cmd_rx2) = std::sync::mpsc::channel::<BackendCommand>();
    app.session.live.as_mut().unwrap().channels.commands = cmd_tx;
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut out = ctx.run_pass(input, |ctx| {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("about-c20-live-root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        app.draw_profile_dock(&mut root, false);
    });
    out.textures_delta.clear();
    let mut commands = Vec::new();
    while let Ok(cmd) = cmd_rx2.try_recv() {
        commands.push(cmd);
    }
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            BackendCommand::FetchContactAbout { chat_jid } if chat_jid == ABOUT_JID
        )),
        "a later dock opening dispatches the About fetch again: {commands:?}"
    );
}

/// The painted rect of the text shape
/// whose galley carries exactly `text`.
pub(super) fn painted_text_rect(out: &egui::FullOutput, text: &str) -> Option<egui::Rect> {
    out.shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Text(shape) if shape.galley.job.text == text => {
            Some(clipped.shape.visual_bounding_rect())
        }
        _ => None,
    })
}

/// The painted rect of the app button
/// whose centred label is `label` (the button paints its
/// fill as a 40 px tall rect around the label's centre).
pub(super) fn painted_button_rect(out: &egui::FullOutput, label: &str) -> Option<egui::Rect> {
    let centre = painted_text_rect(out, label)?.center();
    out.shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Rect(shape)
            if shape.rect.contains(centre) && (shape.rect.height() - 40.0).abs() < 1.5 =>
        {
            Some(shape.rect)
        }
        _ => None,
    })
}

/// The blocked-contacts picker paints
/// the candidate name as an unbounded label in a
/// non-wrapping horizontal row, so an ordinary 32-char
/// name ends past the card row's right edge (276) and
/// collides with the Block button at 320x480.
#[test]
pub(super) fn the_block_picker_row_fits_the_minimum_window() {
    const CANDIDATE_JID: &str = "6287777777777@s.whatsapp.net";
    const CANDIDATE_NAME: &str = "Alexander Maximilian Christopher";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(super::burst_drain_tests::dm_upsert_titled(CANDIDATE_JID, CANDIDATE_NAME)).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.chatlist.chats.iter().any(|c| c.title == CANDIDATE_NAME),
        "control: the candidate chat is on the roster"
    );
    app.settings.motion = crate::motion::MotionSetting::Off;
    app.shell.single_pane = true;
    app.shell.settings_page_open = true;
    app.settings.settings_tab = "Privacy & Security";
    app.panels.settings_blocked_open = true;
    app.panels.block_picker_open = true;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("block-picker-c20-root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_settings(&mut root);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the settings pass paints");
    let title = painted_text_rect(&out, CANDIDATE_NAME).expect("the candidate name paints");
    let block = painted_button_rect(&out, "Block").expect("the Block button paints");
    assert!(
        title.right() <= 276.5,
        "the candidate name ends at {:.1}, past the card row's right edge (276)",
        title.right()
    );
    assert!(
        block.right() <= 320.0,
        "the Block button ends at {:.1}, past the window's right edge (320)",
        block.right()
    );
    assert!(
        block.left() >= title.right() - 0.5,
        "the Block button starts at {:.1}, overlapping the name ending at {:.1}",
        block.left(),
        title.right()
    );
}

/// Group join-request rows put an
/// unbounded requester name beside two fixed buttons in a
/// 288 px dock row, so the Reject button paints off the
/// 320 window for an ordinary-length requester name.
#[test]
pub(super) fn join_request_row_buttons_stay_on_screen_at_the_minimum_window() {
    const GROUP_JID: &str = "120363001234567820@g.us";
    const REQUESTER_JID: &str = "6285555555555@s.whatsapp.net";
    const REQUESTER_NAME: &str = "Alexander Maximilian Christopher";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    app.panels.groups.approval.insert(chat_id, true);
    app.panels.groups.join_requests =
        Some((chat_id, vec![(REQUESTER_JID.to_owned(), REQUESTER_NAME.to_owned())]));
    app.chatlist.selected_chat = chat_id;
    app.settings.motion = crate::motion::MotionSetting::Off;
    let fill = crate::theme::rgb(app.tokens().bg_panel);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("join-request-c20-dock"),
                egui::UiBuilder::new().max_rect(screen),
            );
            egui::Panel::right("profile_dock")
                .exact_size(320.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(16, 12)))
                .show(&mut root, |ui| {
                    app.draw_profile_dock(ui, false);
                });
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the dock pass paints");
    // The requester name's own Text shape never reaches
    // the painted output in this harness (the row sits deep
    // in the dock's scroll area), so the name expect is
    // dropped. The buttons are the evidence: their
    // displacement is the overflow.
    let approve = painted_button_rect(&out, "Approve").expect("the Approve button paints");
    let reject = painted_button_rect(&out, "Reject").expect("the Reject button paints");
    assert!(
        approve.right() <= 320.0,
        "the Approve button ends at {:.1}, past the window's right edge (320)",
        approve.right()
    );
    assert!(
        reject.right() <= 320.0,
        "the Reject button ends at {:.1}, past the window's right edge (320)",
        reject.right()
    );
}

/// Dock_member_row_labeled charges
/// the member label's UNBOUNDED natural width against
/// the name budget (name_max = col_max - label_w), so a
/// 42-char peer-set member label drives the name's
/// budget to zero and no name shape paints, at the
/// shipped test's 320x480 dock geometry (row
/// x 16..304, col_max 206 with kebab only). Painted
/// through the real profile dock: seed the group
/// through a chat upsert (seed_group_chat_c18), seed
/// the member through a GroupMembers event, select the
/// chat, paint the dock in a 320-wide right Panel over
/// repeated run_pass frames at 320x480, and read the
/// painted shapes. The member label rides the
/// GroupMembers tuple's fourth element (the
/// backend::GroupMemberRow label slot, the same slot
/// that carries Carol's "Design" label in
/// member_rows_lead_with_names), which
/// resolve_member_rows stores verbatim as
/// MemberRow::member_label.
#[test]
pub(super) fn long_member_label_keeps_a_visible_member_name_in_the_profile_dock() {
    const GROUP_JID: &str = "120363001234567831@g.us";
    const MEMBER_JID: &str = "6285555555556@s.whatsapp.net";
    const NAME: &str = "Alexander Maximilian Christopher";
    const LABEL: &str = "Ketua kelompok tani makmur sejahtera abadi";
    assert_eq!(LABEL.chars().count(), 42, "control: the member label is 42 chars");
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = seed_group_chat_c18(&mut app, &tx, &ctx, GROUP_JID);
    tx.send(BackendEvent::GroupMembers {
        chat_jid: GROUP_JID.to_owned(),
        members: vec![(MEMBER_JID.to_owned(), NAME.to_owned(), false, Some(LABEL.to_owned()))],
        own_admin: false,
        own_label: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let rows = app
            .panels
            .groups
            .live_members
            .get(&chat_id)
            .expect("control: the member rows are stored");
        assert_eq!(rows.len(), 1, "control: exactly the seeded member is stored");
        assert_eq!(rows[0].label, NAME, "control: the member row carries the member name");
        assert_eq!(
            rows[0].member_label.as_deref(),
            Some(LABEL),
            "control: the member row carries the long member label"
        );
    }
    app.chatlist.selected_chat = chat_id;
    app.settings.motion = crate::motion::MotionSetting::Off;
    let fill = crate::theme::rgb(app.tokens().bg_panel);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("a21-member-label-dock"),
                egui::UiBuilder::new().max_rect(screen),
            );
            egui::Panel::right("profile_dock")
                .exact_size(320.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(16, 12)))
                .show(&mut root, |ui| {
                    app.draw_profile_dock(ui, false);
                });
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the dock pass paints");
    // Controls: the member label and the row's kebab
    // both paint, and both stay inside the row (the
    // dock content row spans x 16..304 at this geometry).
    // The kebab paints its MoreVert glyph as a text
    // shape (icons::draw, Icon::MoreVert, U+E5D4); the
    // member row's kebab is the dock's only MoreVert.
    let label = painted_text_rect(&out, LABEL).expect("control: the member label paints");
    assert!(
        label.right() <= 304.5,
        "control: the member label ends at {:.1}, past the row's right edge (304)",
        label.right()
    );
    let kebab = painted_text_rect(&out, "\u{e5d4}").expect("control: the kebab paints");
    assert!(
        kebab.right() <= 304.5,
        "control: the kebab ends at {:.1}, past the row's right edge (304)",
        kebab.right()
    );
    // Discriminating asserts last: a visible name shape
    // exists beside the long label. On the defective
    // tree name_max is 0, so the name galley is empty
    // (width 0, or no shape at all, read here as a zero
    // rect so the width assert below is the failure).
    let name = painted_text_rect(&out, NAME)
        .unwrap_or(egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::ZERO));
    assert!(
        name.right() <= 304.5,
        "the member name ends at {:.1}, past the row's right edge (304)",
        name.right()
    );
    assert!(
        name.width() >= 60.0,
        "the member name paints {:.1} wide beside a long member label, \
             not a recognisable fragment (60 or more)",
        name.width()
    );
}

/// The Channels panel's
/// found-channel card paints the channel name as an
/// unbounded label in a non-wrapping horizontal row,
/// so a 40-char server channel name paints past the
/// card's inner right edge (292) and the window edge at
/// 320x480, pushing the verified badge offscreen.
#[test]
pub(super) fn found_channel_card_truncates_a_long_name_before_the_verified_badge() {
    const CHANNEL_JID: &str = "120363000000000002@newsletter";
    const NAME: &str = "Alexander Maximilian Christopher Junior";
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    app.panels.channel_found = Some(backend::LiveChannel {
        jid: CHANNEL_JID.to_owned(),
        name: NAME.to_owned(),
        description: String::new(),
        followers: 42,
        verified: true,
        role: backend::LiveChannelRole::Guest,
        muted: false,
        follower_muted: false,
        invite_code: None,
        created_at: 0,
    });
    assert_eq!(
        app.panels.channel_found.as_ref().map(|c| c.name.as_str()),
        Some(NAME),
        "control: the found channel carries the long server name"
    );
    // Since the channels discovery rework the found card
    // paints on the Find channels page (the only place a
    // lookup can start), so the pass opens that page.
    app.panels.channel_find_page_open = true;
    app.settings.motion = crate::motion::MotionSetting::Off;
    app.shell.single_pane = true;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("a21-found-card-root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_channels_panel(&mut root);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the channels pass paints");
    let follow = painted_button_rect(&out, "Follow").expect("control: the Follow button paints");
    assert!(
        follow.right() <= 320.0,
        "control: the Follow button ends at {:.1}, past the window's right edge (320)",
        follow.right()
    );
    let name = painted_text_rect(&out, NAME).expect("the found channel name paints");
    // The verified badge paints its check glyph as a
    // text shape (icons::draw, Icon::Check, U+E668).
    let badge = painted_text_rect(&out, "\u{e668}").expect("the verified badge paints");
    // Discriminating asserts last.
    assert!(
        name.right() <= 292.5,
        "the found channel name ends at {:.1}, past the card's inner right edge (292)",
        name.right()
    );
    assert!(
        badge.right() <= 320.0,
        "the verified badge ends at {:.1}, past the window's right edge (320)",
        badge.right()
    );
}

/// The channel info dialog paints
/// the channel name as an unbounded horizontal label
/// beside the verified badge and the close button, so
/// a 40-char name sizes the dialog's Window to content
/// and centres it partially off the 320-wide screen
/// (the name's painted min x measured -4.0 on the
/// build box).
#[test]
pub(super) fn channel_info_dialog_keeps_a_long_name_fully_on_screen() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    const NAME: &str = "Alexander Maximilian Christopher Junior";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: NAME.to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    app.session.live.as_mut().unwrap().channel_meta.insert(
        CHANNEL_JID.to_owned(),
        backend::LiveChannel {
            jid: CHANNEL_JID.to_owned(),
            name: NAME.to_owned(),
            description: String::new(),
            followers: 42,
            verified: true,
            role: backend::LiveChannelRole::Guest,
            muted: false,
            follower_muted: false,
            invite_code: None,
            created_at: 0,
        },
    );
    app.panels.channel_info_for = Some(chat_id);
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the info dialog pass paints");
    // The close button paints its glyph as a text shape
    // (icons::draw, Icon::X, U+E5CD).
    let close = painted_text_rect(&out, "\u{e5cd}").expect("control: the close button paints");
    let name = painted_text_rect(&out, NAME).expect("the channel name paints");
    // Discriminating asserts last: the name shape sits
    // fully on the 320-wide screen, and the close glyph
    // paints within the screen too.
    assert!(
        name.min.x >= 0.0,
        "the channel name starts at {:.1}, off the left edge of the 320-wide screen",
        name.min.x
    );
    assert!(
        name.max.x <= 320.0,
        "the channel name ends at {:.1}, past the right edge of the 320-wide screen",
        name.max.x
    );
    assert!(
        close.min.x >= 0.0 && close.right() <= 320.0,
        "the close glyph paints at {:.1}..{:.1}, outside the 320-wide screen",
        close.min.x,
        close.right()
    );
}

/// The channel info dialog
/// paints the invite-link row as two plain labels in a
/// horizontal row with no truncation or width budget,
/// so the value built from the server-supplied
/// invite_code paints past the dialog and the window.
/// With the fake backend's own shipped own-channel
/// invite code ("WeekendBuildsDemo") the value's
/// painted text ends past the 320-wide screen's right
/// edge, even though the short channel name and the
/// close glyph stay fully on screen as controls.
#[test]
pub(super) fn channel_info_dialog_keeps_the_invite_link_on_screen() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    const NAME: &str = "City News";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: NAME.to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    app.session.live.as_mut().unwrap().channel_meta.insert(
        CHANNEL_JID.to_owned(),
        backend::LiveChannel {
            jid: CHANNEL_JID.to_owned(),
            name: NAME.to_owned(),
            description: String::new(),
            followers: 42,
            verified: true,
            role: backend::LiveChannelRole::Guest,
            muted: false,
            follower_muted: false,
            invite_code: Some("WeekendBuildsDemo".to_owned()),
            created_at: 0,
        },
    );
    app.panels.channel_info_for = Some(chat_id);
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the info dialog pass paints");
    // The close button paints its glyph as a text shape
    // (icons::draw, Icon::X, U+E5CD).
    let close = painted_text_rect(&out, "\u{e5cd}").expect("control: the close button paints");
    let name = painted_text_rect(&out, NAME).expect("control: the channel name paints");
    // The invite link is the one painted text that
    // carries the channel URL.
    let invite = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.job.text.contains("whatsapp.com/channel/") => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("the invite link paints");
    // Control first: the close glyph sits fully on
    // the 320-wide screen.
    assert!(
        close.right() <= 320.0,
        "control: the close glyph ends at {:.1}, past the right edge of the 320-wide screen",
        close.right()
    );
    // Discriminating assert: the invite link's painted
    // text stays on the 320-wide screen. (The name
    // control from the first construction ran before
    // this assert and blocked it: the unbounded invite
    // row widens the dialog and drags the name off the
    // left edge, so the name check runs after this one;
    // both must hold once the invite row is bounded.)
    assert!(
        invite.right() <= 320.0,
        "the invite link ends at {:.1}, past the right edge of the 320-wide screen",
        invite.right()
    );
    assert!(
        name.min.x >= 0.0 && name.max.x <= 320.0,
        "the channel name paints at {:.1}..{:.1}, outside the 320-wide screen",
        name.min.x,
        name.max.x
    );
}

/// Clicking the channel info dialog's invite link copies
/// it: the row used to paint as two plain labels with
/// hover sense only, so the click the link invites did
/// nothing. The copy lands in the frame's copied text
/// and the confirmation notice stands.
#[test]
pub(super) fn channel_info_invite_link_copies_on_click() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    const NAME: &str = "City News";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: NAME.to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    app.session.live.as_mut().unwrap().channel_meta.insert(
        CHANNEL_JID.to_owned(),
        backend::LiveChannel {
            jid: CHANNEL_JID.to_owned(),
            name: NAME.to_owned(),
            description: String::new(),
            followers: 42,
            verified: true,
            role: backend::LiveChannelRole::Guest,
            muted: false,
            follower_muted: false,
            invite_code: Some("WeekendBuildsDemo".to_owned()),
            created_at: 0,
        },
    );
    app.panels.channel_info_for = Some(chat_id);
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the info dialog pass paints");
    let invite = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.job.text.contains("whatsapp.com/channel/") => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("the invite link paints");
    let at = invite.center();
    let press = egui::RawInput {
        screen_rect: Some(screen),
        events: vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut press_out = ctx.run_pass(press, |ctx| {
        app.draw_channel_info_dialog(ctx);
    });
    press_out.textures_delta.clear();
    let release = egui::RawInput {
        screen_rect: Some(screen),
        events: vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut release_out = ctx.run_pass(release, |ctx| {
        app.draw_channel_info_dialog(ctx);
    });
    release_out.textures_delta.clear();
    let copied: Vec<&str> = release_out
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        copied,
        ["https://whatsapp.com/channel/WeekendBuildsDemo"],
        "the click copies the invite link"
    );
    assert!(app.shell.notice.is_some(), "the copy is confirmed by a notice");
}

/// The Updates feed row ellipsizes
/// the status preview to the FULL row budget and then
/// appends " · {count/age subtitle}" outside that
/// budget, so the composed snippet paints past the
/// row's right edge (row right - 8) in the 440-wide
/// panel and the count/age tail is clipped off it.
#[test]
pub(super) fn long_status_preview_reserves_its_count_suffix_inside_the_feed_row() {
    const AUTHOR_JID: &str = "6286666666666@s.whatsapp.net";
    let (mut app, _tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let body = "The quick brown fox jumps over the lazy dog. ".repeat(5);
    for i in 0..3 {
        app.apply_status_received(backend::LiveStatus {
            id: format!("a21-status-{i}"),
            author_jid: AUTHOR_JID.to_owned(),
            author_name: Some("Status Author".to_owned()),
            body: if i == 2 { body.clone() } else { "earlier".to_owned() },
            timestamp: BASE_TS + i64::from(i) * 60,
            from_me: false,
            kind: backend::LiveMessageKind::Text,
            background_argb: Some(0xFF00_A884),
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
        });
    }
    assert_eq!(
        app.panels.updates.feed.len(),
        3,
        "control: the author's three statuses are in the feed"
    );
    app.settings.motion = crate::motion::MotionSetting::Off;
    // The feed row under test is the desktop panel's row.
    // Since the portrait Updates composition landed, the
    // single-pane surface paints the phone composition
    // (Status as a card row) instead, so this pass paints
    // the panel form at the panel's native 440 width.
    app.shell.single_pane = false;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(440.0, 800.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("a21-updates-root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_updates(&mut root);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the updates pass paints");
    let author = painted_text_rect(&out, "Status Author").expect("control: the author name paints");
    assert!(
        author.right() <= 432.5,
        "control: the author name ends at {:.1}, past the row's text edge (432)",
        author.right()
    );
    // The composed snippet is the one painted text that
    // carries the count subtitle ("3 updates").
    let snippet = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.job.text.contains("3 updates") => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("the feed row's snippet paints");
    // Discriminating: the panel row spans x 16..440,
    // so its text must end by row right - 8 (432).
    assert!(
        snippet.right() <= 432.5,
        "the feed snippet ends at {:.1}, past the row's right edge minus its inset (432)",
        snippet.right()
    );
}

/// The channel info dialog
/// paints one label per follower name in the follower
/// sample with no ScrollArea and no height cap, so a
/// normal 50-name sample totals about 1000 px of
/// content centred on the 480 height, with the close
/// glyph and the tail names offscreen.
#[test]
pub(super) fn channel_info_dialog_keeps_the_follower_sample_on_screen() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    const NAME: &str = "City News";
    const FIRST_FOLLOWER: &str = "Follower Number 01";
    const LAST_FOLLOWER: &str = "Follower Number 50";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: NAME.to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    let channel = super::groups::channel_admin::follower_sample_channel(CHANNEL_JID, NAME);
    app.session.live.as_mut().unwrap().channel_meta.insert(CHANNEL_JID.to_owned(), channel.clone());
    app.session.live.as_mut().unwrap().channel_infos.insert(
        CHANNEL_JID.to_owned(),
        backend::LiveChannelInfo {
            channel,
            admin_count: Some(2),
            follower_names: (1..=50).map(|n| format!("Follower Number {n:02}")).collect(),
        },
    );
    app.panels.channel_info_for = Some(chat_id);
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the info dialog pass paints");
    let close = painted_text_rect(&out, "\u{e5cd}").expect("control: the close button paints");
    painted_text_rect(&out, NAME).expect("control: the channel name paints");
    // Discriminating assert first: the close glyph sits
    // above the screen on this tree. (The follower
    // expects below are discriminating too, not
    // controls: egui's Label paints no shape at all for
    // a rect outside the clip, so an offscreen follower
    // name is absent from the output, verified by a
    // shape dump of this construction: name at -270..-255, close at -264..-255,
    // followers 01-08 culled, 09-35 painted.)
    assert!(
        close.top() >= 0.0 && close.bottom() <= 480.0,
        "the close glyph paints at {:.1}..{:.1} vertically, outside the 480 height",
        close.top(),
        close.bottom()
    );
    let first = painted_text_rect(&out, FIRST_FOLLOWER).expect("the first follower name paints");
    assert!(
        first.top() >= 0.0 && first.bottom() <= 480.0,
        "the first follower name paints at {:.1}..{:.1} vertically, outside the 480 height",
        first.top(),
        first.bottom()
    );
    // The tail of the sample is reachable by scrolling
    // no bounded dialog can paint
    // the 50th name in the initial pass, since egui's
    // Label emits no shape outside the clip, so this leg
    // wheels the dialog to the bottom and then holds
    // the last name to the same on-screen bounds.
    let mut last = None;
    for frame in 1..=40u32 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.05),
            events: vec![
                egui::Event::PointerMoved(egui::pos2(160.0, 240.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
            ..Default::default()
        };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        last = painted_text_rect(&pass, LAST_FOLLOWER);
        if last.is_some() {
            break;
        }
    }
    let last = last.expect("the last follower name paints after scrolling");
    assert!(
        last.top() >= 0.0 && last.bottom() <= 480.0,
        "the last follower name paints at {:.1}..{:.1} vertically, outside the 480 height",
        last.top(),
        last.bottom()
    );
}

/// The guest view of the channel info dialog carries
/// no admin section, so its scroll body holds only the
/// fact rows and the follower sample: with the body
/// shrunk to the widest fact row, a wheel over the
/// rest of the dialog never reaches the scroll area,
/// and the tail of the sample stays offscreen no
/// matter how long the user scrolls.
#[test]
pub(super) fn channel_info_dialog_keeps_the_follower_sample_on_screen_for_a_guest() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    const NAME: &str = "City News";
    const FIRST_FOLLOWER: &str = "Follower Number 01";
    const LAST_FOLLOWER: &str = "Follower Number 50";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: NAME.to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    let mut channel = super::groups::channel_admin::follower_sample_channel(CHANNEL_JID, NAME);
    channel.role = backend::LiveChannelRole::Guest;
    app.session.live.as_mut().unwrap().channel_meta.insert(CHANNEL_JID.to_owned(), channel.clone());
    app.session.live.as_mut().unwrap().channel_infos.insert(
        CHANNEL_JID.to_owned(),
        backend::LiveChannelInfo {
            channel,
            admin_count: Some(2),
            follower_names: (1..=50).map(|n| format!("Follower Number {n:02}")).collect(),
        },
    );
    app.panels.channel_info_for = Some(chat_id);
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the info dialog pass paints");
    let close = painted_text_rect(&out, "\u{e5cd}").expect("control: the close button paints");
    painted_text_rect(&out, NAME).expect("control: the channel name paints");
    // Discriminating assert first: the close glyph sits
    // above the screen on this tree. (The follower
    // expects below are discriminating too, not
    // controls: egui's Label paints no shape at all for
    // a rect outside the clip, so an offscreen follower
    // name is absent from the output, verified by a
    // shape dump of this construction: name at -270..-255, close at -264..-255,
    // followers 01-08 culled, 09-35 painted.)
    assert!(
        close.top() >= 0.0 && close.bottom() <= 480.0,
        "the close glyph paints at {:.1}..{:.1} vertically, outside the 480 height",
        close.top(),
        close.bottom()
    );
    let first = painted_text_rect(&out, FIRST_FOLLOWER).expect("the first follower name paints");
    assert!(
        first.top() >= 0.0 && first.bottom() <= 480.0,
        "the first follower name paints at {:.1}..{:.1} vertically, outside the 480 height",
        first.top(),
        first.bottom()
    );
    // The tail of the sample is reachable by scrolling
    // no bounded dialog can paint
    // the 50th name in the initial pass, since egui's
    // Label emits no shape outside the clip, so this leg
    // wheels the dialog to the bottom and then holds
    // the last name to the same on-screen bounds.
    let mut last = None;
    for frame in 1..=40u32 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.05),
            events: vec![
                egui::Event::PointerMoved(egui::pos2(160.0, 240.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
            ..Default::default()
        };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_info_dialog(ctx);
        });
        pass.textures_delta.clear();
        last = painted_text_rect(&pass, LAST_FOLLOWER);
        if last.is_some() {
            break;
        }
    }
    let last = last.expect("the last follower name paints after scrolling");
    assert!(
        last.top() >= 0.0 && last.bottom() <= 480.0,
        "the last follower name paints at {:.1}..{:.1} vertically, outside the 480 height",
        last.top(),
        last.bottom()
    );
}

/// The channel poll
/// composer paints the question field, one field row
/// per option, the multiple-answers checkbox and the
/// Cancel / Send row with no ScrollArea and no height
/// cap, so at 12 options the content totals about
/// 620 px centred on the 480 height, with Cancel and
/// Send offscreen.
#[test]
pub(super) fn channel_poll_composer_keeps_cancel_and_send_on_screen_at_twelve_options() {
    const CHANNEL_JID: &str = "120363000000000003@newsletter";
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHANNEL_JID.to_owned(),
        title: "City News".to_owned(),
        kind: LiveChatKind::Channel,
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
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
    }))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHANNEL_JID);
    app.panels.channel_poll_for = Some(chat_id);
    app.panels.channel_poll_question = "Lunch?".to_owned();
    app.panels.channel_poll_options = (1..=12).map(|n| format!("Option {n:02}")).collect();
    app.settings.motion = crate::motion::MotionSetting::Off;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(320.0, 480.0));
    let mut out = None;
    for _ in 0..4 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut pass = ctx.run_pass(input, |ctx| {
            app.draw_channel_poll_composer(ctx);
        });
        pass.textures_delta.clear();
        out = Some(pass);
    }
    let out = out.expect("the poll composer pass paints");
    let cancel = painted_text_rect(&out, "Cancel").expect("control: the Cancel button paints");
    let send = painted_text_rect(&out, "Post poll").expect("control: the Send button paints");
    let first_option =
        painted_text_rect(&out, "1.").expect("control: the first option label paints");
    assert!(
        cancel.top() >= 0.0 && cancel.bottom() <= 480.0,
        "the Cancel button paints at {:.1}..{:.1} vertically, outside the 480 height",
        cancel.top(),
        cancel.bottom()
    );
    assert!(
        send.top() >= 0.0 && send.bottom() <= 480.0,
        "the Send button paints at {:.1}..{:.1} vertically, outside the 480 height",
        send.top(),
        send.bottom()
    );
    assert!(
        first_option.top() >= 0.0,
        "the first option label paints at {:.1}, above the top of the 480 height",
        first_option.top()
    );
}

/// The #126 merge-blocker, at the application layer: a
/// snapshot resync replay re-emits the account's stored
/// clear/delete mutations, and applying one locally would
/// wipe the chat's archive rows. A repair action must never
/// destroy the archive, so a replay-tagged delete and a
/// replay-tagged clear both leave the chat, its list entry
/// and every stored message exactly as they were, while the
/// same events untagged (the ordinary path, covered by the
/// tests above) still apply in full.
#[test]
pub(super) fn snapshot_replay_delete_and_clear_leave_the_archive_intact() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let stored = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap().len()
    };
    let archived = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.chats().unwrap().iter().any(|c| c.jid == CHAT_JID)
    };
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "keep1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "archived history",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 1, "the message is archived before the replay");
    assert!(archived(&app));

    // The replay's clear: the stored messages survive.
    tx.send(BackendEvent::ChatCleared {
        chat_jid: CHAT_JID.to_owned(),
        delete_starred: true,
        last_message_timestamp: None,
        from_snapshot_replay: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 1, "a replayed clear must not wipe the archive");
    assert!(
        app.chatlist.chats.iter().any(|c| c.id == jid_id(CHAT_JID)),
        "the chat stays listed after a replayed clear"
    );

    // The replay's delete: the chat and its rows survive.
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(archived(&app), "a replayed delete must not remove the archive row");
    assert_eq!(stored(&app), 1, "a replayed delete must not remove stored messages");
    assert!(
        app.chatlist.chats.iter().any(|c| c.id == jid_id(CHAT_JID)),
        "the chat stays listed after a replayed delete"
    );

    // Control: the same delete untagged still applies in
    // full, so the suppression is the tag's doing, not a
    // broken delete path.
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!archived(&app), "an ordinary delete still removes the archive row");
    assert_eq!(stored(&app), 0, "an ordinary delete still removes stored messages");
}

/// The same archive rule for a replayed per-message
/// deletion: a snapshot resync replay re-emits the
/// account's stored delete-for-me records, and applying
/// one locally would remove a message the archive still
/// holds. A replay-tagged delete-for-me leaves the stored
/// message exactly as it was, while the same event
/// untagged (the ordinary path) still removes it.
#[test]
pub(super) fn snapshot_replay_delete_for_me_leaves_the_archive_intact() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    seed_chat(&mut app, &tx, &ctx);
    let stored = |app: &App| {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.messages(CHAT_JID).unwrap().len()
    };
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "keep1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "archived history",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 1, "the message is archived before the replay");

    // The replay's delete-for-me: the stored row survives.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "keep1".to_owned(),
        from_snapshot_replay: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 1, "a replayed delete-for-me must not remove the archived message");

    // Control: the same deletion untagged still applies in
    // full, so the suppression is the tag's doing, not a
    // broken delete path.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "keep1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(stored(&app), 0, "an ordinary delete-for-me still removes the message");
}
