use super::*;
use crate::state::{App, Args};
use std::path::PathBuf;
mod username_tests;
const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
const BASE_TS: i64 = 1_700_000_000;

/// An app in live mode whose backend channel the test feeds by hand, with an in-memory archive attached so the batch
/// flush is exercised too. The command receiver is returned with the app: dropping it would close the channel the
/// session sends commands on.
pub(super) fn live_app() -> (
    App,
    std::sync::mpsc::Sender<BackendEvent>,
    egui::Context,
    std::sync::mpsc::Receiver<BackendCommand>,
) {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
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
    (app, evt_tx, ctx, cmd_rx)
}

pub(super) fn incoming(id: &str, ts: i64) -> BackendEvent {
    BackendEvent::MessageUpsert(LiveMessage::text(
        id,
        CHAT_JID,
        Some("Sender".to_owned()),
        format!("message {id}"),
        ts,
        false,
    ))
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
        // starve it past the iteration cap on a slow or
        // throttled machine.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the event queue did not drain");
}

pub(super) fn viewed_status(id: &str, author_jid: &str) -> backend::LiveStatus {
    backend::LiveStatus {
        id: id.to_owned(),
        author_jid: author_jid.to_owned(),
        author_name: Some("Sarah".to_owned()),
        body: "hello status".to_owned(),
        timestamp: BASE_TS,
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
    }
}

/// With read receipts off, viewing a status must not tell the author. The local viewed
/// mark still lands, so the UI shows the status as seen, but no MarkAsRead command leaves the app.
#[test]
fn status_view_sends_no_receipt_when_read_receipts_are_off() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.settings.read_receipts = false;
    let status = viewed_status("st-off", CHAT_JID);
    app.mark_status_viewed(&status);
    assert!(
        app.panels.updates.viewed.contains("st-off"),
        "the local viewed mark lands regardless of the toggle"
    );
    assert!(
        cmd_rx.try_recv().is_err(),
        "no command, in particular no MarkAsRead, is sent with receipts off"
    );
}

/// With read receipts on, the
/// first view sends exactly one MarkAsRead addressed to
/// the broadcast with the author as participant, and the
/// once-guard keeps a second view silent.
#[test]
fn status_view_sends_one_receipt_when_read_receipts_are_on() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.settings.read_receipts = true;
    let status = viewed_status("st-on", CHAT_JID);
    app.mark_status_viewed(&status);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::MarkAsRead { chat_jid, sender_jid, message_ids }) => {
            assert_eq!(chat_jid, crate::live::STATUS_BROADCAST_JID);
            assert_eq!(sender_jid.as_deref(), Some(CHAT_JID));
            assert_eq!(message_ids, vec!["st-on".to_owned()]);
        }
        other => panic!("expected one MarkAsRead, got {other:?}"),
    }
    app.mark_status_viewed(&status);
    assert!(cmd_rx.try_recv().is_err(), "the second view sends nothing more");
}

/// `Mark_status_viewed`
/// spends its once-guard before the dispatch, inserting
/// the status id into `updates.viewed` first and only
/// then sending the MarkAsRead receipt through the
/// outcome-discarding `send_backend`. On a dead command
/// channel the receipt never leaves, the id is never
/// removed, and every later opening returns at the spent
/// guard, so the status shows viewed for the whole
/// session while the author never receives the receipt
/// and no retry is possible.
#[test]
fn a_status_view_whose_receipt_dispatch_fails_is_not_marked_viewed() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.settings.read_receipts = true;
    drop(cmd_rx);
    app.mark_status_viewed(&viewed_status("st-dead", CHAT_JID));
    assert!(
        !app.panels.updates.viewed.contains("st-dead"),
        "a view whose receipt never left must not spend the once-guard"
    );
    let notice = app.shell.notice.as_ref().expect("a notice stands");
    assert_eq!(
        notice.text,
        crate::i18n::t("notice.dispatch_failed"),
        "the standing notice is the dispatch-failed error"
    );
}

/// A status viewed on the phone reports back as a
/// read-self receipt addressed to the broadcast (the
/// library's status receipt addressing folds an own-account
/// actor to ReadSelf). The feed must file the status as
/// viewed here too, and nothing is sent back: the phone
/// already sent the author the only receipt there is.
#[test]
fn a_status_read_self_receipt_marks_the_feed_status_viewed() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.settings.read_receipts = true;
    app.apply_status_received(viewed_status("st-phone", CHAT_JID));
    tx.send(BackendEvent::Receipt {
        chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
        message_ids: vec!["st-phone".to_owned()],
        kind: ReceiptKind::ReadSelf,
        at: BASE_TS + 60,
        actor: Some("10000000001@s.whatsapp.net".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.panels.updates.viewed.contains("st-phone"),
        "a status viewed on the phone counts as viewed here"
    );
    let sent_back: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        !sent_back.iter().any(|c| matches!(c, BackendCommand::MarkAsRead { .. })),
        "no receipt is sent back for a self view"
    );
}

/// A read receipt addressed to the broadcast names a
/// viewer of one of my statuses: the library's status
/// receipt addressing puts the viewer in the actor slot.
/// The viewer is recorded against the status, and nothing
/// is sent back.
#[test]
fn a_status_read_receipt_records_the_viewer_of_my_status() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    let mut mine = viewed_status("st-mine", "10000000001@s.whatsapp.net");
    mine.from_me = true;
    app.apply_status_received(mine);
    tx.send(BackendEvent::Receipt {
        chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
        message_ids: vec!["st-mine".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 120,
        actor: Some(CHAT_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let viewers = app.panels.updates.status_viewers.get("st-mine").expect("the viewer is recorded");
    assert_eq!(viewers, &vec![(CHAT_JID.to_owned(), BASE_TS + 120)]);
    let sent_back: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        !sent_back.iter().any(|c| matches!(c, BackendCommand::MarkAsRead { .. })),
        "no receipt is sent back for a view report"
    );
}

/// A second view by the same person refreshes their
/// entry's time instead of counting them twice, a
/// replayed receipt carrying an older time does not move
/// the entry backward, and a receipt for a status I do
/// not hold records nothing.
#[test]
fn a_repeat_status_view_refreshes_instead_of_double_counting() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let mut mine = viewed_status("st-mine", "10000000001@s.whatsapp.net");
    mine.from_me = true;
    app.apply_status_received(mine);
    for (id, at) in [
        ("st-mine", BASE_TS + 60),
        ("st-mine", BASE_TS + 300),
        ("st-mine", BASE_TS + 120),
        ("st-other", BASE_TS + 400),
    ] {
        tx.send(BackendEvent::Receipt {
            chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
            message_ids: vec![id.to_owned()],
            kind: ReceiptKind::Read,
            at,
            actor: Some(CHAT_JID.to_owned()),
        })
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let viewers = app.panels.updates.status_viewers.get("st-mine").expect("the viewer is recorded");
    assert_eq!(
        viewers,
        &vec![(CHAT_JID.to_owned(), BASE_TS + 300)],
        "one entry per viewer, at their latest view"
    );
    assert!(
        !app.panels.updates.status_viewers.contains_key("st-other"),
        "no viewer record for a status that is not mine or not held"
    );
}

/// A revoked own status takes its viewers with it: the
/// list belongs to the post, not to the session.
#[test]
fn a_revoked_status_takes_its_viewers_with_it() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let mut mine = viewed_status("st-mine", "10000000001@s.whatsapp.net");
    mine.from_me = true;
    app.apply_status_received(mine);
    tx.send(BackendEvent::Receipt {
        chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
        message_ids: vec!["st-mine".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 60,
        actor: Some(CHAT_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.updates.status_viewers.contains_key("st-mine"));
    app.apply_status_revoked("st-mine");
    assert!(
        !app.panels.updates.status_viewers.contains_key("st-mine"),
        "the viewers leave with the revoked status"
    );
}

/// A status mute made on another device lands as
/// `StatusMuteChanged`: the author's row files under
/// Muted here too, an unmute files it back, and nothing
/// is sent back either way (the change is already the
/// account's state).
#[test]
fn a_status_mute_from_another_device_is_adopted() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::StatusMuteChanged { author_jid: CHAT_JID.to_owned(), muted: true })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.panels.updates.status_muted.contains(CHAT_JID),
        "a phone-side mute files the author under Muted here"
    );
    tx.send(BackendEvent::StatusMuteChanged { author_jid: CHAT_JID.to_owned(), muted: false })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.panels.updates.status_muted.contains(CHAT_JID),
        "a phone-side unmute files the author back"
    );
    let sent_back: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    assert!(
        !sent_back.iter().any(|c| matches!(c, BackendCommand::SetStatusMute { .. })),
        "no status mute command is sent back for an adopted mute"
    );
}

pub(super) const SAVED_JID: &str = "6281111111111@s.whatsapp.net";
pub(super) const STRANGER_DM_JID: &str = "6289999999999@s.whatsapp.net";

pub(super) fn dm_upsert_titled(jid: &str, title: &str) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: jid.to_owned(),
        title: title.to_owned(),
        kind: LiveChatKind::Dm,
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
    })
}

pub(super) fn posted_recipients(
    cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
) -> Vec<Vec<String>> {
    cmd_rx
        .try_iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::PostTextStatus { recipients, .. } => Some(recipients),
            _ => None,
        })
        .collect()
}

pub(super) fn status_privacy_writes(
    cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
) -> Vec<(String, Vec<String>)> {
    cmd_rx
        .try_iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::SetStatusPrivacy { mode, jids } => Some((mode, jids)),
            _ => None,
        })
        .collect()
}

pub(super) fn saved_contact(jid: &str, name: &str, alt_jids: &[&str]) -> backend::SavedContact {
    backend::SavedContact {
        jid: jid.to_owned(),
        name: name.to_owned(),
        alt_jids: alt_jids.iter().map(|alt| (*alt).to_owned()).collect(),
    }
}

/// A SavedContacts report replaces
/// the session's saved-contacts copy whole: a later report
/// that omits a contact removes them, it does not merge
/// over the earlier set.
#[test]
fn saved_contacts_report_replaces_the_session_copy() {
    const SAVED_LID: &str = "111111111111111@lid";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(SAVED_JID, "Saved Sarah", &[SAVED_LID])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.live.as_ref().unwrap().saved_contacts.get(SAVED_JID).map(String::as_str),
        Some("Saved Sarah")
    );
    assert_eq!(
        app.session.live.as_ref().unwrap().saved_contact_forms.get(SAVED_JID).map(String::as_str),
        Some(SAVED_JID),
        "the canonical form maps to itself"
    );
    assert_eq!(
        app.session.live.as_ref().unwrap().saved_contact_forms.get(SAVED_LID).map(String::as_str),
        Some(SAVED_JID),
        "the alternate form maps to the canonical JID"
    );
    tx.send(BackendEvent::SavedContacts { contacts: Vec::new() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live.as_ref().unwrap().saved_contacts.is_empty(),
        "the second report replaced the first, it did not merge"
    );
    assert!(
        app.session.live.as_ref().unwrap().saved_contact_forms.is_empty(),
        "the form map is replaced whole with the same report, it does not merge either"
    );
}

/// The status audience is the
/// saved contacts, never the DM partners. Both chats below
/// are DM partners; only the saved one may receive a
/// contacts-mode post, and in except mode the stranger is
/// outside the base set entirely, exception list or not.
#[test]
fn status_audience_posts_only_to_saved_contacts() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert_titled(SAVED_JID, "Saved Sarah")).unwrap();
    tx.send(dm_upsert_titled(STRANGER_DM_JID, "Stranger")).unwrap();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(SAVED_JID, "Saved Sarah", &[])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.status_privacy_mode = "contacts".to_owned();
    app.panels.updates.draft = "hello contacts".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![SAVED_JID.to_owned()]],
        "contacts mode posts to the saved contact only, not to every DM partner"
    );
    app.panels.updates.status_privacy_mode = "except".to_owned();
    app.panels.updates.status_privacy_list = vec![STRANGER_DM_JID.to_owned()];
    app.panels.updates.draft = "hello except".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![SAVED_JID.to_owned()]],
        "except mode still yields only the saved contact: the stranger is outside the base set"
    );
}

/// A status post in flight is
/// session-scoped, so a post dispatched in a session
/// that ends before its outcome arrives must release
/// the posting flag at the boundary. On this tree
/// updates.posting survives end_live_session, and since
/// it clears only in the ended session's answer
/// handlers, the next session's composer stays disabled.
#[test]
fn a_status_post_in_flight_at_session_end_does_not_disable_the_next_sessions_composer() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.panels.updates.draft = "hello".to_owned();
    app.panels.updates.status_privacy_mode = "share_with".to_owned();
    app.panels.updates.status_privacy_list = vec![CHAT_JID.to_owned()];
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![CHAT_JID.to_owned()]],
        "control: a PostTextStatus command left for the DM recipient"
    );
    assert!(app.panels.updates.posting, "control: the post is in flight");
    // The session ends with the post unsettled: its
    // event channel drops with the session, so no
    // outcome for it can ever land.
    app.end_live_session();
    assert!(app.session.live.is_none(), "control: the session is gone");
    // Discriminating assert: the posting flag is
    // released at the boundary.
    assert!(
        !app.panels.updates.posting,
        "the ended session's in-flight post does not disable the next session's composer"
    );
}

/// A status
/// post in flight at a backend crash is run-scoped, so
/// the restarted run must release the posting flag at
/// the crash boundary. On this tree updates.posting
/// survives the Crashed arm, and since it clears only in
/// the dead run's answer handlers, the restarted run's
/// composer stays disabled.
#[test]
fn a_status_post_in_flight_at_a_crash_does_not_disable_the_restarted_runs_composer() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.updates.draft = "hello".to_owned();
    app.panels.updates.status_privacy_mode = "share_with".to_owned();
    app.panels.updates.status_privacy_list = vec![CHAT_JID.to_owned()];
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![CHAT_JID.to_owned()]],
        "control: a PostTextStatus command left for the DM recipient"
    );
    assert!(app.panels.updates.posting, "control: the post is in flight");
    // The backend crashes and restarts on the same
    // session object: the dead run's outcome for the
    // post can never land.
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.is_some(), "control: the session survives the crash restart");
    // Discriminating assert: the posting flag is
    // released at the crash boundary.
    assert!(
        !app.panels.updates.posting,
        "the crashed run's in-flight post does not disable the restarted run's composer"
    );
}

/// An exception recorded under a
/// person's LID form excepts that person exactly as the
/// same exception recorded under their canonical PN form
/// does: the privacy list is canonicalized through the
/// saved-contact form map before it is compared against
/// the canonical base set.
#[test]
fn status_except_mode_canonicalizes_the_exception_list() {
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(SAVED_JID, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.status_privacy_mode = "except".to_owned();
    app.panels.updates.status_privacy_list = vec![PERSON_A_LID.to_owned()];
    app.panels.updates.draft = "hello except lid".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception under the LID form excepts person A, leaving only person B"
    );
    app.panels.updates.status_privacy_list = vec![SAVED_JID.to_owned()];
    app.panels.updates.draft = "hello except pn".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception under the PN form excepts person A, leaving only person B"
    );
}

/// The end-to-end close of the
/// stale form map. The privacy mirror was fetched before
/// the backend book learned person A's form mapping, so
/// the exception stands under A's LID form while the
/// first saved-contacts report (also pre-mapping) gives
/// the form map no LID edge. Once the mapping is learned,
/// the backend re-reports the set with A's alternate form;
/// the rebuilt form map canonicalizes the stale exception
/// at post time and A receives nothing.
#[test]
fn status_except_mode_excludes_once_a_late_report_teaches_the_form() {
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(SAVED_JID, "Person A", &[]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.status_privacy_mode = "except".to_owned();
    app.panels.updates.status_privacy_list = vec![PERSON_A_LID.to_owned()];
    assert_eq!(
        app.session.live.as_ref().unwrap().saved_contact_forms.get(PERSON_A_LID),
        None,
        "before the mapping is learned the form map has no edge for A's LID"
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(SAVED_JID, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .saved_contact_forms
            .get(PERSON_A_LID)
            .map(String::as_str),
        Some(SAVED_JID),
        "the re-report teaches the form map A's LID edge"
    );
    app.panels.updates.draft = "hello except late form".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception recorded under the LID form excepts person A end to end"
    );
}

/// The report the backend now
/// produces for a contact whose history record carried
/// both JID forms with no mappings-table pair: ONE entry,
/// the LID as its alternate (proven from the raw payload
/// by the backend test
/// history_inline_contact_with_both_forms_is_one_saved_
/// person_without_a_mappings_entry). Fed that report, the
/// people picker offers person A once, and an except-mode
/// post excludes A under EITHER form the exception names:
/// the person the user excepted receives nothing. Before
/// the backend fix this payload reported two entries with
/// no alternates, the picker listed both forms as
/// separate rows, and the exception removed only the form
/// it named.
#[test]
fn status_except_mode_excludes_a_both_forms_contact_under_either_form() {
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(SAVED_JID, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.privacy_contact_options(),
        vec![
            (SAVED_JID.to_owned(), "Person A".to_owned()),
            (PERSON_B_JID.to_owned(), "Person B".to_owned()),
        ],
        "one picker row per person: A's two forms are one row under the canonical JID"
    );
    app.panels.updates.status_privacy_mode = "except".to_owned();
    app.panels.updates.status_privacy_list = vec![PERSON_A_LID.to_owned()];
    app.panels.updates.draft = "hello except lid form".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception under the LID form leaves person A with nothing"
    );
    app.panels.updates.status_privacy_list = vec![SAVED_JID.to_owned()];
    app.panels.updates.draft = "hello except pn form".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception under the phone form leaves person A with nothing"
    );
}

/// A saved contact changes
/// numbers. The backend's re-report moves the person to
/// the new number as ONE entry (the old number's entry is
/// gone, not merely unlinked: the book's pairings stay
/// inverses across a re-point, proven from the raw
/// payloads by the backend re-point tests), the form map
/// follows, and an exception recorded under the person's
/// LID form still excepts them: the post reaches neither
/// of the person's numbers. The same holds for the
/// exception recorded against the new number's row.
#[test]
fn status_except_mode_follows_a_contact_to_their_new_number() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.status_privacy_mode = "except".to_owned();
    app.panels.updates.status_privacy_list = vec![PERSON_A_LID.to_owned()];
    // The re-point lands: one entry under the new number,
    // the LID as its alternate, no entry under the old.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session
            .live
            .as_ref()
            .unwrap()
            .saved_contact_forms
            .get(PERSON_A_LID)
            .map(String::as_str),
        Some(PERSON_A_NEW),
        "the form map follows the person to the new number"
    );
    assert_eq!(
        app.session.live.as_ref().unwrap().saved_contact_forms.get(PERSON_A_OLD),
        None,
        "the old number has no form edge any more"
    );
    app.panels.updates.draft = "hello except repoint".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the LID-form exception excepts person A at the new number too: neither number receives the post"
    );
    app.panels.updates.status_privacy_list = vec![PERSON_A_NEW.to_owned()];
    app.panels.updates.draft = "hello except new row".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the exception against the new number's row leaves person A with nothing"
    );
}

/// The placement the test
/// missed. The picker row for a both-forms contact carries
/// the canonical JID (the number), so excepting the
/// contact in the status editor stores the exception under
/// their NUMBER, through the real set_status_privacy write
/// path. When the contact then changes number, the
/// re-point report retires that number: the stored list
/// must follow the person to the new canonical key, the
/// healed list must go back to the account, and an
/// except-mode post must still leave the excepted person
/// with nothing.
#[test]
fn status_except_mode_follows_an_exception_recorded_under_the_old_number() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.privacy_contact_options().iter().any(|(jid, _)| jid == PERSON_A_OLD),
        "the picker's row for person A carries their number, the canonical JID"
    );
    app.set_status_privacy("except", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_OLD.to_owned()],
        "the editor stores the exception under the person's number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "the editor's write carries the number placement"
    );
    // The re-point lands: one entry under the new number,
    // the LID as its alternate, no entry under the old.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the stored exception followed the person to the new number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_NEW.to_owned()])],
        "the healed list is re-sent so the account record heals too"
    );
    app.panels.updates.draft = "hello except old placement".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the excepted person receives nothing at the new number; only person B does"
    );
}

/// The share_with direction
/// of the same dangling entry. A person chosen under their
/// number keeps receiving after their number change: the
/// stored allowlist follows them, the heal goes back to
/// the account, and the backend's answer (the record as it
/// now stands) reads back as the healed list.
#[test]
fn status_share_with_mode_follows_a_choice_recorded_under_the_old_number() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("share_with", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "the editor's write carries the number placement"
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the stored choice followed the person to the new number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_A_NEW.to_owned()])],
        "the healed list is re-sent so the account record heals too"
    );
    app.panels.updates.draft = "hello share with old placement".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_A_NEW.to_owned()]],
        "the chosen person keeps receiving, at the new number"
    );
    // The backend's answer to the heal write re-asserts
    // the audience it now holds: a later read shows the
    // healed list, and adopting it sends nothing back.
    let mut state = std::collections::BTreeMap::new();
    state.insert("statusprivacy".to_owned(), "share_with".to_owned());
    state.insert("statusprivacy_list".to_owned(), PERSON_A_NEW.to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the read-back shows the healed list"
    );
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "adopting the healed record sends nothing back"
    );
}

/// The contacts-mode side of the
/// same follow, after the backend learned to keep the
/// record's stored list in contacts mode (the list is
/// dormant there: a syncd Set replaces the record whole,
/// so a fresh action would erase it). The mirror still
/// follows the person locally, but the heal is NOT
/// re-sent: the command discards the list in this mode,
/// so the write cannot land, and the healed list reaches
/// the record with the next list-mode write instead.
#[test]
fn status_contacts_mode_heals_the_mirror_without_resending_the_list() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("contacts", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("contacts".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "control: the editor's contacts write left with the list it was given"
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the mirror still follows the person to the new number in contacts mode"
    );
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "no heal write is dispatched in contacts mode: the command keeps the stored list there, so it could not land"
    );
}

/// The read-back loop the
/// contacts guard closes. The record's stored list still
/// names a person under their retired number; a privacy
/// state landing heals it in the mirror, and because the
/// backend (correctly) keeps answering with the stored
/// list in contacts mode, the same state lands again.
/// Neither landing may dispatch a heal write: the first
/// discarded write's own read-back would otherwise
/// re-trigger the heal on every state, forever, with no
/// user edit in between.
#[test]
fn status_contacts_mode_readback_of_an_unhealed_list_sends_no_heal_write() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let stored = || {
        let mut state = std::collections::BTreeMap::new();
        state.insert("statusprivacy".to_owned(), "contacts".to_owned());
        state.insert("statusprivacy_list".to_owned(), PERSON_A_OLD.to_owned());
        state
    };
    tx.send(BackendEvent::PrivacyState(stored())).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the adopted list heals in the mirror even in contacts mode"
    );
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "the heal is not sent back in contacts mode"
    );
    tx.send(BackendEvent::PrivacyState(stored())).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the same stored list landing again changes nothing"
    );
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "and it dispatches nothing again: no read-back heal loop"
    );
}

/// The cross-device
/// path. The re-point reports land BEFORE the account's
/// status record is fetched (the phone wrote the exception
/// under the old number; the backend's canonical rewrite
/// through the book returns a retired form unchanged, so
/// the record arrives naming the old number). The adopted
/// entry follows the person through the retired forms,
/// across two successive number changes, the heal goes
/// back to the account, and the post honors it.
#[test]
fn status_list_adopted_after_a_repoint_follows_the_person() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_MID: &str = "6285555555555@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    for number in [PERSON_A_OLD, PERSON_A_MID, PERSON_A_NEW] {
        tx.send(BackendEvent::SavedContacts {
            contacts: vec![
                saved_contact(number, "Person A", &[PERSON_A_LID]),
                saved_contact(PERSON_B_JID, "Person B", &[]),
            ],
        })
        .unwrap();
        drain_all(&mut app, &ctx);
    }
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "reports landing with an empty stored list dispatch nothing"
    );
    let mut state = std::collections::BTreeMap::new();
    state.insert("statusprivacy".to_owned(), "except".to_owned());
    state.insert("statusprivacy_list".to_owned(), PERSON_A_OLD.to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the adopted entry followed the person across both number changes"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_NEW.to_owned()])],
        "the heal is re-sent so the account record follows too"
    );
    app.panels.updates.draft = "hello adopted exception".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the adopted exception excepts person A at their current number"
    );
}

/// A report landing
/// with no re-point in it rewrites nothing and dispatches
/// nothing. The stored list keeps the exact forms it was
/// recorded in (here the editor's number placement), and
/// the exception still bites at post time.
#[test]
fn saved_contacts_report_without_a_repoint_leaves_the_status_list_alone() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("except", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_OLD.to_owned()])]
    );
    // A later report with no re-point: the same persons,
    // plus one new saved contact.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_OLD.to_owned()],
        "no re-point: the stored list is byte-identical"
    );
    assert!(status_privacy_writes(&cmd_rx).is_empty(), "no re-point: nothing is dispatched");
    app.panels.updates.draft = "hello no repoint".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned(), PERSON_C_JID.to_owned()]],
        "the exception still excepts person A; the new contact is in the audience"
    );
}

/// The atomic step. Person A
/// changes number and the old number is re-saved under a
/// new contact B inside ONE report, so the old number
/// never appears absent: the flattened form maps show it
/// present throughout, under a canonical key that is
/// string-identical for A's old entry and B's new one.
/// The entry grouping is the evidence that separates the
/// two (A's LID sits with the new number, the old number
/// sits with B's LID), and the follow is learned from
/// it: the stored exception, recorded under the old
/// number through the real set_status_privacy, follows A
/// to the new number, the heal goes back to the account,
/// and an except-mode post reaches B and C but not A.
#[test]
fn status_except_mode_follows_an_exception_when_the_number_is_resaved_in_the_same_report() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("except", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "the editor's write carries the old number placement"
    );
    // The atomic step lands as a single report: A under
    // the new number with the same LID, B under the old
    // number with B's own LID, C unchanged.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_A_OLD, "Person B", &[PERSON_B_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the stored exception followed person A to the new number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_NEW.to_owned()])],
        "the healed list is re-sent so the account record heals too"
    );
    app.panels.updates.draft = "hello atomic except".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_A_OLD.to_owned(), PERSON_C_JID.to_owned()]],
        "person A receives nothing; B (the old number's new holder) and C do"
    );
}

/// The same
/// atomic step against an allowlist recorded under the
/// old number. The choice follows A to the new number,
/// and the post reaches A there and NOT B at the old
/// number.
#[test]
fn status_share_with_mode_follows_a_choice_when_the_number_is_resaved_in_the_same_report() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("share_with", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "the editor's write carries the old number placement"
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_A_OLD, "Person B", &[PERSON_B_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_NEW.to_owned()],
        "the stored choice followed person A to the new number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_A_NEW.to_owned()])],
        "the healed list is re-sent so the account record heals too"
    );
    app.panels.updates.draft = "hello atomic share with".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_A_NEW.to_owned()]],
        "the post reaches person A at the new number, not B at the old one"
    );
}

/// H-1 vanished owner, share_with:
/// person X is removed from the saved set entirely and
/// their number is re-saved under B in the same report.
/// No follow can be learned (X stands nowhere in the new
/// report), so the stored allowlist entry naming the
/// number names nobody now: it drops out of the list
/// rather than retargeting to B, the heal goes back to
/// the account, and the post refuses with no recipients
/// instead of delivering to B.
#[test]
fn status_share_with_entry_drops_when_its_person_leaves_and_the_number_is_resaved() {
    const PERSON_X_JID: &str = "6281111111111@s.whatsapp.net";
    const PERSON_X_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_X_JID, "Person X", &[PERSON_X_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("share_with", vec![PERSON_X_JID.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_X_JID.to_owned()])]
    );
    // X is gone from the report entirely; the number
    // stands under B, with B's own LID.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_X_JID, "Person B", &[PERSON_B_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        Vec::<String>::new(),
        "the entry naming the vanished person's number drops out of the list"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), Vec::<String>::new())],
        "the healed list is re-sent so the account record drops it too"
    );
    app.panels.updates.draft = "hello vanished share with".to_owned();
    app.post_my_status();
    assert!(
        posted_recipients(&cmd_rx).is_empty(),
        "the post delivers to nobody, in particular not to B at the recycled number"
    );
    assert!(app.panels.updates.error.is_some(), "the post refuses with the no-recipients error");
}

/// The
/// same removal and re-save against an exception list.
/// The entry was X's exception; with X gone it excludes
/// nobody new, so it drops out and B, a saved contact
/// the user never excepted, still receives the post.
#[test]
fn status_except_entry_drops_when_its_person_leaves_and_the_number_is_resaved() {
    const PERSON_X_JID: &str = "6281111111111@s.whatsapp.net";
    const PERSON_X_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_X_JID, "Person X", &[PERSON_X_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("except", vec![PERSON_X_JID.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_X_JID.to_owned()])]
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_X_JID, "Person B", &[PERSON_B_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        Vec::<String>::new(),
        "the vanished person's exception drops out of the list"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), Vec::<String>::new())],
        "the healed list is re-sent so the account record drops it too"
    );
    app.panels.updates.draft = "hello vanished except".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_X_JID.to_owned(), PERSON_C_JID.to_owned()]],
        "B (the number's new holder) and C receive the post; the dropped exception excludes nobody"
    );
}

/// The category exception
/// editor's checked state follows the person. The mirror
/// entry names person A under their old number; after a
/// mid-session re-point their editor row carries the new
/// number, and the row must display as excepted (the
/// account still excepts them) and unchecking it must
/// remove the retired-form entry. The comparison and
/// the toggle go through the session's stored-JID
/// resolution, the same one the status surfaces use;
/// the draw itself is immediate-mode egui and not
/// reachable in this harness, so the pin is on the two
/// helpers the draw calls.
#[test]
fn privacy_exception_editor_follows_a_repoint() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_privacy_exceptions("last", vec![PERSON_A_OLD.to_owned()]);
    let mirror = app.session.privacy_exception_lists.get("last").unwrap().clone();
    assert!(app.privacy_exception_contains(&mirror, PERSON_A_OLD), "checked before the re-point");
    assert!(!app.privacy_exception_contains(&mirror, PERSON_B_JID), "person B is not excepted");
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NEW, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.privacy_exception_contains(&mirror, PERSON_A_NEW),
        "the row under the new number displays as excepted"
    );
    assert_eq!(
        app.privacy_exception_toggled(&mirror, PERSON_A_NEW, true),
        Vec::<String>::new(),
        "unchecking the row removes the entry recorded under the retired number"
    );
    assert_eq!(
        app.privacy_exception_toggled(&mirror, PERSON_B_JID, false),
        vec![PERSON_A_OLD.to_owned(), PERSON_B_JID.to_owned()],
        "checking another row appends its current canonical key"
    );
}

/// A number handoff inside ONE
/// report step. B changes number (pnB to pnC) and A
/// changes into the number B just vacated (pnA to pnB),
/// so the step learns two follows in a chain: pnA -> pnB
/// (A's move) and pnB -> pnC (B's move, out of the key A
/// now stands under). The stored exception names pnA.
/// The heal must stop at pnB, the canonical key the
/// first follow lands on: that key's own outgoing edge
/// is the other person's move.
#[test]
fn status_except_mode_follows_the_first_move_of_a_same_step_number_handoff() {
    const PERSON_A_OLD: &str = "6281111111111@s.whatsapp.net";
    const SHARED_NUMBER: &str = "6282222222222@s.whatsapp.net";
    const PERSON_B_NEW: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_OLD, "Person A", &[PERSON_A_LID]),
            saved_contact(SHARED_NUMBER, "Person B", &[PERSON_B_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("except", vec![PERSON_A_OLD.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_OLD.to_owned()])],
        "the editor's write carries the old number placement"
    );
    // The handoff lands as a single report: B under the
    // new number with B's LID, A under B's vacated number
    // with A's LID, C unchanged.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_B_NEW, "Person B", &[PERSON_B_LID]),
            saved_contact(SHARED_NUMBER, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![SHARED_NUMBER.to_owned()],
        "the stored exception followed person A to the number they took, not one move further"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![SHARED_NUMBER.to_owned()])],
        "the healed list re-sent to the account record names person A's new number"
    );
    app.panels.updates.draft = "hello handoff chain".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_C_JID.to_owned(), PERSON_B_NEW.to_owned()]],
        "person A receives nothing at the number they took; B (not excepted) and C receive"
    );
}

/// A
/// same-step swap. A and B exchange numbers in one
/// report step, so the two follows form a cycle
/// (pnA -> pnB, pnB -> pnA). The stored share_with
/// choice names pnA. Each follow target is a canonical
/// key of the new report, so the heal stops at the
/// first key it reaches, which is the entry's own
/// person's new key, and the post delivers to A at pnB.
#[test]
fn status_share_with_mode_follows_each_person_across_a_same_step_number_swap() {
    const PERSON_A_NUMBER: &str = "6281111111111@s.whatsapp.net";
    const PERSON_B_NUMBER: &str = "6282222222222@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_LID: &str = "222222222222222@lid";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_A_NUMBER, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_B_NUMBER, "Person B", &[PERSON_B_LID]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.set_status_privacy("share_with", vec![PERSON_A_NUMBER.to_owned()]);
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_A_NUMBER.to_owned()])],
        "the editor's write carries the number placement"
    );
    // The swap lands as a single report: A under B's
    // number with A's LID, B under A's number with B's
    // LID.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_B_NUMBER, "Person A", &[PERSON_A_LID]),
            saved_contact(PERSON_A_NUMBER, "Person B", &[PERSON_B_LID]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_B_NUMBER.to_owned()],
        "the stored choice followed person A to the number they took in the swap"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_B_NUMBER.to_owned()])],
        "the healed list is re-sent so the account record heals too"
    );
    app.panels.updates.draft = "hello swap".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_NUMBER.to_owned()]],
        "the post delivers to person A at their new number, not to B at A's old one"
    );
}

/// The stop rule
/// must not shorten the legitimate transitive walk.
/// Person A changes number across TWO successive steps
/// (pn1 to pn2, then pn2 to pn3) while the stored list
/// is empty; a record the phone wrote under pn1 is
/// adopted only afterwards. The intermediate pn2 is
/// absent from the current form map (it retired in the
/// second step and nobody holds it), so the heal walk
/// passes through it and lands on pn3: the adoption
/// case pinned, re-pinned against the walk that
/// now stops at canonical keys.
#[test]
fn status_list_adopted_after_two_repoints_still_walks_the_whole_chain() {
    const PERSON_A_FIRST: &str = "6281111111111@s.whatsapp.net";
    const PERSON_A_SECOND: &str = "6285555555555@s.whatsapp.net";
    const PERSON_A_THIRD: &str = "6289999999999@s.whatsapp.net";
    const PERSON_A_LID: &str = "111111111111111@lid";
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    for number in [PERSON_A_FIRST, PERSON_A_SECOND, PERSON_A_THIRD] {
        tx.send(BackendEvent::SavedContacts {
            contacts: vec![
                saved_contact(number, "Person A", &[PERSON_A_LID]),
                saved_contact(PERSON_B_JID, "Person B", &[]),
            ],
        })
        .unwrap();
        drain_all(&mut app, &ctx);
    }
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "reports landing with an empty stored list dispatch nothing"
    );
    let mut state = std::collections::BTreeMap::new();
    state.insert("statusprivacy".to_owned(), "except".to_owned());
    state.insert("statusprivacy_list".to_owned(), PERSON_A_FIRST.to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_A_THIRD.to_owned()],
        "the adopted entry walked both retired edges and landed on the current number"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_A_THIRD.to_owned()])],
        "the heal is re-sent so the account record follows too"
    );
    app.panels.updates.draft = "hello adopted chain".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "the adopted exception excepts person A at their current number"
    );
}

/// The late-adoption two-step
/// case the stop rule misanswered. Person P moves
/// pn1 to pn2 in one report step and pn2 to pn3 in the
/// next, and pn2 is recycled to saved contact R in the
/// very step of the second move. A status record the
/// phone wrote under pn1 is first fetched only after
/// both steps. The session holds both retired edges and
/// each speaks for P: the second was learned a step
/// later than the first, so the adoption heal follows
/// both and lands on pn3, even though pn2 stands in the
/// current form map as R's key. Under the stop rule the
/// walk halted at pn2 and the heal named R in P's place,
/// in the mirror and in the account record alike.
#[test]
fn status_except_mode_follows_a_record_adopted_after_the_intermediate_number_was_recycled() {
    const PERSON_P_FIRST: &str = "6281111111111@s.whatsapp.net";
    const PERSON_P_SECOND: &str = "6285555555555@s.whatsapp.net";
    const PERSON_P_THIRD: &str = "6289999999999@s.whatsapp.net";
    const PERSON_P_LID: &str = "111111111111111@lid";
    const PERSON_R_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    // First report: P under pn1, C alongside.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_FIRST, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Second report: P moves pn1 to pn2.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_SECOND, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // Third report: P moves pn2 to pn3, and pn2 is
    // recycled to R in the same report.
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_THIRD, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_P_SECOND, "Person R", &[PERSON_R_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "reports landing with an empty stored list dispatch nothing"
    );
    // The record naming pn1 is first fetched only now,
    // after both moves have landed.
    let mut state = std::collections::BTreeMap::new();
    state.insert("statusprivacy".to_owned(), "except".to_owned());
    state.insert("statusprivacy_list".to_owned(), PERSON_P_FIRST.to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_P_THIRD.to_owned()],
        "the adopted entry followed both of P's moves and landed on pn3, not on pn2's new holder"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("except".to_owned(), vec![PERSON_P_THIRD.to_owned()])],
        "the heal re-sent to the account record names pn3, not R"
    );
    app.panels.updates.draft = "hello late adoption".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_C_JID.to_owned(), PERSON_P_SECOND.to_owned()]],
        "P is excepted at pn3; R (not excepted) and C receive"
    );
}

/// The same two moves
/// and the same late adoption, with the record naming
/// pn1 as the only share_with choice. The heal follows
/// both edges to pn3, so the post delivers to P at pn3;
/// R, who merely holds the intermediate number now,
/// receives nothing. Under the stop rule the choice
/// healed to pn2 and the post delivered to R instead of
/// P.
#[test]
fn status_share_with_mode_follows_a_record_adopted_after_the_intermediate_number_was_recycled() {
    const PERSON_P_FIRST: &str = "6281111111111@s.whatsapp.net";
    const PERSON_P_SECOND: &str = "6285555555555@s.whatsapp.net";
    const PERSON_P_THIRD: &str = "6289999999999@s.whatsapp.net";
    const PERSON_P_LID: &str = "111111111111111@lid";
    const PERSON_R_LID: &str = "222222222222222@lid";
    const PERSON_C_JID: &str = "6283333333333@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_FIRST, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_SECOND, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(PERSON_P_THIRD, "Person P", &[PERSON_P_LID]),
            saved_contact(PERSON_P_SECOND, "Person R", &[PERSON_R_LID]),
            saved_contact(PERSON_C_JID, "Person C", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        status_privacy_writes(&cmd_rx).is_empty(),
        "reports landing with an empty stored list dispatch nothing"
    );
    let mut state = std::collections::BTreeMap::new();
    state.insert("statusprivacy".to_owned(), "share_with".to_owned());
    state.insert("statusprivacy_list".to_owned(), PERSON_P_FIRST.to_owned());
    tx.send(BackendEvent::PrivacyState(state)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.panels.updates.status_privacy_list,
        vec![PERSON_P_THIRD.to_owned()],
        "the adopted choice followed both of P's moves and landed on pn3, not on pn2's new holder"
    );
    assert_eq!(
        status_privacy_writes(&cmd_rx),
        vec![("share_with".to_owned(), vec![PERSON_P_THIRD.to_owned()])],
        "the heal re-sent to the account record names pn3, not R"
    );
    app.panels.updates.draft = "hello late adoption".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_P_THIRD.to_owned()]],
        "the post delivers to P at pn3, not to R at the intermediate number"
    );
}

/// A SavedContacts report
/// that omits a contact (the removal case) shrinks the
/// status audience with it: the removed contact receives
/// nothing from the next post.
#[test]
fn status_audience_shrinks_when_a_contact_is_removed() {
    const PERSON_B_JID: &str = "6282222222222@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![
            saved_contact(SAVED_JID, "Person A", &[]),
            saved_contact(PERSON_B_JID, "Person B", &[]),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.status_privacy_mode = "contacts".to_owned();
    app.panels.updates.draft = "hello both".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![SAVED_JID.to_owned(), PERSON_B_JID.to_owned()]],
        "contacts mode posts to both saved contacts"
    );
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(PERSON_B_JID, "Person B", &[])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.panels.updates.draft = "hello after removal".to_owned();
    app.post_my_status();
    assert_eq!(
        posted_recipients(&cmd_rx),
        vec![vec![PERSON_B_JID.to_owned()]],
        "after the removal report only the remaining contact receives the post"
    );
}

/// The people picker offers one
/// row per person: a DM chat addressed under person A's
/// LID form and A's saved-contact entry (canonical PN,
/// LID as alternate) collapse into a single option keyed
/// by the canonical PN JID.
#[test]
fn privacy_contact_options_dedup_by_person_across_jid_forms() {
    const PERSON_A_LID: &str = "111111111111111@lid";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert_titled(PERSON_A_LID, "Saved Sarah")).unwrap();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(SAVED_JID, "Saved Sarah", &[PERSON_A_LID])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.privacy_contact_options(),
        vec![(SAVED_JID.to_owned(), "Saved Sarah".to_owned())],
        "exactly one option for person A, keyed by the canonical PN JID"
    );
}

pub(super) fn stored_messages(app: &App) -> &Vec<(i64, Message)> {
    app.session
        .live
        .as_ref()
        .unwrap()
        .messages
        .get(&jid_id(CHAT_JID))
        .expect("the chat has messages")
}

pub(super) fn call_changed(
    call_id: &str,
    phase: backend::CallPhase,
    seconds: u32,
    reason: Option<&str>,
) -> BackendEvent {
    BackendEvent::CallChanged {
        call_id: call_id.to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        phase,
        seconds,
        reason: reason.map(str::to_owned),
    }
}

pub(super) fn archived_calls(app: &App) -> Vec<backend::CallRecord> {
    app.session.live.as_ref().unwrap().store.as_ref().unwrap().call_history().unwrap()
}

/// A call record synced from the phone's history
/// lands in the archive and in the Calls panel data, filed
/// under its chat, without any live call taking place.
#[test]
pub(super) fn synced_call_history_lands_in_the_archive_and_panel() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::CallHistoryRecord {
        record: backend::CallRecord {
            id: 0,
            call_id: "synced-1".to_owned(),
            chat_jid: CHAT_JID.to_owned(),
            video: true,
            outgoing: false,
            missed: true,
            duration_secs: 0,
            started_at: BASE_TS - 86_400,
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let history = archived_calls(&app);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].call_id, "synced-1");
    assert!(history[0].missed && history[0].video);
    assert_eq!(app.calls.live_entries.len(), 1);
    assert_eq!(app.calls.live_entries[0].chat_id, jid_id(CHAT_JID));
    assert!(app.calls.live_entries[0].missed);
}

/// The phone's favorites list is adopted as the
/// complete set: listed chats become favorites in the mirror
/// and the archive, and a later sync that omits a chat
/// un-favorites it.
#[test]
pub(super) fn favorites_sync_adopts_the_complete_phone_set() {
    const OTHER: &str = "6289999999999@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(dm_upsert(OTHER)).unwrap();
    tx.send(BackendEvent::FavoritesSync { chat_jids: vec![CHAT_JID.to_owned()] }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(chat_of(&app, jid_id(CHAT_JID)).favorite);
    assert!(!chat_of(&app, jid_id(OTHER)).favorite);
    let stored =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().chat_favorites().unwrap();
    assert_eq!(stored, vec![CHAT_JID.to_owned()]);
    tx.send(BackendEvent::FavoritesSync { chat_jids: vec![OTHER.to_owned()] }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!chat_of(&app, jid_id(CHAT_JID)).favorite, "omission un-favorites");
    assert!(chat_of(&app, jid_id(OTHER)).favorite);
}

/// Avatar events drive the cache lifecycle: bytes
/// are staged and archived, a change event drops both, and a
/// missing answer records the negative in both places.
#[test]
pub(super) fn avatar_events_cache_invalidate_and_negative() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::AvatarBytes {
        jid: CHAT_JID.to_owned(),
        picture_id: Some("pic-1".to_owned()),
        bytes: png_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(session.avatar_bytes.contains_key(CHAT_JID), "bytes staged for painting");
        let store = session.store.as_ref().unwrap();
        let (_, bytes, _) = store.avatar(CHAT_JID).unwrap().unwrap();
        assert!(bytes.is_some(), "bytes archived for the next launch");
    }
    tx.send(BackendEvent::AvatarChanged { jid: CHAT_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(!session.avatar_bytes.contains_key(CHAT_JID), "a change drops the photo");
        let store = session.store.as_ref().unwrap();
        assert!(store.avatar(CHAT_JID).unwrap().is_none(), "and its archive row");
    }
    tx.send(BackendEvent::AvatarMissing { jid: CHAT_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.avatar_missing.contains_key(CHAT_JID), "the negative is remembered");
    let store = session.store.as_ref().unwrap();
    let (_, bytes, _) = store.avatar(CHAT_JID).unwrap().unwrap();
    assert!(bytes.is_none(), "the negative is archived without bytes");
}

/// An unanswered picture lookup (transport failure, or a
/// LID whose mapping is still unknown) must not latch the
/// in-flight mark for the whole session: the outcome event
/// clears it, records no persisted miss, and the answered
/// outcomes clear it too, so the negative's 24-hour re-ask
/// can fire. Before the fix the mark was only ever removed
/// by a picture change, so one failure froze the avatar
/// until restart.
#[test]
pub(super) fn avatar_outcomes_clear_the_in_flight_mark() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    {
        let session = app.session.live.as_mut().unwrap();
        session.avatar_requested.insert(CHAT_JID.to_owned());
    }
    tx.send(BackendEvent::AvatarUnavailable { jid: CHAT_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(!session.avatar_requested.contains(CHAT_JID), "unavailable clears the mark");
        let store = session.store.as_ref().unwrap();
        assert!(store.avatar(CHAT_JID).unwrap().is_none(), "no miss is persisted");
    }
    {
        let session = app.session.live.as_mut().unwrap();
        session.avatar_requested.insert(CHAT_JID.to_owned());
    }
    tx.send(BackendEvent::AvatarMissing { jid: CHAT_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.avatar_requested.contains(CHAT_JID), "an answer clears the mark");
    assert!(session.avatar_missing.contains_key(CHAT_JID), "the miss is remembered");
}

/// A generic backend error must not mark an in-flight
/// send failed: the error arm carries every remaining
/// failure, and an unrelated one (a rename, a lookup) says
/// nothing about the send. Even a worded error that names
/// sending is not a send outcome anymore: chat send
/// failures arrive typed as MessageSendFailed, and only
/// that event marks an echo.
#[test]
pub(super) fn unrelated_backend_errors_leave_pending_sends_alone() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_001, "on its way".to_owned(), "…")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, echo));
    }
    let delivery_of =
        |app: &App| app.session.live.as_ref().unwrap().messages[&chat_id][0].1.delivery;
    tx.send(BackendEvent::Error { message: "Renaming the group failed: boom".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        delivery_of(&app),
        Some(Delivery::Sending),
        "an unrelated error is not a send outcome"
    );
    tx.send(BackendEvent::Error { message: "Sending failed: boom".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        delivery_of(&app),
        Some(Delivery::Sending),
        "a worded error is not a send outcome either; the typed event is"
    );
}

/// A MessageSendFailed binds per chat. Two chats
/// hold pending echoes, the other chat's echo OLDER than
/// the named chat's; the failure for one chat fails only
/// its own echo (the old global-oldest binding would have
/// failed the other chat's), and the notice is the
/// localized sentence for the failure kind.
#[test]
pub(super) fn send_failure_binds_to_its_own_chat_only() {
    const OTHER_JID: &str = "6289999999999@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(dm_upsert(OTHER_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let other_id = jid_id(OTHER_JID);
    {
        let session = app.session.live.as_mut().unwrap();
        // The other chat's echo is the globally oldest:
        // exactly the row the old binding would have failed.
        let older = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_002, "other chat first".to_owned(), "…")
        };
        session.messages.entry(other_id).or_default().push((BASE_TS, older));
        let newer = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_003, "this chat second".to_owned(), "…")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 60, newer));
    }
    tx.send(BackendEvent::MessageSendFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "3EB0FA11URE0000000001".to_owned(),
        failure: backend::SendFailure {
            kind: backend::SendFailureKind::Timeout,
            stage: backend::SendFailureStage::Write,
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(
        session.messages[&chat_id][0].1.delivery,
        Some(Delivery::Failed),
        "the named chat's echo fails"
    );
    assert_eq!(
        session.messages[&other_id][0].1.delivery,
        Some(Delivery::Sending),
        "the other chat's older echo is untouched"
    );
    assert_eq!(
        app.notice_str(),
        Some(crate::i18n::t("notice.send_failed_timeout").as_str()),
        "the notice is the localized timeout sentence for the failure kind"
    );
}

/// A failed comment echo's body must not come back as a
/// plain composer draft: the comment target is not
/// restored with it, so the draft's Send would publish
/// the text as an ordinary message instead of a comment
/// on its post (CodeRabbit #127). The failed echo stays
/// in the conversation and its Resend is the comment
/// retry. A failed plain text keeps the existing draft
/// restoration.
#[test]
pub(super) fn failed_comment_body_does_not_return_as_a_plain_draft() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    // The harness app loads the machine's persisted settings,
    // which an earlier run may have left holding a draft for
    // this chat (the plain leg below persists one itself):
    // start from a known-empty draft so the assertions judge
    // only this test's failures.
    app.conversation.composer.draft.clear();
    app.conversation.composer.chat_drafts.remove(&chat_id);
    let failure = |message_id: &str| BackendEvent::MessageSendFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: message_id.to_owned(),
        failure: backend::SendFailure {
            kind: backend::SendFailureKind::Offline,
            stage: backend::SendFailureStage::Write,
        },
    };
    let draft_holds = |app: &App, body: &str| {
        app.conversation.composer.draft == body
            || app.conversation.composer.chat_drafts.get(&chat_id).is_some_and(|d| d == body)
    };
    {
        let session = app.session.live.as_mut().unwrap();
        let mut echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_011, "a comment that failed".to_owned(), "…")
        };
        echo.comment_parent = Some(42);
        session.messages.entry(chat_id).or_default().push((BASE_TS, echo));
    }
    tx.send(failure("3EB0FA11URE0000000011")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.live.as_ref().unwrap().messages[&chat_id][0].1.delivery,
        Some(Delivery::Failed),
        "the comment echo itself still fails in place"
    );
    assert!(
        !draft_holds(&app, "a comment that failed"),
        "the failed comment's body must not become a plain draft"
    );

    // The plain-text control: the same failure restores
    // the body to the draft as before.
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_012, "a text that failed".to_owned(), "…")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS + 60, echo));
    }
    tx.send(failure("3EB0FA11URE0000000012")).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        draft_holds(&app, "a text that failed"),
        "a failed plain text still restores its draft"
    );
    // The restoration persisted the draft to the machine's
    // settings file: scrub it back out so a later test's
    // fresh app does not load this test's draft.
    app.conversation.composer.draft.clear();
    app.conversation.composer.chat_drafts.remove(&chat_id);
    let _ = app.persist_settings();
}

/// Resend re-dispatches a failed text echo's send
/// under the echo's OWN protocol ID (the ID its failure
/// bound, so a retry after a post-write timeout is a
/// duplicate the recipient dedupes, not a second copy) and
/// flips the same echo back to Sending; a message that is
/// not failed, and a failed media echo (no retained bytes),
/// dispatch nothing.
#[test]
pub(super) fn resend_redispatches_a_failed_text_echo_only() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.selected_chat = chat_id;
    {
        let session = app.session.live.as_mut().unwrap();
        let failed = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_006, "send me again".to_owned(), "…")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, failed));
        let mut media = Message::mine(9_000_007, String::new(), "…");
        media.kind = MessageKind::Image { caption: String::new(), view_once: false };
        media.delivery = Some(Delivery::Failed);
        session.messages.entry(chat_id).or_default().push((BASE_TS + 60, media));
    }
    // The failure that marked the echo bound its protocol
    // ID, the binding a same-ID resend reuses.
    app.session.protocol_ids.insert(9_000_006, "3EB0RESEND000000000001".to_owned());
    assert!(app.resend_failed_message(9_000_006), "a failed text echo resends");
    match cmd_rx.try_recv() {
        Ok(BackendCommand::SendText { chat_jid, send_id, body, .. }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(body, "send me again");
            assert_eq!(
                send_id.as_deref(),
                Some("3EB0RESEND000000000001"),
                "the retry carries the original send's protocol ID"
            );
        }
        other => panic!("expected a same-ID SendText, got {other:?}"),
    }
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(
        session.messages[&chat_id][0].1.delivery,
        Some(Delivery::Sending),
        "the same echo is pending again"
    );
    assert!(!app.resend_failed_message(9_000_006), "a pending echo does not resend twice");
    assert!(!app.resend_failed_message(9_000_007), "a media echo retains no bytes to resend");
    assert!(cmd_rx.try_recv().is_err(), "the refused resends sent nothing");
}

/// A Failed echo is unconfirmed, not dead.
/// When the backend's own upsert for the same protocol ID
/// lands later (the send had in fact reached the server),
/// the upsert takes the Failed echo's slot: one row, under
/// the protocol ID, in the confirmed state.
#[test]
pub(super) fn failed_echo_reconciles_with_a_later_upsert() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_mut().unwrap();
        let failed = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_020, "landed anyway".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, failed));
    }
    // The binding the failure event recorded: this synthetic
    // echo is the send that carried proto-landed-1.
    app.session.protocol_ids.insert(9_000_020, "proto-landed-1".to_owned());
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-landed-1",
        CHAT_JID,
        None,
        "landed anyway",
        BASE_TS,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.len(), 1, "the upsert reconciles the echo, never duplicates it");
    assert_eq!(rows[0].1.id, message_id(CHAT_JID, "proto-landed-1"));
    assert_eq!(
        rows[0].1.delivery,
        Some(Delivery::Sent),
        "the confirmed state replaces the unconfirmed failure"
    );
}

/// A delivery receipt carrying the protocol
/// ID of a Failed echo filed under that ID (the compose-time
/// text path) advances the echo itself to the receipt's
/// state: the failure was a post-write timeout and the
/// message had landed.
#[test]
pub(super) fn failed_echo_reconciles_with_a_later_receipt() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "proto-landed-2");
    {
        let session = app.session.live.as_mut().unwrap();
        let failed = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(mid, "landed anyway".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, failed));
    }
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["proto-landed-2".to_owned()],
        kind: ReceiptKind::Delivered,
        at: BASE_TS + 30,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.delivery, Some(Delivery::Delivered));
}

/// When the confirmed row was already filed
/// under the protocol ID (an upsert that arrived while the
/// echo could not be matched), a later receipt collapses
/// the leftover Failed echo into it: one row remains, in
/// the receipt's state, and the position index still
/// resolves it.
#[test]
pub(super) fn receipt_collapses_a_failed_echo_duplicate() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "proto-landed-3");
    {
        let session = app.session.live.as_mut().unwrap();
        let confirmed = Message {
            delivery: Some(Delivery::Sent),
            ..Message::mine(mid, "twice on paper".to_owned(), "10:00")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, confirmed));
        let failed = Message {
            delivery: Some(Delivery::Failed),
            ..Message::mine(9_000_021, "twice on paper".to_owned(), "\u{2026}")
        };
        session.messages.entry(chat_id).or_default().push((BASE_TS, failed));
    }
    app.session.protocol_ids.insert(9_000_021, "proto-landed-3".to_owned());
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["proto-landed-3".to_owned()],
        kind: ReceiptKind::Delivered,
        at: BASE_TS + 30,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_mut().unwrap();
    let rows = &session.messages[&chat_id];
    assert_eq!(rows.len(), 1, "the failed duplicate collapses into the confirmed row");
    assert_eq!(rows[0].1.id, mid);
    assert_eq!(rows[0].1.delivery, Some(Delivery::Delivered));
    let session = app.session.live.as_mut().unwrap();
    assert_eq!(
        session.message_position(chat_id, mid),
        Some(0),
        "the index resolves the surviving row after the collapse"
    );
}

/// A failed text send restores its body into the
/// chat's composer draft when that draft is empty, and
/// never overwrites text typed since. The failed chat here
/// is not the open one, so the restore lands in the parked
/// draft map, the same persistence a typed draft uses.
#[test]
pub(super) fn send_failure_restores_the_text_into_an_empty_draft_only() {
    const OTHER_JID: &str = "6289999999999@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(dm_upsert(OTHER_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let other_id = jid_id(OTHER_JID);
    let fail = |tx: &std::sync::mpsc::Sender<BackendEvent>, message_id: &str| {
        tx.send(BackendEvent::MessageSendFailed {
            chat_jid: OTHER_JID.to_owned(),
            message_id: message_id.to_owned(),
            failure: backend::SendFailure {
                kind: backend::SendFailureKind::Offline,
                stage: backend::SendFailureStage::Other,
            },
        })
        .unwrap();
    };
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_004, "restore me".to_owned(), "…")
        };
        session.messages.entry(other_id).or_default().push((BASE_TS, echo));
    }
    fail(&tx, "3EB0FA11URE0000000002");
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.conversation.composer.chat_drafts.get(&other_id).map(String::as_str),
        Some("restore me"),
        "the failed text returns to its chat's draft"
    );
    // A second failure for the same chat, with a draft the
    // user has since typed, leaves that draft alone.
    {
        let session = app.session.live.as_mut().unwrap();
        let echo = Message {
            delivery: Some(Delivery::Sending),
            ..Message::mine(9_000_005, "do not restore over".to_owned(), "…")
        };
        session.messages.entry(other_id).or_default().push((BASE_TS + 60, echo));
    }
    app.conversation.composer.chat_drafts.insert(other_id, "typed since".to_owned());
    fail(&tx, "3EB0FA11URE0000000003");
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.conversation.composer.chat_drafts.get(&other_id).map(String::as_str),
        Some("typed since"),
        "a non-empty draft is never clobbered"
    );
}

/// A picture negative recorded for a LID identity while its
/// LID-to-phone mapping was unknown may be a LID-form miss
/// rather than a true absence: when the mapping is learned
/// (the healer broadcasts the phone-formatted name for the
/// LID), the negative is dropped so the next paint retries
/// the fetch, which now resolves under the phone form.
#[test]
pub(super) fn learned_lid_mapping_drops_the_avatar_negative() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let lid = "123456789012345@lid";
    tx.send(BackendEvent::AvatarMissing { jid: lid.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live.as_ref().unwrap().avatar_missing.contains_key(lid),
        "the negative is remembered"
    );
    tx.send(BackendEvent::SenderNamed {
        sender_jid: lid.to_owned(),
        name: "+628123456789".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.avatar_missing.contains_key(lid), "the mapping drops the negative");
    let store = session.store.as_ref().unwrap();
    assert!(store.avatar(lid).unwrap().is_none(), "and its archive row");
}

/// The defect behind the owner's largest group
/// showing its raw JID: a live upsert titled with the raw
/// identifier must not re-stamp a healed group title, in the
/// mirror or the archive, while a resolved rename still
/// lands.
#[test]
pub(super) fn healed_group_title_survives_a_raw_live_upsert() {
    const GROUP: &str = "120363412811529147@g.us";
    let group_upsert = |title: &str| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: GROUP.to_owned(),
            title: title.to_owned(),
            kind: LiveChatKind::Group,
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
        })
    };
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(group_upsert("Grup Kebesaran")).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(group_upsert("120363412811529147")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(GROUP)).title, "Grup Kebesaran");
    let stored = app.session.live.as_ref().unwrap().store.as_ref().unwrap().chats().unwrap();
    assert_eq!(stored.iter().find(|c| c.jid == GROUP).unwrap().title, "Grup Kebesaran");
    tx.send(group_upsert("Grup Kebesaran Baru")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(GROUP)).title, "Grup Kebesaran Baru");
}

/// A session that starts on an empty archive
/// leaves the selection at the sentinel (0); the first
/// chat to land must become the open conversation, or the
/// shell's fallback header sits over a stream that never
/// loads (every sync keys on the raw selection id) until
/// the user clicks the row. Later chats never move the
/// adopted selection.
#[test]
pub(super) fn first_chat_landing_adopts_the_selection() {
    let upsert = |jid: &str, title: &str| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: jid.to_owned(),
            title: title.to_owned(),
            kind: LiveChatKind::Dm,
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
        })
    };
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    app.chatlist.chats.clear();
    app.conversation.conversation.clear();
    tx.send(upsert(CHAT_JID, "First Chat")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.chatlist.selected_chat, jid_id(CHAT_JID), "the first chat is adopted");
    // A message for the adopted chat reaches the open
    // conversation with no click anywhere.
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "m-adopt-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "hello".to_owned(),
        BASE_TS + 1,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.conversation.conversation.len(), 1, "the adopted chat's stream loads");
    // A second chat landing later never steals it.
    const OTHER: &str = "6289999999999@s.whatsapp.net";
    tx.send(upsert(OTHER, "Second Chat")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.chatlist.selected_chat, jid_id(CHAT_JID), "the selection stays adopted");
}

/// v1.6.12: the identity discipline on titles. A direct
/// chat's arrival upsert titles from the sender's push name;
/// once the session directory knows the saved name, arrivals
/// must not downgrade the title back to the push name. A
/// heal rename never replaces a resolved title, an
/// authoritative rename does (mirror and archive), a title
/// healed to the formatted phone number still upgrades to a
/// name, and a channel's healed name never enters the person
/// directory.
#[test]
pub(super) fn dm_titles_follow_the_identity_discipline() {
    let dm_upsert_title = |title: &str| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: CHAT_JID.to_owned(),
            title: title.to_owned(),
            kind: LiveChatKind::Dm,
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
        })
    };
    let stored_title = |app: &App| {
        app.session
            .live
            .as_ref()
            .unwrap()
            .store
            .as_ref()
            .unwrap()
            .chats()
            .unwrap()
            .iter()
            .find(|c| c.jid == CHAT_JID)
            .unwrap()
            .title
            .clone()
    };
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // The chat arrives titled by the push name; the saved
    // name is learned (a history payload or contact update
    // broadcasts it), and the next push-name arrival must
    // not downgrade the title.
    tx.send(dm_upsert_title("Push Sarah")).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::SenderNamed {
        sender_jid: CHAT_JID.to_owned(),
        name: "Saved Sarah".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(dm_upsert_title("Push Sarah")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Saved Sarah");
    assert_eq!(stored_title(&app), "Saved Sarah");
    // A heal rename cannot replace a resolved title; an
    // authoritative one can, in the mirror and the archive.
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: CHAT_JID.to_owned(),
        title: "Heal Name".to_owned(),
        authoritative: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Saved Sarah");
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: CHAT_JID.to_owned(),
        title: "Sarah Wijaya".to_owned(),
        authoritative: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Sarah Wijaya");
    assert_eq!(stored_title(&app), "Sarah Wijaya");
    // A channel's healed name stays out of the person
    // directory.
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: "120363999888777@newsletter".to_owned(),
        title: "Some Channel".to_owned(),
        authoritative: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.names.contains_key("120363999888777@newsletter"));
}

/// v1.6.12: a direct chat healed to its formatted phone
/// number upgrades when the name arrives through the heal
/// path (the number is a healable state, not a resolution).
#[test]
pub(super) fn phone_healed_dm_title_upgrades_to_the_name() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "+6281234567890".to_owned(),
        kind: LiveChatKind::Dm,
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
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: CHAT_JID.to_owned(),
        title: "Saved Sarah".to_owned(),
        authoritative: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Saved Sarah");
}

/// A direct chat whose title already advanced to
/// the formatted phone (the LID-to-phone heal landed, no
/// name was known then) is still reported for resolution
/// on connect, like a raw-titled chat: the formatted phone
/// is a healable state, and without the report a name the
/// identity book learns later can never replace the number
/// on a later launch, so a saved contact would show as a
/// bare number in every chat row indefinitely. A resolved
/// title is never reported.
#[test]
pub(super) fn phone_titled_dm_is_reported_for_resolution_on_connect() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    let dm = |jid: &str, title: &str| {
        BackendEvent::ChatUpsert(LiveChat {
            jid: jid.to_owned(),
            title: title.to_owned(),
            kind: LiveChatKind::Dm,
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
        })
    };
    tx.send(dm(CHAT_JID, "+6281234567890")).unwrap();
    tx.send(dm("6285554443333@s.whatsapp.net", "6285554443333")).unwrap();
    tx.send(dm("6289998887777@s.whatsapp.net", "Named Nadia")).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::Connected { account: "Test account".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let reported: Vec<String> = cmd_rx
        .try_iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::ResolveTitles { jids } => Some(jids),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(
        reported.iter().any(|jid| jid.as_str() == CHAT_JID),
        "the phone-titled chat is reported for resolution: {reported:?}"
    );
    assert!(
        reported.iter().any(|jid| jid.as_str() == "6285554443333@s.whatsapp.net"),
        "the raw-titled chat is still reported: {reported:?}"
    );
    assert!(
        !reported.iter().any(|jid| jid.as_str() == "6289998887777@s.whatsapp.net"),
        "a resolved title is never reported: {reported:?}"
    );
    // The heal the report exists to trigger: when the
    // backend answers with the learned name, the mirror
    // title upgrades from the number.
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: CHAT_JID.to_owned(),
        title: "Saved Sarah".to_owned(),
        authoritative: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Saved Sarah");
}

/// An undecryptable message the wire says to show
/// becomes a placeholder in the conversation, exactly once:
/// a copy the archive already holds is never duplicated.
#[test]
pub(super) fn undecryptable_placeholder_is_inserted_once() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    let unavailable = BackendEvent::MessageUnavailable {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "lost-1".to_owned(),
        sender_jid: Some(CHAT_JID.to_owned()),
        from_me: false,
        timestamp: BASE_TS,
    };
    tx.send(unavailable.clone()).unwrap();
    tx.send(unavailable).unwrap();
    drain_all(&mut app, &ctx);
    let messages = stored_messages(&app);
    assert_eq!(messages.len(), 1, "one placeholder, not two");
    // The placeholder is a dedicated kind with no body:
    // the sentence every surface shows is derived from
    // the kind, never stored as message content.
    assert_eq!(messages[0].1.kind, core::model::MessageKind::Unavailable);
    assert!(messages[0].1.body.is_empty(), "a placeholder carries no body");
    assert_eq!(messages[0].1.preview_text(), core::model::UNDECRYPTABLE_PLACEHOLDER);
}

/// A message that first arrives undecryptable and later
/// receives a decryptable edit heals out of the
/// placeholder kind: the edit supplies the real content,
/// so the row becomes a text message carrying the edited
/// body in the mirror, the chat preview, and the archive.
#[test]
pub(super) fn an_edit_of_an_undecryptable_message_reveals_the_text() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(BackendEvent::MessageUnavailable {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "lost-1".to_owned(),
        sender_jid: Some(CHAT_JID.to_owned()),
        from_me: false,
        timestamp: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        stored_messages(&app)[0].1.kind,
        core::model::MessageKind::Unavailable,
        "control: the row starts as a placeholder"
    );
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "lost-1".to_owned(),
        new_body: "the healed text".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let messages = stored_messages(&app);
    assert_eq!(messages.len(), 1, "the edit creates no second row");
    assert_eq!(
        messages[0].1.kind,
        core::model::MessageKind::Text,
        "the edit promotes the placeholder to a text message"
    );
    assert_eq!(messages[0].1.body, "the healed text");
    assert!(messages[0].1.edited, "the healed row carries the edited marker");
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).preview, "the healed text");
}

/// An undecryptable group message arrives with no
/// paired ChatUpsert, so the upsert preview leg itself must
/// move the group sender prefix: the placeholder must not
/// paint under the previous sender's name.
#[test]
pub(super) fn an_undecryptable_group_message_does_not_inherit_the_previous_senders_preview_prefix()
{
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    const GROUP_JID: &str = "120363000000000000@g.us";
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP_JID.to_owned(),
        title: "Test group".to_owned(),
        kind: LiveChatKind::Group,
        preview: "alice text".to_owned(),
        preview_sender: Some("Alice".to_owned()),
        timestamp: BASE_TS + 100,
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
    tx.send(BackendEvent::MessageUnavailable {
        chat_jid: GROUP_JID.to_owned(),
        message_id: "lost-1".to_owned(),
        sender_jid: Some("6285554443333@s.whatsapp.net".to_owned()),
        from_me: false,
        timestamp: BASE_TS + 200,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = chat_of(&app, jid_id(GROUP_JID));
    assert!(chat.preview.contains("could not be decrypted"), "{}", chat.preview);
    assert_eq!(chat.preview_sender, None);
    assert!(!crate::chat_list::chat_preview_line(&chat).starts_with("Alice:"));
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let row = store
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.jid == GROUP_JID)
        .expect("the group chat reached the archive");
    assert_eq!(row.preview_sender, None);
}

/// An outgoing call that connects and ends is
/// recorded in the live history (and in the archive behind
/// it) with the duration the backend reported.
#[test]
pub(super) fn connected_outgoing_call_is_recorded_with_its_duration() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for event in [
        call_changed("call-1", backend::CallPhase::Ringing, 0, None),
        call_changed("call-1", backend::CallPhase::Active, 0, None),
        call_changed("call-1", backend::CallPhase::Active, 65, None),
        call_changed("call-1", backend::CallPhase::Ended, 65, Some("Call ended")),
    ] {
        tx.send(event).unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Outgoing);
    assert!(!entry.missed, "a connected call is not missed");
    assert_eq!(entry.duration_secs, 65);
    assert_eq!(entry.chat_id, jid_id(CHAT_JID));
    let history = archived_calls(&app);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].call_id, "call-1");
    assert!(history[0].outgoing && !history[0].missed);
    assert_eq!(history[0].duration_secs, 65);
}

/// An outgoing call the peer never answers is
/// recorded as an outgoing entry with no duration, not as a
/// missed call (missed is an incoming outcome).
#[test]
pub(super) fn unanswered_outgoing_call_is_recorded_not_missed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(call_changed("call-2", backend::CallPhase::Ringing, 0, None)).unwrap();
    tx.send(call_changed("call-2", backend::CallPhase::Ended, 0, Some("No answer"))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Outgoing);
    assert!(!entry.missed);
    assert_eq!(entry.duration_secs, 0);
}

/// An incoming call that rings out unanswered is
/// recorded as missed, in the live list and the archive.
#[test]
pub(super) fn unanswered_incoming_call_is_recorded_as_missed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::IncomingCall {
        call_id: "call-3".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        video: false,
        group_jid: None,
    })
    .unwrap();
    tx.send(call_changed("call-3", backend::CallPhase::Ended, 0, Some("Missed call"))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(entry.missed, "an unanswered incoming call is missed");
    assert_eq!(entry.duration_secs, 0);
    let history = archived_calls(&app);
    assert_eq!(history.len(), 1);
    assert!(history[0].missed);
}

/// A call the user declines is recorded as a
/// normal incoming entry, not a missed one: declining is an
/// answer. The decline goes through the same action the
/// overlay's button uses, and a missed-call report for the
/// same call afterwards adds no second entry.
#[test]
pub(super) fn declined_incoming_call_is_recorded_but_not_missed() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::IncomingCall {
        call_id: "call-4".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        video: false,
        group_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.reject_active_call();
    assert!(
        matches!(cmd_rx.try_recv(), Ok(BackendCommand::RejectCall)),
        "the decline sends the reject command"
    );
    tx.send(call_changed("call-4", backend::CallPhase::Ended, 0, Some("Declined"))).unwrap();
    tx.send(BackendEvent::CallMissed {
        call_id: "call-4".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1, "one call, one entry");
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(!entry.missed, "a declined call is not a missed call");
    assert_eq!(archived_calls(&app).len(), 1);
}

/// A missed call the app never showed ringing (the
/// CallMissed path: another call was in progress, or the call
/// rang while this device was offline) is still recorded,
/// stamped when it rang rather than when it was reported,
/// and a repeat report of it changes nothing.
#[test]
pub(super) fn missed_call_event_records_an_entry_stamped_when_it_rang() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let rang_at = BASE_TS - 7_200;
    for _ in 0..2 {
        tx.send(BackendEvent::CallMissed {
            call_id: "call-5".to_owned(),
            chat_jid: CHAT_JID.to_owned(),
            at: rang_at,
        })
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(entry.missed);
    assert_eq!(entry.timestamp, rang_at);
    assert_eq!(entry.chat_id, jid_id(CHAT_JID));
    assert_eq!(archived_calls(&app).len(), 1);
}

/// Perfection round: a call that never rang here surfaces
/// by name, not only as a Calls list entry: the CallMissed
/// event also leaves a notice naming the caller through the
/// roster.
#[test]
pub(super) fn missed_call_event_names_the_caller_in_a_notice() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(incoming("m-1", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    let title = app
        .chatlist
        .chats
        .iter()
        .find(|c| c.id == jid_id(CHAT_JID))
        .map(|c| c.title.clone())
        .expect("the upsert created the chat");
    assert!(!title.is_empty());
    app.shell.notice = None;
    tx.send(BackendEvent::CallMissed {
        call_id: "call-missed-1".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.notice_str(),
        Some(format!("Missed call from {title}").as_str()),
        "the notice names the caller"
    );
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.kind),
        Some(crate::state::NoticeKind::Info),
        "a missed call is a fact, not a failure"
    );
}

/// Perfection round: a media download rides the in-flight
/// set from its command to the backend's answer: MediaSaved
/// clears the message's entry (its chip stops spinning) and
/// leaves the saved-path notice.
#[test]
pub(super) fn media_saved_clears_the_download_in_flight() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let mid = message_id(CHAT_JID, "doc-1");
    app.media.downloads.insert(mid);
    tx.send(BackendEvent::MediaSaved {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "doc-1".to_owned(),
        path: "/tmp/doc.pdf".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.media.downloads.contains(&mid), "the chip stops spinning");
    assert_eq!(app.notice_str(), Some("Saved to /tmp/doc.pdf"));
}

/// The call ringing here is answered on the
/// phone. The elsewhere event ends the overlay with that
/// reason, and the history entry is an incoming call that
/// is not missed: the call was answered, just not here.
#[test]
pub(super) fn incoming_call_answered_elsewhere_ends_the_overlay_and_is_not_missed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::IncomingCall {
        call_id: "call-7".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        video: false,
        group_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let active = app.calls.active.as_ref().expect("the call is on screen");
    assert_eq!(active.phase, crate::call_ui::CallUiPhase::Incoming);
    tx.send(BackendEvent::CallEndedElsewhere {
        call_id: "call-7".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        answered: true,
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let active = app.calls.active.as_ref().expect("the ended card is still shown");
    assert_eq!(active.phase, crate::call_ui::CallUiPhase::Ended);
    assert_eq!(active.reason.as_deref(), Some("Answered on another device"));
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(!entry.missed, "a call answered on another device is not missed");
    assert_eq!(entry.duration_secs, 0);
    let history = archived_calls(&app);
    assert_eq!(history.len(), 1);
    assert!(!history[0].missed && !history[0].outgoing);
}

/// The call ringing here is declined on the
/// phone. Same shape as the answered case: the overlay
/// ends with the elsewhere reason and the entry is a
/// normal incoming call, not a missed one.
#[test]
pub(super) fn incoming_call_declined_elsewhere_is_recorded_not_missed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::IncomingCall {
        call_id: "call-8".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        video: false,
        group_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::CallEndedElsewhere {
        call_id: "call-8".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        answered: false,
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let active = app.calls.active.as_ref().expect("the ended card is still shown");
    assert_eq!(active.phase, crate::call_ui::CallUiPhase::Ended);
    assert_eq!(active.reason.as_deref(), Some("Declined on another device"));
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(!entry.missed, "a call declined on another device is not missed");
    assert_eq!(archived_calls(&app).len(), 1);
}

/// A call that ended elsewhere without ever
/// ringing here (another call held the line, or it rang
/// while this device was away) is still recorded, as an
/// incoming call that is not missed, stamped with the
/// event's own time; a repeat report changes nothing.
#[test]
pub(super) fn unshown_call_ended_elsewhere_is_recorded_not_missed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let ended_at = BASE_TS - 3_600;
    for _ in 0..2 {
        tx.send(BackendEvent::CallEndedElsewhere {
            call_id: "call-9".to_owned(),
            chat_jid: CHAT_JID.to_owned(),
            answered: true,
            at: ended_at,
        })
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    assert!(app.calls.active.is_none(), "no overlay for a call that never rang here");
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Incoming);
    assert!(!entry.missed);
    assert_eq!(entry.timestamp, ended_at);
    assert_eq!(archived_calls(&app).len(), 1);
}

/// An elsewhere report for a second call while
/// one is ringing here records the second call and leaves
/// the ringing one untouched: it still ends through its
/// own end event afterwards, as a missed call.
#[test]
pub(super) fn elsewhere_report_for_another_call_leaves_the_ringing_one_alone() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::IncomingCall {
        call_id: "call-10".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        video: false,
        group_jid: None,
    })
    .unwrap();
    tx.send(BackendEvent::CallEndedElsewhere {
        call_id: "call-11".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        answered: true,
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let active = app.calls.active.as_ref().expect("the first call is still on screen");
    assert_eq!(active.call_id, "call-10");
    assert_eq!(active.phase, crate::call_ui::CallUiPhase::Incoming);
    assert_eq!(app.calls.live_entries.len(), 1);
    assert!(!app.calls.live_entries[0].missed);
    // The ringing call ends on its own path, unaffected.
    tx.send(call_changed("call-10", backend::CallPhase::Ended, 0, Some("Missed call"))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 2);
    let missed = app.calls.live_entries.iter().filter(|e| e.missed).collect::<Vec<_>>();
    assert_eq!(missed.len(), 1, "only the call that rang out here is missed");
    assert_eq!(archived_calls(&app).len(), 2);
}

/// The recorded history is durable across app
/// sessions: a new session loading the same archive (the
/// load start_live performs) renders the same entries, and
/// the loaded call IDs keep a replayed report of an already
/// archived call from entering twice.
#[test]
pub(super) fn call_history_is_reloaded_from_the_archive_by_a_new_session() {
    let dir =
        std::env::temp_dir().join(format!("whatsheaven-app-calls-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("archive.db");
    let _ = std::fs::remove_file(&path);
    let key = [3u8; 32];
    {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().store = Some(store::Store::open(&path, &key).unwrap());
        for event in [
            call_changed("call-6", backend::CallPhase::Ringing, 0, None),
            call_changed("call-6", backend::CallPhase::Active, 42, None),
            call_changed("call-6", backend::CallPhase::Ended, 42, Some("Call ended")),
        ] {
            tx.send(event).unwrap();
        }
        drain_all(&mut app, &ctx);
        assert_eq!(app.calls.live_entries.len(), 1);
    }
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.session.live.as_mut().unwrap().store = Some(store::Store::open(&path, &key).unwrap());
    app.calls.live_entries = Vec::new();
    super::calls::load_call_history(&mut app);
    assert_eq!(app.calls.live_entries.len(), 1);
    let entry = &app.calls.live_entries[0];
    assert_eq!(entry.direction, CallDirection::Outgoing);
    assert_eq!(entry.duration_secs, 42);
    // A missed-call replay of the archived call adds nothing.
    tx.send(BackendEvent::CallMissed {
        call_id: "call-6".to_owned(),
        chat_jid: CHAT_JID.to_owned(),
        at: BASE_TS,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.calls.live_entries.len(), 1);
    let _ = std::fs::remove_file(&path);
}

/// Privacy finding B1: a received message containing a URL
/// must never make the client fetch a preview from the
/// sender-chosen host (that leaks the recipient's address and
/// online timing). Applying the upsert leaves the message
/// without a preview; previews exist only when the sender's
/// client attached one.
#[test]
pub(super) fn received_url_message_gets_no_fetched_preview() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "url-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "look at https://example.com/page".to_owned(),
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let (_, msg) =
        stored_messages(&app).iter().find(|(_, m)| m.body.contains("example.com")).unwrap();
    assert!(msg.link_preview.is_none(), "a received link must not be fetched");
}

/// The other half of B1: a preview the sender's client
/// attached to the message is carried through to the mirror
/// untouched, so it can render with no network call.
#[test]
pub(super) fn sender_attached_preview_reaches_the_mirror() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let mut live = LiveMessage::text(
        "prev-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "look at https://example.com/page".to_owned(),
        BASE_TS,
        false,
    );
    live.link_preview = Some(backend::LivePreview {
        title: "Example Page".to_owned(),
        description: "A page about examples".to_owned(),
        url: "https://example.com/page".to_owned(),
        thumbnail: None,
    });
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    let (_, msg) =
        stored_messages(&app).iter().find(|(_, m)| m.body.contains("example.com")).unwrap();
    let preview = msg.link_preview.as_ref().expect("the attached preview survives");
    assert_eq!(preview.title, "Example Page");
    assert_eq!(preview.description, "A page about examples");
    assert_eq!(preview.url, "https://example.com/page");
}

/// Builds a view-once photo upsert whose body is its
/// caption, the way the backend delivered it before the D2
/// fix taught it not to promote the caption. The app must
/// stay safe whatever body a view-once message carries.
pub(super) fn view_once_photo(id: &str, caption: &str, ts: i64) -> LiveMessage {
    let mut live = LiveMessage::text(id, CHAT_JID, Some("Sender".to_owned()), caption, ts, false);
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Photo,
        caption: caption.to_owned(),
        seconds: 0,
        size_bytes: 42_000,
    };
    live.view_once = true;
    live
}

/// Privacy finding D2: a view-once message's caption is part
/// of its sealed payload and must not reach the chat-list
/// preview, a notification popup (the lock screen), or the
/// archive. The preview and the popup body carry only the
/// generic placeholder; the archive row keeps the kind and
/// the view-once flag but no caption.
#[test]
pub(super) fn view_once_caption_stays_out_of_preview_popups_and_archive() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(view_once_photo("vo-1", "a secret caption", BASE_TS)))
        .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, core::model::VIEW_ONCE_PREVIEW, "the preview is the placeholder");
    assert!(!chat.preview.contains("secret"), "the caption must not be the preview");

    // The popup plan with the preview toggle on and off: the
    // caption appears in neither. On shows the placeholder,
    // off the generic notice.
    let on =
        crate::notify::NotifySettings { messages: true, groups: true, sound: false, preview: true };
    let popups = crate::notify::plan_popups(on, &app.session.pending_notifications, None);
    assert_eq!(popups.len(), 1, "one popup for the one new message");
    assert_eq!(popups[0].1, core::model::VIEW_ONCE_PREVIEW);
    assert!(
        !popups[0].0.contains("secret") && !popups[0].1.contains("secret"),
        "the caption must not reach the popup: {popups:?}"
    );
    let off = crate::notify::NotifySettings { preview: false, ..on };
    let popups = crate::notify::plan_popups(off, &app.session.pending_notifications, None);
    assert_eq!(popups.len(), 1);
    assert_eq!(popups[0].1, "New message");

    // The archive row: kind + flag survive, the caption does not.
    let session = app.session.live.as_ref().unwrap();
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "vo-1").unwrap().0;
    assert_eq!(row.body, "", "the archived body must not be the caption");
    assert!(row.view_once, "the view-once flag survives archiving");
    match &row.kind {
        backend::LiveMessageKind::Media { caption, .. } => {
            assert_eq!(caption, "", "the archived kind must not carry the caption");
        }
        other => panic!("expected the media kind to survive, got {other:?}"),
    }
}

/// Privacy finding D13: opening a view-once message
/// persists the opened state with the message's stored
/// flags, so the archive load after a restart seeds the
/// opened set from it and the message never presents as
/// unopened again.
#[test]
pub(super) fn view_once_opened_state_persists_with_the_message() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(view_once_photo("vo-1", "a caption", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    let msg_id = message_id(CHAT_JID, "vo-1");

    app.mark_view_once_opened(msg_id);
    assert!(app.media.opened_view_once.contains(&msg_id), "the session set knows");

    let session = app.session.live.as_ref().unwrap();
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let (_, flags) = stored.iter().find(|(m, _)| m.id == "vo-1").unwrap();
    assert_ne!(
        flags & store::FLAG_VIEW_ONCE_OPENED,
        0,
        "the opened state is persisted with the message's flags"
    );
}

/// A photo upsert carrying its re-download reference, the
/// shape the backend now delivers for every photo whose wire
/// payload was complete.
pub(super) fn photo_message(id: &str, ts: i64, view_once: bool) -> LiveMessage {
    let mut live =
        LiveMessage::text(id, CHAT_JID, Some("Sender".to_owned()), String::new(), ts, false);
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Photo,
        caption: String::new(),
        seconds: 0,
        size_bytes: 123_456,
    };
    live.view_once = view_once;
    live.photo_ref = Some(backend::PhotoRef {
        direct_path: "/v/t62.7118-24/photo.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![8u8; 32],
        file_enc_sha256: vec![9u8; 32],
        file_length: 123_456,
    });
    live
}

/// A voice-note upsert carrying its re-download reference,
/// the shape the backend delivers for every voice note whose
/// wire payload was complete.
pub(super) fn voice_message(id: &str, ts: i64) -> LiveMessage {
    let mut live =
        LiveMessage::text(id, CHAT_JID, Some("Sender".to_owned()), String::new(), ts, false);
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Voice,
        caption: String::new(),
        seconds: 1,
        size_bytes: 4_096,
    };
    live.voice_ref = Some(backend::VoiceRef {
        direct_path: "/v/t62.7119-24/voice.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![8u8; 32],
        file_enc_sha256: vec![9u8; 32],
        file_length: 4_096,
    });
    live
}

/// A small real voice note, encoded in memory with the app's
/// own recorder encoder: a one-second tone in Ogg/Opus.
pub(super) fn voice_bytes() -> Vec<u8> {
    let pcm: Vec<i16> = (0..48_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            ((t * 440.0 * std::f64::consts::TAU).sin() * 12_000.0) as i16
        })
        .collect();
    crate::recorder::encode_ogg_opus(&pcm).unwrap()
}

/// A small real image, encoded in memory, standing in for
/// fetched photo bytes.
pub(super) fn png_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 40, 40, 255]));
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

/// Turns the harness session into a real one: the harness
/// runs the fake backend (test mode, where the fixture photo
/// is the disclosed content), while the photo-fetch behaviour
/// under test is the real live session's.
pub(super) fn make_real(app: &mut App) {
    app.session.live.as_mut().unwrap().fake = false;
}

/// A real live session never paints the demo
/// fixture for a received photo. Before any fetch the tile is
/// Idle, the fetch command carries the archived reference,
/// and a second request while one is running sends nothing.
#[test]
pub(super) fn photo_fetch_sends_the_command_with_the_archived_reference() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "ph-1");

    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Idle);
    app.ensure_photo_fetch(mid);
    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Loading);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchPhoto { chat_jid, message_id, photo_ref }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(message_id, "ph-1");
            let reference = photo_ref.expect("the archived reference rides along");
            assert_eq!(reference.direct_path, "/v/t62.7118-24/photo.enc");
            assert_eq!(reference.file_length, 123_456);
        }
        other => panic!("expected a FetchPhoto command, got {other:?}"),
    }
    app.ensure_photo_fetch(mid);
    assert!(cmd_rx.try_recv().is_err(), "a running fetch is not duplicated");
}

/// Fetched bytes become the message's own texture,
/// and the tile flips to Real. In the fake session the same
/// message would have painted the fixture instead (the mode
/// split the honesty rule draws).
#[test]
pub(super) fn photo_bytes_install_the_real_texture() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "ph-1");
    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Demo, "test mode fixture");

    make_real(&mut app);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.ensure_photo_fetch(mid);
    tx.send(BackendEvent::PhotoBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-1".to_owned(),
        bytes: png_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.media.textures.contains_key(&mid), "the real bytes are the texture now");
    assert!(!app.media.photo_fetch.contains_key(&mid), "the fetch state clears");
    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Real);
}

/// A failed fetch marks the tile Failed (the
/// placeholder state), and bytes that do not decode fail the
/// same way. Neither path ever falls back to the demo photo
/// in a real session.
#[test]
pub(super) fn photo_fetch_failure_marks_the_tile_failed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("ph-1", BASE_TS, false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "ph-1");

    app.ensure_photo_fetch(mid);
    tx.send(BackendEvent::PhotoFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-1".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Failed);

    app.retry_photo_fetch(mid);
    assert_eq!(app.photo_tile(mid), crate::media::PhotoTile::Loading);
    tx.send(BackendEvent::PhotoBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "ph-1".to_owned(),
        bytes: vec![1, 2, 3],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.photo_tile(mid),
        crate::media::PhotoTile::Failed,
        "undecodable bytes are a failed fetch, not a photo"
    );
    assert!(!app.media.textures.contains_key(&mid));
}

/// Pressing play on a live voice note fetches its
/// bytes with the archived reference riding along, and a
/// second press while the fetch runs sends nothing new.
#[test]
pub(super) fn voice_play_fetches_with_the_archived_reference() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(voice_message("vn-1", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vn-1");

    app.toggle_voice(mid);
    assert_eq!(app.media.voice_fetch.get(&mid), Some(&crate::state::VoiceFetchState::Loading));
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchVoice { chat_jid, message_id, voice_ref }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(message_id, "vn-1");
            let reference = voice_ref.expect("the archived reference rides along");
            assert_eq!(reference.direct_path, "/v/t62.7119-24/voice.enc");
            assert_eq!(reference.file_length, 4_096);
        }
        other => panic!("expected a FetchVoice command, got {other:?}"),
    }
    app.toggle_voice(mid);
    assert!(cmd_rx.try_recv().is_err(), "a running fetch is not duplicated");
    assert!(app.media.voice_player.is_none(), "nothing plays before the bytes land");
}

/// Fetched voice bytes decode and start the real
/// playback engine (against the null sink on this machine);
/// the play gesture then pauses the engine itself.
#[test]
pub(super) fn voice_bytes_start_the_playback_engine() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    app.media.voice_sink = crate::player::VoiceSink::Null;
    tx.send(BackendEvent::MessageUpsert(voice_message("vn-1", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vn-1");

    app.toggle_voice(mid);
    tx.send(BackendEvent::VoiceBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vn-1".to_owned(),
        bytes: voice_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let player = app.media.voice_player.as_ref().expect("the engine session exists");
    assert_eq!(player.id, mid);
    assert!(player.is_playing(), "the engine is consuming the note");
    assert!(!app.media.voice_fetch.contains_key(&mid), "the fetch state clears");

    app.toggle_voice(mid);
    let player = app.media.voice_player.as_ref().expect("the session survives a pause");
    assert!(!player.is_playing(), "the pause reaches the engine");
}

/// A failed fetch and bytes that do not decode both
/// fail the note honestly: a Failed state and a spoken reason,
/// never a player animating over silence.
#[test]
pub(super) fn voice_failures_mark_the_note_failed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    app.media.voice_sink = crate::player::VoiceSink::Null;
    tx.send(BackendEvent::MessageUpsert(voice_message("vn-1", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vn-1");

    app.toggle_voice(mid);
    tx.send(BackendEvent::VoiceFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vn-1".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.media.voice_fetch.get(&mid), Some(&crate::state::VoiceFetchState::Failed));
    assert!(app.media.voice_player.is_none());
    assert_eq!(app.notice_str(), Some("Download failed."));

    // Retrying fetches again; undecodable bytes fail the same
    // way instead of playing.
    app.toggle_voice(mid);
    assert_eq!(app.media.voice_fetch.get(&mid), Some(&crate::state::VoiceFetchState::Loading));
    tx.send(BackendEvent::VoiceBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vn-1".to_owned(),
        bytes: vec![1, 2, 3],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.media.voice_fetch.get(&mid),
        Some(&crate::state::VoiceFetchState::Failed),
        "undecodable bytes are a failed fetch, not playback"
    );
    assert!(app.media.voice_player.is_none());
    assert!(app.shell.notice.is_some(), "the decode failure is said out loud");
}

/// In demo (test) mode a voice note has no audio
/// behind it, so pressing play states that plainly and starts
/// nothing: no fetch, no player, no simulated playhead.
#[test]
pub(super) fn demo_voice_press_states_unavailable() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.session.live = None;
    app.session.live_mode = false;
    app.toggle_voice(42);
    assert_eq!(app.media.voice_fetch.get(&42), Some(&crate::state::VoiceFetchState::Failed));
    assert!(app.media.voice_player.is_none());
    assert_eq!(app.notice_str(), Some(crate::i18n::t("voice.demo_unavailable").as_str()));
    assert!(cmd_rx.try_recv().is_err(), "no fetch leaves a sessionless app");
}

/// Closing the viewer on a
/// view-once photo whose real pixels were never shown does
/// NOT spend the view. The opened set stays empty, the user
/// is told, and the archived re-download reference survives
/// so the photo can still be opened later.
#[test]
pub(super) fn view_once_close_without_shown_pixels_keeps_the_view() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("vo-ph", BASE_TS, true))).unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "vo-ph");
    app.media.viewing_photo = Some(mid);

    app.close_photo_viewer(mid, true);
    assert!(!app.media.opened_view_once.contains(&mid), "an unshown photo has not been viewed");
    assert!(app.shell.notice.is_some(), "the kept view is said out loud");
    assert!(app.media.viewing_photo.is_none(), "the viewer still closes");
    let session = app.session.live.as_ref().unwrap();
    assert!(session.photo_refs.contains_key(&mid), "the reference survives for a retry");
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "vo-ph").unwrap().0;
    assert!(row.photo_ref.is_some(), "the archived reference survives too");
}

/// Once the real pixels were
/// actually painted, closing spends the view, and the spend
/// is complete: the opened state persists, the decoded pixels
/// are dropped, and the re-download reference is removed from
/// the session and the archive, so the photo cannot be
/// brought back.
#[test]
pub(super) fn view_once_close_after_shown_pixels_spends_the_view() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(photo_message("vo-ph", BASE_TS, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vo-ph");

    app.ensure_photo_fetch(mid);
    tx.send(BackendEvent::PhotoBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vo-ph".to_owned(),
        bytes: png_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.media.textures.contains_key(&mid));
    // The viewer painted the real pixels during this viewing.
    app.media.view_once_shown = Some(mid);
    app.media.viewing_photo = Some(mid);

    app.close_photo_viewer(mid, true);
    assert!(app.media.opened_view_once.contains(&mid), "the view is spent");
    assert!(!app.media.textures.contains_key(&mid), "the pixels are dropped");
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.photo_refs.contains_key(&mid), "the session reference is dropped");
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let (row, flags) = stored.iter().find(|(m, _)| m.id == "vo-ph").unwrap();
    assert_ne!(flags & store::FLAG_VIEW_ONCE_OPENED, 0, "the spend persists");
    assert!(row.photo_ref.is_none(), "the archived reference is dropped");
}

/// The mode split, pinned from the other side: in test mode
/// the fixture photo is the content, so closing the viewer on
/// a view-once photo spends the view exactly as before.
#[test]
pub(super) fn view_once_close_in_test_mode_still_spends_the_view() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(photo_message("vo-ph", BASE_TS, true))).unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "vo-ph");
    app.media.viewing_photo = Some(mid);
    app.close_photo_viewer(mid, true);
    assert!(app.media.opened_view_once.contains(&mid));
}

/// A small real JPEG, encoded in memory, standing in for a
/// video's wire thumbnail bytes.
pub(super) fn jpeg_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([40, 120, 200, 255]));
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).write_to(&mut buf, image::ImageFormat::Jpeg).unwrap();
    buf.into_inner()
}

/// A video upsert carrying its re-download reference and,
/// optionally, its embedded thumbnail: the shape the backend
/// now delivers for every video whose wire payload was
/// complete.
pub(super) fn video_message(id: &str, ts: i64, view_once: bool, with_thumb: bool) -> LiveMessage {
    let mut live =
        LiveMessage::text(id, CHAT_JID, Some("Sender".to_owned()), String::new(), ts, false);
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Video,
        caption: String::new(),
        seconds: 1,
        size_bytes: 3_992,
    };
    live.view_once = view_once;
    live.video_ref = Some(backend::VideoRef {
        direct_path: "/v/t62.7118-24/video.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![8u8; 32],
        file_enc_sha256: vec![9u8; 32],
        file_length: 3_992,
    });
    if with_thumb {
        live.video_thumbnail = Some(jpeg_bytes());
    }
    live
}

/// A video's tile is its own wire thumbnail when
/// those bytes arrived with the message, and the neutral
/// tile when they did not. There is no third option: no mode
/// ever paints a generated picture for a video.
#[test]
pub(super) fn video_tile_is_the_wire_thumbnail_or_neutral() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-1", BASE_TS, false, true))).unwrap();
    tx.send(BackendEvent::MessageUpsert(video_message("vid-2", BASE_TS + 1, false, false)))
        .unwrap();
    drain_all(&mut app, &ctx);
    let with = message_id(CHAT_JID, "vid-1");
    let without = message_id(CHAT_JID, "vid-2");
    assert_eq!(app.video_tile(with), crate::media::VideoTile::Thumb);
    assert_eq!(app.video_tile(without), crate::media::VideoTile::Neutral);
    // The thumbnail decodes into a real texture, and the
    // tile learns the frame's aspect from the poster (the
    // fixture JPEG is 4:3).
    let tex = App::video_thumb_texture(&mut app.media, app.session.live.as_ref(), &ctx, with);
    let (_tex_id, aspect) = tex.expect("the wire thumbnail decodes");
    assert!((aspect - 4.0 / 3.0).abs() < 0.01, "poster aspect was {aspect}");
    assert!(app.media.video_textures.contains_key(&with));
    // The archived copy round-trips too (later sessions).
    let stored =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "vid-1").unwrap().0;
    assert_eq!(row.video_thumbnail.as_deref(), Some(jpeg_bytes().as_slice()));
    assert!(row.video_ref.is_some());
}

/// Pressing play on a live video fetches its bytes
/// with the archived reference riding along (and the
/// view-once discipline for a view-once video); the route
/// tracks the fetch state, and a second request while one
/// runs sends nothing.
#[test]
pub(super) fn video_fetch_sends_the_command_with_the_archived_reference() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-1", BASE_TS, false, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-1");

    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Idle);
    app.ensure_video_fetch(mid, false);
    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Loading);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchVideo { chat_jid, message_id, video_ref, view_once }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(message_id, "vid-1");
            assert!(!view_once, "a regular video fetches to a cache file");
            let reference = video_ref.expect("the archived reference rides along");
            assert_eq!(reference.direct_path, "/v/t62.7118-24/video.enc");
            assert_eq!(reference.file_length, 3_992);
        }
        other => panic!("expected a FetchVideo command, got {other:?}"),
    }
    app.ensure_video_fetch(mid, false);
    assert!(cmd_rx.try_recv().is_err(), "a running fetch is not duplicated");

    // The landed file flips the route to Ready.
    tx.send(BackendEvent::VideoReady {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-1".to_owned(),
        path: "/tmp/whatsheaven-test-video.mp4".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Ready);
    assert_eq!(
        app.media.video_files.get(&mid).map(String::as_str),
        Some("/tmp/whatsheaven-test-video.mp4")
    );
}

/// A failed video fetch marks the route Failed and
/// a retry runs the fetch again.
#[test]
pub(super) fn video_fetch_failure_marks_the_route_failed() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-1", BASE_TS, false, false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-1");

    app.ensure_video_fetch(mid, false);
    tx.send(BackendEvent::VideoFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-1".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Failed);
    app.retry_video_fetch(mid, false);
    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Loading);
}

/// Row 22: a video whose payload carried no embedded
/// thumbnail fetches its hosted poster with the archived
/// reference riding along; the landed poster becomes the
/// message's thumbnail in the session and in the archive,
/// and the wire dimensions seed alongside.
#[test]
pub(super) fn poster_fetch_lands_as_the_videos_thumbnail() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    let mut live = video_message("vid-p", BASE_TS, false, false);
    live.poster_ref = Some(backend::PosterRef {
        direct_path: "/v/t62.7118-24/poster.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![11u8; 32],
        file_enc_sha256: vec![12u8; 32],
    });
    live.video_width = Some(1280);
    live.video_height = Some(720);
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-p");
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(session.poster_refs.contains_key(&mid), "the poster reference is seeded");
        assert_eq!(session.video_dims.get(&mid), Some(&(1280, 720)));
    }
    assert_eq!(app.video_tile(mid), crate::media::VideoTile::Neutral);

    app.ensure_poster_fetch(mid);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchVideoPoster { chat_jid, message_id, poster_ref }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(message_id, "vid-p");
            let reference = poster_ref.expect("the archived reference rides along");
            assert_eq!(reference.direct_path, "/v/t62.7118-24/poster.enc");
        }
        other => panic!("expected a FetchVideoPoster command, got {other:?}"),
    }
    app.ensure_poster_fetch(mid);
    assert!(cmd_rx.try_recv().is_err(), "a running poster fetch is not duplicated");

    tx.send(BackendEvent::VideoPosterBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-p".to_owned(),
        bytes: jpeg_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.video_tile(mid), crate::media::VideoTile::Thumb);
    assert!(!app.media.poster_fetch.contains_key(&mid), "the fetch state clears on landing");
    let stored =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "vid-p").unwrap().0;
    assert_eq!(
        row.video_thumbnail.as_deref(),
        Some(jpeg_bytes().as_slice()),
        "the poster is archived as the video's thumbnail"
    );
}

/// Row 22: a failed poster fetch is recorded and quiet: the
/// tile stays neutral and no notice fires.
#[test]
pub(super) fn poster_fetch_failure_stays_neutral() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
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
    app.ensure_poster_fetch(mid);
    // Whatever the harness raised before is not this test's
    // concern; the failure event must add nothing.
    app.shell.notice = None;
    tx.send(BackendEvent::VideoPosterFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-p".to_owned(),
        message: "Download failed.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.media.poster_fetch.get(&mid), Some(&crate::state::PhotoFetchState::Failed));
    assert_eq!(app.video_tile(mid), crate::media::VideoTile::Neutral);
    assert!(app.shell.notice.is_none(), "a poster failure never raises a notice");
}

pub(super) fn sticker_message(id: &str, view_once: bool) -> LiveMessage {
    let mut live =
        LiveMessage::text(id, CHAT_JID, Some("Sender".to_owned()), String::new(), BASE_TS, false);
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Sticker,
        caption: String::new(),
        seconds: 0,
        size_bytes: 12_345,
    };
    live.view_once = view_once;
    live.sticker_ref = Some(backend::StickerRef {
        direct_path: "/v/t62.7118-24/sticker.enc".to_owned(),
        media_key: vec![7u8; 32],
        file_sha256: vec![8u8; 32],
        file_enc_sha256: vec![9u8; 32],
        file_length: 12_345,
    });
    live
}

/// An audio file (no ptt flag) converts to the audio card
/// kind with its format label, duration and size, never to
/// the voice-note kind.
#[test]
pub(super) fn audio_file_converts_to_an_audio_card() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    let mut live = LiveMessage::text(
        "aud-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        String::new(),
        BASE_TS,
        false,
    );
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Audio,
        caption: "MP3 audio file".to_owned(),
        seconds: 83,
        size_bytes: 1_234_567,
    };
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    let want = message_id(CHAT_JID, "aud-1");
    let (_, msg) = stored_messages(&app).iter().find(|(_, m)| m.id == want).unwrap();
    match &msg.kind {
        core::model::MessageKind::Audio { secs, name, size_bytes } => {
            assert_eq!(*secs, 83);
            assert_eq!(name, "MP3 audio file");
            assert_eq!(*size_bytes, 1_234_567);
        }
        other => panic!("an audio file must convert to the audio card, got {other:?}"),
    }
}

/// A document converts with its own name and page count
/// from the message's document fields, its real size in
/// bytes, and its caption as the body.
#[test]
pub(super) fn document_message_carries_its_own_metadata() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    let mut live = LiveMessage::text(
        "doc-1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "the quarterly report".to_owned(),
        BASE_TS,
        false,
    );
    live.kind = backend::LiveMessageKind::Media {
        media: backend::MediaKind::Document,
        caption: "the quarterly report".to_owned(),
        seconds: 0,
        size_bytes: 54_321,
    };
    live.document_name = Some("report.pdf".to_owned());
    live.document_page_count = Some(12);
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    let want = message_id(CHAT_JID, "doc-1");
    let (_, msg) = stored_messages(&app).iter().find(|(_, m)| m.id == want).unwrap();
    match &msg.kind {
        core::model::MessageKind::Document { name, size_bytes, page_count } => {
            assert_eq!(name, "report.pdf");
            assert_eq!(*size_bytes, 54_321);
            assert_eq!(*page_count, Some(12));
        }
        other => panic!("expected the document kind, got {other:?}"),
    }
    assert_eq!(msg.body, "the quarterly report");
}

/// A failed sticker fetch is retried on demand, like a
/// failed photo's: the retry sends the fetch command again
/// with the archived reference.
#[test]
pub(super) fn failed_sticker_retries_on_demand() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(sticker_message("stk-1", false))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "stk-1");
    app.ensure_sticker_fetch(mid);
    // Other commands may already be queued; scan for the
    // fetch instead of assuming it is next.
    let mut sent_fetch = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if matches!(cmd, BackendCommand::FetchSticker { ref message_id, .. } if message_id.as_str() == "stk-1")
        {
            sent_fetch = true;
            break;
        }
    }
    assert!(sent_fetch, "the first fetch command is sent");
    tx.send(BackendEvent::StickerFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "stk-1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.sticker_tile(mid), crate::media::PhotoTile::Failed);
    app.retry_sticker_fetch(mid);
    assert_eq!(app.sticker_tile(mid), crate::media::PhotoTile::Loading);
    // A presence subscription for the open chat may be
    // queued ahead of the retry; scan for it.
    let mut retry_ref = None;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::FetchSticker { sticker_ref, .. } = cmd {
            retry_ref = Some(sticker_ref);
            break;
        }
    }
    let reference =
        retry_ref.flatten().expect("the retry sends a FetchSticker with the archived reference");
    assert_eq!(reference.direct_path, "/v/t62.7118-24/sticker.enc");
}

/// A view-once sticker's view is spent when its bytes land
/// as a paintable picture: the opened state is recorded and
/// the archived reference is dropped.
#[test]
pub(super) fn view_once_sticker_spends_when_its_bytes_land() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(sticker_message("stk-vo", true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "stk-vo");
    tx.send(BackendEvent::StickerBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "stk-vo".to_owned(),
        bytes: jpeg_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.media.opened_view_once.contains(&mid), "the spend is recorded");
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.sticker_refs.contains_key(&mid), "the session reference is dropped");
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "stk-vo").unwrap().0;
    assert_eq!(row.sticker_ref, None, "the archived reference is dropped");
}

/// The badge hangs on the envelope's asserted tier, not
/// on the certified name: a usync answer and a history
/// payload can both prove the name (every business
/// account holds one) without badging the chat, a lower
/// asserted tier does not badge either, and only the top
/// tier sets the flag the list and the header paint from.
#[test]
pub(super) fn verified_badge_requires_the_top_tier() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.chats.push(to_chat(&backend::LiveChat {
        jid: CHAT_JID.to_owned(),
        kind: backend::LiveChatKind::Dm,
        title: "Sender".to_owned(),
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 0,
        unread_reported: false,
        pinned: false,
        archived: false,
        locked: false,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
        ephemeral_secs: 0,
    }));
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(chat_id, CHAT_JID.to_owned());
    }
    // The ask goes out once per identity.
    app.ensure_verified_name(CHAT_JID);
    app.ensure_verified_name(CHAT_JID);
    let asks =
        cmd_rx.try_iter().filter(|c| matches!(c, BackendCommand::FetchVerifiedName { .. })).count();
    assert_eq!(asks, 1, "one verified-name ask per identity per session");
    tx.send(BackendEvent::VerifiedNameResult {
        jid: CHAT_JID.to_owned(),
        name: Some("Toko Berkah".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(
        !chat.verified,
        "a proven certified name alone does not badge: every business account holds one"
    );
    // A history payload stating the name seeds the book
    // too, and still does not badge without a tier.
    let mut live = LiveMessage::text(
        "biz-1",
        CHAT_JID,
        Some("Toko Berkah".to_owned()),
        "promo today",
        BASE_TS,
        false,
    );
    live.sender_jid = Some(CHAT_JID.to_owned());
    live.sender_verified_name = Some("Toko Berkah".to_owned());
    tx.send(BackendEvent::MessageUpsert(live)).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert_eq!(session.verified_names.get(CHAT_JID).map(String::as_str), Some("Toko Berkah"));
    }
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(!chat.verified, "the name in the book is not the badge");
    // A lower asserted tier does not badge either.
    let mut low = LiveMessage::text(
        "biz-2",
        CHAT_JID,
        Some("Toko Berkah".to_owned()),
        "still not verified",
        BASE_TS,
        false,
    );
    low.sender_jid = Some(CHAT_JID.to_owned());
    low.sender_verified_level = Some("low".to_owned());
    tx.send(BackendEvent::MessageUpsert(low)).unwrap();
    drain_all(&mut app, &ctx);
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(!chat.verified, "a low asserted tier is not the badge");
    // The top tier badges.
    let mut high = LiveMessage::text(
        "biz-3",
        CHAT_JID,
        Some("Toko Berkah".to_owned()),
        "verified at last",
        BASE_TS,
        false,
    );
    high.sender_jid = Some(CHAT_JID.to_owned());
    high.sender_verified_level = Some("high".to_owned());
    tx.send(BackendEvent::MessageUpsert(high)).unwrap();
    drain_all(&mut app, &ctx);
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(chat.verified, "the top asserted tier badges the chat");
    // A later assertion below the top tier retracts the
    // badge within the same session: the
    // book holds the latest word, not a ratchet.
    let mut downgraded = LiveMessage::text(
        "biz-4",
        CHAT_JID,
        Some("Toko Berkah".to_owned()),
        "tier dropped",
        BASE_TS,
        false,
    );
    downgraded.sender_jid = Some(CHAT_JID.to_owned());
    downgraded.sender_verified_level = Some("low".to_owned());
    tx.send(BackendEvent::MessageUpsert(downgraded)).unwrap();
    drain_all(&mut app, &ctx);
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(!chat.verified, "a later low assertion retracts the badge");
}

/// The level book is keyed by the form the
/// envelope carried, and the chat is keyed by the person's
/// other form once the session knows the pairing: the
/// badge read follows the counterpart forms instead of
/// missing, and a downgrade asserted under the exact form
/// still retracts a badge the counterpart form granted.
#[test]
pub(super) fn verified_badge_resolves_the_assertion_across_jid_forms() {
    const LID_JID: &str = "123456789012345@lid";
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.chats.push(to_chat(&backend::LiveChat {
        jid: CHAT_JID.to_owned(),
        kind: backend::LiveChatKind::Dm,
        title: "Sender".to_owned(),
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 0,
        unread_reported: false,
        pinned: false,
        archived: false,
        locked: false,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
        ephemeral_secs: 0,
    }));
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(chat_id, CHAT_JID.to_owned());
        // The pairing, as a saved-contacts report teaches
        // it: the LID form maps to the PN canonical.
        session.saved_contact_forms.insert(LID_JID.to_owned(), CHAT_JID.to_owned());
        // The only assertion arrived under the LID form.
        session.verified_levels.insert(LID_JID.to_owned(), "high".to_owned());
    }
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(chat.verified, "the LID-form top-tier assertion badges the PN-keyed chat");
    // A downgrade under the chat's own form retracts it:
    // the exact form is read first.
    app.session
        .live
        .as_mut()
        .unwrap()
        .verified_levels
        .insert(CHAT_JID.to_owned(), "low".to_owned());
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(!chat.verified, "the exact-form downgrade retracts the badge");
}

/// The tier fold covers the exact form
/// too. A downgrade asserted under the counterpart form
/// withholds the badge while the exact form's older
/// top-tier entry stands: the tier is one account-level
/// assertion, and the badge hangs on it being
/// unambiguous, not on which form happens to be read
/// first.
#[test]
pub(super) fn verified_badge_withholds_on_a_counterpart_downgrade() {
    const LID_JID: &str = "123456789012345@lid";
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.chats.push(to_chat(&backend::LiveChat {
        jid: CHAT_JID.to_owned(),
        kind: backend::LiveChatKind::Dm,
        title: "Sender".to_owned(),
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 0,
        unread_reported: false,
        pinned: false,
        archived: false,
        locked: false,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
        ephemeral_secs: 0,
    }));
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(chat_id, CHAT_JID.to_owned());
        session.saved_contact_forms.insert(LID_JID.to_owned(), CHAT_JID.to_owned());
        // The exact form asserts the top tier; the
        // counterpart form's latest word is a downgrade.
        session.verified_levels.insert(CHAT_JID.to_owned(), "high".to_owned());
        session.verified_levels.insert(LID_JID.to_owned(), "low".to_owned());
    }
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(!chat.verified, "a counterpart downgrade withholds the badge");
    // Once the counterpart form asserts the top tier
    // too, the assertion is unambiguous and badges.
    app.session
        .live
        .as_mut()
        .unwrap()
        .verified_levels
        .insert(LID_JID.to_owned(), "high".to_owned());
    app.apply_verified_badges();
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert!(chat.verified, "agreement at the top tier badges the chat");
}

/// The info dock's header resolves its
/// title through the shared display_chat_title, the
/// resolution the panel hands the header before painting
/// it, so the self chat reads "<own name> (You)" in the
/// dock like on every other surface, where it previously
/// painted the stored title raw.
#[test]
pub(super) fn self_chat_dock_title_carries_the_you_suffix() {
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    app.panels.my_profile.name = "Rifan".to_owned();
    let own_jid = backend::fake::FAKE_OWN_JID;
    let live_chat = |jid: &str, title: &str| backend::LiveChat {
        jid: jid.to_owned(),
        kind: backend::LiveChatKind::Dm,
        title: title.to_owned(),
        preview: String::new(),
        preview_sender: None,
        timestamp: BASE_TS,
        unread: 0,
        unread_reported: false,
        pinned: false,
        archived: false,
        locked: false,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
        ephemeral_secs: 0,
    };
    let self_chat = to_chat(&live_chat(own_jid, "+10000000000"));
    app.session.live.as_mut().unwrap().jids.insert(jid_id(own_jid), own_jid.to_owned());
    assert_eq!(app.display_chat_title(&self_chat), "Rifan (You)", "the self chat's dock title");
    let other = to_chat(&live_chat(CHAT_JID, "Sender"));
    app.session.live.as_mut().unwrap().jids.insert(jid_id(CHAT_JID), CHAT_JID.to_owned());
    assert_eq!(app.display_chat_title(&other), "Sender", "another chat keeps its stored title");
}

/// View-once video bytes land in memory (never a
/// file), the player starts from them and presents a real
/// decoded frame of the actual video. This is the fake
/// session's flow: a real linked session never serves
/// view-once bytes at all (see the refusal test below),
/// so the player-from-bytes path is exercised where it
/// remains reachable.
#[test]
pub(super) fn view_once_video_bytes_start_a_real_player() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::MessageUpsert(video_message("vid-vo", BASE_TS, true, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-vo");

    app.ensure_video_fetch(mid, true);
    match cmd_rx.try_recv() {
        Ok(BackendCommand::FetchVideo { view_once, .. }) => {
            assert!(view_once, "a view-once video fetches into memory only");
        }
        other => panic!("expected a FetchVideo command, got {other:?}"),
    }
    tx.send(BackendEvent::VideoBytes {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "vid-vo".to_owned(),
        bytes: include_bytes!("../../testdata/tiny.mp4").to_vec(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.media.video_bytes.contains_key(&mid), "the bytes are held in memory");
    assert!(!app.media.video_files.contains_key(&mid), "never as a file");
    assert_eq!(app.video_play_route(mid), crate::media::VideoPlayRoute::Ready);

    app.start_video_player(mid, 1);
    let player = app.media.video_player.as_ref().expect("the player started");
    assert_eq!(player.key, mid);
    // Pump the app-side handle until the worker presents the
    // first real frame.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let presented = {
            let player = app.media.video_player.as_mut().unwrap();
            player.pump();
            player.current.is_some()
        };
        if presented {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the first frame never arrived");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let player = app.media.video_player.as_ref().unwrap();
    let frame = player.current.as_ref().unwrap();
    assert_eq!((frame.width, frame.height), (128, 96));
    assert_eq!(frame.pts, 0.0);
}

/// In a real linked session a view-once video is never
/// fetched: WhatsApp does not serve view-once content to
/// linked devices, so neither the video fetch nor the
/// poster fetch dispatches a command, and the bubble
/// stays the unavailable placeholder.
#[test]
pub(super) fn view_once_video_fetch_is_refused_in_a_real_session() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-vo", BASE_TS, true, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "vid-vo");

    app.ensure_video_fetch(mid, true);
    assert!(
        cmd_rx.try_recv().is_err(),
        "no FetchVideo command may leave for view-once content in a real session"
    );
    app.ensure_poster_fetch(mid);
    assert!(
        cmd_rx.try_recv().is_err(),
        "no FetchVideoPoster command may leave for view-once content in a real session"
    );
}

/// Closing the
/// viewer on a view-once video whose real content was never
/// presented does NOT spend the view. The reference and the
/// thumbnail survive, in the session and in the archive.
#[test]
pub(super) fn view_once_video_close_without_presentation_keeps_the_view() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-vo", BASE_TS, true, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.sync_conversation();
    let mid = message_id(CHAT_JID, "vid-vo");
    app.media.viewing_photo = Some(mid);

    app.close_photo_viewer(mid, true);
    assert!(!app.media.opened_view_once.contains(&mid), "an unpresented video has not been viewed");
    assert!(app.shell.notice.is_some(), "the kept view is said out loud");
    assert_eq!(app.notice_str(), Some(crate::i18n::t("video.view_once_not_loaded").as_str()));
    let session = app.session.live.as_ref().unwrap();
    assert!(session.video_refs.contains_key(&mid), "the reference survives for a retry");
    assert!(session.video_thumbs.contains_key(&mid), "the thumbnail survives too");
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = &stored.iter().find(|(m, _)| m.id == "vid-vo").unwrap().0;
    assert!(row.video_ref.is_some(), "the archived reference survives");
    assert!(row.video_thumbnail.is_some(), "the archived thumbnail survives");
}

/// Once the video's real content
/// was presented in the viewer, closing spends the view
/// completely: the opened state persists, the in-memory
/// bytes are dropped, and the reference and thumbnail are
/// removed from the session and the archive.
#[test]
pub(super) fn view_once_video_close_after_presentation_spends_the_view() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    make_real(&mut app);
    tx.send(BackendEvent::MessageUpsert(video_message("vid-vo", BASE_TS, true, true))).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    app.sync_conversation();
    let mid = message_id(CHAT_JID, "vid-vo");
    app.media.video_bytes.insert(mid, vec![1, 2, 3]);
    // The viewer presented the video's real thumbnail during
    // this viewing.
    app.media.video_presented = Some(mid);
    app.media.viewing_photo = Some(mid);

    app.close_photo_viewer(mid, true);
    assert!(app.media.opened_view_once.contains(&mid), "the view is spent");
    assert!(!app.media.video_bytes.contains_key(&mid), "the in-memory bytes are dropped");
    assert!(app.media.video_presented.is_none(), "the presentation record clears");
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.video_refs.contains_key(&mid), "the session reference is dropped");
    assert!(!session.video_thumbs.contains_key(&mid), "the session thumbnail is dropped");
    let stored = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let (row, flags) = stored.iter().find(|(m, _)| m.id == "vid-vo").unwrap();
    assert_ne!(flags & store::FLAG_VIEW_ONCE_OPENED, 0, "the spend persists");
    assert!(row.video_ref.is_none(), "the archived reference is dropped");
    assert!(row.video_thumbnail.is_none(), "the archived thumbnail is dropped");
}

/// Without a live session there is nothing to
/// play: the route is the honest test-mode answer and no
/// fetch is ever sent.
#[test]
pub(super) fn video_route_without_a_session_is_demo_unavailable() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.session.live = None;
    app.session.live_mode = false;
    assert_eq!(app.video_play_route(42), crate::media::VideoPlayRoute::DemoUnavailable);
    app.ensure_video_fetch(42, false);
    assert!(cmd_rx.try_recv().is_err(), "no fetch leaves a sessionless app");
    assert!(!app.media.video_fetch.contains_key(&42));
}

/// Privacy finding C6: backend error text is largely library
/// Display output and can embed server-supplied strings,
/// phone numbers, and secret shapes. The surfaces that
/// display it (the notice banner, the pre-link status line)
/// must receive the scrubbed form.
#[test]
pub(super) fn backend_error_text_is_scrubbed_before_display() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // Pre-link, so the status line takes the message too.
    app.session.live.as_mut().unwrap().status = LinkStatus::Starting;
    tx.send(BackendEvent::Error {
        message: "server refused the call from +62 812-3456-7890, token=zzz999888".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let notice = app.notice_str().expect("the error surfaces as a notice");
    assert!(!notice.contains("812-3456"), "phone leaked into the notice: {notice}");
    assert!(!notice.contains("zzz999888"), "secret leaked into the notice: {notice}");
    let status = app.session.live.as_ref().unwrap().status.label();
    assert!(!status.contains("812-3456"), "phone leaked into the status line: {status}");
    assert!(!status.contains("zzz999888"), "secret leaked into the status line: {status}");
}

/// The other half of C6: a plain error string with no secret
/// or phone shapes (the shape of the app's own authored
/// errors) reaches the notice banner byte-identical.
#[test]
pub(super) fn plain_backend_error_text_is_displayed_unchanged() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::Error { message: "The group settings could not be changed.".to_owned() })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.notice_str(), Some("The group settings could not be changed."));
}

/// The removal-refresh path (delete-for-me, clear, expiry)
/// recomputes the preview from the mirror: falling back to
/// a view-once message must yield its placeholder, not the
/// caption its mirror body still carries for the viewer,
/// and the refreshed preview is written through to the
/// archive row.
#[test]
pub(super) fn preview_falls_back_to_the_view_once_placeholder() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let chat_id = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(view_once_photo("vo-1", "a secret caption", BASE_TS)))
        .unwrap();
    tx.send(incoming("m2", BASE_TS + 10)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview,
        "message m2",
        "the newer text message previews as itself"
    );
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "m2".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, core::model::VIEW_ONCE_PREVIEW, "the fallback is the placeholder");
    let session = app.session.live.as_ref().unwrap();
    let stored = session.store.as_ref().unwrap().chats().unwrap();
    assert_eq!(
        stored.iter().find(|c| c.jid == CHAT_JID).unwrap().preview,
        core::model::VIEW_ONCE_PREVIEW,
        "and the archive row follows"
    );
}

/// The audit's freeze scenario, shrunk: a 600-message history
/// burst must spread over several frames (never all in the
/// first), lose nothing, and keep arrival order. Completeness
/// lives in the archive: the batch flush writes every row
/// through before the retention trim runs, so the mirror and
/// the rendered conversation hold the retained window (the
/// newest rows, ) while the archive holds all.
#[test]
pub(super) fn burst_drains_over_multiple_frames_in_order() {
    const TOTAL: i64 = 600;
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    for i in 0..TOTAL {
        tx.send(incoming(&format!("m{i}"), BASE_TS + i)).unwrap();
    }

    app.poll_backend(&ctx);
    let after_first = stored_messages(&app).len();
    assert!(
        after_first <= MAX_EVENTS_PER_FRAME,
        "one frame must stay within its budget, applied {after_first}"
    );
    assert!(after_first < TOTAL as usize, "the burst must not land in a single frame");
    assert!(ctx.has_requested_repaint(), "the remainder schedules its next frame");

    drain_all(&mut app, &ctx);
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert_eq!(archived.len(), TOTAL as usize, "no event was dropped");
    assert_eq!(archived.first().unwrap().0.body, "message m0");
    assert_eq!(archived.last().unwrap().0.body, format!("message m{}", TOTAL - 1));
    let stored = stored_messages(&app);
    assert_eq!(stored.len(), MIRROR_RETENTION_BACKGROUND, "the mirror holds its window");
    assert!(stored.windows(2).all(|w| w[0].0 < w[1].0), "messages end up sorted by timestamp");
    assert_eq!(
        stored.first().unwrap().1.body,
        format!("message m{}", TOTAL as usize - MIRROR_RETENTION_BACKGROUND),
        "the window starts at the oldest retained message"
    );
    assert_eq!(stored.last().unwrap().1.body, format!("message m{}", TOTAL - 1));
    let chat = app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap();
    assert_eq!(chat.unread, u32::try_from(TOTAL).unwrap(), "every upsert counted once");
    assert_eq!(
        app.conversation.conversation.len(),
        MIRROR_RETENTION_BACKGROUND,
        "the open conversation is rebuilt from the window"
    );
}

/// The flag word the archive holds for one message of
/// this module's chat, read straight from the store.
fn archived_flags(app: &App, protocol_id: &str) -> i64 {
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    store
        .messages(CHAT_JID)
        .unwrap()
        .into_iter()
        .find(|(m, _)| m.id == protocol_id)
        .expect("the message reached the archive")
        .1
}

/// A message filed in a batch burst and drained
/// by the same flush's retention trim must keep its star
/// and pin in the archive. The trim removes the drained
/// rows' flag-map entries before the flush's write step
/// resolves flags, so the write must resolve from the
/// trim's snapshot, not the emptied map. The batch is
/// applied directly so the construction is exact: one
/// batch, one flush, the trim inside it.
#[test]
pub(super) fn burst_trimmed_in_the_same_flush_keeps_star_and_pin_flags() {
    const TOTAL: i64 = 300;
    let (mut app, _tx, ctx, _cmd_rx) = live_app();
    app.session.event_batch.active = true;
    for i in 0..TOTAL {
        let mut msg = LiveMessage::text(
            format!("m{i}"),
            CHAT_JID,
            Some("Sender".to_owned()),
            format!("message m{i}"),
            BASE_TS + i,
            false,
        );
        // The drained prefix of the flush (the oldest rows,
        // m0..m49 with a 250 window over 300 filed): one
        // starred, one pinned, one both, one at the drain
        // boundary. m50 is the first retained row and m299
        // sits deep inside the window: both are controls the
        // flag map always covered.
        if i == 0 || i == 2 || i == 49 || i == 50 || i == 299 {
            msg.starred = true;
        }
        if i == 1 || i == 2 {
            msg.pinned = true;
        }
        app.apply_event(&ctx, BackendEvent::MessageUpsert(msg));
    }
    // A star that lands inside the same batch, for a
    // message filed unstarred into the drained prefix: the
    // flag write-through finds no archive row yet, so the
    // flush's write is the only landing, and it must carry
    // the star the map held at drain time.
    app.apply_event(
        &ctx,
        BackendEvent::StarChanged {
            chat_jid: CHAT_JID.to_owned(),
            message_id: "m3".to_owned(),
            starred: true,
        },
    );
    for _ in 0..64 {
        if !app.session.event_batch.active && !app.session.event_batch.flush_pending {
            break;
        }
        app.finish_event_batch();
    }
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert_eq!(archived.len(), TOTAL as usize, "the archive holds the whole burst");
    assert_eq!(
        stored_messages(&app).len(),
        MIRROR_RETENTION_BACKGROUND,
        "the flush's trim really drained the prefix in the same flush"
    );
    assert_eq!(archived_flags(&app, "m0"), store::FLAG_STARRED, "starred at filing, drained");
    assert_eq!(archived_flags(&app, "m1"), store::FLAG_PINNED_MESSAGE, "pinned at filing, drained");
    assert_eq!(
        archived_flags(&app, "m2"),
        store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
        "starred and pinned at filing, drained"
    );
    assert_eq!(
        archived_flags(&app, "m3"),
        store::FLAG_STARRED,
        "starred inside the batch, drained"
    );
    assert_eq!(archived_flags(&app, "m49"), store::FLAG_STARRED, "starred at the drain boundary");
    assert_eq!(
        archived_flags(&app, "m50"),
        store::FLAG_STARRED,
        "the first retained row keeps its star"
    );
    assert_eq!(
        archived_flags(&app, "m299"),
        store::FLAG_STARRED,
        "the in-window control keeps its star"
    );
    assert_eq!(archived_flags(&app, "m4"), 0, "an unflagged drained row stays unflagged");
}

/// The same message queued twice in one
/// batch (an overlapping history page, a receipt-driven
/// re-upsert) must keep its flags even when the flush's
/// trim drained it. The trim snapshot is consumed by the
/// first copy's flag resolution; the winning second copy
/// must share that resolution, not fall through to the
/// emptied flag map and store 0 over it. Same
/// construction as the H-1 test, with the drained prefix's
/// flagged message filed a second time late in the batch.
#[test]
pub(super) fn burst_trimmed_message_queued_twice_keeps_its_flags() {
    const TOTAL: i64 = 300;
    let (mut app, _tx, ctx, _cmd_rx) = live_app();
    app.session.event_batch.active = true;
    let flagged = |id: &str, ts: i64| {
        let mut msg = LiveMessage::text(
            id.to_owned(),
            CHAT_JID,
            Some("Sender".to_owned()),
            format!("message {id}"),
            ts,
            false,
        );
        msg.starred = true;
        msg.pinned = true;
        msg
    };
    for i in 0..TOTAL {
        if i == 0 {
            app.apply_event(&ctx, BackendEvent::MessageUpsert(flagged("m0", BASE_TS)));
        } else {
            app.apply_event(
                &ctx,
                BackendEvent::MessageUpsert(LiveMessage::text(
                    format!("m{i}"),
                    CHAT_JID,
                    Some("Sender".to_owned()),
                    format!("message m{i}"),
                    BASE_TS + i,
                    false,
                )),
            );
        }
    }
    // The duplicate filing of the drained message, as an
    // overlapping page or a re-upsert in the same burst
    // delivers it: a second queued copy of m0.
    app.apply_event(&ctx, BackendEvent::MessageUpsert(flagged("m0", BASE_TS)));
    for _ in 0..64 {
        if !app.session.event_batch.active && !app.session.event_batch.flush_pending {
            break;
        }
        app.finish_event_batch();
    }
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert_eq!(archived.len(), TOTAL as usize, "the archive holds the whole burst");
    assert_eq!(
        stored_messages(&app).len(),
        MIRROR_RETENTION_BACKGROUND,
        "the flush's trim really drained the prefix in the same flush"
    );
    assert_eq!(
        archived_flags(&app, "m0"),
        store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
        "the duplicated drained message keeps its star and pin"
    );
}

/// A server flag report for a
/// message the session no longer mirrors (its flag-map
/// entry went with the retention trim; the archive row is
/// the only record of its word) must change the one bit in
/// the stored word, not rewrite the word from the session's
/// empty view. The post-trim state is constructed directly:
/// the archive carries STARRED | PINNED and the flag map
/// holds no entry, exactly what the trim leaves behind.
#[test]
pub(super) fn server_flag_report_on_an_unmirrored_message_keeps_its_other_bits() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let mid = message_id(CHAT_JID, "s1");
    let mut msg = LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "star and pin me",
        BASE_TS,
        false,
    );
    msg.starred = true;
    msg.pinned = true;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_flags(&app, "s1"),
        store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
        "the archive holds both bits before the report"
    );
    app.session.live.as_mut().unwrap().flags.remove(&mid);

    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_flags(&app, "s1"),
        store::FLAG_PINNED_MESSAGE,
        "the unstar clears its own bit and keeps the pin"
    );

    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_flags(&app, "s1"),
        store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
        "the star sets its own bit and keeps the pin"
    );
}

/// A delete-for-everyone on a starred message
/// in a chat that is not open must rebuild the Starred
/// panel's memoized view. The revoke moves no input the
/// old key folded (the starred set, the roster generation,
/// titles, the open conversation); it only adds
/// FLAG_DELETED to the row's flag word, so the word itself
/// rides the key now.
#[test]
pub(super) fn starred_panel_rebuilds_when_a_background_star_is_revoked() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // The chat is never the open one in this test: its
    // panel rows come from the archive, the surface the
    // memo caches.
    app.chatlist.selected_chat = 0;
    let mid = message_id(CHAT_JID, "s1");
    let mut msg = LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "a secret worth revoking",
        BASE_TS,
        false,
    );
    msg.starred = true;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    let entry = {
        let memo = app.starred_view();
        memo.entries
            .iter()
            .find(|(_, _, m)| m.id == mid)
            .map(|(_, _, m)| (m.body.clone(), m.deleted))
    };
    assert_eq!(
        entry,
        Some(("a secret worth revoking".to_owned(), false)),
        "the panel first shows the starred body, not yet deleted"
    );

    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let entry = {
        let memo = app.starred_view();
        memo.entries
            .iter()
            .find(|(_, _, m)| m.id == mid)
            .map(|(_, _, m)| (m.body.clone(), m.deleted))
    };
    assert_eq!(
        entry.map(|(_, deleted)| deleted),
        Some(true),
        "after the revoke the panel renders the row deleted, not its body"
    );
}

/// Files one starred message into a background chat, then
/// puts it in the seed-window state: the archive
/// holds the row with its star, but the mirror no longer
/// retains it and the session flag map holds no entry for
/// it, exactly what the staged seed leaves for a starred
/// message older than the newest 250 of its chat and what
/// the trim leaves behind as the mirror slides. Returns
/// the message's app id.
pub(super) fn seed_unmirrored_star(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) -> u64 {
    let mid = message_id(CHAT_JID, "s1");
    let mut msg = LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "an old star outside the window",
        BASE_TS,
        false,
    );
    msg.starred = true;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(app, ctx);
    assert_eq!(
        archived_flags(app, "s1"),
        store::FLAG_STARRED,
        "the archive holds the star before the surgery"
    );
    let chat_id = jid_id(CHAT_JID);
    let session = app.session.live.as_mut().unwrap();
    session.flags.remove(&mid);
    if let Some(msgs) = session.messages.get_mut(&chat_id) {
        msgs.retain(|(_, m)| m.id != mid);
    }
    assert!(
        !session.flags.contains_key(&mid)
            && session
                .messages
                .get(&chat_id)
                .is_none_or(|msgs| msgs.iter().all(|(_, m)| m.id != mid)),
        "the message now stands entry-less and unmirrored"
    );
    mid
}

/// An unstar from another
/// device for a starred message outside the seed window.
/// The flag write-through clears the star in the archive,
/// but the session flag map ends byte-identical (the entry
/// is created at zero, cleared, and removed again), so
/// before the fix no input the Starred panel's memo folds
/// moved and the panel kept showing the star for the rest
/// of the session.
#[test]
pub(super) fn starred_panel_rebuilds_when_an_unmirrored_star_is_unstarred() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    let mid = seed_unmirrored_star(&mut app, &tx, &ctx);
    let key_before = app.starred_key();
    {
        let memo = app.starred_view();
        assert!(
            memo.entries.iter().any(|(_, _, m)| m.id == mid),
            "the panel first shows the archived star"
        );
    }

    tx.send(BackendEvent::StarChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        starred: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(archived_flags(&app, "s1"), 0, "the unstar landed in the archive");
    assert_ne!(app.starred_key(), key_before, "the memo key moved on the unstar");
    let memo = app.starred_view();
    assert!(
        memo.entries.iter().all(|(_, _, m)| m.id != mid),
        "the rebuilt panel no longer shows the unstarred message"
    );
}

/// Unstarring from the Starred panel reaches a star the
/// loaded conversation never saw: the panel lists stars
/// the archive holds, so the row's message is not in
/// memory, and before the fix the unstar returned
/// silently and the row stayed put. The seed strips the
/// protocol identity too (the mirror inserted it when
/// the star first arrived), so the toggle must recover
/// it from the archive: the StarMessage it sends has to
/// carry the archived chat JID, the protocol ID, and
/// `star: false`, or the unstar would clear only the
/// local flag while WhatsApp kept the star.
#[test]
pub(super) fn starred_panel_unstar_removes_an_unmirrored_star() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    let mid = seed_unmirrored_star(&mut app, &tx, &ctx);
    let chat_id = jid_id(CHAT_JID);
    // The seed's drain auto-selected the chat and synced
    // its conversation from the mirror, so the working
    // copies still hold the row: reset them too, the same
    // stranded-state surgery the archive-pass test uses,
    // so the row resolves only from the archive.
    app.chatlist.selected_chat = 0;
    app.conversation.conversation.clear();
    if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
        chat.messages.retain(|m| m.id != mid);
    }
    app.session.protocol_ids.remove(&mid);
    app.session.live.as_mut().unwrap().jids.remove(&chat_id);
    assert!(
        !app.session.protocol_ids.contains_key(&mid)
            && !app.session.live.as_ref().unwrap().jids.contains_key(&chat_id),
        "the star now stands with no protocol identity to send with"
    );
    {
        let memo = app.starred_view();
        assert!(
            memo.entries.iter().any(|(_, _, m)| m.id == mid),
            "the panel first shows the archived star"
        );
    }
    app.media_hub_toggle_star(chat_id, mid);
    let sent: Vec<BackendCommand> = std::iter::from_fn(|| cmd_rx.try_recv().ok()).collect();
    let star = sent.iter().find_map(|c| match c {
        BackendCommand::StarMessage { chat_jid, message_id, star, .. } => {
            Some((chat_jid.clone(), message_id.clone(), *star))
        }
        _ => None,
    });
    assert_eq!(
        star,
        Some((CHAT_JID.to_owned(), "s1".to_owned(), false)),
        "the unstar reaches WhatsApp with the archived identity: {sent:?}"
    );
    assert_eq!(archived_flags(&app, "s1"), 0, "the unstar cleared the stored star");
    let memo = app.starred_view();
    assert!(
        memo.entries.iter().all(|(_, _, m)| m.id != mid),
        "the rebuilt panel no longer shows the unstarred message"
    );
}

/// A delete-for-me on another
/// device for a starred message outside the seed window.
/// The adoption deletes the archive row, and the forgotten
/// message's only flag-map contact is a no-op remove, so
/// before the fix the memo kept displaying a message the
/// user removed from their account on every device, body
/// included, for the rest of the session.
#[test]
pub(super) fn starred_panel_rebuilds_when_an_unmirrored_star_is_deleted_for_me() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    let mid = seed_unmirrored_star(&mut app, &tx, &ctx);
    let key_before = app.starred_key();
    {
        let memo = app.starred_view();
        assert!(
            memo.entries.iter().any(|(_, _, m)| m.id == mid),
            "the panel first shows the archived star"
        );
    }

    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "s1".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert!(archived.is_empty(), "the delete removed the archive row");
    assert_ne!(app.starred_key(), key_before, "the memo key moved on the delete");
    let memo = app.starred_view();
    assert!(
        memo.entries.iter().all(|(_, _, m)| m.id != mid),
        "the rebuilt panel no longer shows the deleted message"
    );
}

/// A starred disappearing message outside the
/// seed window, past its timer. Neither expiry mechanism
/// can reach it (the index path verifies against the
/// mirror and drops the pair; the reconciliation scan reads
/// the mirror only), so before the fix the archive row, and
/// with it the panel row and the search hit, lived forever.
/// The archive-side pass on the reconciliation cadence
/// deletes the row by its own stamp.
#[test]
pub(super) fn stranded_expired_star_is_deleted_by_the_archive_pass() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    let mid = message_id(CHAT_JID, "s1");
    let mut msg = LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "stranded timed secret",
        BASE_TS,
        false,
    );
    msg.starred = true;
    msg.expires_at = BASE_TS + 100;
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    // The seed-window surgery, as in seed_unmirrored_star:
    // the archive holds the row, the mirror and the flag
    // map hold nothing for it. The drain auto-selected the
    // chat and synced its conversation from the mirror, so
    // the selection and the working copy are reset too:
    // the stranded state the seed leaves is a chat nobody
    // opened, whose row no working copy holds either.
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_mut().unwrap();
        session.flags.remove(&mid);
        if let Some(msgs) = session.messages.get_mut(&chat_id) {
            msgs.retain(|(_, m)| m.id != mid);
        }
    }
    app.chatlist.selected_chat = 0;
    app.conversation.conversation.clear();
    assert_eq!(archived_flags(&app, "s1"), store::FLAG_STARRED);
    {
        let memo = app.starred_view();
        assert!(
            memo.entries.iter().any(|(_, _, m)| m.id == mid),
            "the panel first shows the archived star"
        );
    }
    let key_before = app.starred_key();

    app.expire_disappearing_messages(u64::try_from(BASE_TS + 200).unwrap());

    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    assert!(
        store.messages(CHAT_JID).unwrap().is_empty(),
        "the archive pass deleted the stranded expired row"
    );
    assert!(
        store.search_messages("stranded timed secret", 10).unwrap().is_empty(),
        "search no longer finds the expired body"
    );
    assert_ne!(app.starred_key(), key_before, "the memo key moved on the pass");
    let memo = app.starred_view();
    assert!(
        memo.entries.iter().all(|(_, _, m)| m.id != mid),
        "the rebuilt panel no longer shows the expired message"
    );
}

/// Global search completeness: the store page is
/// newest-first across every chat, and the app drops the
/// hits of locked chats (and of chats the roster does not
/// hold). A locked chat owning the newest matches must
/// not starve the page: the search widens its fetch until
/// the cap of valid hits is filled or the store runs out.
#[test]
fn global_search_pages_past_locked_hits() {
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    const LOCKED_JID: &str = "6281111111111@s.whatsapp.net";
    const OPEN_JID: &str = "6282222222222@s.whatsapp.net";
    let locked_id = jid_id(LOCKED_JID);
    let open_id = jid_id(OPEN_JID);
    let mut locked_chat = core::model::demo_announcement_chat();
    locked_chat.id = locked_id;
    locked_chat.locked = true;
    locked_chat.title = "Locked".to_owned();
    let mut open_chat = core::model::demo_announcement_chat();
    open_chat.id = open_id;
    open_chat.title = "Open".to_owned();
    app.chatlist.chats = vec![locked_chat, open_chat];
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        let mut batch: Vec<(LiveMessage, i64)> = Vec::new();
        for i in 0..150i64 {
            batch.push((
                LiveMessage::text(
                    format!("lock{i}"),
                    LOCKED_JID,
                    Some("Sender".to_owned()),
                    "zebra in the locked chat",
                    BASE_TS + 10_000 + i,
                    false,
                ),
                0,
            ));
        }
        for i in 0..3i64 {
            batch.push((
                LiveMessage::text(
                    format!("open{i}"),
                    OPEN_JID,
                    Some("Sender".to_owned()),
                    "zebra in the open chat",
                    BASE_TS + i,
                    false,
                ),
                0,
            ));
        }
        store.upsert_messages(&batch).unwrap();
    }
    app.chatlist.search = "zebra".to_owned();
    app.refresh_global_search();
    assert_eq!(
        app.panels.global_search.hits.len(),
        3,
        "the open chat's hits survive a locked chat owning the newest matches"
    );
    assert!(
        app.panels.global_search.hits.iter().all(|h| h.chat_id == open_id),
        "no locked hit is shown"
    );
    assert!(!app.panels.global_search.capped, "the store was exhausted, not capped");
}

/// A kept disappearing message the backend
/// redelivers while the session flag map holds no entry
/// for it (beyond the seed window, or trimmed) keeps its
/// archive row through the expiry pass: the placement
/// folds the archive's stored keep bit into the flag
/// word, so the mirror copy reads kept and never enters
/// the expiry work set whose key deletion has no keep
/// guard of its own.
#[test]
pub(super) fn a_reupserted_kept_message_is_not_expired_out_of_the_archive() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let mut kept = LiveMessage::text("k1", CHAT_JID, None, "kept secret", BASE_TS, false);
    kept.expires_at = BASE_TS + 100;
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.upsert_message(&kept, store::FLAG_KEPT).unwrap();
    }
    tx.send(BackendEvent::MessageUpsert(kept)).unwrap();
    drain_all(&mut app, &ctx);
    app.expire_disappearing_messages(u64::try_from(BASE_TS + 200).unwrap());
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    assert!(rows.iter().any(|(m, _)| m.id == "k1"), "the kept row survives the expiry pass");
}

/// A receipt advances the mirror row and
/// the archive, and the chat row's preview ticks must
/// follow: the row paints preview_delivery alone and
/// no paired upsert ever resyncs it.
#[test]
fn a_receipt_advances_the_chat_rows_preview_ticks() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    let mut mine = LiveMessage::text("proto-tick", CHAT_JID, None, "hello", BASE_TS, true);
    mine.delivery = Some(backend::DeliveryState::Sent);
    tx.send(BackendEvent::MessageUpsert(mine)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview_delivery, Some(core::model::Delivery::Sent), "control");
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["proto-tick".to_owned()],
        kind: backend::ReceiptKind::Read,
        at: BASE_TS + 30,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(
        chat.preview_delivery,
        Some(core::model::Delivery::Read),
        "the row's ticks follow the receipt"
    );
}

/// The receipt leg
/// dies when the preview was recomputed from the
/// archive (which removes the preview-source memo) and
/// the mirror is later refilled by paging (which does
/// not restore the memo): the receipt advances the
/// mirror row but the chat row's ticks stay at Sent.
/// Fixtures as in
/// a_receipt_advances_the_chat_rows_preview_ticks, with
/// the archive seeded directly in the shape.
#[test]
fn a_receipt_after_an_archive_refresh_and_a_paging_refill_advances_the_preview_ticks() {
    // A JID of this test's own: the harness archive file
    // is shared across the suite's runs in one process,
    // and a sibling receipt test archives a same-named
    // row for the shared chat already read.
    const TICK_JID: &str = "555@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(TICK_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(TICK_JID);
    // Seed the archive directly: an older incoming row
    // and the newest own row, neither of them mirrored.
    let older =
        LiveMessage::text("proto-old", TICK_JID, Some("Sender".to_owned()), "old", BASE_TS, false);
    let mut newest = LiveMessage::text("proto-tick", TICK_JID, None, "hello", BASE_TS + 60, true);
    newest.delivery = Some(backend::DeliveryState::Sent);
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.upsert_message(&older, 0).unwrap();
        store.upsert_message(&newest, 0).unwrap();
    }
    // The scenario is a chat whose rows live beyond
    // the mirror: stage that state directly (the
    // harness fixture may hold rows of its own for the
    // chat, which would take the mirror branch instead).
    if let Some(session) = app.session.live.as_mut() {
        session.messages.remove(&chat_id);
    }
    // Delete-for-me on the unmirrored older row: the
    // preview is recomputed from the archive, and the
    // refresh removes the preview-source memo.
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: TICK_JID.to_owned(),
        message_id: "proto-old".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
        assert_eq!(chat.preview, "hello", "control: the refresh rebuilt the preview");
        assert!(chat.preview_mine, "control: the preview is the own row");
        assert_eq!(
            chat.preview_delivery,
            Some(core::model::Delivery::Sent),
            "control: the row carries the archived row's ticks"
        );
    }
    assert!(
        !app.chatlist.preview_sources.contains_key(&chat_id),
        "control: the archive refresh removed the memo"
    );
    // Page the archive back into the mirror; the refill
    // restores the row but not the memo.
    assert_eq!(app.load_older_from_store(chat_id), 1, "the refill pages one row");
    {
        let session = app.session.live.as_ref().unwrap();
        let rows = session.messages.get(&chat_id).expect("the mirror holds rows again");
        assert!(
            rows.iter().any(|(_, m)| m.id == message_id(TICK_JID, "proto-tick")),
            "the refill landed the proto-tick row"
        );
    }
    assert!(
        !app.chatlist.preview_sources.contains_key(&chat_id),
        "the refill does not restore the memo"
    );
    tx.send(BackendEvent::Receipt {
        chat_jid: TICK_JID.to_owned(),
        message_ids: vec!["proto-tick".to_owned()],
        kind: backend::ReceiptKind::Read,
        at: BASE_TS + 90,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        let row = session.messages[&chat_id]
            .iter()
            .find(|(_, m)| m.id == message_id(TICK_JID, "proto-tick"))
            .expect("the mirror row exists");
        assert_eq!(
            row.1.delivery,
            Some(Delivery::Read),
            "control: the receipt applied to the mirror row"
        );
    }
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(
        chat.preview_delivery,
        Some(core::model::Delivery::Read),
        "the row's ticks follow the receipt"
    );
}

/// The mirror removal refresh writes the
/// preview in the one-line form every other writer
/// keeps: a multi-line survivor is flattened, in the
/// row and in its archived copy.
#[test]
fn a_removal_refresh_flattens_a_multiline_survivors_preview() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "survivor",
        CHAT_JID,
        None,
        "line one\nline two",
        BASE_TS,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "newest",
        CHAT_JID,
        None,
        "newest",
        BASE_TS + 60,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    assert_eq!(app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview, "newest");
    tx.send(BackendEvent::MessageDeletedForMe {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "newest".to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap();
    assert_eq!(chat.preview, "line one line two", "the row's preview is flattened");
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let archived = store.chats().unwrap();
    let row = archived.iter().find(|c| c.jid == CHAT_JID).expect("the chat is archived");
    assert_eq!(row.preview, "line one line two", "the archived preview is flattened");
}

/// A server pin report for the unmirrored
/// kept message creates a PARTIAL session flag entry
/// (the pin bit only, no keep bit), and the
/// entry-absence gate then skipped the keep fold on
/// the message's re-upsert. The fold now keys on the
/// resolved word lacking the keep bit, so the row
/// still survives the expiry pass.
#[test]
pub(super) fn a_flag_report_for_an_unmirrored_kept_message_keeps_it_through_reupsert_and_expiry() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let mut kept = LiveMessage::text("k1", CHAT_JID, None, "kept secret", BASE_TS, false);
    kept.expires_at = BASE_TS + 100;
    {
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        store.upsert_message(&kept, store::FLAG_KEPT).unwrap();
    }
    tx.send(BackendEvent::MessagePinChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "k1".to_owned(),
        pinned: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "k1");
    assert_eq!(
        app.session.live.as_ref().unwrap().flags.get(&mid).copied(),
        Some(store::FLAG_PINNED_MESSAGE),
        "the pin report left a partial entry without the keep bit"
    );
    assert_eq!(archived_flags(&app, "k1"), store::FLAG_KEPT | store::FLAG_PINNED_MESSAGE);
    tx.send(BackendEvent::MessageUpsert(kept)).unwrap();
    drain_all(&mut app, &ctx);
    app.expire_disappearing_messages(u64::try_from(BASE_TS + 200).unwrap());
    let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
    let rows = store.messages(CHAT_JID).unwrap();
    assert!(rows.iter().any(|(m, _)| m.id == "k1"), "the kept row survives the expiry pass");
}

/// Seeds a saved download and a cached playback file for
/// one message in the real data dir, under the stem the
/// removal helpers match. Leftover from an earlier run goes first.
pub(super) fn seed_media_files(chat_jid: &str, message_id: &str) -> (PathBuf, PathBuf) {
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

/// The archive expiry pass deletes the
/// row of an expired message outside the mirror window;
/// the row's saved download and cached playback file go
/// with it (privacy audit A3), as they do on the mirror
/// path. Before the fix the pass returned only a count,
/// so neither call site could name the rows whose files
/// had to go, and the plaintext files stayed for the
/// life of the install. A kept row past its timer and
/// an unexpired row keep their rows and their files.
#[test]
pub(super) fn archive_pass_removes_the_expired_rows_media_files() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    for (pid, expires) in [("dl1", BASE_TS + 100), ("dl2", BASE_TS + 100), ("dl3", 4_000_000_000)] {
        let mut msg = LiveMessage::text(
            pid,
            CHAT_JID,
            Some("Sender".to_owned()),
            format!("timed {pid}"),
            BASE_TS,
            false,
        );
        msg.expires_at = expires;
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    }
    drain_all(&mut app, &ctx);
    // The keep lands on dl2's archive row, the way a
    // keep-in-chat toggle lands it.
    {
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        assert!(store.update_message_flag(CHAT_JID, "dl2", store::FLAG_KEPT, true).unwrap());
    }
    // The seed-window surgery, as in
    // seed_unmirrored_star: the archive holds the rows,
    // the mirror and the flag map hold nothing for them.
    let chat_id = jid_id(CHAT_JID);
    let mids: Vec<u64> =
        ["dl1", "dl2", "dl3"].iter().map(|pid| message_id(CHAT_JID, pid)).collect();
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
    let (dl1_download, dl1_cache) = seed_media_files(CHAT_JID, "dl1");
    let (dl2_download, dl2_cache) = seed_media_files(CHAT_JID, "dl2");
    let (dl3_download, dl3_cache) = seed_media_files(CHAT_JID, "dl3");

    app.expire_disappearing_messages(u64::try_from(BASE_TS + 200).unwrap());

    assert!(!dl1_download.exists(), "the expired row's saved download is removed");
    assert!(!dl1_cache.exists(), "the expired row's cached playback file is removed");
    assert!(dl2_download.exists() && dl2_cache.exists(), "the kept row's files survive");
    assert!(dl3_download.exists() && dl3_cache.exists(), "the unexpired row's files survive");
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let ids: Vec<&str> = archived.iter().map(|(m, _)| m.id.as_str()).collect();
    assert_eq!(ids, ["dl2", "dl3"], "only the expired unkept row left the archive");
    // Leave no seeded files behind for other tests.
    backend::remove_download_for_message(&backend::data_dir(), CHAT_JID, "dl2");
    backend::remove_download_for_message(&backend::data_dir(), CHAT_JID, "dl3");
}

/// A settled revoke takes the message's
/// saved download and cached playback file with it
/// (privacy audit A3), as every other deletion verb does.
/// Before the fix apply_revoke tombstoned the mirror entry
/// and persisted FLAG_DELETED but touched no file, and a
/// revoked message in a chat without a timer never becomes
/// expiry-due, so no later pass could reach the files.
/// An author's revoke of a mirrored message first.
#[test]
pub(super) fn settled_revoke_removes_the_messages_media_files() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "rv1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "a video worth revoking",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let (download, cache) = seed_media_files(CHAT_JID, "rv1");

    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "rv1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    assert_eq!(
        archived_flags(&app, "rv1"),
        store::FLAG_DELETED,
        "the tombstone landed in the archive"
    );
    assert!(!download.exists(), "the revoked message's saved download is removed");
    assert!(!cache.exists(), "the revoked message's cached playback file is removed");
}

/// The same
/// settle for a message the mirror no longer retains. The
/// removal resolves the chat JID and protocol ID through
/// the session's own maps, so the row's files go even
/// though no mirror entry names the message.
#[test]
pub(super) fn settled_revoke_removes_an_unmirrored_messages_media_files() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    let mid = message_id(CHAT_JID, "rv2");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "rv2",
        CHAT_JID,
        Some("Sender".to_owned()),
        "an old video worth revoking",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    // The seed-window surgery, as in seed_unmirrored_star:
    // the archive holds the row, the mirror and the flag
    // map hold nothing for it. The protocol ID entry
    // stays: filing put it there, and only the expiry and
    // delete-for-me paths ever drop it.
    let chat_id = jid_id(CHAT_JID);
    {
        let session = app.session.live.as_mut().unwrap();
        session.flags.remove(&mid);
        if let Some(msgs) = session.messages.get_mut(&chat_id) {
            msgs.retain(|(_, m)| m.id != mid);
        }
    }
    app.chatlist.selected_chat = 0;
    app.conversation.conversation.clear();
    let (download, cache) = seed_media_files(CHAT_JID, "rv2");

    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "rv2".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    assert_eq!(
        archived_flags(&app, "rv2"),
        store::FLAG_DELETED,
        "the tombstone landed in the archive"
    );
    assert!(!download.exists(), "the revoked message's saved download is removed");
    assert!(!cache.exists(), "the revoked message's cached playback file is removed");
}

/// The same
/// removal runs when the backend confirms my revoke. A
/// revoke the server rejects restores the message and
/// keeps its files, because the removal lives at the
/// settled-event site the failure path never reaches.
#[test]
pub(super) fn own_revoke_settle_removes_files_and_failed_revoke_keeps_them() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for pid in ["rv3", "rv4"] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            None,
            "my own video",
            BASE_TS,
            true,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    assert_eq!(app.conversation.conversation.len(), 2, "the chat is open with both messages");
    let mid3 = message_id(CHAT_JID, "rv3");
    let mid4 = message_id(CHAT_JID, "rv4");
    let (rv3_download, rv3_cache) = seed_media_files(CHAT_JID, "rv3");
    let (rv4_download, rv4_cache) = seed_media_files(CHAT_JID, "rv4");

    app.delete_for_everyone(mid3);
    assert!(
        app.conversation.conversation.iter().find(|m| m.id == mid3).unwrap().deleted,
        "the optimistic apply marks the message deleted"
    );
    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "rv3".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.conversation.pending_revokes.contains_key(&mid3), "the wait is settled");
    assert!(!rv3_download.exists(), "the settled revoke's saved download is removed");
    assert!(!rv3_cache.exists(), "the settled revoke's cached playback file is removed");

    app.delete_for_everyone(mid4);
    tx.send(BackendEvent::RevokeMessageFailed {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "rv4".to_owned(),
        message: "Deleting the message failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.conversation.conversation.iter().find(|m| m.id == mid4).unwrap().deleted,
        "the failed revoke restores the message"
    );
    assert!(rv4_download.exists(), "the failed revoke keeps the saved download");
    assert!(rv4_cache.exists(), "the failed revoke keeps the cached playback file");
    // Leave no seeded files behind for other tests.
    backend::remove_download_for_message(&backend::data_dir(), CHAT_JID, "rv4");
}

/// Builds the post-restart state the tests need:
/// an archive holding 300 rows for this module's chat, the
/// oldest of them ("old1") carrying a saved download and a
/// cached playback file, installed into a FRESH app through
/// the real staged seed. The seed window keeps the newest
/// 250 rows, so old1 ends up in the archive alone: no
/// mirror row, no flag entry, and no protocol ID entry,
/// exactly as after a restart before the user pages the
/// chat back. Returns the app, its event channel, and the
/// two seeded file paths.
fn restarted_app_with_stranded_message() -> (
    App,
    std::sync::mpsc::Sender<BackendEvent>,
    egui::Context,
    std::sync::mpsc::Receiver<BackendCommand>,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let store = store::Store::open_in_memory().unwrap();
    store
        .upsert_chat(&backend::LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: backend::LiveChatKind::Dm,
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
        })
        .unwrap();
    store
        .upsert_message(
            &LiveMessage::text(
                "old1",
                CHAT_JID,
                Some("Sender".to_owned()),
                "an old video worth revoking",
                BASE_TS,
                false,
            ),
            0,
        )
        .unwrap();
    for i in 1..300i64 {
        store
            .upsert_message(
                &LiveMessage::text(
                    format!("f{i}"),
                    CHAT_JID,
                    Some("Sender".to_owned()),
                    format!("filler {i}"),
                    BASE_TS + i * 60,
                    false,
                ),
                0,
            )
            .unwrap();
    }
    let (download, cache) = seed_media_files(CHAT_JID, "old1");
    let load = crate::live::session::load_archive_snapshot(store);
    let (mut app, tx, ctx, cmd_rx) = live_app();
    let (load_tx, load_rx) = std::sync::mpsc::channel();
    app.session.archive_load = Some(crate::live::PendingArchiveLoad {
        rx: load_rx,
        gen: app.session.archive_load_gen,
        started: std::time::Instant::now(),
    });
    load_tx.send(load).unwrap();
    app.poll_archive_load();
    let mut slices = 0;
    while app.session.live.as_ref().is_some_and(|s| s.pending_archive.is_some()) {
        app.poll_archive_load();
        slices += 1;
        assert!(slices < 1_000, "the staged apply did not terminate");
    }
    assert!(app.session.archive_load.is_none(), "the formal load closed at the finish");
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "old1");
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.messages[&chat_id].len(), 250, "the seed kept only its window");
    assert!(
        session.messages[&chat_id].iter().all(|(_, m)| m.id != mid),
        "the stranded message is not mirrored"
    );
    assert!(
        !app.session.protocol_ids.contains_key(&mid),
        "the seed never created the stranded message's protocol ID entry"
    );
    (app, tx, ctx, cmd_rx, download, cache)
}

/// The post-restart construction the
/// tests could not see. Their unmirrored case was
/// the trim state (filing had created the protocol ID
/// entry, and only the mirror row went away); the seed
/// boundary is a never-create, so a settled revoke for a
/// message beyond the seed window resolved its protocol
/// ID through a map with no entry for it: the flag
/// write-through skipped the archive row and the file
/// removal removed nothing. The event's own ID now lands
/// first, as the sibling settled verbs record it.
#[test]
pub(super) fn settled_revoke_after_restart_removes_files_and_persists_the_tombstone() {
    let (mut app, tx, ctx, _cmd_rx, download, cache) = restarted_app_with_stranded_message();
    assert_eq!(archived_flags(&app, "old1"), 0, "the archive row starts unflagged");

    tx.send(BackendEvent::MessageRevoked {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "old1".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    assert_eq!(
        archived_flags(&app, "old1"),
        store::FLAG_DELETED,
        "the tombstone reached the archive row the seed skipped"
    );
    assert!(!download.exists(), "the stranded message's saved download is removed");
    assert!(!cache.exists(), "the stranded message's cached playback file is removed");
}

/// Apply_server_pin_changed had the
/// same never-create shape. It resolved the message
/// through the mirror rows and their bindings and returned
/// early when no row matched, so a pin reported for a
/// message beyond the seed window never reached the
/// archive row either; the message paged in later rendered
/// unpinned while pinned everywhere else. The canonical ID
/// and the binding are now recorded as the other settled
/// verbs record them, and the write-through lands.
#[test]
pub(super) fn server_pin_after_restart_persists_to_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _download, _cache) = restarted_app_with_stranded_message();

    tx.send(BackendEvent::MessagePinChanged {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "old1".to_owned(),
        pinned: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    assert_eq!(
        archived_flags(&app, "old1"),
        store::FLAG_PINNED_MESSAGE,
        "the reported pin reached the archive row the seed skipped"
    );
    // Leave no seeded files behind for other tests.
    backend::remove_download_for_message(&backend::data_dir(), CHAT_JID, "old1");
}

/// the entry-less counterpart of
/// arrival_upsert_keeps_the_known_star: the same uninformed
/// arrival upsert (it reports starred: false without
/// knowing better) aimed at a starred message whose
/// flag-map entry the trim has drained. The merge resolves
/// its word from the map and finds nothing, so before the
/// fix the write carried zero and erased the archive's
/// star wholesale; the store now floors the rewrite's word
/// at the stored word.
#[test]
pub(super) fn arrival_upsert_keeps_an_entry_less_star() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = 0;
    seed_unmirrored_star(&mut app, &tx, &ctx);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "s1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "an old star outside the window",
        BASE_TS,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        archived_flags(&app, "s1"),
        store::FLAG_STARRED,
        "the entry-less star survives the uninformed re-file"
    );
}

/// An edit that lands in the same burst as its message's
/// upsert reaches the archive with the message: the copy
/// queued for the flush takes the new body, so the flush
/// cannot cement the pre-edit snapshot over the mirror's
/// edited state.
#[test]
pub(super) fn an_edit_in_the_same_batch_reaches_the_archive() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    tx.send(incoming("edit-1", BASE_TS)).unwrap();
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "edit-1".to_owned(),
        new_body: "edited in the same burst".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let stored = stored_messages(&app);
    let mirror = stored.iter().find(|(_, m)| m.id == message_id(CHAT_JID, "edit-1")).unwrap();
    assert_eq!(mirror.1.body, "edited in the same burst", "control: the mirror took the edit");
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = archived.iter().find(|(m, _)| m.id == "edit-1").unwrap();
    assert_eq!(row.0.body, "edited in the same burst", "the archive took the edit too");
    assert!(row.0.edited, "and the archived row carries the edited mark");
}

/// An edit that lands in a later batch than its message's
/// upsert reaches the archive too: the edit updates the
/// archived row in place, so a restart reloads the edited
/// body instead of the pre-edit one.
#[test]
pub(super) fn an_edit_in_a_later_batch_reaches_the_archive() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    tx.send(incoming("edit-2", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "edit-2".to_owned(),
        new_body: "edited later".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = archived.iter().find(|(m, _)| m.id == "edit-2").unwrap();
    assert_eq!(row.0.body, "edited later", "the archive took the later edit");
    assert!(row.0.edited, "and the archived row carries the edited mark");
}

/// A receipt and an edit that arrive in the same burst as
/// their message must still find it: batching defers sorts
/// and writes, never the application order.
#[test]
pub(super) fn receipt_and_edit_in_the_same_burst_still_apply() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "mine-1",
        CHAT_JID,
        None,
        "sent from here",
        BASE_TS,
        true,
    )))
    .unwrap();
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["mine-1".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 60,
        actor: None,
    })
    .unwrap();
    tx.send(incoming("theirs-1", BASE_TS + 120)).unwrap();
    tx.send(BackendEvent::MessageEdited {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "theirs-1".to_owned(),
        new_body: "edited in the same burst".to_owned(),
    })
    .unwrap();

    drain_all(&mut app, &ctx);
    let stored = stored_messages(&app);
    assert_eq!(stored.len(), 2);
    let mine = stored.iter().find(|(_, m)| m.body == "sent from here").unwrap();
    assert_eq!(mine.1.delivery, Some(Delivery::Read), "the receipt advanced the message");
    let theirs = stored.iter().find(|(_, m)| m.id == message_id(CHAT_JID, "theirs-1")).unwrap();
    assert_eq!(theirs.1.body, "edited in the same burst");
    assert!(theirs.1.edited);
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert_eq!(archived.len(), 2, "both burst messages reached the archive");
}

/// A Read receipt survives a re-upsert of the
/// same message (a reaction, an edit, a history re-delivery)
/// in the mirror and in the archive.
#[test]
pub(super) fn receipt_then_reupsert_keeps_read_ticks() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    let upsert = || {
        BackendEvent::MessageUpsert(LiveMessage::text(
            "mine-1",
            CHAT_JID,
            None,
            "sent from here",
            BASE_TS,
            true,
        ))
    };
    tx.send(upsert()).unwrap();
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["mine-1".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 60,
        actor: None,
    })
    .unwrap();
    tx.send(upsert()).unwrap();
    drain_all(&mut app, &ctx);
    let stored = stored_messages(&app);
    let mine = stored.iter().find(|(_, m)| m.body == "sent from here").unwrap();
    assert_eq!(mine.1.delivery, Some(Delivery::Read), "re-upsert must not downgrade Read");
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let archived_mine = archived.iter().find(|(m, _)| m.id == "mine-1").unwrap();
    assert_eq!(
        archived_mine.0.delivery,
        Some(backend::DeliveryState::Read),
        "the receipt persisted to the archive"
    );
}

/// One group member's Read receipt advances a
/// group message to Delivered at most, never to Read.
#[test]
pub(super) fn group_receipt_from_one_member_caps_at_delivered() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    const GROUP: &str = "120363000000000001@g.us";
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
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
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "g-1",
        GROUP,
        None,
        "group hello",
        BASE_TS,
        true,
    )))
    .unwrap();
    tx.send(BackendEvent::Receipt {
        chat_jid: GROUP.to_owned(),
        message_ids: vec!["g-1".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 60,
        actor: Some("6281111111111@s.whatsapp.net".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let entry = app.session.live.as_ref().unwrap().messages.get(&jid_id(GROUP)).unwrap();
    let mine = entry.iter().find(|(_, m)| m.body == "group hello").unwrap();
    assert_eq!(mine.1.delivery, Some(Delivery::Delivered));
}

/// An interrupted drain is not a completion:
/// the sync row stays up and synced_once stays unlatched
/// until a real completion arrives.
#[test]
pub(super) fn interrupted_sync_never_latches_synced_once() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncProgress { percent: None }).unwrap();
    tx.send(BackendEvent::SyncInterrupted).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.syncing, "the row stays up after an interruption");
    assert!(!session.synced_once, "an interruption never latches synced_once");
    tx.send(BackendEvent::SyncCompleted).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.syncing);
    assert!(session.synced_once);
}

/// The library can deliver the completion before the
/// Connected event that nominally starts the episode
/// (both were observed in the same millisecond on a
/// fresh pairing). The trailing Connected must not
/// re-arm the sync row or clear the completion hold:
/// the row retires at the completion, not 180 s later
/// at the quiet fallback.
#[test]
pub(super) fn connected_after_sync_completed_does_not_rearm_the_sync_row() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncCompleted).unwrap();
    tx.send(BackendEvent::Connected { account: "Test account".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.synced_once);
    assert!(
        !session.syncing,
        "a trailing Connected re-armed a completed sync: the row would sit for 180 s"
    );
    assert!(
        session.sync_completed_at.is_some(),
        "the completion hold survives the trailing Connected"
    );
    assert_eq!(session.sync_percent, Some(100));
}

/// An episode whose completion never
/// arrives still ends at the quiet bound, even while
/// unrelated work sits in the event queue and a batch flush
/// is pending: the bound is measured from the last
/// sync-bearing activity only, and the fallback clear is
/// not a completion, so synced_once stays unlatched.
#[test]
pub(super) fn missing_completion_episode_ends_at_the_quiet_bound() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncProgress { percent: Some(100) }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.syncing && session.sync_finishing);
    // The last sync-bearing activity falls outside the
    // quiet window, an unrelated event waits unapplied in
    // the queue, and a batch flush is still pending: none
    // of that may hold the row past the bound.
    app.session
        .event_queue
        .push_back(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true });
    app.session.event_batch.flush_pending = true;
    if let Some(session) = &mut app.session.live {
        session.sync_last_activity =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(181));
    }
    app.poll_backend(&ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.syncing, "the episode ends at the quiet bound");
    assert!(!session.synced_once, "a fallback clear never latches synced_once");
    assert_eq!(session.sync_percent, None, "no invented completion percent survives");
    assert!(!session.sync_finishing, "the finishing phase ends with the episode");
}

/// A name learned under one of a person's
/// JID forms resolves under the other form too. The sender
/// name arrives under the LID form; the directory must
/// answer a phone-form query, and a name seeded under the
/// phone form before the pairing was known must answer a
/// LID-form query once the saved-contacts report lands.
#[test]
pub(super) fn names_resolve_under_both_jid_forms() {
    const PERSON_PN: &str = "6285550001111@s.whatsapp.net";
    const PERSON_LID: &str = "5550001111@lid";
    const GROUP: &str = "120363000000000009@g.us";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(PERSON_PN, "Sarah", &[PERSON_LID])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    // A group message whose sender is addressed by LID.
    let mut msg = LiveMessage::text("c1", GROUP, Some("Sarah".to_owned()), "hello", BASE_TS, false);
    msg.sender_jid = Some(PERSON_LID.to_owned());
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.names.get(PERSON_LID).map(String::as_str), Some("Sarah"));
    assert_eq!(
        session.names_resolve(PERSON_PN),
        Some("Sarah"),
        "a name learned under the LID form resolves for a phone-form query"
    );
    assert_eq!(session.names_resolve(PERSON_LID), Some("Sarah"));

    // The other direction: the name is already in the
    // directory under the phone form when the pairing
    // report lands; the report backfills the LID form.
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    if let Some(session) = &mut app.session.live {
        session.names.insert(PERSON_PN.to_owned(), "Sarah".to_owned());
    }
    tx.send(BackendEvent::SavedContacts {
        contacts: vec![saved_contact(PERSON_PN, "Sarah", &[PERSON_LID])],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(
        session.names_resolve(PERSON_LID),
        Some("Sarah"),
        "a name learned under the phone form resolves for a LID-form query"
    );
    assert_eq!(session.names.get(PERSON_LID).map(String::as_str), Some("Sarah"));
}

/// Only library-reported numbers are
/// kept, max-clamped within the episode, and a mid-sync stamp
/// never reads as 100: that value belongs to completion.
#[test]
pub(super) fn sync_percent_is_reported_max_clamped_and_never_100_mid_sync() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncProgress { percent: None }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.session.live.as_ref().unwrap().sync_percent, None, "no report, no number");
    tx.send(BackendEvent::SyncProgress { percent: Some(40) }).unwrap();
    tx.send(BackendEvent::SyncProgress { percent: Some(25) }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.sync_percent, Some(40), "the strongest stamp of the episode wins");
    assert!(session.syncing);
    tx.send(BackendEvent::SyncProgress { percent: Some(100) }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.sync_percent, Some(99), "a mid-sync stamp never displays as finished");
    assert!(session.syncing && !session.synced_once);
}

/// Completion is the only source of
/// 100 and starts the brief hold; fresh progress cancels the
/// hold and starts a clean episode.
#[test]
pub(super) fn sync_completion_holds_100_until_new_progress() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncProgress { percent: Some(55) }).unwrap();
    tx.send(BackendEvent::SyncCompleted).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.sync_percent, Some(100));
    assert!(session.sync_completed_at.is_some(), "the completed state holds briefly");
    tx.send(BackendEvent::SyncProgress { percent: Some(10) }).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.sync_completed_at.is_none(), "new progress cancels the hold");
    assert_eq!(session.sync_percent, Some(10), "a fresh episode starts from its own reports");
    assert!(session.syncing);
}

/// An interruption that arrives
/// after a completed episode starts a new episode, so the
/// completed 100 never displays as mid-sync progress.
#[test]
pub(super) fn sync_interruption_after_completion_starts_a_clean_episode() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::SyncProgress { percent: Some(80) }).unwrap();
    tx.send(BackendEvent::SyncCompleted).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.session.live.as_ref().unwrap().sync_percent, Some(100));
    tx.send(BackendEvent::SyncInterrupted).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(session.syncing, "the interrupted drain keeps the row up");
    assert_eq!(session.sync_percent, None, "the completed 100 does not ride into the new episode");
    assert!(session.sync_completed_at.is_none());
}

/// The flag needs both halves, the
/// episode stamp at its 99 ceiling AND sync work still
/// being applied after it (an app-state patch, or any
/// other event: the tail is receipts, messages and history
/// chunks too); completion and interruption clear it.
#[test]
pub(super) fn sync_finishing_needs_the_ceiling_and_late_work() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    // A patch before any progress: no episode, no flag.
    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.live.as_ref().unwrap().sync_finishing);
    // Progress short of the ceiling, then a patch: still no.
    tx.send(BackendEvent::SyncProgress { percent: Some(50) }).unwrap();
    tx.send(BackendEvent::PinChanged { chat_jid: CHAT_JID.to_owned(), pinned: false }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.session.live.as_ref().unwrap().sync_finishing,
        "a patch at 50 is mid-sync work, not finishing"
    );
    // The ceiling (a reported 100 clamps to 99 mid-sync),
    // then a patch: the finishing phase.
    tx.send(BackendEvent::SyncProgress { percent: Some(100) }).unwrap();
    tx.send(BackendEvent::MuteChanged {
        chat_jid: CHAT_JID.to_owned(),
        muted: true,
        mute_until: 0,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.sync_percent, Some(99));
    assert!(session.sync_finishing, "a patch after the ceiling is the finishing phase");
    // Completion clears it.
    tx.send(BackendEvent::SyncCompleted).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.live.as_ref().unwrap().sync_finishing, "completion clears the phase");
    // A new episode can reach finishing again through work
    // that is not an app-state patch at all: a roster
    // upsert landing while the stamp sits at the ceiling
    // is sync tail work, and the row must not sit at a bare
    // 99 through it.
    tx.send(BackendEvent::SyncProgress { percent: Some(100) }).unwrap();
    tx.send(dm_upsert("628999888777@s.whatsapp.net")).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live.as_ref().unwrap().sync_finishing,
        "non-patch work at the ceiling is the finishing phase too"
    );
    // An interruption clears it, and does not re-enter it
    // through the drain's own per-event note.
    tx.send(BackendEvent::SyncInterrupted).unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert!(!session.sync_finishing, "an interruption clears the finishing phase");
    assert!(session.syncing, "the interrupted drain keeps the row up");
}

/// Inserts, renames, verified
/// changes and removals bump it, and so does a re-upsert
/// that moves only a filter field (the preview the search
/// reads, the unread count the Unread filter reads); a
/// re-upsert that changes nothing and a repeated verified
/// name do not.
#[test]
pub(super) fn roster_generation_tracks_roster_changes_only() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let generation = |app: &App| app.session.live.as_ref().unwrap().roster_generation;
    assert_eq!(generation(&app), 0);
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 1, "the insert bumps it");
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 1, "an identical re-upsert changes no roster entry");
    tx.send(BackendEvent::ChatRenamed {
        chat_jid: CHAT_JID.to_owned(),
        title: "Sarah Connor".to_owned(),
        authoritative: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 2, "a rename bumps it");
    tx.send(BackendEvent::VerifiedNameResult {
        jid: CHAT_JID.to_owned(),
        name: Some("Sarah Connor".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 3, "a verified name landing bumps it");
    tx.send(BackendEvent::VerifiedNameResult {
        jid: CHAT_JID.to_owned(),
        name: Some("Sarah Connor".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 3, "the same verified name again does not");
    // A re-upsert that moves only the preview: the title
    // and every flag restate the current row, but the
    // search reads the preview, so this is a roster
    // change.
    let mut preview_only = dm_upsert(CHAT_JID);
    if let BackendEvent::ChatUpsert(chat) = &mut preview_only {
        chat.title = "Sarah Connor".to_owned();
        chat.preview = "a different preview".to_owned();
    }
    tx.send(preview_only).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 4, "a preview-only re-upsert bumps it");
    // The same re-upsert again changes nothing at all.
    let mut identical = dm_upsert(CHAT_JID);
    if let BackendEvent::ChatUpsert(chat) = &mut identical {
        chat.title = "Sarah Connor".to_owned();
        chat.preview = "a different preview".to_owned();
    }
    tx.send(identical).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 4, "an identical re-upsert still does not");
    // A re-upsert that moves only the unread count: the
    // Unread filter reads it, so this is a roster change
    // too.
    let mut unread_only = dm_upsert(CHAT_JID);
    if let BackendEvent::ChatUpsert(chat) = &mut unread_only {
        chat.title = "Sarah Connor".to_owned();
        chat.preview = "a different preview".to_owned();
        chat.unread = 2;
    }
    tx.send(unread_only).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 5, "an unread-only re-upsert bumps it");
    tx.send(BackendEvent::ChatDeleted {
        chat_jid: CHAT_JID.to_owned(),
        from_snapshot_replay: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(generation(&app), 6, "the removal bumps it");
}

/// The visible-chats memo keys
/// on the roster generation, so a re-upsert that moves
/// only a filter input must still move the visible set: a
/// preview-only change under a search query (the chat
/// stops matching), and an unread-only change under the
/// Unread filter (the chat starts matching).
#[test]
pub(super) fn visible_chats_follow_filter_only_upserts() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    app.chatlist.search = "hello".to_owned();
    assert_eq!(app.visible_chats().len(), 1, "the preview matches the search");
    let mut preview_only = dm_upsert(CHAT_JID);
    if let BackendEvent::ChatUpsert(chat) = &mut preview_only {
        chat.preview = "goodbye".to_owned();
    }
    tx.send(preview_only).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.visible_chats().is_empty(), "a preview-only upsert leaves the search");
    app.chatlist.search = String::new();
    app.chatlist.filter = core::filter::ChatFilter::Unread;
    assert!(app.visible_chats().is_empty(), "no unread chats yet");
    let mut unread_only = dm_upsert(CHAT_JID);
    if let BackendEvent::ChatUpsert(chat) = &mut unread_only {
        chat.preview = "goodbye".to_owned();
        chat.unread = 2;
    }
    tx.send(unread_only).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.visible_chats().len(), 1, "an unread-only upsert enters the Unread view");
}

/// The label-filter memo keys on a
/// fold of the label's member set, not the member count,
/// so a tag/untag swap that preserves the count still
/// re-runs the filter and the visible set follows the
/// new member.
#[test]
pub(super) fn visible_chats_follow_a_same_count_label_swap() {
    const OTHER_JID: &str = "6289876543210@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(dm_upsert(OTHER_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let first_id = jid_id(CHAT_JID);
    let other_id = jid_id(OTHER_JID);
    let visible_ids = |app: &App| -> Vec<u64> {
        let indices: Vec<usize> = app.visible_chats().iter().copied().collect();
        indices.iter().map(|&index| app.chatlist.chats[index].id).collect()
    };
    app.panels.business.label_filter = Some("l1".to_owned());
    app.panels.business.chat_labels.entry(CHAT_JID.to_owned()).or_default().insert("l1".to_owned());
    assert_eq!(visible_ids(&app), vec![first_id], "only the tagged chat shows");
    // Untag the first chat and tag the second: the count
    // carrying the label is still one.
    if let Some(set) = app.panels.business.chat_labels.get_mut(CHAT_JID) {
        set.remove("l1");
    }
    app.panels
        .business
        .chat_labels
        .entry(OTHER_JID.to_owned())
        .or_default()
        .insert("l1".to_owned());
    assert_eq!(visible_ids(&app), vec![other_id], "the swap moves the visible set");
}

/// At or under
/// the cap nothing is held back; over the cap the first
/// chunk is exactly the cap and the remainder keeps every
/// remaining ID in order, so chunked application covers the
/// receipt exactly once.
#[test]
pub(super) fn receipt_split_holds_back_only_the_overflow() {
    let ids: Vec<String> = (0..300).map(|i| format!("m-{i}")).collect();
    let (chunk, rest) = split_receipt_ids(ids.clone(), MAX_EVENTS_PER_FRAME);
    assert_eq!(chunk.len(), MAX_EVENTS_PER_FRAME);
    assert_eq!(rest.len(), 300 - MAX_EVENTS_PER_FRAME);
    let mut rejoined = chunk.clone();
    rejoined.extend(rest.iter().cloned());
    assert_eq!(rejoined, ids, "the chunks rejoin into the receipt, in order");
    let (chunk, rest) = split_receipt_ids(ids[..10].to_vec(), MAX_EVENTS_PER_FRAME);
    assert_eq!(chunk.len(), 10);
    assert!(rest.is_empty(), "an in-cap receipt has no continuation");
}

/// One receipt naming
/// more messages than the per-frame cap still advances
/// every named message: the continuation chunks lose no ID
/// and duplicate none. The advance is durable at the levels
/// the design keeps whole: the archive's rows (the mirror
/// holds only its retained window, ) and the
/// receipt log, and the mirrored rows advance in place.
#[test]
pub(super) fn oversized_receipt_advances_every_message_across_chunks() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    let total = MAX_EVENTS_PER_FRAME + 44;
    let mut ids: Vec<String> = Vec::new();
    for i in 0..total {
        let pid = format!("own-{i}");
        ids.push(pid.clone());
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            pid,
            CHAT_JID,
            None,
            "mine",
            BASE_TS + i as i64,
            true,
        )))
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: ids,
        kind: ReceiptKind::Read,
        at: BASE_TS + 10_000,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.len(), MIRROR_RETENTION_BACKGROUND, "the mirror holds its window");
    assert!(
        rows.iter().all(|(_, m)| m.delivery == Some(Delivery::Read)),
        "every mirrored message the receipt named advanced to Read"
    );
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    assert_eq!(archived.len(), total, "no message was filed twice");
    let archived_ids: std::collections::HashSet<&str> =
        archived.iter().map(|(m, _)| m.id.as_str()).collect();
    assert_eq!(archived_ids.len(), total, "the archive holds each message exactly once");
    assert!(
        archived.iter().all(|(m, _)| m.delivery == Some(backend::DeliveryState::Read)),
        "every message the receipt named advanced to Read in the archive"
    );
    assert_eq!(
        app.session.receipt_log.len(),
        total,
        "the receipt log recorded each ID exactly once"
    );
}

/// Once a batch flush has rebuilt a
/// chat's position index, the index is complete, so a lookup
/// for a genuinely new message proves absence from the index
/// alone, and a second burst of new messages files each one
/// exactly once (a completeness lie would duplicate rows).
#[test]
pub(super) fn complete_index_files_new_bursts_without_duplicates() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    let chat_id = jid_id(CHAT_JID);
    let burst = |tx: &std::sync::mpsc::Sender<BackendEvent>, from: i64, to: i64| {
        for i in from..to {
            tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
                format!("c-{i}"),
                CHAT_JID,
                Some("Sender".to_owned()),
                "burst",
                BASE_TS + i,
                false,
            )))
            .unwrap();
        }
    };
    burst(&tx, 0, 30);
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_mut().unwrap();
        assert!(
            session.msg_index_complete.contains(&chat_id),
            "the flush rebuild completes the index"
        );
        assert!(session.message_position(chat_id, message_id(CHAT_JID, "c-7")).is_some());
        assert_eq!(session.message_position(chat_id, message_id(CHAT_JID, "absent")), None);
    }
    burst(&tx, 30, 60);
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    assert_eq!(session.messages[&chat_id].len(), 60, "every new message filed exactly once");
}

/// Files one pending local echo the way `send_live_text`
/// does: appended to the chat's vec and recorded in its
/// position index.
pub(super) fn file_sending_echo(app: &mut App, chat_id: u64, local_id: u64, body: &str, ts: i64) {
    let session = app.session.live.as_mut().unwrap();
    let mut echo = Message::mine(local_id, body.to_owned(), "…");
    echo.delivery = Some(Delivery::Sending);
    let entry = session.messages.entry(chat_id).or_default();
    entry.push((ts, echo));
    session.msg_index.entry(chat_id).or_default().insert(local_id, entry.len() - 1);
}

/// Seeds the chat and drives its position index complete
/// the way a batch flush does, returning the chat ID.
pub(super) fn seed_complete_chat(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) -> u64 {
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(incoming("seed-1", BASE_TS)).unwrap();
    drain_all(app, ctx);
    let chat_id = jid_id(CHAT_JID);
    assert!(
        app.session.live.as_ref().unwrap().msg_index_complete.contains(&chat_id),
        "the flush rebuild completes the index"
    );
    chat_id
}

/// Binding an echo to its protocol ID must
/// move the index entry with it. While the index claims
/// completeness, a stale entry for the dead local ID and no
/// entry for the protocol ID make `message_position` prove
/// a false absence, and the backend's own upsert of the
/// sent message then files a duplicate row.
#[test]
pub(super) fn message_sent_bind_keeps_complete_index_truthful() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let chat_id = seed_complete_chat(&mut app, &tx, &ctx);
    let local_id = 9_000_001;
    file_sending_echo(&mut app, chat_id, local_id, "hello", BASE_TS + 10);
    tx.send(BackendEvent::MessageSent {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "proto-1".to_owned(),
        echo_id: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "proto-1");
    {
        let session = app.session.live.as_mut().unwrap();
        assert_eq!(
            session.message_position(chat_id, mid),
            Some(1),
            "the bound protocol ID resolves to the echo's row"
        );
        assert_eq!(
            session.message_position(chat_id, local_id),
            None,
            "the dead local ID no longer resolves"
        );
    }
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-1",
        CHAT_JID,
        None,
        "hello",
        BASE_TS + 10,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.len(), 2, "the upsert replaces the bound echo, never duplicates it");
    assert_eq!(rows.iter().filter(|(_, m)| m.id == mid).count(), 1);
}

/// The receipt fallback binds
/// the oldest pending echo when the backend never upserted
/// the send; that bind must move the index entry too, for
/// the same completeness reason as the MessageSent bind.
#[test]
pub(super) fn receipt_fallback_bind_keeps_complete_index_truthful() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let chat_id = seed_complete_chat(&mut app, &tx, &ctx);
    let local_id = 9_000_002;
    file_sending_echo(&mut app, chat_id, local_id, "hello again", BASE_TS + 10);
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["proto-2".to_owned()],
        kind: ReceiptKind::Delivered,
        at: BASE_TS + 11,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mid = message_id(CHAT_JID, "proto-2");
    {
        let session = app.session.live.as_mut().unwrap();
        assert_eq!(
            session.message_position(chat_id, mid),
            Some(1),
            "the receipt-bound protocol ID resolves to the echo's row"
        );
        assert_eq!(session.message_position(chat_id, local_id), None);
    }
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "proto-2",
        CHAT_JID,
        None,
        "hello again",
        BASE_TS + 10,
        true,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows = &app.session.live.as_ref().unwrap().messages[&chat_id];
    assert_eq!(rows.len(), 2, "the upsert replaces the bound echo, never duplicates it");
    assert_eq!(rows.iter().filter(|(_, m)| m.id == mid).count(), 1);
}

/// A sender naming that lands in the
/// same batch as the message's own upsert still rewrites the
/// ARCHIVE row: the rename defers to the batch flush instead
/// of UPDATEing a row that does not exist yet and being
/// overwritten by the queued upsert copy.
#[test]
pub(super) fn sender_naming_in_the_upserts_batch_rewrites_the_archive() {
    const GROUP: &str = "120363000000000002@g.us";
    const SENDER: &str = "6281234567890@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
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
    let mut msg = LiveMessage::text("g-1", GROUP, None, "hello group", BASE_TS, false);
    msg.sender = Some("6281234567890".to_owned());
    msg.sender_jid = Some(SENDER.to_owned());
    // One drain applies both events in a single batch.
    tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
    tx.send(BackendEvent::SenderNamed { sender_jid: SENDER.to_owned(), name: "Sarah".to_owned() })
        .unwrap();
    drain_all(&mut app, &ctx);
    let session = app.session.live.as_ref().unwrap();
    let mirror = &session.messages[&jid_id(GROUP)];
    assert_eq!(mirror[0].1.sender.as_deref(), Some("Sarah"), "the mirror label is renamed");
    let stored = session.store.as_ref().unwrap().messages(GROUP).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].0.sender.as_deref(),
        Some("Sarah"),
        "the archive row is renamed too, not overwritten by the queued copy"
    );
}

/// A fake roster with a parent group and a
/// linked child yields one community containing the child.
#[test]
pub(super) fn community_structure_derives_from_parent_links() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for chat in backend::fake::scripted_chats() {
        tx.send(BackendEvent::ChatUpsert(chat)).unwrap();
    }
    drain_all(&mut app, &ctx);
    let communities = app.communities();
    assert_eq!(communities.len(), 1, "one community from the parent link");
    let community = &communities[0];
    assert_eq!(community.name, "Weekend Community (live demo)");
    assert_eq!(
        community.announcement_chat_id,
        jid_id(backend::fake::FAKE_COMMUNITY_JID),
        "the parent is the announcement chat"
    );
    assert_eq!(
        community.group_chat_ids,
        vec![jid_id(backend::fake::FAKE_GROUP_JID)],
        "the linked group is its member"
    );
}

/// P6: a ChatCommunity report with no parent stands a
/// linked group alone again (the unlink answer's shape),
/// and a CommunityDeactivated answer removes the parent
/// chat while its subgroups keep their chats, unlinked.
#[test]
pub(super) fn community_unlink_and_deactivation_apply() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for chat in backend::fake::scripted_chats() {
        tx.send(BackendEvent::ChatUpsert(chat)).unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(app.communities().len(), 1, "the scripted community derives");
    let group_id = jid_id(backend::fake::FAKE_GROUP_JID);
    tx.send(BackendEvent::ChatCommunity {
        chat_jid: backend::fake::FAKE_GROUP_JID.to_owned(),
        parent_jid: None,
        is_parent: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.chatlist.chats.iter().find(|c| c.id == group_id).is_some_and(|c| c.community.is_none()),
        "the unlinked group's tag clears"
    );
    assert_eq!(
        app.communities()[0].group_chat_ids,
        Vec::<u64>::new(),
        "the community remains, with no linked groups"
    );
    tx.send(BackendEvent::ChatCommunity {
        chat_jid: backend::fake::FAKE_GROUP_JID.to_owned(),
        parent_jid: Some(backend::fake::FAKE_COMMUNITY_JID.to_owned()),
        is_parent: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.communities().len(), 1, "the re-linked community derives again");
    tx.send(BackendEvent::CommunityDeactivated {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let parent_id = jid_id(backend::fake::FAKE_COMMUNITY_JID);
    assert!(!app.chatlist.chats.iter().any(|c| c.id == parent_id), "the parent chat is removed");
    assert!(
        app.chatlist.chats.iter().find(|c| c.id == group_id).is_some_and(|c| c.community.is_none()),
        "the subgroup survives, unlinked"
    );
    assert_eq!(app.communities().len(), 0, "no community remains");
}

/// The message-info popover renders exactly what the
/// receipt log holds for a message (draw_message_info
/// reads `receipt_log` for its rows), so the log's
/// population from Receipt events is the feature: kinds
/// in arrival order, each stamped with its own event
/// time, kept per message.
#[test]
pub(super) fn receipt_events_populate_the_message_info_log() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    for (id, body, ts) in [("mine-1", "first", BASE_TS), ("mine-2", "second", BASE_TS + 1)] {
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(id, CHAT_JID, None, body, ts, true)))
            .unwrap();
    }
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["mine-1".to_owned()],
        kind: ReceiptKind::Sent,
        at: BASE_TS + 600,
        actor: None,
    })
    .unwrap();
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["mine-1".to_owned()],
        kind: ReceiptKind::Delivered,
        at: BASE_TS + 1_200,
        actor: None,
    })
    .unwrap();
    // One receipt event can cover several messages at once.
    tx.send(BackendEvent::Receipt {
        chat_jid: CHAT_JID.to_owned(),
        message_ids: vec!["mine-1".to_owned(), "mine-2".to_owned()],
        kind: ReceiptKind::Read,
        at: BASE_TS + 1_800,
        actor: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);

    let mid1 = message_id(CHAT_JID, "mine-1");
    assert_eq!(
        app.session.receipt_log.get(&mid1),
        Some(&vec![
            (ReceiptKind::Sent, fmt_time(BASE_TS + 600)),
            (ReceiptKind::Delivered, fmt_time(BASE_TS + 1_200)),
            (ReceiptKind::Read, fmt_time(BASE_TS + 1_800)),
        ]),
        "every receipt lands in the log, in order, with its own time"
    );
    let mid2 = message_id(CHAT_JID, "mine-2");
    assert_eq!(
        app.session.receipt_log.get(&mid2),
        Some(&vec![(ReceiptKind::Read, fmt_time(BASE_TS + 1_800))]),
        "the shared receipt logs once for the other message too"
    );
    let mine = stored_messages(&app).iter().find(|(_, m)| m.id == mid1).unwrap();
    assert_eq!(mine.1.delivery, Some(Delivery::Read), "the log and the ticks agree");
}

/// The log is bounded per message: a
/// long receipt history keeps only the newest entries.
#[test]
pub(super) fn receipt_log_keeps_only_the_newest_entries() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "mine-1", CHAT_JID, None, "tracked", BASE_TS, true,
    )))
    .unwrap();
    for i in 0..40i64 {
        tx.send(BackendEvent::Receipt {
            chat_jid: CHAT_JID.to_owned(),
            message_ids: vec!["mine-1".to_owned()],
            kind: ReceiptKind::Delivered,
            at: BASE_TS + i * 60,
            actor: None,
        })
        .unwrap();
    }
    drain_all(&mut app, &ctx);
    let log = app.session.receipt_log.get(&message_id(CHAT_JID, "mine-1")).unwrap();
    assert_eq!(log.len(), 32, "the log is capped");
    assert_eq!(
        log.first(),
        Some(&(ReceiptKind::Delivered, fmt_time(BASE_TS + 8 * 60))),
        "the oldest entries drain away"
    );
    assert_eq!(log.last(), Some(&(ReceiptKind::Delivered, fmt_time(BASE_TS + 39 * 60))));
}

/// The log's size cap drops the oldest histories
/// and keeps the recent ones.
#[test]
pub(super) fn receipt_log_cap_drops_oldest_and_keeps_recent() {
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    for id in 0..4_100u64 {
        app.session.receipt_log.insert(id, vec![(ReceiptKind::Read, "09:05".to_owned())]);
        app.session.receipt_log_order.push_back(id);
    }
    app.prune_receipt_log();
    assert_eq!(app.session.receipt_log.len(), 4_096);
    for dropped in 0..4u64 {
        assert!(!app.session.receipt_log.contains_key(&dropped), "oldest {dropped} dropped");
    }
    assert!(app.session.receipt_log.contains_key(&4), "the fifth history survives");
    assert!(app.session.receipt_log.contains_key(&4_099), "the newest history survives");
    // A stale slot in the order queue (a forgotten
    // message) does not stall or corrupt the prune.
    app.session.receipt_log_order.push_front(999_999);
    app.session.receipt_log.insert(500_000, vec![(ReceiptKind::Read, "09:06".to_owned())]);
    app.session.receipt_log_order.push_back(500_000);
    app.prune_receipt_log();
    assert_eq!(app.session.receipt_log.len(), 4_096);
    assert!(app.session.receipt_log.contains_key(&500_000));
}

/// Incoming typing: a TypingReceived event marks the chat
/// (the conversation header and the chat list read the
/// mark's freshness, under six seconds), and the matching
/// stop event clears it, per chat.
#[test]
pub(super) fn typing_received_marks_and_clears_per_chat() {
    const OTHER_JID: &str = "6289999999999@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let other_id = jid_id(OTHER_JID);
    tx.send(BackendEvent::TypingReceived { chat_jid: CHAT_JID.to_owned(), typing: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live_typing.get(&chat_id).is_some_and(|at| at.elapsed().as_secs() < 6),
        "a fresh mark is what the header's typing label reads"
    );
    tx.send(BackendEvent::TypingReceived { chat_jid: OTHER_JID.to_owned(), typing: true }).unwrap();
    tx.send(BackendEvent::TypingReceived { chat_jid: CHAT_JID.to_owned(), typing: false }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.live_typing.contains_key(&chat_id), "the stop event clears the mark");
    assert!(app.session.live_typing.contains_key(&other_id), "the other chat keeps its own mark");
}

/// v1.6.8: the older-history state machine (design
/// standard section 22): firing anchors on the oldest
/// archived message and marks the chat fetching; a landed
/// page returns it to idle, the end of history latches it
/// exhausted, and a failure returns it to idle without
/// latching, so a later scroll can retry.
#[test]
pub(super) fn history_fetch_state_moves_with_the_outcome_events() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(incoming("m2", BASE_TS + 200)).unwrap();
    tx.send(incoming("m1", BASE_TS + 100)).unwrap();
    drain_all(&mut app, &ctx);
    let id = jid_id(CHAT_JID);
    app.select_chat_now(id);
    while cmd_rx.try_recv().is_ok() {}
    app.request_older_page(id);
    {
        let session = app.session.live.as_ref().unwrap();
        assert_eq!(session.history.get(&id), Some(&HistoryFetch::Fetching));
        assert!(!session.history_armed.contains(&id), "firing disarms the trigger");
    }
    let mut fetch_cmd = None;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if matches!(cmd, BackendCommand::FetchOlderMessages { .. }) {
            fetch_cmd = Some(cmd);
        }
    }
    match fetch_cmd {
        Some(BackendCommand::FetchOlderMessages {
            chat_jid,
            oldest_message_id,
            oldest_from_me,
            oldest_timestamp_ms,
        }) => {
            assert_eq!(chat_jid, CHAT_JID);
            assert_eq!(oldest_message_id, "m1", "the anchor is the oldest message on hand");
            assert!(!oldest_from_me);
            assert_eq!(oldest_timestamp_ms, (BASE_TS + 100) * 1000);
        }
        other => panic!("expected a fetch command, got {other:?}"),
    }
    // A page with more behind it: back to idle.
    tx.send(BackendEvent::HistoryPageFetched {
        chat_jid: CHAT_JID.to_owned(),
        added: 50,
        end_of_history: false,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.session.live.as_ref().unwrap().history.contains_key(&id),
        "a landed page idles the chat"
    );
    // A failure: idle too, never latched, and surfaced
    // because the chat is the one on screen.
    app.request_older_page(id);
    tx.send(BackendEvent::HistoryFetchFailed {
        chat_jid: CHAT_JID.to_owned(),
        message: "no answer".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.session.live.as_ref().unwrap().history.contains_key(&id),
        "a failure idles the chat"
    );
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.kind),
        Some(crate::state::NoticeKind::Error),
        "the failure is surfaced for the open chat"
    );
    // The end of history latches for the session.
    app.request_older_page(id);
    tx.send(BackendEvent::HistoryPageFetched {
        chat_jid: CHAT_JID.to_owned(),
        added: 0,
        end_of_history: true,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.live.as_ref().unwrap().history.get(&id),
        Some(&HistoryFetch::Exhausted),
        "the end of history latches"
    );
}

/// v1.6.8: a resolved number opens the person's chat (design standard section 23): a new person enters
/// through the upsert path and is selected; a person the roster already holds, under either address form, is selected as-is and never duplicated or renamed.
#[test]
pub(super) fn contact_resolved_opens_one_chat_per_person() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let dm_chat = |jid: &str, title: &str| LiveChat {
        jid: jid.to_owned(),
        title: title.to_owned(),
        kind: LiveChatKind::Dm,
        preview: String::new(),
        preview_sender: None,
        timestamp: 0,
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
    };
    app.panels.new_chat.open = true;
    // The lookup the resolution answers: the real flow always has the typed number in flight (set by start_new_chat_lookup) before a resolution can arrive, and the handler correlates the two.
    app.panels.new_chat.checking = Some("10000000007".to_owned());
    tx.send(BackendEvent::ContactResolved {
        chat: dm_chat("10000000007@s.whatsapp.net", "Emma Wilson"),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let emma_id = jid_id("10000000007@s.whatsapp.net");
    assert_eq!(app.chatlist.selected_chat, emma_id, "the resolved chat opens");
    assert!(!app.panels.new_chat.open, "the dialog closes on resolution");
    assert_eq!(chat_of(&app, emma_id).title, "Emma Wilson");
    // The roster person, resolved under their other
    // address form: the existing chat is selected, no
    // second chat appears, its known title stands.
    app.panels.new_chat.open = true;
    app.panels.new_chat.checking = Some("10000000001".to_owned());
    tx.send(BackendEvent::ContactResolved {
        chat: dm_chat("10000000001@s.whatsapp.net", "+10000000001"),
        alt_jid: Some(CHAT_JID.to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.chatlist.selected_chat, jid_id(CHAT_JID), "the roster chat opens");
    assert!(
        app.chatlist.chats.iter().all(|c| c.id != jid_id("10000000001@s.whatsapp.net")),
        "no duplicate chat for the same person"
    );
    assert_eq!(chat_of(&app, jid_id(CHAT_JID)).title, "Sender", "the known title stands");
}

/// v1.6.8: lookup outcomes move only the dialog state that
/// asked (section 23): not-found is recorded as its own
/// outcome, and a stale failure for a replaced input is
/// ignored.
#[test]
pub(super) fn lookup_outcomes_move_only_the_dialog_that_asked() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.phone = "999999999".to_owned();
    app.start_new_chat_lookup();
    assert_eq!(app.panels.new_chat.checking.as_deref(), Some("999999999"));
    tx.send(BackendEvent::ContactNotFound { phone: "999999999".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.new_chat.not_found.as_deref(), Some("999999999"));
    assert!(app.panels.new_chat.checking.is_none());
    assert!(app.panels.new_chat.error.is_none(), "not found is not an error");
    app.panels.new_chat.phone = "10000000007".to_owned();
    app.start_new_chat_lookup();
    tx.send(BackendEvent::ContactLookupFailed {
        phone: "999999999".to_owned(),
        message: "stale".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.new_chat.error.is_none(), "a stale outcome changes nothing");
    assert_eq!(app.panels.new_chat.checking.as_deref(), Some("10000000007"));
}

/// The dialpad's confirm path in live mode: a number
/// typed on the keypad (through the same press rule the
/// panel applies) that passes the seven-digit threshold
/// dispatches exactly one LookupContact with the number
/// as typed when the panel's start action runs, and the
/// lookup state lands on the dialog.
#[test]
pub(super) fn dialpad_typed_number_dispatches_the_lookup_in_live_mode() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::Dialpad;
    for key in ["+", "6", "2", "8", "1", "2", "3", "4", "5"] {
        crate::live::dialpad_press(&mut app.panels.new_chat.phone, key);
    }
    assert_eq!(app.panels.new_chat.phone, "+62812345");
    assert!(crate::live::dialpad_can_submit(&app.panels.new_chat.phone), "nine digits pass");
    app.do_new_contact_message();
    assert_eq!(app.panels.new_chat.checking.as_deref(), Some("+62812345"));
    match cmd_rx.try_recv() {
        Ok(BackendCommand::LookupContact { phone }) => {
            assert_eq!(phone, "+62812345");
        }
        other => panic!("the dialpad confirm dispatches one lookup, got {other:?}"),
    }
    assert!(cmd_rx.try_recv().is_err(), "exactly one command leaves");
}

/// The new-contact form's Save action dispatches exactly
/// one SaveContact with the names as collected, and the
/// landed save continues into the lookup that opens the
/// chat: the two backend steps read as the one action the
/// button promises.
#[test]
pub(super) fn new_contact_save_dispatches_then_saved_opens_the_chat() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
    app.panels.new_chat.phone = "+1 (000) 000-0099".to_owned();
    app.panels.new_chat.first_name = "Nadia".to_owned();
    app.panels.new_chat.surname = "Rahman".to_owned();
    app.panels.new_chat.also_save = true;
    app.do_new_contact_save();
    match cmd_rx.try_recv() {
        Ok(BackendCommand::SaveContact {
            phone,
            full_name,
            first_name,
            save_on_primary,
            request_id,
        }) => {
            assert_eq!(phone, "+1 (000) 000-0099");
            assert_eq!(full_name, "Nadia Rahman");
            assert_eq!(first_name, "Nadia");
            assert!(save_on_primary);
            assert_eq!(request_id, 1, "the session's first save carries id 1");
        }
        other => panic!("expected a SaveContact, got {other:?}"),
    }
    assert_eq!(app.panels.new_chat.saving, Some(("+1 (000) 000-0099".to_owned(), 1)));
    assert!(cmd_rx.try_recv().is_err(), "nothing else leaves before the save answers");
    tx.send(BackendEvent::ContactSaved { phone: "+1 (000) 000-0099".to_owned(), request_id: 1 })
        .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.new_chat.saving.is_none(), "the save flag clears");
    match cmd_rx.try_recv() {
        Ok(BackendCommand::LookupContact { phone }) => {
            assert_eq!(phone, "+1 (000) 000-0099");
        }
        other => panic!("expected the follow-up LookupContact, got {other:?}"),
    }
    assert_eq!(app.panels.new_chat.checking.as_deref(), Some("+1 (000) 000-0099"));
}

/// A backend crash between the save dispatch and its
/// answer releases the saving flag at the run boundary:
/// the restarted run's form must not sit on its saving
/// text forever, the draft stays for a manual retry,
/// and the write is not replayed (it may have landed).
#[test]
pub(super) fn a_contact_save_on_a_dead_run_releases_its_flag_at_the_boundary() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
    app.panels.new_chat.phone = "+1 (000) 000-0099".to_owned();
    app.panels.new_chat.first_name = "Nadia".to_owned();
    app.panels.new_chat.surname = "Rahman".to_owned();
    app.panels.new_chat.also_save = true;
    app.do_new_contact_save();
    assert_eq!(
        app.panels.new_chat.saving,
        Some(("+1 (000) 000-0099".to_owned(), 1)),
        "control: the save is in flight"
    );
    assert!(
        matches!(cmd_rx.try_recv(), Ok(BackendCommand::SaveContact { .. })),
        "control: the save left before the crash"
    );
    tx.send(BackendEvent::Crashed { summary: "worker died".to_owned(), restarted: true }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.new_chat.saving.is_none(), "the saving flag releases with the dead run");
    assert_eq!(app.panels.new_chat.first_name, "Nadia", "the draft stays for a manual retry");
    while let Ok(cmd) = cmd_rx.try_recv() {
        assert!(
            !matches!(cmd, BackendCommand::SaveContact { .. }),
            "the save is not replayed after the restart"
        );
    }
}

/// The form's Message action starts the chat through the
/// lookup alone: no save leaves, even with the name
/// fields filled.
#[test]
pub(super) fn new_contact_message_looks_up_without_saving() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
    app.panels.new_chat.phone = "10000000099".to_owned();
    app.panels.new_chat.first_name = "Nadia".to_owned();
    app.do_new_contact_message();
    match cmd_rx.try_recv() {
        Ok(BackendCommand::LookupContact { phone }) => {
            assert_eq!(phone, "10000000099");
        }
        other => panic!("expected a LookupContact, got {other:?}"),
    }
    assert!(cmd_rx.try_recv().is_err(), "no save follows a Message");
    assert!(app.panels.new_chat.saving.is_none());
}

/// A failed save stays in the form with its reason, and
/// only the form's own outstanding save can fail it: a
/// stale failure for a replaced input changes nothing. A
/// save with no first name never leaves at all.
#[test]
pub(super) fn new_contact_save_failure_stays_in_the_form() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
    app.panels.new_chat.phone = "10000000099".to_owned();
    // No first name yet: the save refuses locally.
    app.do_new_contact_save();
    assert!(cmd_rx.try_recv().is_err(), "a nameless save never leaves");
    assert!(app.panels.new_chat.save_error.is_some(), "the refusal says why");
    app.panels.new_chat.first_name = "Nadia".to_owned();
    app.do_new_contact_save();
    assert!(matches!(cmd_rx.try_recv(), Ok(BackendCommand::SaveContact { .. })));
    assert_eq!(app.panels.new_chat.saving, Some(("10000000099".to_owned(), 1)));
    // A failure for another number is not this form's.
    tx.send(BackendEvent::ContactSaveFailed {
        phone: "10000000007".to_owned(),
        message: "stale".to_owned(),
        request_id: 1,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.new_chat.saving, Some(("10000000099".to_owned(), 1)));
    assert!(app.panels.new_chat.save_error.is_none(), "a stale failure changes nothing");
    // Neither is a failure for the same number under a
    // different request id (a late answer to an earlier,
    // abandoned save of the same number).
    tx.send(BackendEvent::ContactSaveFailed {
        phone: "10000000099".to_owned(),
        message: "stale".to_owned(),
        request_id: 99,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.new_chat.saving, Some(("10000000099".to_owned(), 1)));
    assert!(app.panels.new_chat.save_error.is_none(), "a stale failure changes nothing");
    tx.send(BackendEvent::ContactSaveFailed {
        phone: "10000000099".to_owned(),
        message: "the server refused".to_owned(),
        request_id: 1,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.new_chat.saving.is_none());
    assert_eq!(app.panels.new_chat.save_error.as_deref(), Some("the server refused"));
    assert!(app.panels.new_chat.open, "the form stays open on a failed save");
    assert_eq!(app.panels.new_chat.step, crate::state::NewChatStep::ContactForm);
    assert!(app.panels.new_chat.checking.is_none(), "no lookup follows a failed save");
}

/// v1.6.8: our own group picture write reconciles through
/// the avatar pipeline (section 23): the change event
/// drops every cached form of the picture, and a failure
/// surfaces as an error notice in the backend's words.
#[test]
pub(super) fn group_picture_events_invalidate_and_report() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::AvatarBytes {
        jid: CHAT_JID.to_owned(),
        picture_id: Some("pic-1".to_owned()),
        bytes: png_bytes(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.live.as_ref().unwrap().avatar_bytes.contains_key(CHAT_JID));
    tx.send(BackendEvent::GroupPictureChanged { chat_jid: CHAT_JID.to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        assert!(!session.avatar_bytes.contains_key(CHAT_JID), "the cached picture drops");
        assert!(
            session.store.as_ref().unwrap().avatar(CHAT_JID).unwrap().is_none(),
            "and its archive row"
        );
    }
    assert_eq!(
        app.shell.notice.as_ref().map(|n| n.kind),
        Some(crate::state::NoticeKind::Info),
        "the landed write confirms"
    );
    tx.send(BackendEvent::GroupPictureFailed {
        chat_jid: CHAT_JID.to_owned(),
        message: "refused".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let notice = app.shell.notice.as_ref().expect("the failure surfaces");
    assert_eq!(notice.kind, crate::state::NoticeKind::Error);
    assert_eq!(notice.text, "refused");
}

pub(super) fn dm_upsert(jid: &str) -> BackendEvent {
    BackendEvent::ChatUpsert(LiveChat {
        jid: jid.to_owned(),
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

pub(super) fn chat_of(app: &App, id: u64) -> Chat {
    app.chatlist.chats.iter().find(|c| c.id == id).expect("the chat exists").clone()
}

/// The live conversion must not invent a header
/// line. Every live kind converts with an empty subtitle;
/// the header derives its line from live state instead.
#[test]
pub(super) fn live_conversion_carries_no_subtitle() {
    for kind in [LiveChatKind::Dm, LiveChatKind::Group, LiveChatKind::Channel] {
        let chat = to_chat(&LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind,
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
        });
        assert!(chat.subtitle.is_empty(), "{kind:?} carries no invented subtitle");
    }
}

/// Opening a DM subscribes to the contact's
/// presence, and the backend's reports drive the header
/// line: online, then a last seen carrying the real
/// instant, then nothing when last seen is hidden.
#[test]
pub(super) fn presence_watch_subscribes_and_reports_drive_the_header_line() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.selected_chat = chat_id;
    app.poll_backend(&ctx);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPresenceSubscription {
            chat_jid: CHAT_JID.to_owned(),
            subscribed: true,
        }),
        "opening the DM subscribes to the contact's presence"
    );
    let chat = chat_of(&app, chat_id);
    assert_eq!(app.header_subtitle(&chat), "", "nothing shows before the first report");

    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: true,
        last_seen: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.header_subtitle(&chat), "online");

    // Offline, last seen at 01:00 today (UTC, the grid the
    // app's clock labels use): the line names that instant.
    let now = i64::try_from(crate::state::now_unix()).unwrap();
    let seen = now.div_euclid(86_400) * 86_400 + 3_600;
    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: false,
        last_seen: Some(seen),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.header_subtitle(&chat),
        format!("last seen today at {}", fmt_time(seen)),
        "the last-seen line carries the reported instant"
    );

    // Offline with the last seen hidden by the contact's
    // privacy settings: there is nothing truthful to show.
    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: false,
        last_seen: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.header_subtitle(&chat), "");
}

/// The watch follows the open chat. Leaving a
/// chat unsubscribes it and drops its reported presence, so
/// an "online" nobody is receiving updates for can never
/// linger.
#[test]
pub(super) fn presence_watch_follows_the_open_chat_and_drops_stale_state() {
    const OTHER_JID: &str = "6289999999999@s.whatsapp.net";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    tx.send(dm_upsert(OTHER_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let first = jid_id(CHAT_JID);
    let second = jid_id(OTHER_JID);
    app.chatlist.selected_chat = first;
    app.poll_backend(&ctx);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPresenceSubscription {
            chat_jid: CHAT_JID.to_owned(),
            subscribed: true,
        })
    );
    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: true,
        last_seen: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let first_chat = chat_of(&app, first);
    assert_eq!(app.header_subtitle(&first_chat), "online");

    app.chatlist.selected_chat = second;
    app.poll_backend(&ctx);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPresenceSubscription {
            chat_jid: CHAT_JID.to_owned(),
            subscribed: false,
        }),
        "leaving the chat unsubscribes it"
    );
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::SetPresenceSubscription {
            chat_jid: OTHER_JID.to_owned(),
            subscribed: true,
        }),
        "the newly open chat is subscribed instead"
    );
    assert_eq!(app.header_subtitle(&first_chat), "", "the left chat's presence is dropped");
    assert!(!app.session.live_presence.contains_key(&first));

    // A late report for the chat nobody watches anymore is
    // not stored either.
    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: true,
        last_seen: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.live_presence.contains_key(&first), "unwatched reports are not stored");
}

/// Losing the connection drops reported presence.
/// An "online" the feed can no longer back must not survive
/// the outage on screen.
#[test]
pub(super) fn connection_loss_drops_reported_presence() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(dm_upsert(CHAT_JID)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    app.chatlist.selected_chat = chat_id;
    app.poll_backend(&ctx);
    tx.send(BackendEvent::PresenceReceived {
        chat_jid: CHAT_JID.to_owned(),
        online: true,
        last_seen: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let chat = chat_of(&app, chat_id);
    assert_eq!(app.header_subtitle(&chat), "online");
    tx.send(BackendEvent::ConnectionLost { reason: "test outage".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.header_subtitle(&chat), "", "presence does not outlive its connection");
    assert!(app.session.live_presence.is_empty());
}

/// A live group's header line is the real member
/// count from the fetched member list. Opening the group
/// asks for the list once; before it arrives the line is
/// empty.
#[test]
pub(super) fn group_header_line_counts_the_fetched_members() {
    const GROUP_JID: &str = "120207777777777777@g.us";
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: GROUP_JID.to_owned(),
        title: "Group".to_owned(),
        kind: LiveChatKind::Group,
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
    let group_id = jid_id(GROUP_JID);
    app.chatlist.selected_chat = group_id;
    app.poll_backend(&ctx);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(BackendCommand::FetchGroupMembers { chat_jid: GROUP_JID.to_owned() }),
        "opening the group asks for its member list"
    );
    let chat = chat_of(&app, group_id);
    assert_eq!(app.header_subtitle(&chat), "", "no count before the list arrives");
    tx.send(BackendEvent::GroupMembers {
        chat_jid: GROUP_JID.to_owned(),
        members: vec![
            ("6281111111111@s.whatsapp.net".to_owned(), "Alice Johnson".to_owned(), true, None),
            ("6282222222222@s.whatsapp.net".to_owned(), "Bob Carter".to_owned(), false, None),
            ("6283333333333@s.whatsapp.net".to_owned(), "Carol Danvers".to_owned(), false, None),
        ],
        own_admin: false,
        own_label: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.header_subtitle(&chat), "3 members");
}

/// The last-seen label names today and yesterday
/// with their word and older reports with the full date,
/// always with the report's own clock time.
#[test]
pub(super) fn last_seen_label_names_today_yesterday_and_older_days() {
    let now = i64::try_from(crate::state::now_unix()).unwrap();
    let day_start = now.div_euclid(86_400) * 86_400;
    let today = day_start + 3_600;
    assert_eq!(last_seen_label(today), format!("last seen today at {}", fmt_time(today)));
    let yesterday = day_start - 3_600;
    assert_eq!(
        last_seen_label(yesterday),
        format!("last seen yesterday at {}", fmt_time(yesterday))
    );
    let older = day_start - 3 * 86_400 + 3_600;
    assert_eq!(
        last_seen_label(older),
        format!("last seen {} at {}", fmt_day(older), fmt_time(older))
    );
}

/// The notification flood scenario: on a real (non-fake)
/// session, a message stamped before the connection came up
/// is offline catch-up and must not queue an OS notification,
/// while a message stamped after it is live and must. Both
/// still land in the chat and raise the unread badge: only
/// the popup is gated.
#[test]
pub(super) fn history_catch_up_queues_no_notification_but_live_does() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    // The harness session runs the fake backend, whose
    // scripted clock exempts it from the history gate; this
    // test exercises the real-backend path.
    app.session.live.as_mut().unwrap().fake = false;
    app.chatlist.selected_chat = jid_id(CHAT_JID);
    tx.send(BackendEvent::Connected { account: "Test account".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.session.live.as_ref().unwrap().connected_at.is_some(),
        "the connect stamps the session clock"
    );

    let now = i64::try_from(crate::state::now_unix()).unwrap();
    tx.send(incoming("weekend-1", now - 7_200)).unwrap();
    tx.send(incoming("fresh-1", now + 120)).unwrap();
    drain_all(&mut app, &ctx);

    assert_eq!(stored_messages(&app).len(), 2, "history still lands in the chat");
    let chat = app.chatlist.chats.iter().find(|c| c.id == jid_id(CHAT_JID)).unwrap();
    assert_eq!(chat.unread, 2, "the badge counts history too");
    assert_eq!(app.session.pending_notifications.len(), 1, "only the live message queues a popup");
    assert_eq!(app.session.pending_notifications[0].body, "message fresh-1");
}

/// WhatsApp's archived rule: a message landing in a chat
/// that stays archived (keep-archived on, the default)
/// still queues its request, but the popup plan fires
/// nothing for it. The one exception WhatsApp keeps, a
/// group message that mentions the account holder, still
/// plans a popup.
#[test]
pub(super) fn archived_chat_plans_no_popup_but_a_mention_does() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let settings =
        crate::notify::NotifySettings { messages: true, groups: true, sound: false, preview: true };
    // A direct chat, archived after its first message.
    tx.send(incoming("a-1", BASE_TS)).unwrap();
    drain_all(&mut app, &ctx);
    let chat_id = jid_id(CHAT_JID);
    assert_eq!(app.session.pending_notifications.len(), 1, "the unarchived arrival queues");
    app.session.pending_notifications.clear();
    app.chatlist.chats.iter_mut().find(|c| c.id == chat_id).unwrap().archived = true;
    tx.send(incoming("a-2", BASE_TS + 60)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.session.pending_notifications.len(), 1, "the archived arrival still queues");
    assert!(
        crate::notify::plan_popups(settings, &app.session.pending_notifications, None).is_empty(),
        "but a chat that stays archived plans no popup"
    );

    // A group, archived the same way: a plain message
    // stays silent, a mention of the account holder does
    // not.
    let group_msg = |id: &str, body: &str, ts: i64| {
        LiveMessage::text(
            id,
            GROUP_JID,
            Some("Alice Johnson".to_owned()),
            body.to_owned(),
            ts,
            false,
        )
    };
    tx.send(BackendEvent::MessageUpsert(group_msg("g-1", "hello everyone", BASE_TS))).unwrap();
    drain_all(&mut app, &ctx);
    let group_id = jid_id(GROUP_JID);
    app.session.pending_notifications.clear();
    app.chatlist.chats.iter_mut().find(|c| c.id == group_id).unwrap().archived = true;
    tx.send(BackendEvent::MessageUpsert(group_msg("g-2", "any news?", BASE_TS + 60))).unwrap();
    let mut mention = group_msg("g-3", "ping", BASE_TS + 120);
    mention.mentions = vec![backend::fake::FAKE_OWN_JID.to_owned()];
    tx.send(BackendEvent::MessageUpsert(mention)).unwrap();
    drain_all(&mut app, &ctx);
    let popups = crate::notify::plan_popups(settings, &app.session.pending_notifications, None);
    assert_eq!(popups.len(), 1, "only the mention plans a popup: {popups:?}");
}

/// Privacy finding D5: member and join-request rows lead
/// with a name, never the raw phone number or the full JID.
/// The backend leaves the name empty when the server
/// rendered none; resolution falls back to names the session
/// already knows (a 1:1 chat's title, a message sender's
/// push name) and finally to a masked identifier.
const GROUP_JID: &str = "120207777777777777@g.us";
const ALICE_JID: &str = "6281111111111@s.whatsapp.net";
const BOB_JID: &str = "6282222222222@s.whatsapp.net";
const CAROL_JID: &str = "6283333333333@s.whatsapp.net";
const STRANGER_JID: &str = "6284444444444@s.whatsapp.net";
const LID_JID: &str = "555555555555555@lid";

/// Alice has a 1:1 chat (its title is her push name) and Bob
/// has spoken in the group (his push name rides his message).
pub(super) fn seed_named_people(
    app: &mut App,
    tx: &std::sync::mpsc::Sender<BackendEvent>,
    ctx: &egui::Context,
) {
    tx.send(BackendEvent::ChatUpsert(LiveChat {
        jid: ALICE_JID.to_owned(),
        title: "Alice Johnson".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "hi".to_owned(),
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
    let mut bob_msg = LiveMessage::text(
        "bob-1",
        GROUP_JID,
        Some("Bob Carter".to_owned()),
        "hello group".to_owned(),
        BASE_TS,
        false,
    );
    bob_msg.sender_jid = Some(BOB_JID.to_owned());
    tx.send(BackendEvent::MessageUpsert(bob_msg)).unwrap();
    drain_all(app, ctx);
}

#[test]
pub(super) fn member_rows_lead_with_names_and_mask_the_unknown() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    seed_named_people(&mut app, &tx, &ctx);
    tx.send(BackendEvent::GroupMembers {
        chat_jid: GROUP_JID.to_owned(),
        members: vec![
            (ALICE_JID.to_owned(), String::new(), false, None),
            (BOB_JID.to_owned(), String::new(), true, None),
            (CAROL_JID.to_owned(), "Carol Danvers".to_owned(), false, Some("Design".to_owned())),
            (STRANGER_JID.to_owned(), String::new(), false, None),
            (LID_JID.to_owned(), String::new(), false, None),
        ],
        own_admin: false,
        own_label: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let rows =
        app.panels.groups.live_members.get(&jid_id(GROUP_JID)).expect("the member rows are stored");
    assert_eq!(rows.len(), 5);
    // Resolved from the 1:1 chat title; the number is only
    // the secondary line under a real name.
    assert_eq!(rows[0].label, "Alice Johnson");
    assert_eq!(rows[0].detail.as_deref(), Some("+6281111111111"));
    assert!(!rows[0].admin);
    // Resolved from the push name on his group message; the
    // admin flag survives resolution.
    assert_eq!(rows[1].label, "Bob Carter");
    assert_eq!(rows[1].detail.as_deref(), Some("+6282222222222"));
    assert!(rows[1].admin);
    // The name the server rendered is carried through.
    assert_eq!(rows[2].label, "Carol Danvers");
    assert_eq!(rows[2].detail.as_deref(), Some("+6283333333333"));
    // Carol's member label rides her row; the
    // others have none.
    assert_eq!(rows[2].member_label.as_deref(), Some("Design"));
    assert_eq!(rows[0].member_label, None);
    // Unknown but number-addressed: the full formatted
    // number, the label the official client gives an
    // unsaved contact, and no second number line beneath
    // it.
    assert_eq!(rows[3].label, "+6284444444444");
    assert_eq!(rows[3].detail, None);
    // LID-addressed and unknown: masked without a plus, and
    // no number line at all.
    assert_eq!(rows[4].label, "555 ••• 5555");
    assert_eq!(rows[4].detail, None);
    for row in rows {
        assert!(!row.label.contains('@'), "no label is a JID: {}", row.label);
        assert_ne!(row.address, row.label, "the address is never the label");
    }
}

#[test]
pub(super) fn join_request_rows_use_the_same_label_rule() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    seed_named_people(&mut app, &tx, &ctx);
    tx.send(BackendEvent::JoinRequests {
        chat_jid: GROUP_JID.to_owned(),
        requests: vec![
            (BOB_JID.to_owned(), String::new()),
            (STRANGER_JID.to_owned(), String::new()),
        ],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let (_, rows) = app.panels.groups.join_requests.as_ref().expect("the requests are stored");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, "Bob Carter", "a requester who has spoken resolves to his name");
    assert_eq!(rows[1].1, "+6284444444444", "an unknown requester shows the full number");
    for (_, label) in rows {
        assert!(!label.contains('@'), "no request label is a JID: {label}");
    }
    // The JID survives as the review command's target.
    assert_eq!(rows[1].0, STRANGER_JID);
}

#[test]
pub(super) fn masked_identifier_strips_a_device_suffix() {
    assert_eq!(
        masked_identifier("6281234567890:21@s.whatsapp.net"),
        "+628 \u{2022}\u{2022}\u{2022} 7890"
    );
}

#[test]
pub(super) fn masked_identifier_never_shows_a_full_number_or_jid() {
    assert_eq!(masked_identifier("6281234567890@s.whatsapp.net"), "+628 ••• 7890");
    assert_eq!(masked_identifier("123456789012345@lid"), "123 ••• 2345");
    // Not phone-like: returned as the bare user part.
    assert_eq!(masked_identifier("12345@s.whatsapp.net"), "12345");
    let masked = masked_identifier(STRANGER_JID);
    assert!(!masked.contains("6284444444444"));
    assert!(!masked.contains('@'));
}

#[test]
pub(super) fn person_label_prefers_backend_then_known_then_masked() {
    let known = HashMap::from([(BOB_JID.to_owned(), "Bob Carter".to_owned())]);
    assert_eq!(
        resolve_person_label("Server Name", BOB_JID, &known),
        ("Server Name".to_owned(), true),
        "the carried name wins"
    );
    assert_eq!(
        resolve_person_label("", BOB_JID, &known),
        ("Bob Carter".to_owned(), true),
        "a known name fills an empty one"
    );
    assert_eq!(
        resolve_person_label("  ", STRANGER_JID, &known),
        ("+6284444444444".to_owned(), false),
        "nothing known means the full number for a number-addressed person"
    );
    assert_eq!(
        resolve_person_label("  ", LID_JID, &known),
        ("555 ••• 5555".to_owned(), false),
        "a LID with nothing known keeps the masked identifier"
    );
    // The detail line follows the label kind and the
    // address form.
    assert_eq!(member_detail(BOB_JID, true).as_deref(), Some("+6282222222222"));
    assert_eq!(member_detail(BOB_JID, false), None, "no detail line under a number label");
    assert_eq!(member_detail(LID_JID, true), None, "no number for a LID row");
}

#[test]
pub(super) fn server_masked_phone_is_an_unresolved_placeholder() {
    // The shape the owner saw as a chat title: country code
    // and last two digits visible, every middle digit one
    // mask glyph. Both glyph spellings count, and the shape
    // is a healable placeholder, never a name.
    for masked in [
        "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49",
        "+62\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}49",
    ] {
        assert!(is_server_masked_phone(masked), "recognised: {masked}");
        assert!(is_unresolved_identifier(masked), "healable: {masked}");
        assert_eq!(
            resolve_person_label(masked, STRANGER_JID, &HashMap::new()),
            ("+6284444444444".to_owned(), false),
            "a server-masked carried name is not a name: {masked}"
        );
    }
    assert!(!is_server_masked_phone("Maulana - IF'26"));
    assert!(!is_server_masked_phone("+6284444444444"), "a full number is not a mask");
    assert!(!is_unresolved_identifier("Deja Astana T_11261069"));
}

#[path = "community_query_tests.rs"]
mod community_query_tests;
