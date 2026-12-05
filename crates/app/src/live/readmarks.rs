//! Mark-as-read actions: the row menu's Mark as read and
//! the chat-list menu's Mark all as read. Free functions
//! over the app rather than App methods in actions.rs,
//! which sits at its size fence.

use super::*;

/// Marks a chat as read from the list (the row menu's
/// Mark as read, and one step of Mark all as read): the
/// badge clears at once and persists through the archive,
/// and the wire state follows through the MarkChatRead
/// app-state patch, the same sync the engagement path
/// sends, so the account's other devices drop the badge
/// too. Per-message receipts are not sent from here: they
/// stay behind the read-by-action gate, and a later real
/// engagement in the chat flushes what is still queued.
/// A failed patch rolls nothing back (the MarkReadFailed
/// contract: the read really happened here, only the sync
/// failed, and the app shows the notice). Demo mode
/// applies the same local change with no command behind
/// it.
pub(crate) fn mark_chat_read(app: &mut crate::state::App, chat_id: u64) {
    // Dispatch first, the mark_chat_unread order: the
    // badge change below persists through the archive,
    // while the failure event can only answer a command
    // that left.
    if app.session.live.is_some() {
        if let Some(jid) = app.live_jid(chat_id) {
            if !app.send_backend_outcome(BackendCommand::MarkChatRead { chat_jid: jid }) {
                return;
            }
        }
    }
    app.apply_chat_read_changed(chat_id, true, 0);
}

/// Mark all as read (the chat-list menu): every chat
/// standing unread in the roster goes through
/// [`mark_chat_read`], so each one dispatches its own
/// patch and persists its own row. Locked chats are
/// skipped: their contents sit behind the lock code, and
/// a list-level sweep must not silently read what the
/// owner has not unlocked.
pub(crate) fn mark_all_chats_read(app: &mut crate::state::App) {
    let ids: Vec<u64> =
        app.chatlist.chats.iter().filter(|c| c.unread > 0 && !c.locked).map(|c| c.id).collect();
    for id in ids {
        mark_chat_read(app, id);
    }
}

#[cfg(test)]
mod readmark_tests {
    use super::*;
    use crate::state::{App, Args};

    const GROUP_JID: &str = "120363001234567890@g.us";
    const ALICE_JID: &str = "6281111111111@s.whatsapp.net";

    /// An app in live mode on a hand-fed backend channel,
    /// the same harness shape as the other live test
    /// modules.
    fn live_app() -> (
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
        app.session.live_start_error = None;
        app.session.logged_out = false;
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
            seeded_unread: std::collections::HashSet::new(),
            msg_index: HashMap::new(),
            msg_index_complete: std::collections::HashSet::new(),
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
            poll_ballots: HashMap::new(),
            event_ballots: HashMap::new(),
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
        });
        app.session.live_mode = true;
        (app, evt_tx, ctx, cmd_rx)
    }

    fn drain_all(app: &mut App, ctx: &egui::Context) {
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
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the event queue did not drain");
    }

    fn sent_commands(cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// Feeds one message into the live mirror and opens
    /// its chat, returning the app message ID.
    fn open_message(
        app: &mut App,
        tx: &std::sync::mpsc::Sender<BackendEvent>,
        ctx: &egui::Context,
        msg: LiveMessage,
    ) -> u64 {
        let chat_jid = msg.chat_jid.clone();
        let proto = msg.id.clone();
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
        drain_all(app, ctx);
        app.chatlist.selected_chat = jid_id(&chat_jid);
        app.sync_conversation();
        message_id(&chat_jid, &proto)
    }

    fn alice_group_message() -> LiveMessage {
        let mut msg = LiveMessage::text(
            "g1",
            GROUP_JID,
            Some("Alice".to_owned()),
            "hello group",
            1_700_000_000,
            false,
        );
        msg.sender_jid = Some(ALICE_JID.to_owned());
        msg
    }

    /// Section 24: mark as read (the row menu's inverse of
    /// mark as unread, and Mark all as read's step) clears
    /// the badge at once, persists the zero in the archive,
    /// and sends the MarkChatRead app-state patch.
    #[test]
    fn mark_read_clears_and_persists_the_badge() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let _mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        let chat_id = jid_id(GROUP_JID);
        app.apply_chat_read_changed(chat_id, false, 3);
        assert_eq!(app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(0, |c| c.unread), 3);
        mark_chat_read(&mut app, chat_id);
        assert_eq!(
            app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
            0,
            "the badge clears"
        );
        let store = app.session.live.as_ref().unwrap().store.as_ref().unwrap();
        let archived = store.chats().unwrap();
        assert_eq!(
            archived.iter().find(|c| c.jid == GROUP_JID).map_or(9, |c| c.unread),
            0,
            "the archive row carries the zero"
        );
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.iter().any(
                |c| matches!(c, BackendCommand::MarkChatRead { chat_jid } if chat_jid == GROUP_JID)
            ),
            "the mark-read patch is sent: {sent:?}"
        );
    }

    /// Section 24: Mark all as read sweeps every unread
    /// chat through mark as read, but never reaches into
    /// the locked folder: a locked chat keeps its badge
    /// until it is unlocked.
    #[test]
    fn mark_all_read_sweeps_unread_and_skips_locked() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let _mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        let chat_id = jid_id(GROUP_JID);
        app.apply_chat_read_changed(chat_id, false, 2);
        if let Some(c) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            c.locked = true;
        }
        mark_all_chats_read(&mut app);
        assert_eq!(
            app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(0, |c| c.unread),
            2,
            "the locked chat keeps its badge through the sweep"
        );
        if let Some(c) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            c.locked = false;
        }
        mark_all_chats_read(&mut app);
        assert_eq!(
            app.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(9, |c| c.unread),
            0,
            "unlocked, the sweep clears the badge"
        );
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.iter().any(
                |c| matches!(c, BackendCommand::MarkChatRead { chat_jid } if chat_jid == GROUP_JID)
            ),
            "the sweep sends the patch: {sent:?}"
        );
    }
}
