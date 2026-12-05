use super::*;
use crate::state::{App, Args};

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";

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
    // The fixture builds against a throwaway data home,
    // never the machine's real profile, and through the
    // no-live test constructor: this harness installs its
    // own session below, so App::new must not start a real
    // backend first (the shell fixtures' pattern). The
    // fixture holds the data-dir lock for the whole test
    // (the returned guard keeps it until the test ends),
    // so no other fixture can pin the override mid-test
    // and retarget this app's reads.
    let mut guard = backend::acquire_data_dir_lock();
    let temp_home = std::env::temp_dir().join("whatsheaven-mirror-pruning-test-home");
    let _ = std::fs::create_dir_all(&temp_home);
    guard.set_home(temp_home.clone());
    backend::set_data_dir_override(Some(temp_home));
    let mut app = App::new(Args::for_test(), &ctx);
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
    let (evt_tx, evt_rx) = std::sync::mpsc::channel::<BackendEvent>();
    app.session.live = Some(LiveSession {
        saved_contacts: std::collections::HashMap::new(),
        saved_contact_forms: std::collections::HashMap::new(),
        retired_contact_forms: std::collections::HashMap::new(),
        saved_contacts_report_step: 0,
        orphaned_contact_forms: std::collections::HashSet::new(),
        sync_finishing: false,
        chat_positions: std::collections::HashMap::new(),
        roster_generation: 0,
        archive_starred_generation: 0,
        pending_archive: None,
        channels: BackendChannels { commands: cmd_tx, events: evt_rx },
        status: LinkStatus::Linked,
        qr: None,
        qr_expires_at: None,
        pair_code: None,
        pair_code_at: None,
        account: "Test account".to_owned(),
        meta_ai_jid: None,
        connected_at: None,
        syncing: false,
        sync_last_activity: None,
        synced_once: false,
        sync_percent: None,
        sync_completed_at: None,
        seeded_unread: std::collections::HashSet::new(),
        msg_index: HashMap::new(),
        msg_index_complete: std::collections::HashSet::new(),
        ephemeral_index: std::collections::BTreeMap::new(),
        store: Some(store::Store::open_in_memory().unwrap()),
        jids: HashMap::new(),
        messages: HashMap::new(),
        times: HashMap::new(),
        passkey: None,
        passkey_ceremony: Default::default(),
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
        history_boundary: std::collections::HashSet::new(),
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
        poll_ballots: HashMap::new(),
        event_ballots: HashMap::new(),
    });
    app.session.live_mode = true;
    (app, evt_tx, ctx, cmd_rx, guard)
}

pub(super) fn drain_all(app: &mut App, ctx: &egui::Context) {
    for _ in 0..512 {
        app.poll_backend(ctx);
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

/// The one path that removes messages from the live mirror
/// (a disappearing message expiring) must take the message's
/// helper entries with it, and only that message's: every
/// per-message map is seeded for an expiring and a surviving
/// message, and after the pass the survivor's entries must
/// still resolve while the expired one's are all gone.
#[test]
pub(super) fn expiry_prunes_helper_entries_of_the_expired_message_only() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let old_mid = message_id(CHAT_JID, "old-pid");
    let new_mid = message_id(CHAT_JID, "new-pid");
    let old = Message { expires_at: 100, ..Message::mine(old_mid, "about to vanish", "09:00") };
    let new = Message { expires_at: 0, ..Message::mine(new_mid, "stays", "09:01") };
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(chat_id, CHAT_JID.to_owned());
        session.messages.insert(chat_id, vec![(1_000, old), (1_060, new)]);
        session.flags.insert(old_mid, store::FLAG_STARRED);
        session.flags.insert(new_mid, store::FLAG_STARRED);
    }
    for mid in [old_mid, new_mid] {
        let pid = if mid == old_mid { "old-pid" } else { "new-pid" };
        app.session.protocol_ids.insert(mid, pid.to_owned());
        app.session.sender_jids.insert(mid, "6281234567890@s.whatsapp.net".to_owned());
        app.session.receipt_log.insert(mid, vec![(ReceiptKind::Read, "09:05".to_owned())]);
        app.conversation.my_reactions.insert(mid, "thumbs-up".to_owned());
        app.conversation.reaction_actors.insert(
            format!("{chat_id}:{mid}"),
            HashMap::from([("Alice".to_owned(), "thumbs-up".to_owned())]),
        );
    }
    app.session.unread_live.insert(chat_id, vec!["old-pid".to_owned()]);

    app.expire_disappearing_messages(200);

    let session = app.session.live.as_ref().unwrap();
    let mirror = session.messages.get(&chat_id).unwrap();
    assert_eq!(mirror.len(), 1, "only the expired message leaves the mirror");
    assert_eq!(mirror[0].1.id, new_mid);
    assert!(!session.flags.contains_key(&old_mid), "expired flags are pruned");
    assert!(session.flags.contains_key(&new_mid), "surviving flags stay");
    for (map, mid) in
        [("protocol", old_mid), ("sender", old_mid), ("receipt", old_mid), ("mine", old_mid)]
    {
        let present = match map {
            "protocol" => app.session.protocol_ids.contains_key(&mid),
            "sender" => app.session.sender_jids.contains_key(&mid),
            "receipt" => app.session.receipt_log.contains_key(&mid),
            _ => app.conversation.my_reactions.contains_key(&mid),
        };
        assert!(!present, "the expired message's {map} entry is pruned");
    }
    assert!(
        !app.conversation.reaction_actors.contains_key(&format!("{chat_id}:{old_mid}")),
        "the expired message's reaction entry is pruned"
    );
    assert!(
        !app.session.unread_live.contains_key(&chat_id),
        "the expired message's pending read receipt is pruned with it"
    );

    // Lookups for the retained message still resolve, through
    // the same paths the UI uses: the protocol map itself,
    // the flag path that reads it to persist, and the quote
    // resolution for a reply aimed at the survivor.
    assert_eq!(app.session.protocol_ids.get(&new_mid).map(String::as_str), Some("new-pid"));
    assert_eq!(
        app.session.sender_jids.get(&new_mid).map(String::as_str),
        Some("6281234567890@s.whatsapp.net")
    );
    assert!(app.session.receipt_log.contains_key(&new_mid));
    assert!(app.conversation.my_reactions.contains_key(&new_mid));
    assert!(app.conversation.reaction_actors.contains_key(&format!("{chat_id}:{new_mid}")));
    app.set_live_flag(chat_id, new_mid, store::FLAG_PINNED_MESSAGE, true);
    assert_eq!(
        app.session.live.as_ref().unwrap().flags.get(&new_mid).copied().unwrap_or(0),
        store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
        "the flag path still finds the survivor's protocol id"
    );
    app.chatlist.selected_chat = chat_id;
    app.sync_conversation();
    app.conversation.composer.reply_to = Some((new_mid, "Sender".to_owned(), "stays".to_owned()));
    let quote = app.live_quote_for_reply().expect("a reply to the survivor still resolves");
    assert_eq!(quote.message_id, "new-pid");
    app.conversation.composer.reply_to = Some((old_mid, "Sender".to_owned(), "gone".to_owned()));
    assert!(
        app.live_quote_for_reply().is_none(),
        "a reply to the expired message resolves to nothing, as before"
    );
}

/// The expiry pass writes the refreshed preview through to
/// the archive chat row, not just the in-memory list: after
/// the newest message expires, the stored preview is the
/// newest survivor's body (a restart must not resurrect the
/// expired body), and when the last message expires the
/// stored preview empties with the mirror's.
#[test]
pub(super) fn expiry_writes_the_refreshed_preview_through_to_the_archive() {
    let (mut app, _tx, _ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let older_mid = message_id(CHAT_JID, "older-pid");
    let newer_mid = message_id(CHAT_JID, "newer-pid");
    let older =
        Message { expires_at: 300, ..Message::mine(older_mid, "older, expires later", "09:00") };
    let newer =
        Message { expires_at: 100, ..Message::mine(newer_mid, "newest, expires first", "09:01") };
    // The list row and the archive row both still preview
    // the newest message, as they did before the pass runs.
    let live_row = LiveChat {
        jid: CHAT_JID.to_owned(),
        title: "Sender".to_owned(),
        kind: LiveChatKind::Dm,
        preview: "newest, expires first".to_owned(),
        preview_sender: None,
        timestamp: 1_060,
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
    app.chatlist.chats.push(to_chat(&live_row));
    {
        let session = app.session.live.as_mut().unwrap();
        session.jids.insert(chat_id, CHAT_JID.to_owned());
        session.times.insert(chat_id, 1_060);
        session.messages.insert(chat_id, vec![(1_000, older), (1_060, newer)]);
        session.store.as_ref().unwrap().upsert_chat(&live_row).unwrap();
    }
    app.session.protocol_ids.insert(older_mid, "older-pid".to_owned());
    app.session.protocol_ids.insert(newer_mid, "newer-pid".to_owned());

    let mirror_preview =
        |app: &App| app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone();
    let stored_preview = |app: &App| {
        app.session
            .live
            .as_ref()
            .unwrap()
            .store
            .as_ref()
            .unwrap()
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.jid == CHAT_JID)
            .expect("the archive chat row stays")
            .preview
    };

    app.expire_disappearing_messages(200);
    assert_eq!(mirror_preview(&app), "older, expires later");
    assert_eq!(
        stored_preview(&app),
        "older, expires later",
        "the stored preview follows the newest survivor, not the expired message"
    );

    app.expire_disappearing_messages(400);
    assert_eq!(mirror_preview(&app), "");
    assert_eq!(stored_preview(&app), "", "with no survivors the stored preview empties too");
}

/// When the last actor removes their reaction, the
/// per-message actor entry itself is dropped, so the map
/// holds only messages with live reactions.
#[test]
pub(super) fn removing_the_last_reaction_drops_the_actor_entry() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "r1");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "r1",
        CHAT_JID,
        Some("Alice".to_owned()),
        "react to me",
        1_700_000_000,
        false,
    )))
    .unwrap();
    tx.send(BackendEvent::ReactionUpdate {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
        actor: "Alice".to_owned(),
        emoji: "thumbs-up".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let key = format!("{chat_id}:{mid}");
    assert!(
        app.conversation.reaction_actors.contains_key(&key),
        "the reaction registers its entry"
    );
    let mirror = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
    assert_eq!(mirror[0].1.reactions, vec![("thumbs-up".to_owned(), 1)]);

    tx.send(BackendEvent::ReactionUpdate {
        chat_jid: CHAT_JID.to_owned(),
        message_id: "r1".to_owned(),
        actor: "Alice".to_owned(),
        emoji: String::new(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.conversation.reaction_actors.contains_key(&key), "the emptied entry is dropped");
    let mirror = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
    assert!(mirror[0].1.reactions.is_empty(), "the mirror count still clears");
}

/// Toggling a flag off removes the in-memory entry (absence
/// and zero are the same to every reader) while the zero
/// itself is still persisted to the archive row.
#[test]
pub(super) fn clearing_the_last_flag_removes_the_entry_but_persists_zero() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    let chat_id = jid_id(CHAT_JID);
    let mid = message_id(CHAT_JID, "f1");
    tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
        "f1",
        CHAT_JID,
        Some("Sender".to_owned()),
        "star me",
        1_700_000_000,
        false,
    )))
    .unwrap();
    drain_all(&mut app, &ctx);

    app.set_live_flag(chat_id, mid, store::FLAG_STARRED, true);
    assert_eq!(
        app.session.live.as_ref().unwrap().flags.get(&mid).copied().unwrap_or(0),
        store::FLAG_STARRED
    );
    app.set_live_flag(chat_id, mid, store::FLAG_STARRED, false);
    assert!(
        !app.session.live.as_ref().unwrap().flags.contains_key(&mid),
        "a zeroed flag entry leaves the map"
    );
    let archived =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let row = archived.iter().find(|(m, _)| m.id == "f1").expect("the row is archived");
    assert_eq!(row.1, 0, "the archive row still records the cleared flag");
}

/// A poll creation as the backend delivers it in this
/// harness: three options, zero counts, and the creation
/// secret plus creator the translation layer extracted.
pub(super) fn poll_upsert(id: &str) -> LiveMessage {
    let mut msg =
        LiveMessage::text(id, CHAT_JID, Some("Alice".to_owned()), "Lunch?", 1_700_000_000, false);
    msg.kind = backend::LiveMessageKind::Poll {
        question: "Lunch?".to_owned(),
        options: vec![("Deli".to_owned(), 0), ("Sushi".to_owned(), 0), ("Delivery".to_owned(), 0)],
        multiple: true,
        my_votes: Vec::new(),
        correct: None,
    };
    msg.poll_secret = Some(vec![7u8; 32]);
    msg.poll_creator = Some(CHAT_JID.to_owned());
    msg
}

pub(super) fn poll_vote(id: &str, voter: &str, from_me: bool, selected: &[usize]) -> BackendEvent {
    BackendEvent::PollVote {
        chat_jid: CHAT_JID.to_owned(),
        message_id: id.to_owned(),
        voter_jid: voter.to_owned(),
        from_me,
        selected: selected.to_vec(),
    }
}

/// (counts, my_votes) of the poll in the mirror.
pub(super) fn mirror_poll(app: &App) -> (Vec<u32>, Vec<usize>) {
    let msg = app
        .session
        .live
        .as_ref()
        .unwrap()
        .messages
        .get(&jid_id(CHAT_JID))
        .expect("the chat has messages")
        .iter()
        .map(|(_, m)| m)
        .find(|m| matches!(m.kind, MessageKind::Poll { .. }))
        .expect("the poll is in the mirror");
    match &msg.kind {
        MessageKind::Poll { options, my_votes, .. } => {
            (options.iter().map(|(_, v)| *v).collect(), my_votes.clone())
        }
        _ => unreachable!(),
    }
}

/// (counts, my_votes, ballots) of one poll, read from the archive.
type ArchivedPoll = (Vec<u32>, Vec<usize>, Vec<(String, Vec<usize>)>);

pub(super) fn archived_poll(app: &App) -> ArchivedPoll {
    let rows =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let (msg, _) = rows
        .iter()
        .find(|(m, _)| matches!(m.kind, backend::LiveMessageKind::Poll { .. }))
        .expect("the poll is in the archive");
    match &msg.kind {
        backend::LiveMessageKind::Poll { options, my_votes, .. } => {
            (options.iter().map(|(_, v)| *v).collect(), my_votes.clone(), msg.poll_ballots.clone())
        }
        _ => unreachable!(),
    }
}

/// incoming votes aggregate onto the poll, in the
/// mirror and in the archive. A voter changing their
/// selection replaces their ballot (counts move, they do not
/// stack), and an empty selection retracts it.
#[test]
pub(super) fn poll_votes_aggregate_with_replacement_and_clear() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app).0, vec![0, 0, 0]);

    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app).0, vec![1, 0, 0]);

    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0, 2])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app).0, vec![1, 0, 1], "a changed vote replaces, not stacks");

    tx.send(poll_vote("poll-1", "10000000008@s.whatsapp.net", false, &[0])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app).0, vec![2, 0, 1]);

    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app).0, vec![1, 0, 0], "an empty selection retracts the ballot");

    let (counts, _mine, ballots) = archived_poll(&app);
    assert_eq!(counts, vec![1, 0, 0], "the archive carries the same tally");
    assert_eq!(
        ballots,
        vec![("10000000008@s.whatsapp.net".to_owned(), vec![0])],
        "and the one surviving ballot it was derived from"
    );
}

/// my vote is applied optimistically when I cast it
/// (what `vote_poll` does after sending the command); the
/// server's echo of the same ballot must not count it twice.
#[test]
pub(super) fn my_poll_vote_applies_once_when_the_echo_repeats_it() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
    drain_all(&mut app, &ctx);

    app.apply_poll_vote(CHAT_JID, "poll-1", "", true, &[1]);
    assert_eq!(mirror_poll(&app), (vec![0, 1, 0], vec![1]));

    tx.send(poll_vote("poll-1", "10000000000@s.whatsapp.net", true, &[1])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(mirror_poll(&app), (vec![0, 1, 0], vec![1]), "the echo changes nothing");
    let (counts, mine, _) = archived_poll(&app);
    assert_eq!((counts, mine), (vec![0, 1, 0], vec![1]), "and the archive agrees");
}

/// a vote for a poll whose chat is not loaded in
/// the mirror still lands, straight on the archived copy.
#[test]
pub(super) fn poll_vote_for_an_unloaded_chat_updates_the_archive() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
    drain_all(&mut app, &ctx);
    app.session.live.as_mut().unwrap().messages.remove(&jid_id(CHAT_JID));

    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[2])).unwrap();
    drain_all(&mut app, &ctx);
    let (counts, _mine, ballots) = archived_poll(&app);
    assert_eq!(counts, vec![0, 0, 1]);
    assert_eq!(ballots, vec![("10000000007@s.whatsapp.net".to_owned(), vec![2])]);
}

/// the ballots seeded from the archive at session
/// start (the load start_live performs) make the next vote
/// from the same voter replace their pre-restart ballot
/// instead of stacking on top of it.
#[test]
pub(super) fn seeded_ballots_make_the_next_vote_replace() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(archived_poll(&app).0, vec![1, 0, 0]);

    // The restart load, performed the way start_live performs
    // it: mirror rebuilt from the archive rows, ballot map
    // seeded from the archived ballots.
    {
        let session = app.session.live.as_mut().unwrap();
        let rows = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
        session.poll_ballots.clear();
        for (m, _) in &rows {
            if !m.poll_ballots.is_empty() {
                session.poll_ballots.insert(message_id(&m.chat_jid, &m.id), m.poll_ballots.clone());
            }
        }
        session.messages.insert(
            jid_id(CHAT_JID),
            rows.iter().map(|(m, flags)| (m.timestamp, to_message_with_flags(m, *flags))).collect(),
        );
    }

    tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[2])).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        mirror_poll(&app).0,
        vec![0, 0, 1],
        "the pre-restart ballot is replaced, not stacked"
    );
    assert_eq!(archived_poll(&app).0, vec![0, 0, 1]);
}

/// an archived poll that kept its creation secret
/// builds the registration command the next session sends to
/// the backend; anything without a kept secret builds none.
#[test]
pub(super) fn archived_poll_secret_builds_a_registration_command() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
    drain_all(&mut app, &ctx);

    let rows =
        app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
    let (msg, _) = rows.iter().find(|(m, _)| m.id == "poll-1").unwrap();
    let cmd = poll_secret_registration(msg).expect("the archived poll carries its secret");
    let BackendCommand::RegisterPollSecret { chat_jid, message_id, creator_jid, secret, options } =
        cmd
    else {
        panic!("the registration is a RegisterPollSecret command");
    };
    assert_eq!(chat_jid, CHAT_JID);
    assert_eq!(message_id, "poll-1");
    assert_eq!(creator_jid, CHAT_JID);
    assert_eq!(secret, vec![7u8; 32]);
    assert_eq!(options, vec!["Deli".to_owned(), "Sushi".to_owned(), "Delivery".to_owned()]);

    let plain = LiveMessage::text("t-1", CHAT_JID, None, "hi", 1_700_000_000, false);
    assert!(poll_secret_registration(&plain).is_none(), "no secret, no registration");
}
