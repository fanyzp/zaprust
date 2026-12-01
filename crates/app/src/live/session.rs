//! Session lifecycle and the outbound path: starting and
//! ending the live session, the backend command channel, the
//! pair code, the presence watch, and sending.

use super::*;

mod pending_waits;
mod session_mirrors;

/// Whether the window is currently visible, as last
/// reported by the shell's per-frame check: the
/// backend wake hook reads it from the backend's threads,
/// where asking egui for the viewport state directly would
/// contend with the UI thread's own input lock. Starts
/// visible: before the first frame reports, visibility is
/// unknown and unknown counts as visible, today's behavior.
static WINDOW_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Records the window's visibility for the backend wake
/// hook: the shell calls this once per frame with the same
/// answer its own expiry gate uses.
pub(crate) fn note_window_visibility(visible: bool) {
    WINDOW_VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// Test-only dispatch failure injection for
    /// [`crate::state::App::send_backend_outcome`]: when armed
    /// with `Some(n)`, the n-th next backend send on this
    /// thread (counting from 0) reports failure without the
    /// command reaching the channel, exactly as a send on a
    /// channel whose receiver is gone does. This is the one
    /// deterministic way to fail a later send of a
    /// multi-dispatch operation: the command channel is a
    /// plain std mpsc channel, so from outside an operation
    /// nothing can drop the receiver between two back-to-back
    /// sends on the operation's own thread (the previous
    /// construction raced a spinning consumer against a 1
    /// microsecond window and could not be produced on a
    /// loaded machine in 200 attempts). The failure is
    /// injected at the send itself and then flows through
    /// the real error path (warn log, dispatch-failed
    /// notice, false return); the operation under test and
    /// its outcome gating stay fully production. Thread
    /// local, so parallel tests never consume each other's
    /// armed failure, and compiled out of release builds.
    pub(crate) static FAIL_BACKEND_SEND_AFTER: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Arms the test-only dispatch failure injection (see
/// `FAIL_BACKEND_SEND_AFTER`): the send that follows
/// `successes` further successful sends on this thread
/// fails as if the backend worker were gone.
#[cfg(test)]
pub(crate) fn fail_backend_send_after(successes: usize) {
    FAIL_BACKEND_SEND_AFTER.with(|slot| slot.set(Some(successes)));
}

impl crate::state::App {
    /// Start fresh after an unlock failure: the recovery the
    /// connect screen's failed-start panel offers once the user
    /// confirms (see `UiConfirm::StartFresh`). The stranded
    /// databases and key file are set aside into a backup
    /// folder, then a normal live start runs: with nothing left
    /// that a key must unlock, it mints a fresh key and links
    /// from zero. When the move itself fails, the failure is
    /// reported as a notice and the start error stays, so the
    /// panel keeps telling the truth about where things stand.
    pub(crate) fn start_fresh(&mut self, ctx: &egui::Context) {
        let data_dir = backend::data_dir();
        match move_stranded_data_aside(&data_dir) {
            Ok(_) => {
                self.session.live_start_error = None;
                self.shell.notice = None;
                self.start_live(ctx, false, false);
            }
            Err(e) => {
                self.shell.notice = Some(Notice::info(format!(
                    "WhatsHeaven could not set the old data aside, so nothing was changed. {e}"
                )));
            }
        }
    }

    /// Starts live mode: opens the archive, spawns the supervised
    /// backend, and kicks off the link flow. The archive itself
    /// is NOT loaded here: its read (every message of every
    /// chat) is the one proven structural startup cost, so it
    /// runs on a worker behind the first paint and
    /// lands through [`App::poll_archive_load`]; the first paint
    /// and the link flow never wait for it. Called from
    /// `App::new` for `--live`, and from the account modal's
    /// "Add account" for the in-app path.
    pub(crate) fn start_live(&mut self, ctx: &egui::Context, fake: bool, fake_auto: bool) {
        if self.session.live.is_some() {
            return;
        }
        let data_dir = backend::data_dir();
        // Both local databases are encrypted under one key from
        // the app key file (SEC-F01; see store::dbkey). Without the key neither can
        // open, and a real start does not try: it fails closed
        // before anything is spawned or opened, leaving the app
        // untouched so the user can retry.
        let key_result = store::load_or_create_key(&data_dir);
        let db_key = match key_decision(&key_result, fake) {
            KeyDecision::Run(key) => key,
            KeyDecision::Abort(message) => {
                // Recorded as state, not only as a notice: the
                // connect screen must present this failure instead
                // of a pairing surface for as long as no session
                // exists (the notice banner alone can be dismissed,
                // and the screen behind it must not fall through
                // to a demo QR with a waiting-for-scan status).
                self.session.live_start_error = Some(message.clone());
                self.shell.notice = Some(Notice::error(message));
                return;
            }
        };
        let archive = match &key_result {
            Ok(key) => store::Store::open(&data_dir.join("archive.db"), key),
            Err(e) => Err(store::StoreError::Io(std::io::Error::other(e.to_string()))),
        };
        if archive.is_ok() {
            crate::profiling::mark("live_store_open");
        }
        // The archive holds the user's chat history; keep it
        // owner-only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                data_dir.join("archive.db"),
                std::fs::Permissions::from_mode(0o600),
            );
        }
        let (store_opt, archive_note) = match archive {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("Chat archive unavailable: {e}"))),
        };
        if store_opt.is_some() {
            // The store is about to go to the archive-load worker; keep its
            // reopen coordinates so a load failure can open a fresh store on
            // the same file instead of leaving the session without one
            if let Ok(key) = &key_result {
                self.session.archive_reopen = Some((data_dir.join("archive.db"), *key));
            }
        }
        if let Some(store) = &store_opt {
            // The blocked set's persisted home is this encrypted archive. A
            // set already stored here is the last known truth and replaces whatever
            // the settings file's legacy copy said. With nothing
            // stored yet, a non-empty legacy copy (loaded from
            // settings.json at startup) migrates in, so blocks
            // made under an older build survive the move; from
            // here on the settings file never carries the set
            // again (settings_json omits it).
            match store.blocked_chats() {
                Ok(Some(ids)) => {
                    self.session.blocked_chats = ids.into_iter().collect();
                }
                Ok(None) if !self.session.blocked_chats.is_empty() => {
                    let mut ids: Vec<u64> = self.session.blocked_chats.iter().copied().collect();
                    ids.sort_unstable();
                    let _ = store.set_blocked_chats(&ids);
                }
                _ => {}
            }
            // The label and quick-reply sets' persisted home is
            // the same archive: the stored sets are the launch
            // seed the backend's sync events then correct.
            self.load_business_archive(store);
        }
        let repaint_ctx = ctx.clone();
        // The wake is visibility-aware: while the
        // window is hidden, a backend event does not need a
        // frame now, it needs the state applied by the next
        // one, so routine events ask for a delayed repaint
        // instead of an immediate one and a hidden window
        // stops burning frames on sync traffic. When the
        // window comes back, egui's own visibility change
        // raises a frame at once, so nothing waits for the
        // delay. An unknown visibility (no frame has reported
        // yet) defaults to visible, today's behavior.
        let wake: backend::WakeFn = std::sync::Arc::new(move || {
            if WINDOW_VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
                repaint_ctx.request_repaint();
            } else {
                repaint_ctx.request_repaint_after(std::time::Duration::from_secs(3));
            }
        });
        let config = BackendConfig { data_dir, account_id: "default".to_owned(), db_key };
        // The stored-session probe for the first paint: read
        // before the backend spawns, while the
        // answer still describes what the previous run left
        // behind. It only chooses the startup gate; the
        // backend's outcome events arbitrate the restore.
        self.session.stored_session = backend::stored_session_exists(&config);
        // Convert a plaintext session store left by an older
        // build before the backend opens it with the key. A
        // failure is kept and posted as an error once the
        // session exists, because a
        // store that could not be converted will fail the
        // backend's open too, and the user should see why.
        let conversion_error = if fake {
            None
        } else {
            store::encrypt_file_in_place(&config.session_db_path(), &config.db_key).err()
        };
        let channels = if fake {
            // The factory must build a fresh backend per (re)start.
            spawn_backend(
                move || {
                    Box::new(if fake_auto { FakeBackend::demo() } else { FakeBackend::waiting() })
                        as Box<dyn Backend>
                },
                config,
                wake,
            )
        } else {
            spawn_backend(|| Box::new(WhatsappBackend) as Box<dyn Backend>, config, wake)
        };
        let session = LiveSession {
            saved_contacts: std::collections::HashMap::new(),
            saved_contact_forms: std::collections::HashMap::new(),
            retired_contact_forms: std::collections::HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            sync_finishing: false,
            chat_positions: std::collections::HashMap::new(),
            roster_generation: 0,
            archive_starred_generation: 0,
            channels,
            status: LinkStatus::Starting,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            passkey: None,
            passkey_ceremony: Default::default(),
            account: String::new(),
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
            // The store starts unset: when it opened, it is
            // away with the archive-load worker and is installed
            // here when the snapshot lands (see poll_archive_load).
            // An archive that failed to open leaves it unset for
            // the session, exactly as before.
            store: None,
            pending_archive: None,
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake,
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
        };
        // Live mode never shows demo data: start from empty
        // and fill from the archive when its load lands.
        self.chatlist.chats = Vec::new();
        self.session.live = Some(session);
        // The pair-code shown latch is app level, so it is
        // reset here at session birth: every new
        // session starts on the number form, never on the
        // empty waiting tiles a previous session left behind.
        self.session.pair_code_shown = false;
        self.session.live_start_error = None;
        self.session.logged_out = false;
        if let Some(e) = conversion_error {
            self.shell.notice = Some(Notice::error(format!(
                "WhatsHeaven could not convert the stored session to its encrypted form: {e}"
            )));
        }
        if let Some(note) = archive_note {
            // An archive that failed to open is an error state,
            // not a footnote: the session is running without
            // its history and every archive write is being
            // skipped, so the failure is recorded as start
            // state (which the connect screen presents) and
            // posted as an error, never an info note.
            self.session.live_start_error = Some(note.clone());
            self.shell.notice = Some(Notice::error(note));
        }
        self.session.live_mode = true;
        // A new session never inherits a recording: cancel any
        // take in progress outright. A take recorded before
        // this session must not be sendable inside it.
        self.cancel_recording();
        // The link flow starts now, in parallel with the
        // archive load, instead of waiting behind it as it used
        // to: restoring a session should not cost the archive's
        // whole read before the backend even begins to connect.
        self.send_backend(BackendCommand::ConnectQr);
        if fake {
            self.trace_fake_script();
        }
        // The archive load itself: the
        // store goes to a worker thread, which reads the whole
        // archive into a snapshot and sends it back with the
        // store (see load_archive_snapshot). The session's
        // store slot stays empty until the snapshot lands, and
        // poll_backend holds event application meanwhile, so
        // nothing can write to or read from a half-loaded
        // archive. With no store (the archive failed to open)
        // there is nothing to load and no worker runs.
        if let Some(store) = store_opt {
            let (tx, rx) = std::sync::mpsc::channel();
            let wake_ctx = ctx.clone();
            self.session.archive_load_gen += 1;
            self.session.archive_load = Some(PendingArchiveLoad {
                rx,
                gen: self.session.archive_load_gen,
                started: std::time::Instant::now(),
            });
            let spawned = std::thread::Builder::new()
                .name("whatsheaven-archive-load".to_owned())
                .spawn(move || {
                    let _ = tx.send(load_archive_snapshot(store));
                    // Wake the UI so the snapshot applies on the
                    // next frame even when nothing else is asking
                    // for a repaint.
                    wake_ctx.request_repaint();
                });
            if spawned.is_err() {
                // The worker could not start and the store went
                // with it: fail the load into the same
                // archive-unavailable state as every other load
                // failure, rather than leaving a pending load
                // that can never land.
                self.session.archive_load = None;
                self.fail_archive_load("the archive load worker could not start");
            }
        }
    }

    /// Applies the deferred archive load when its snapshot
    /// lands, and fails it honestly when it never does. Called
    /// at the top of `poll_backend`, before any event is
    /// applied: while a load is in flight event application
    /// holds (see `poll_backend`), so the snapshot always lands
    /// on the untouched mirror, and no event can observe a
    /// half-loaded archive.
    pub(crate) fn poll_archive_load(&mut self) {
        // A staged apply in flight drives its next slice here:
        // the formal pending load the begin installed
        // stays open for the staging's whole lifetime, and this
        // branch runs before the channel checks below so the
        // watchdog and the disconnect path, which belong to the
        // worker phase, can never fire mid-staging. The slices
        // are infallible mirror writes, so a staging has no
        // failure path of its own: the only way it ends early
        // is the session ending, which drops it with the
        // session, exactly as a snapshot landing on a dead
        // session was dropped before.
        if self.session.live.as_ref().is_some_and(|session| session.pending_archive.is_some()) {
            self.advance_archive_apply();
            return;
        }
        let Some(pending) = &self.session.archive_load else {
            return;
        };
        if pending.gen != self.session.archive_load_gen {
            // A load from a superseded start: its snapshot (and
            // the store it carries) belongs to a session that no
            // longer exists. Drop it unapplied.
            self.session.archive_load = None;
            return;
        }
        match pending.rx.try_recv() {
            Ok(load) => {
                self.session.archive_load = None;
                self.begin_archive_apply(load);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                // The watchdog: a load that never lands must
                // not trap the session behind held events and a
                // missing store. Real loads take seconds even on
                // a large archive; two minutes is a wedge, not
                // a slow disk. The worker's late snapshot is
                // dropped with the receiver, store and all.
                if pending.started.elapsed() > ARCHIVE_LOAD_TIMEOUT {
                    self.session.archive_load = None;
                    self.fail_archive_load("the archive load did not finish in time");
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                // The worker died without reporting (a panic in
                // the read): the store went with it, so the
                // session continues without its archive, the
                // designed archive-unavailable state.
                self.session.archive_load = None;
                self.fail_archive_load("the archive load worker stopped");
            }
        }
    }

    /// Settles a deferred archive load that will never land.
    /// The history snapshot is lost, so the failure is recorded
    /// as start state, which the connect screen presents, with
    /// the wording an archive that failed to open uses. The
    /// store, though, is recovered: the one that went to the
    /// load worker never comes back, so a fresh store opens on
    /// the same file from the coordinates `start_live` kept.
    /// The archive runs in WAL mode and the worker only ever
    /// reads, so the fresh connection coexists with a wedged
    /// worker, and on the worker-death path the worker's
    /// connection is already gone. With a store installed,
    /// every archive write from here on lands again instead of
    /// being silently skipped for the rest of the session.
    /// Only when the reopen itself fails does
    /// the session stay in the presented archive-unavailable
    /// state, exactly like an archive that failed to open.
    fn fail_archive_load(&mut self, reason: &str) {
        if self.session.live.as_ref().is_some_and(|session| session.store.is_none()) {
            if let Some((path, key)) = &self.session.archive_reopen {
                if let Ok(store) = store::Store::open(path, key) {
                    if let Some(session) = &mut self.session.live {
                        session.store = Some(store);
                    }
                }
            }
        }
        let message = format!("Chat archive unavailable: {reason}");
        self.session.live_start_error = Some(message.clone());
        self.shell.notice = Some(Notice::error(message));
    }

    /// Begins installing one archive snapshot into the mirror:
    /// stage 0 of the staged apply. The chat list and
    /// the per-chat metadata (JIDs, activity times, DM names)
    /// land here, in the frame the snapshot arrives, so the
    /// list is usable immediately; the store is installed too,
    /// so archive writes work from here on. The messages
    /// themselves are NOT seeded here: they move into
    /// [`PendingArchiveApply`] on the session and are seeded
    /// slice by slice by [`App::advance_archive_apply`] on the
    /// following frames, so a large archive never costs one
    /// frame of O(total messages) on the UI thread.
    ///
    /// The event-ordering invariant survives the staging
    /// because `poll_backend` holds event application while
    /// `self.archive_load` is set, so this begin keeps a formal
    /// pending load open (a fresh channel whose sender the
    /// staging state holds, which therefore never delivers and
    /// never disconnects) until the last slice lands. Queued
    /// backend events still apply only after the snapshot is
    /// fully installed, in their original order, and the
    /// restore gate keeps presenting the load as in flight for
    /// exactly as long as it did before.
    fn begin_archive_apply(&mut self, load: ArchiveLoad) {
        let ArchiveLoad { store, avatars, chats, messages, call_records, problems } = load;
        let Some(mut session) = self.session.live.take() else {
            // The session ended while its load was in flight:
            // the snapshot, and the store it carries, belonged
            // to it and go with it.
            return;
        };
        session.store = Some(store);
        // Stored profile pictures seed the avatar cache:
        // positives stage their bytes for first display,
        // negatives remember when they were answered.
        for (jid, _picture_id, bytes, fetched_at) in avatars {
            match bytes {
                Some(bytes) => {
                    session.put_avatar_bytes(jid, bytes);
                }
                None => {
                    session.avatar_missing.insert(jid, fetched_at);
                }
            }
        }
        for chat in &chats {
            session.jids.insert(jid_id(&chat.jid), chat.jid.clone());
            session.times.insert(jid_id(&chat.jid), chat.timestamp);
            // A direct chat's resolved title is the
            // contact's display name: it seeds the name
            // directory under the chat's JID and, once the
            // session learns the person's other form, under
            // that form too (the saved-contacts handler
            // backfills pairings learned later).
            if chat.kind == backend::LiveChatKind::Dm
                && !chat.title.is_empty()
                && !is_unresolved_identifier(&chat.title)
            {
                session.insert_name_all_forms(&chat.jid, &chat.title);
            }
        }
        // Archives written before the status fix can hold the
        // bogus "status" DM row for status@broadcast: it never
        // becomes a chat here (its stored messages stay in the
        // archive, unrendered, for the Updates round).
        self.chatlist.chats = chats
            .iter()
            .filter(|c| c.jid != "status@broadcast" && c.kind != backend::LiveChatKind::Broadcast)
            .map(to_chat)
            .collect();
        // The formal pending load that keeps event application
        // held while the slices run (see the doc comment
        // above): its sender lives in the staging state, so
        // the channel stays open and silent for exactly the
        // staging's lifetime.
        let (hold_tx, hold_rx) = std::sync::mpsc::channel();
        self.session.archive_load = Some(PendingArchiveLoad {
            rx: hold_rx,
            gen: self.session.archive_load_gen,
            started: std::time::Instant::now(),
        });
        session.pending_archive = Some(PendingArchiveApply {
            _hold: hold_tx,
            chat_jids: chats.iter().map(|chat| chat.jid.clone()).collect(),
            messages,
            call_records,
            problems,
            poll_secrets: Vec::new(),
            next_chat: 0,
            next_message: 0,
            current_rows: Vec::new(),
            current_index: HashMap::new(),
        });
        self.session.live = Some(session);
    }

    /// Seeds one bounded slice of a staged archive apply and,
    /// when the last chat is seeded, finishes the install.
    /// Called from [`App::poll_archive_load`] once per frame
    /// while a staging is in flight: each call seeds at most
    /// [`ARCHIVE_SLICE_MESSAGE_CAP`] messages and stops at the
    /// event drain's frame budget ([`EVENT_FRAME_BUDGET`]), so
    /// the UI paints between slices. A slice always makes
    /// progress (the budget is only consulted after some work
    /// has been done), so the staging terminates structurally,
    /// chat by chat, with no watchdog needed of its own.
    fn advance_archive_apply(&mut self) {
        let Some(mut session) = self.session.live.take() else {
            return;
        };
        let Some(mut staging) = session.pending_archive.take() else {
            self.session.live = Some(session);
            return;
        };
        let started = std::time::Instant::now();
        let mut seeded = 0usize;
        let mut completed = 0usize;
        while staging.next_chat < staging.chat_jids.len() {
            if (seeded > 0 || completed > 0) && started.elapsed() >= EVENT_FRAME_BUDGET {
                break;
            }
            let chat_index = staging.next_chat;
            let chat_id = jid_id(&staging.chat_jids[chat_index]);
            let total = staging.messages[chat_index].len();
            if staging.next_message == 0 && total > MIRROR_RETENTION_BACKGROUND {
                // The background retention tier applies at the
                // seed too: no chat is open while the archive
                // seeds, so every chat seeds only its newest
                // background rows. The skipped rows stay in the
                // archive and page back on demand; their
                // per-message side state is seeded then, by the
                // paging path, exactly as it is here.
                staging.next_message = total - MIRROR_RETENTION_BACKGROUND;
            }
            let take = archive_slice_len(total - staging.next_message, seeded);
            for _ in 0..take {
                let (m, flags) = &staging.messages[chat_index][staging.next_message];
                self.seed_archived_message(&mut session, m, *flags, &mut staging.poll_secrets);
                let converted = to_message_with_flags(m, *flags);
                staging.current_index.insert(converted.id, staging.current_rows.len());
                staging.current_rows.push((m.timestamp, converted));
                staging.next_message += 1;
                seeded += 1;
                if started.elapsed() >= EVENT_FRAME_BUDGET {
                    break;
                }
            }
            if staging.next_message < total {
                break;
            }
            // The chat is fully seeded: its rows and position
            // index land together, so no reader can observe a
            // chat whose index disagrees with its vec. The
            // loaded vec is final for now, so its index starts
            // complete and the first sync's lookups are O(1)
            // from the first message.
            let rows = std::mem::take(&mut staging.current_rows);
            let index = std::mem::take(&mut staging.current_index);
            // The seeded rows join the ephemeral index as they
            // land: an archived disappearing message
            // must expire on schedule after a restart, not
            // wait for the reconciliation scan to find it.
            for (_, m) in &rows {
                session.seed_ephemeral(chat_id, m.id, m.expires_at);
            }
            if let Some(existing) = session.messages.remove(&chat_id) {
                // Rows filed while the staging ran (a local
                // echo sent into a chat whose history had not
                // landed yet) stay after the archived rows, and
                // the index is rebuilt over the merged vec.
                let mut merged = rows;
                merged.extend(existing);
                session.messages.insert(chat_id, merged);
                session.rebuild_msg_index(chat_id);
                // The merge can exceed the retention window
                // when many rows were filed during the staging:
                // the same trim as every other install path.
                session.trim_chat_window(chat_id, None);
            } else {
                session.messages.insert(chat_id, rows);
                session.msg_index.insert(chat_id, index);
                session.msg_index_complete.insert(chat_id);
            }
            staging.next_chat += 1;
            staging.next_message = 0;
            completed += 1;
        }
        if staging.next_chat >= staging.chat_jids.len() {
            self.finish_archive_apply(session, staging);
        } else {
            session.pending_archive = Some(staging);
            self.session.live = Some(session);
        }
    }

    /// Finishes a staged archive apply whose last chat has
    /// been seeded: the post-seeding steps run here, in
    /// order. The formal
    /// pending load closes last of all, so the events that
    /// queued behind the staging apply only from the next
    /// application block on, in their original order.
    fn finish_archive_apply(&mut self, session: LiveSession, staging: PendingArchiveApply) {
        let PendingArchiveApply { call_records, problems, poll_secrets, .. } = staging;
        self.session.live = Some(session);
        // The archive's favorite flags belong to the chats just
        // loaded: the conversion cannot carry them (they are
        // not part of the synced chat row), so they are applied
        // from the archive's own record here.
        self.apply_stored_favorites();
        // The snapshot is installed; before anything reads the
        // archive, rows whose disappearing timer ran out while
        // the app was away are deleted from the archive itself.
        // The mirror-bound expiry mechanisms can
        // never reach a row outside the seed window, so without
        // this pass every restart would re-strand the same
        // already-expired rows and the archive-fed panels and
        // search would keep serving their bodies. The pass runs
        // under the wall clock the load finished with; rows it
        // removes move the archive starred generation like any
        // other archive deletion.
        if let Some(session) = &mut self.session.live {
            if let Some(store) = &session.store {
                if let Ok(removed) = store.delete_expired_messages(crate::state::now_unix()) {
                    if !removed.is_empty() {
                        session.note_archive_starred_change();
                        // The rows are gone; each row's saved
                        // download and cached playback file
                        // goes with it.
                        let data_dir = backend::data_dir();
                        for (chat_jid, id) in &removed {
                            backend::remove_download_for_message(&data_dir, chat_jid, id);
                        }
                    }
                }
            }
        }
        if !problems.is_empty() {
            // A partial load: the archive opened and the rest
            // loaded, but something was lost on the way in and
            // the user hears about it exactly once.
            self.shell.notice = Some(Notice::error(format!(
                "Some saved data could not be read: {}. Everything else loaded normally.",
                problems.join("; ")
            )));
        }
        // The Calls panel's live history came with the
        // snapshot, read from the same archive at the same
        // point the chats were. Entries recorded while the
        // load was in flight (their archive rows could not be
        // written yet) are kept after the archived ones, and
        // the recorded set unions both, so no call is ever
        // entered twice.
        for record in &call_records {
            self.calls.recorded_ids.insert(record.call_id.clone());
        }
        let archived_entry_ids: std::collections::HashSet<u64> =
            call_records.iter().map(|record| record.id).collect();
        let mut entries: Vec<core::model::CallEntry> =
            call_records.iter().map(to_call_entry).collect();
        entries.extend(
            self.calls
                .live_entries
                .iter()
                .filter(|entry| !archived_entry_ids.contains(&entry.id))
                .cloned(),
        );
        self.calls.live_entries = entries;
        // Entering live mode is a chat switch too (the Add
        // account path starts it from a running demo session):
        // the composer state of the chat being left parks under
        // its own id, and the first live chat starts from a
        // clean composer, never with demo state inside it.
        let first_live = self.chatlist.chats.first().map_or(0, |c| c.id);
        let previous = self.chatlist.selected_chat;
        self.switch_composer_chat(previous, first_live);
        self.chatlist.selected_chat = first_live;
        self.sync_conversation();
        // The deferred --community hook resolves now that the
        // chat list it derives from exists.
        if let Some(id) = self.chatlist.pending_community.take() {
            if self.communities().iter().any(|c| c.id == id) {
                self.panels.open_community = Some(id);
            }
        }
        for cmd in poll_secrets {
            self.send_backend(cmd);
        }
        // The snapshot is fully installed: the formal pending
        // load closes here, which is what releases the held
        // backend events.
        self.session.archive_load = None;
    }

    /// Seeds one archived message's per-message state into the
    /// session and app mirrors: the per-message fill of the
    /// seeding loop. The
    /// message's row itself is converted and filed by the
    /// caller ([`App::advance_archive_apply`]); this fills
    /// everything around the row. Poll and event creation
    /// secrets are not sent from here: they collect into
    /// `poll_secrets` and are handed back to the backend when
    /// the apply finishes, once the session exists to send
    /// commands through.
    pub(super) fn seed_archived_message(
        &mut self,
        session: &mut LiveSession,
        m: &backend::LiveMessage,
        flags: i64,
        poll_secrets: &mut Vec<BackendCommand>,
    ) {
        if flags != 0 {
            session.flags.insert(message_id(&m.chat_jid, &m.id), flags);
        }
        // An opened view-once message stays
        // opened across restarts: seed the
        // session's opened set from the stored
        // flag.
        if flags & store::FLAG_VIEW_ONCE_OPENED != 0 {
            self.media.opened_view_once.insert(message_id(&m.chat_jid, &m.id));
        }
        // Archived messages must stay actionable
        // after a restart: per-message live actions
        // look the protocol id up here, so this map is
        // filled for archived messages too, or every
        // action on history would silently no-op.
        self.session.protocol_ids.insert(message_id(&m.chat_jid, &m.id), m.id.clone());
        // The author's JID is seeded the same
        // way: a group reaction must name the
        // author, and an archived message whose
        // author was never seeded could not be
        // reacted to after a restart.
        if let Some(jid) = &m.sender_jid {
            self.note_sender_jid(message_id(&m.chat_jid, &m.id), jid);
        }
        // A photo's re-download reference is
        // seeded the same way, so a photo from
        // before this session can still be
        // fetched for display.
        if let Some(reference) = &m.photo_ref {
            session.photo_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        // A voice note's reference is seeded
        // the same way, for playback.
        if let Some(reference) = &m.voice_ref {
            session.voice_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        // A video's reference and thumbnail
        // are seeded the same way, for
        // playback and presentation.
        if let Some(reference) = &m.video_ref {
            session.video_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        if let Some(thumb) = &m.video_thumbnail {
            session.put_video_thumb(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        if let Some(reference) = &m.poster_ref {
            session.poster_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        if let (Some(w), Some(h)) = (m.video_width, m.video_height) {
            session.video_dims.insert(message_id(&m.chat_jid, &m.id), (w, h));
        }
        // A sticker's reference and a
        // photo's thumbnail are seeded the
        // same way.
        if let Some(reference) = &m.sticker_ref {
            session.sticker_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        if let Some(thumb) = &m.photo_thumbnail {
            session.put_photo_thumb(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        // The media extras seed the same
        // way: document references and
        // thumbnails, the GIF flag, sticker
        // animation state, location
        // snapshots, preview images and the
        // view-once set.
        if let Some(reference) = &m.document_ref {
            session.document_refs.insert(message_id(&m.chat_jid, &m.id), reference.clone());
        }
        if let Some(thumb) = &m.document_thumbnail {
            session.document_thumbs.insert(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        if m.gif_playback {
            session.gif_videos.insert(message_id(&m.chat_jid, &m.id));
        }
        if m.sticker_animated || m.sticker_lottie {
            session
                .sticker_anim
                .insert(message_id(&m.chat_jid, &m.id), (m.sticker_animated, m.sticker_lottie));
        }
        if let Some(thumb) = &m.sticker_thumbnail {
            session.sticker_thumbs.insert(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        if let Some(thumb) = &m.location_thumbnail {
            session.location_thumbs.insert(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        if let Some(thumb) = m.link_preview.as_ref().and_then(|p| p.thumbnail.as_ref()) {
            session.preview_thumbs.insert(message_id(&m.chat_jid, &m.id), thumb.clone());
        }
        if m.view_once {
            session.view_once_ids.insert(message_id(&m.chat_jid, &m.id));
        }
        if !m.mentions.is_empty() {
            session.message_mentions.insert(message_id(&m.chat_jid, &m.id), m.mentions.clone());
        }
        // A stored sender label seeds the
        // name directory under its JID and the
        // sender's known counterpart form, so
        // mentions in archived messages
        // resolve on the first frame too.
        if let (Some(jid), Some(name)) = (&m.sender_jid, &m.sender) {
            if !name.is_empty() && !is_unresolved_identifier(name) {
                session.insert_name_all_forms(jid, name);
            }
        }
        // A poll's per-voter ballots are seeded
        // the same way, so the next vote event
        // replaces the right previous ballot
        // instead of double-counting.
        if !m.poll_ballots.is_empty() {
            session.poll_ballots.insert(message_id(&m.chat_jid, &m.id), m.poll_ballots.clone());
        }
        // A poll whose creation secret was
        // archived is re-registered with the
        // backend below, once the session
        // exists to send commands through.
        if let Some(cmd) = poll_secret_registration(m) {
            poll_secrets.push(cmd);
        }
        // Events ride the same two rails:
        // ballots seeded so the next response
        // replaces the right previous answer,
        // and the creation secret re-registered
        // so responses to an event created
        // before this start still decrypt.
        if !m.event_ballots.is_empty() {
            session.event_ballots.insert(message_id(&m.chat_jid, &m.id), m.event_ballots.clone());
        }
        if let Some(cmd) = event_secret_registration(m) {
            poll_secrets.push(cmd);
        }
    }

    /// Publishes this account's own presence from the app's
    /// foreground state, once per frame from `poll_backend`.
    /// Available is earned only while the session is linked, the
    /// window is in the foreground, and the account's fetched
    /// `online` privacy value allows being seen online: with
    /// `online` set to `none` the app never announces available
    /// at all, so a stored privacy choice is never contradicted
    /// (the server enforces the same setting for watchers, this
    /// is the sending side honoring it too). While the privacy
    /// state has not been fetched yet nothing is announced
    /// either: an unknown value must not be read as permission.
    /// Leaving the foreground, losing the link, or tightening
    /// the privacy value publishes unavailable; a dropped link
    /// also forgets what was sent, so the next link starts from
    /// a clean slate instead of trusting a stale marker.
    pub(super) fn sync_own_presence(&mut self, ctx: &egui::Context) {
        let foreground = ctx.input(|i| i.viewport().focused.unwrap_or(false))
            && crate::chat_list::window_visible(ctx);
        self.sync_own_presence_foreground(foreground);
    }

    pub(super) fn sync_own_presence_foreground(&mut self, foreground: bool) {
        let linked = self.session.live.as_ref().is_some_and(|s| s.status.is_linked());
        if !linked {
            self.session.own_presence_sent = None;
            return;
        }
        let privacy_allows = !self.session.privacy_state.is_empty()
            && self.session.privacy_state.get("online").map(String::as_str) != Some("none");
        let desired = foreground && privacy_allows;
        if self.session.own_presence_sent == Some(desired) {
            return;
        }
        if !desired && self.session.own_presence_sent.is_none() {
            // Nothing was ever announced this link, so there is
            // no availability to withdraw: the state is recorded
            // without a send, and a later foreground earns the
            // real transition.
            self.session.own_presence_sent = Some(false);
            return;
        }
        // The marker stands only when the command actually
        // left, like the presence watch: on a dead channel
        // nothing was published, and a later frame re-earns it.
        if self.send_backend_outcome(BackendCommand::SetOwnPresence { available: desired }) {
            self.session.own_presence_sent = Some(desired);
        }
    }

    /// Dispatches one command and reports whether it
    /// reached the backend worker. Send paths that file a
    /// local echo read the outcome: an echo filed for a
    /// command that never left the app must not sit at
    /// Sending forever.
    pub(crate) fn send_backend_outcome(&mut self, cmd: BackendCommand) -> bool {
        if self.shell.debug.mode {
            let name = format!("{cmd:?}");
            let name = name.split([' ', '{', '(']).next().unwrap_or("Command");
            self.trace_push("command", &format!("Command {name} sent to backend"), None);
        }
        if let Some(session) = &self.session.live {
            // A failed dispatch is never silent: the
            // channel only fails when the backend worker is
            // gone, and a user action vanishing without a word
            // reads as the app ignoring the click. The failure
            // is logged with the command's name and surfaced
            // once per burst (the notice is only replaced when
            // it is not already this one).
            #[cfg(test)]
            let injected_failure = FAIL_BACKEND_SEND_AFTER.with(|slot| match slot.get() {
                Some(0) => {
                    slot.set(None);
                    true
                }
                Some(n) => {
                    slot.set(Some(n - 1));
                    false
                }
                None => false,
            });
            #[cfg(not(test))]
            let injected_failure = false;
            let send_failed = injected_failure || session.channels.commands.send(cmd).is_err();
            if send_failed {
                tracing::warn!("backend command could not be dispatched (worker gone)");
                let text = crate::i18n::t("notice.dispatch_failed");
                if self.shell.notice.as_ref().map(|n| n.text.as_str()) != Some(text.as_str()) {
                    self.shell.notice = Some(Notice::error(text));
                }
                return false;
            }
        }
        true
    }

    /// Starts the new-chat picker's username lookup (see
    /// `crate::live::actions::username_lookup`).
    pub(crate) fn start_username_lookup(&mut self, username: String, with_key: bool) {
        crate::live::actions::username_lookup::start_username_lookup(self, username, with_key);
    }

    pub(crate) fn send_backend(&mut self, cmd: BackendCommand) {
        let _ = self.send_backend_outcome(cmd);
    }

    /// Whether the account menu may offer Log out: a session
    /// exists and this device is linked (connected now, or
    /// temporarily disconnected, in which case the backend still
    /// holds the link to end). A session that is still pairing
    /// has nothing to unlink, and a dead session cannot act.
    pub(crate) fn can_log_out(&self) -> bool {
        self.session.live.as_ref().is_some_and(|session| {
            !session.logout_requested
                && matches!(session.status, LinkStatus::Linked | LinkStatus::Lost(_))
        })
    }

    /// Logs the linked device out; the account menu parks the
    /// confirmation and its confirm button lands here. Sends the
    /// backend's disconnect command exactly once: the request is
    /// latched on the session, so a repeat call sends nothing.
    /// The backend unlinks the device and deletes its sign-in
    /// data when the run ends; the session object itself is
    /// dropped by [`App::end_live_session`] once the backend has
    /// finished reporting, so a deregistration failure it emits
    /// is applied (and shown) before the teardown.
    pub(crate) fn log_out(&mut self) {
        let ready = self.session.live.as_ref().is_some_and(|session| {
            !session.logout_requested
                && matches!(session.status, LinkStatus::Linked | LinkStatus::Lost(_))
        });
        if !ready {
            return;
        }
        // The disconnect is dispatched before any state moves:
        // on a dead channel the dispatch fails (and
        // send_backend_outcome surfaces it), the latch stays
        // unspent and the session stays linked, so the logout
        // can be re-issued instead of being stranded.
        if !self.send_backend_outcome(BackendCommand::Disconnect) {
            return;
        }
        if let Some(session) = &mut self.session.live {
            session.logout_requested = true;
            session.status = LinkStatus::LoggingOut;
            session.clear_qr();
        }
        self.panels.my_profile_open = false;
        // The logout plays out on the connect screen: its status
        // line names the in-flight state, then the logged-out
        // state once the session is gone.
        self.shell.screen = crate::state::Screen::Connect;
    }

    /// Whether the Settings resync action may run: a session
    /// exists, this device is linked, and no resync is already
    /// running. A session still pairing has no synced state to
    /// repair, and a dead session cannot act. A lost session
    /// counts only when it completed a link first: the
    /// connection stamp the Connected handler sets beside
    /// `Linked` is the record, and a session that only ever
    /// waited for a scan has none.
    pub(crate) fn can_resync_app_state(&self) -> bool {
        self.session.live.as_ref().is_some_and(|session| {
            !session.app_state_resyncing
                && (matches!(session.status, LinkStatus::Linked)
                    || (matches!(session.status, LinkStatus::Lost(_))
                        && session.connected_at.is_some()))
        })
    }

    /// Starts a user-triggered app-state resync (the Settings >
    /// Chats repair action): claims the session's resync latch,
    /// sends the command exactly once, and leaves a Busy notice
    /// standing so the start is visible; the backend's result
    /// event replaces it with the outcome. A call while one is
    /// already running, or without a linked session, sends
    /// nothing. On a dead command channel the dispatch failure
    /// is surfaced by `send_backend_outcome` and the latch stays
    /// unspent, so the action can be tried again.
    pub(crate) fn start_app_state_resync(&mut self) {
        if !self.can_resync_app_state() {
            return;
        }
        if !self.send_backend_outcome(BackendCommand::ResyncAppState) {
            return;
        }
        if let Some(session) = &mut self.session.live {
            session.app_state_resyncing = true;
        }
        self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.resyncing_app_state")));
    }

    /// Releases every in-flight operation whose outcome was
    /// settled only by the run that just ended, whether it
    /// ended by logout ([`App::end_live_session`]) or by a
    /// backend crash (the Crashed arm in events.rs): the dead
    /// run's outcome events can never arrive, so a stranded
    /// snapshot, flag or Loading entry would be spent by, or
    /// would suppress, the next run instead. Failure latches
    /// are deliberately not touched: they are the retry
    /// gestures' state, not in-flight state.
    pub(crate) fn release_in_flight_state(&mut self) {
        // In-flight group saves and the member-label set are
        // settled only by the ended session's outcome events,
        // which can never arrive now: the queued subjects go
        // with it, or the next session's first GroupInfoSaved
        // would spend a stale subject on the roster and the
        // archive (items 191/221), and the pending flag goes
        // with it, or it would disable that group's
        // member-label Save for good, Save being the only
        // dispatch that could ever clear it.
        self.conversation.pending_group_info.clear();
        // A username lookup task of the ended session can
        // still finish into the void: its in-flight slot
        // goes with the session, or it would refuse every
        // lookup of the next session forever.
        self.session.username_lookup_in_flight = None;
        self.panels.groups.member_label_pending = None;
        // The self-read adoption ledger is this session's
        // memory: the next session re-seeds its badges from the
        // archive and must be free to adopt the same messages
        // against those fresh counts.
        self.session.self_read_adopted.clear();
        // The mark-unread and edit rollback snapshots are
        // settled only by the ended session's outcome events
        // too, so they go with it: a stale snapshot would be
        // spent by the next session's first failure instead
        // of that session's own pre-edit state.
        self.conversation.pending_unread.clear();
        self.conversation.pending_event_edits.clear();
        self.conversation.pending_edits.clear();
        // The fetched group member state belonged to the
        // ended session, and its fetch-once mark would
        // suppress the next session's refetch, leaving the
        // stale roster and admin flag in place.
        self.panels.groups.live_members.clear();
        self.panels.groups.own_admin.clear();
        self.panels.groups.own_member_labels.clear();
        self.panels.groups.members_requested.clear();
        // A status post in flight belonged to the ended
        // session: its answer can never arrive now, and the
        // posting flag gates the whole composer, so it and
        // its staged media go with the session. The composer
        // open state is the user's own and stays.
        self.panels.updates.posting = false;
        // An app-state resync in flight belonged to the ended
        // session too: its result event can never arrive now,
        // and the latch gates the Settings repair action, so
        // it is released with the session.
        if let Some(session) = &mut self.session.live {
            session.app_state_resyncing = false;
        }
        self.panels.updates.pending_media = None;
        // Media fetches in flight belonged to the ended
        // session: their outcome events can never arrive now,
        // and every ensure_*_fetch early-returns on an entry
        // that is already present, so a stranded Loading entry
        // would spin its tile forever in the next session.
        // Only the Loading entries go: a Failed entry is the
        // retry gestures' latch and stays, and landed bytes
        // live in the texture and file maps, not here.
        self.media.photo_fetch.retain(|_, state| *state != crate::state::PhotoFetchState::Loading);
        self.media
            .sticker_fetch
            .retain(|_, state| *state != crate::state::PhotoFetchState::Loading);
        self.media.voice_fetch.retain(|_, state| *state != crate::state::VoiceFetchState::Loading);
        self.media.video_fetch.retain(|_, state| *state != crate::state::PhotoFetchState::Loading);
        self.media.poster_fetch.retain(|_, state| *state != crate::state::PhotoFetchState::Loading);
        // The synced sticker picker's in-flight set follows
        // the same rule: its outcome arms belonged to the
        // ended session, so a stranded hash is never re-asked.
        // The failed latch stays, like the media maps above.
        self.conversation.picker.synced_sticker_fetching.clear();
        // Business profile fetches in flight belonged to the
        // ended session too: their fetched and failed arms can
        // never land now, and both ensure fns gate on these
        // marks every frame, so a stranded mark would keep
        // that profile from ever being fetched again. The
        // failure latches (profiles_failed, own_profile_failed)
        // are not touched: items 157/225 govern those.
        self.panels.business.profile_fetching.clear();
        self.panels.business.own_profile_fetching = false;
        // Catalog page fetches in flight belonged to the
        // ended session: no fetched or failed arm can land
        // now, so the loading flag releases, leaving the
        // loaded pages, the cursor and any recorded failure
        // exactly as they were. A surviving cursor offers
        // its page again through the load-more row, which
        // gates on this flag. Product images in flight get
        // the media rule above: the Loading entries go, so
        // the catalog paint can ask again, and Ready and
        // Failed entries stay.
        for state in self.panels.business.catalogs.values_mut() {
            state.loading = false;
            // A collections fetch in flight belonged to the
            // ended session too: releasing its flag
            // is what puts the missing collections back in the
            // reopen plan, since a landed answer is `Some`.
            state.collections_loading = false;
        }
        self.panels
            .business
            .product_images
            .retain(|_, state| !matches!(state, crate::state::ProductImageState::Loading));
        // Poll votes and event RSVPs in flight belonged to
        // the ended run too: their rollback snapshots are
        // settled only by that run's outcome events, so they
        // go with it, or the next run's first failure would
        // roll back to a vote or RSVP it never made.
        self.conversation.pending_poll_votes.clear();
        self.conversation.pending_event_rsvps.clear();
        // A call-link create or preview in flight belonged
        // to the ended run: its answer can never arrive now,
        // and the busy flag gates every later link action.
        self.calls.link_busy = false;
        // The outgoing call's adoption flags belonged to
        // the ended run too: they are remembered only until
        // the run's first phase event adopts the call, an
        // event that can never arrive now, and a surviving
        // flag would be adopted by the next run's first
        // unrelated call instead, claiming a video or
        // call-link call that is neither.
        self.calls.outgoing_video = false;
        self.calls.outgoing_link = false;
        // The remaining optimistic rollback snapshots are
        // settled only by the ended run's outcome events,
        // exactly like the edit, unread, poll and RSVP
        // snapshots above: a survivor would be spent by
        // the next run instead, and the send paths take
        // their snapshots first-wins (entry().or_insert),
        // so a stale snapshot is not even overwritten by
        // the next run's own send before its failure
        // restores it. The set: reactions and channel
        // reactions, stars, pins, keeps, chat actions,
        // lock actions, blocks, leaves, disappearing
        // timers, revokes, delete-for-me rows, and the
        // business saves and toggles (label definitions,
        // chat and message label toggles, quick replies).
        self.conversation.pending_reactions.clear();
        self.conversation.pending_channel_reactions.clear();
        self.conversation.pending_stars.clear();
        self.conversation.pending_pins.clear();
        self.conversation.pending_keeps.clear();
        self.conversation.pending_chat_actions.clear();
        self.conversation.pending_lock_actions.clear();
        self.conversation.pending_favorites.clear();
        self.conversation.pending_blocks.clear();
        self.conversation.pending_leave.clear();
        self.conversation.pending_timers.clear();
        self.conversation.pending_revokes.clear();
        self.conversation.pending_delete_for_me.clear();
        self.panels.business.pending_label_saves.clear();
        self.panels.business.pending_chat_labels.clear();
        self.panels.business.pending_message_labels.clear();
        self.panels.business.pending_quick_saves.clear();
        pending_waits::clear_pending_chat_waits(self);
        // A group create in flight belonged to the ended
        // run: the first group upsert of the next run
        // would otherwise claim the create's outcome and
        // speak its notice for a group this run did not
        // create (the hazard the backend Error arm already
        // guards for its own path). The add-participant
        // wait is settled by the ended run's refreshed
        // member list the same way.
        self.panels.groups.create_pending = false;
        self.panels.groups.participant_add_awaiting = None;
        // An open order dialog belonged to the ended run:
        // its answer can never arrive now, and the dialog's
        // Loading state has no other way out.
        self.panels.business.order_dialog = None;
        // Media downloads in flight belonged to the ended
        // run: their MediaSaved answers can never arrive
        // now, and a surviving entry spins its message's
        // download chip in the next run forever (the
        // backend Error arm clears the set for its path;
        // the boundary is the same shape).
        self.media.downloads.clear();
        // Status reactions in flight and the status
        // audience adoption latch belonged to the ended
        // run: a surviving reaction snapshot would be
        // restored by the next run's first status
        // reaction failure, and a surviving latch would
        // suppress the next session's one audience ask,
        // leaving the previous session's adopted audience
        // standing as the new session's own. The adopted
        // values themselves are left to the next
        // session's privacy state to re-adopt.
        self.panels.updates.reaction_pending.clear();
        self.panels.updates.status_privacy_synced = false;
        // The About fetch-once marks belonged to the
        // ended session, like the group member marks
        // above: a surviving mark suppresses the next
        // session's ask for that contact forever. The
        // fetched texts are a mirror and go at logout
        // (see end_live_session).
        self.session.contact_about_requested.clear();
        self.session.contact_about_bulk_requested.clear();
        self.session.contact_info_requested.clear();
        // A number lookup in flight belonged to the
        // ended run: its outcome events carry the number
        // back, and none can arrive now, so the dialog's
        // checking state would wait forever.
        self.panels.new_chat.checking = None;
        self.panels.new_chat.username_checking = None;
        // A contact save in flight belonged to the ended
        // run the same way: its answer can never arrive
        // now, and the saving flag gates the form's save
        // and paints its progress text, so the form would
        // sit on "Saving the contact..." and refuse a
        // retry. The draft itself stays so the user can
        // retry by hand; the write is not replayed, since
        // it may already have landed.
        self.panels.new_chat.saving = None;
    }

    /// Ends the current live session for good after a logout:
    /// the session object is dropped, the live data mirrors are
    /// cleared so nothing from the unlinked account is presented
    /// as current, and the app lands on the connect screen's
    /// logged-out state, from which a fresh link can start. The
    /// chat archive on disk is untouched: logging out ends the
    /// link, it does not erase the local archive, and the next
    /// start reloads it exactly as before.
    pub(crate) fn end_live_session(&mut self) {
        // The live call's history entry is written before the
        // session (and its archive handle) goes: no end event
        // can arrive for it after teardown, and the archive on
        // disk is exactly what survives a logout.
        self.record_active_call_at_boundary();
        // A parked link belongs to the session being ended: it
        // was parked because that session was not ready to act
        // on it, so it must not survive into the next session,
        // where it could select a matching chat or prefill an
        // invite the next account did not open. Clearing it
        // before the early return covers a link parked while
        // the session was still starting, when there is no live
        // session object left to take.
        self.services.pending_link = None;
        // The inbox files are the parked link's on-disk
        // counterpart: a file a second process forwarded but
        // no poll drained yet would be taken by the next
        // session's first poll, so logout discards them too.
        crate::deep_link::discard_link_inbox(&backend::data_dir());
        if self.session.live.take().is_none() {
            return;
        }
        // The ended session takes the pair-code shown latch
        // with it.
        self.session.pair_code_shown = false;
        crate::community::community_query::reset_query_state(self);
        // A staged send belongs to the account that staged
        // it: the staged files, their pending reads and the
        // send itself all die with this session, so a file
        // staged under one account can never be submitted
        // under the next one that signs in.
        self.conversation.staged_send = None;
        self.release_in_flight_state();
        // A load still in flight belonged to the ended session:
        // dropping its receiver discards the late snapshot (and
        // the store it carries) instead of letting it land in
        // whatever session starts next.
        self.session.archive_load = None;
        self.session.archive_reopen = None;
        self.session.logged_out = true;
        self.chatlist.chats = Vec::new();
        self.conversation.conversation = Vec::new();
        // The presence feed belonged to the ended session: the
        // watch is dropped without an unsubscribe (the backend
        // is gone; there is nothing left to answer it) and the
        // reported state goes with it.
        self.session.presence_watch = None;
        self.session.live_presence.clear();
        self.sync_conversation();
        // The call history mirror goes with the chats: it is
        // reloaded from the archive when the next session starts.
        self.calls.live_entries = Vec::new();
        self.calls.recorded_ids.clear();
        // The live call goes with the session too: its control
        // sends settle only on the ended session's events, which
        // can never arrive now, and a surviving card would stand
        // into the next session refusing every later call, its
        // action latch armed against a call that no longer
        // exists.
        self.calls.active = None;
        self.calls.pending_incoming = None;
        self.calls.media = crate::call_ui::CallMediaState::default();
        self.calls.invite_open = false;
        self.panels.my_profile.forget_account();
        self.panels.my_profile_open = false;
        // The new-chat panel goes with the session too: its
        // group draft carries contact snapshots copied from
        // the ended account's roster, so a panel left open
        // would present (and could submit) the previous
        // account's picks under the next account that links
        // in this instance. Closing it returns the flow to
        // its pristine picker state and empties the draft.
        self.close_new_chat();
        // The lock code goes with the session: it is the
        // documented recovery for a forgotten code (log out to
        // unlink), and a fresh link starts without one. The
        // chats' lock state itself is account state and is
        // untouched; only this device's local gate is removed.
        if self.session.lock_code.is_some() || self.session.app_lock_enabled {
            self.session.lock_code = None;
            self.session.app_lock_enabled = false;
            let _ = self.persist_settings();
        }
        teardown::clear_status_mirror(self);
        session_mirrors::clear_contact_and_privacy_mirrors(&mut self.session); // The account's own business profile goes with
                                                                               // the account, like my_profile above: its ensure
                                                                               // gates on the value being present, so a survivor
                                                                               // would stand as the next account's own profile
                                                                               // and suppress its fetch for good.
        self.panels.business.own_profile = None;
        self.panels.business.own_profile_failed = None;
        self.session.app_locked_now = false;
        self.session.lock_logout_armed = false;
        self.shell.screen = crate::state::Screen::Connect;
    }

    /// Keeps the presence watch on the open conversation. The
    /// watch is a single subscription: the DM chat currently
    /// open, while the session is linked. Moving it unsubscribes
    /// the chat being left and drops its reported presence, so
    /// the header only ever shows presence that is still being
    /// fed. Runs once per frame from `poll_backend`; every
    /// selection path (chat list, search, calls, notifications)
    /// is covered without each one having to know.
    ///
    /// The same reconciliation asks for the open group's member
    /// list the first time it is needed: the header's group line
    /// is the real member count, and the list is shared with the
    /// profile panel (same request set, same answers).
    pub(super) fn sync_presence_watch(&mut self) {
        let desired: Option<(u64, String)> = self.session.live.as_ref().and_then(|session| {
            if !session.status.is_linked() {
                return None;
            }
            let id = self.chatlist.selected_chat;
            let chat = self.chatlist.chats.iter().find(|c| c.id == id)?;
            if chat.kind != ChatKind::Dm {
                return None;
            }
            session.jids.get(&id).map(|jid| (id, jid.clone()))
        });
        if desired != self.session.presence_watch {
            if let Some((old_id, old_jid)) = self.session.presence_watch.take() {
                self.session.live_presence.remove(&old_id);
                self.send_backend(BackendCommand::SetPresenceSubscription {
                    chat_jid: old_jid,
                    subscribed: false,
                });
            }
            if let Some((id, jid)) = desired {
                // The watch is armed only when the subscription
                // actually left, like the group
                // members fetch below: on a dead
                // channel nothing was subscribed, so the watch
                // stays unarmed and a later frame can re-earn it.
                if self.send_backend_outcome(BackendCommand::SetPresenceSubscription {
                    chat_jid: jid.clone(),
                    subscribed: true,
                }) {
                    self.session.presence_watch = Some((id, jid));
                }
            }
        }
        let group_jid: Option<String> = self.session.live.as_ref().and_then(|session| {
            if !session.status.is_linked() {
                return None;
            }
            let id = self.chatlist.selected_chat;
            let chat = self.chatlist.chats.iter().find(|c| c.id == id)?;
            if chat.kind != ChatKind::Group || self.panels.groups.members_requested.contains(&id) {
                return None;
            }
            session.jids.get(&id).cloned()
        });
        if let Some(jid) = group_jid {
            // The fetch-once mark stands only when the fetch
            // actually left.
            if self.send_backend_outcome(BackendCommand::FetchGroupMembers { chat_jid: jid }) {
                self.panels.groups.members_requested.insert(self.chatlist.selected_chat);
            }
        }
    }

    /// The conversation header's second line for a chat. Demo
    /// chats carry their own (presence text for DMs, member
    /// names for groups). For live chats the line is derived
    /// from live state only: the watched contact's presence for
    /// a DM, the fetched member count for a group, and nothing
    /// for a channel (the backend surfaces no channel counts).
    /// A live chat whose state has not arrived gets an empty
    /// line, never a placeholder.
    pub(crate) fn header_subtitle(&self, chat: &Chat) -> String {
        if self.session.live.is_none() {
            return chat.subtitle.clone();
        }
        match chat.kind {
            ChatKind::Dm => match self.session.live_presence.get(&chat.id) {
                Some(presence) if presence.online => crate::i18n::t("presence.online"),
                Some(presence) => presence.last_seen.map(last_seen_label).unwrap_or_default(),
                None => String::new(),
            },
            ChatKind::Group => self
                .panels
                .groups
                .live_members
                .get(&chat.id)
                .map(|rows| {
                    crate::i18n::tf("conversation.member_count", "count", &rows.len().to_string())
                })
                .unwrap_or_default(),
            ChatKind::Channel => String::new(),
        }
    }

    /// Requests a pairing code for the typed phone number (digits
    /// only, the protocol wants international format without `+`).
    /// Asks the backend for a pairing code. Reports whether
    /// the command actually left, so the caller can arm the
    /// code-shown latch only for a code that is coming
    pub(crate) fn request_pair_code(&mut self) -> bool {
        let digits: String = self.session.pair_phone.chars().filter(char::is_ascii_digit).collect();
        if digits.is_empty() {
            self.shell.notice = Some(Notice::info(
                "Type your phone number first (digits, with country code).".to_owned(),
            ));
            return false;
        }
        self.send_backend_outcome(BackendCommand::ConnectPairCode { phone: digits })
    }

    /// Resolves the composer's reply target into the quote that
    /// rides on the wire for the OPEN chat. The protocol id map
    /// is global across chats, so the target must first prove it
    /// belongs to the open conversation: a quote set in another
    /// chat resolves to nothing here instead of landing in the
    /// wrong conversation. (The per-chat parking keeps the
    /// target from ever being foreign in the first place; this
    /// is the boundary check behind it.)
    pub(crate) fn live_quote_for_reply(&self) -> Option<QuotedRef> {
        let (id, _, excerpt) = self.conversation.composer.reply_to.as_ref()?;
        if !self.in_open_conversation(*id) {
            return None;
        }
        let message_id = self.session.protocol_ids.get(id)?.clone();
        let sender_jid = self.session.sender_jids.get(id).cloned();
        Some(QuotedRef {
            message_id,
            sender_jid,
            // The excerpt is resolved at send time, not read
            // from the snapshot parked when the reply was
            // armed: a target edited since then quotes its
            // edited text, and a target deleted for everyone
            // since then quotes its tombstone placeholder,
            // never the wiped body (see `quote_excerpt_now`).
            excerpt: self.quote_excerpt_now(*id, excerpt),
            remote_jid: None,
        })
    }

    /// Appends a locally filed row (a send echo or a
    /// system notice) to the mirror. While a batch flush
    /// is pending, the retention trim the push may run
    /// gets the batch's flag snapshot, so a drained row's
    /// flag word survives for its queued archive write
    /// and for the expiry purge's keep check.
    pub(crate) fn push_local_message(&mut self, chat_id: u64, ts: i64, msg: Message) {
        let mut snapshot = if self.session.event_batch.active {
            Some(std::mem::take(&mut self.session.event_batch.trimmed_flags))
        } else {
            None
        };
        if let Some(session) = &mut self.session.live {
            session.push_message(chat_id, ts, msg, snapshot.as_mut());
        }
        if let Some(map) = snapshot {
            self.session.event_batch.trimmed_flags = map;
        }
        // The trim the push may run drains from the front of the vec, which during
        // a deferred flush is arrival order, not stamp order: the drained rows can
        // include the preview memo's source. Retarget it to the surviving selection.
        if let Some((_, source_id, _)) = self.chatlist.preview_sources.get(&chat_id).cloned() {
            let rows = self.session.live.as_ref().and_then(|s| s.messages.get(&chat_id));
            if rows.is_some_and(|rows| rows.iter().all(|(_, m)| m.id != source_id)) {
                let rows = rows.cloned();
                Self::retarget_preview_source(
                    &mut self.chatlist.preview_sources,
                    &self.session.sender_jids,
                    chat_id,
                    source_id,
                    rows.as_ref(),
                );
            }
        }
    }

    /// Sends a text message to the currently selected live chat,
    /// carrying the reply context when `quoted` is present so the
    /// quote reaches the wire (extendedText contextInfo).
    pub(crate) fn send_live_text(&mut self, body: &str, quoted: Option<QuotedRef>) {
        let Some(jid) = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.jids.get(&self.chatlist.selected_chat).cloned())
        else {
            return;
        };
        // The chat's disappearing timer rides on the command so
        // the wire message carries the expiration, and on the
        // local echo so the expiry pass treats it like the
        // backend's upsert will.
        let ephemeral_secs = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == self.chatlist.selected_chat)
            .map_or(0, |c| c.ephemeral_secs);
        // The protocol ID is minted HERE, at compose time, in
        // the library's own format: the echo is filed under it,
        // the command carries it to the backend, and the wire
        // stanza goes out under it, so the echo, the send and
        // every later receipt name one ID from birth. A retry of
        // a failed send reuses the same ID (see
        // `resend_failed_message`), which is what makes a retry
        // after a post-write timeout safe: the recipient dedupes
        // on the ID instead of showing the message twice.
        let proto_id = backend::mint_message_id();
        let dispatched = self.send_backend_outcome(BackendCommand::SendText {
            chat_jid: jid.clone(),
            send_id: Some(proto_id.clone()),
            body: body.to_owned(),
            quoted,
            ephemeral_secs,
        });
        // Local echo, marked Sending; the backend's own upsert (when
        // it comes back) replaces it, see `apply_message_upsert`.
        self.conversation.sent_counter += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let echo_app_id = message_id(&jid, &proto_id);
        let echo = Message {
            // A command that never reached the worker settles
            // as Failed at once: nothing will ever confirm it,
            // and Failed is the state resend acts on.
            delivery: Some(if dispatched { Delivery::Sending } else { Delivery::Failed }),
            expires_at: if ephemeral_secs > 0 {
                u64::try_from(now + i64::from(ephemeral_secs)).unwrap_or(0)
            } else {
                0
            },
            ..Message::mine(echo_app_id, body.to_owned(), "…")
        };
        self.session.protocol_ids.insert(echo_app_id, proto_id.clone());
        // push_local_message records the append in the position
        // index and the ephemeral index, the same discipline
        // every other push follows.
        self.push_local_message(self.chatlist.selected_chat, now, echo);
        if let Some(session) = &mut self.session.live {
            // The pending echo is persisted BEFORE the send can
            // resolve: if the app dies mid-send, the archive
            // restores the row as Sending (never as sent), and a
            // later upsert or receipt for the same protocol ID
            // reconciles it. Without this write the echo existed
            // only in memory and vanished on restart.
            if let Some(store) = &session.store {
                let mut archived = backend::LiveMessage::text(
                    proto_id.clone(),
                    jid.clone(),
                    None,
                    body.to_owned(),
                    now,
                    true,
                );
                archived.delivery = Some(if dispatched {
                    backend::DeliveryState::Sending
                } else {
                    backend::DeliveryState::Failed
                });
                if ephemeral_secs > 0 {
                    archived.expires_at = now + i64::from(ephemeral_secs);
                }
                let _ = store.upsert_message(&archived, 0);
            }
        }
        self.sync_conversation();
    }

    /// Binds a pending local echo of a chat to the protocol ID
    /// the backend's send went out under, and marks it Sent: the
    /// server accepted the message, which is what the single
    /// tick means. The bind is by ID first: every live send
    /// files its echo under the protocol ID minted at compose
    /// time, so it matches directly (and a Failed echo
    /// re-confirmed by a successful resend binds the same way).
    /// The oldest-pending bind remains only as a safety net
    /// for an uncorrelated confirmation whose ID the echo
    /// does not carry. A correlated confirmation (`echo_id`,
    /// carried by sends whose protocol ID the library assigned,
    /// such as comments) binds to that echo alone: when no echo
    /// answers to the correlated ID, nothing binds, because the
    /// oldest pending echo of the chat belongs to a different
    /// send and settling it would confirm a message the server
    /// may never have accepted. From here the backend's own
    /// upsert replaces the echo by ID and receipts find it
    /// directly.
    pub(crate) fn apply_message_sent(
        &mut self,
        chat_jid: &str,
        proto_id: &str,
        echo_id: Option<&str>,
    ) {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, proto_id);
        self.session.protocol_ids.insert(mid, proto_id.to_owned());
        let echo_mid = echo_id.map(|id| message_id(chat_jid, id));
        let mut bound = false;
        let mut bound_old_proto: Option<String> = None;
        if let Some(session) = &mut self.session.live {
            // The search enumerates positions so the index entry
            // can follow the bind when the echo still carries a
            // synthetic ID: the echo's row keeps its slot, only
            // its ID changes.
            let bind = session.messages.get_mut(&chat_id).and_then(|entry| {
                let exact = entry.iter().position(|row| {
                    row.1.id == mid
                        && row.1.is_mine()
                        && matches!(row.1.delivery, Some(Delivery::Sending | Delivery::Failed))
                });
                let pos = exact.or_else(|| {
                    if let Some(echo_mid) = &echo_mid {
                        // A correlated confirmation settles only
                        // its own echo (filed under the correlated
                        // ID), never another send's pending echo.
                        return entry.iter().position(|row| {
                            &row.1.id == echo_mid
                                && row.1.is_mine()
                                && matches!(
                                    row.1.delivery,
                                    Some(Delivery::Sending | Delivery::Failed)
                                )
                        });
                    }
                    entry
                        .iter()
                        .enumerate()
                        .filter(|item| {
                            item.1 .1.delivery == Some(Delivery::Sending) && item.1 .1.is_mine()
                        })
                        .min_by_key(|item| item.1 .0)
                        .map(|(pos, _)| pos)
                })?;
                let stamp = entry[pos].0;
                let echo = &mut entry[pos].1;
                let old_id = echo.id;
                echo.id = mid;
                echo.delivery = Some(Delivery::Sent);
                // The confirmation is what dates the echo:
                // it went out at the row's stamp, so the
                // bubble can show its clock time from here
                // on instead of waiting for a receipt (or
                // forever, when none names it).
                if echo.time == "\u{2026}" {
                    echo.time = crate::live::fmt_time(stamp);
                }
                Some((pos, old_id))
            });
            if let Some((pos, old_id)) = bind {
                bound_old_proto = self.session.protocol_ids.get(&old_id).cloned();
                if old_id != mid {
                    session.reindex_message_id(chat_id, pos, old_id, mid);
                    // The preview memo follows the rename, or it names a dead ID.
                    if let Some((ts, id, jid)) =
                        self.chatlist.preview_sources.get(&chat_id).cloned()
                    {
                        if id == old_id {
                            self.chatlist.preview_sources.insert(chat_id, (ts, mid, jid));
                        }
                    }
                }
                bound = true;
            }
        }
        if bound {
            // The confirmed echo is the chat's newest row:
            // the chat row's preview, time, and ticks
            // follow it, the same refresh an upsert of the
            // message would have run. Without this the row
            // stayed on the previous message until some
            // unrelated upsert happened to move it.
            self.refresh_preview_from_mirror(chat_id);
        }
        if bound {
            // A send whose wire ID the library assigned (a
            // channel comment) filed its pending archive row
            // under the app-minted ID: migrate that row to the
            // confirmed protocol ID, or the minted row stays
            // Sending forever and resend refuses it as unsettled.
            // Outside a batch the delivery advance lands on the
            // minted row BEFORE the rekey, so the Sent state
            // travels with the row to its new ID: a rekey that
            // fails (or a stop between the two writes) then
            // leaves a Sent row under the minted ID instead of
            // a Sending row no later write can advance, and a
            // rekey that finds no minted row (the confirmed
            // upsert landed first) falls through to the write
            // under the confirmed ID below.
            let store = self.session.live.as_ref().and_then(|session| session.store.as_ref());
            let migrated = match bound_old_proto.as_deref() {
                Some(old_proto) if old_proto != proto_id => {
                    // A confirmed row already under the new ID
                    // means the rekey drops the minted row
                    // instead of renaming it: the advance then
                    // dies with the minted row, so the write
                    // under the confirmed ID below must still
                    // run. Only a true rename carries the
                    // advance to the new ID.
                    let rename = store.is_some_and(|store| {
                        !store.has_message(chat_jid, proto_id).unwrap_or(true)
                    });
                    let mut advanced = false;
                    if !self.session.event_batch.active {
                        if let Some(store) = store {
                            advanced = store
                                .set_message_delivery(
                                    chat_jid,
                                    old_proto,
                                    backend::DeliveryState::Sent,
                                )
                                .unwrap_or(false);
                        }
                    }
                    let rekeyed = store.is_some_and(|store| {
                        store.rekey_message(chat_jid, old_proto, proto_id).unwrap_or(false)
                    });
                    Some(advanced && rekeyed && rename)
                }
                _ => None,
            };
            // The confirmation is archived through the monotonic
            // delivery path: a pending row advances to Sent, and
            // a row the receipts already advanced further is
            // never lowered. Inside a batch the write queues
            // with the batch's other delivery writes. A row the
            // advance-and-rekey above already settled is not
            // written twice.
            if self.session.event_batch.active {
                self.session.event_batch.delivery_writes.push((
                    chat_jid.to_owned(),
                    proto_id.to_owned(),
                    backend::DeliveryState::Sent,
                ));
            } else if migrated != Some(true) {
                if let Some(store) = store {
                    let _ = store.set_message_delivery(
                        chat_jid,
                        proto_id,
                        backend::DeliveryState::Sent,
                    );
                }
            }
            if self.chatlist.selected_chat == chat_id {
                self.sync_conversation();
            }
        }
    }

    /// Marks every pending send echo as failed after a backend
    /// crash. Without this, a failed send sat in "Sending"
    /// forever and silently vanished on restart. A crash
    /// takes every in-flight send with it, across
    /// all chats; a single send's failure is not this path's to
    /// mark, it arrives typed as
    /// [`BackendEvent::MessageSendFailed`] and binds per chat
    /// through [`Self::fail_chat_sending_echo`].
    pub(crate) fn fail_pending_echoes(&mut self) {
        let mut touched = false;
        let mut flipped: Vec<(String, String)> = Vec::new();
        if let Some(session) = &mut self.session.live {
            for (chat_id, msgs) in session.messages.iter_mut() {
                for (_, m) in msgs.iter_mut() {
                    if m.delivery == Some(Delivery::Sending) {
                        m.delivery = Some(Delivery::Failed);
                        touched = true;
                        if let (Some(jid), Some(proto)) =
                            (session.jids.get(chat_id), self.session.protocol_ids.get(&m.id))
                        {
                            flipped.push((jid.clone(), proto.clone()));
                        }
                    }
                }
            }
            // The flip is archived like the per-send failure
            // (fail_chat_sending_echo): without it a restart
            // reloads the compose-time rows as Sending and
            // the resend path, which requires Failed, refuses
            // them.
            if let Some(store) = &session.store {
                for (jid, proto) in &flipped {
                    let _ = store.set_local_delivery(jid, proto, backend::DeliveryState::Failed);
                }
            }
        }
        if touched {
            self.sync_conversation();
        }
    }

    /// Marks the echo a send failure names as failed and
    /// returns a copy of it, the binding for
    /// [`BackendEvent::MessageSendFailed`]. The event names its
    /// chat AND the protocol ID the send carried, so the bind
    /// is exact: the echo filed under that ID (a compose-time
    /// text echo, or a synthetic echo this failure is the first
    /// news of, which takes the protocol ID here so later
    /// evidence finds it) is the one that failed. The
    /// oldest-pending bind remains only as the fallback for an
    /// ID no echo can claim. The failed echo keeps its protocol
    /// ID bound in `protocol_ids`: Failed means unconfirmed, so
    /// a later upsert or receipt carrying that ID reconciles
    /// the echo instead of filing a duplicate (see
    /// `apply_message_upsert` and the receipt handler).
    pub(crate) fn fail_chat_sending_echo(
        &mut self,
        chat_jid: &str,
        proto_id: &str,
    ) -> Option<Message> {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, proto_id);
        // The echo this failure names, when an earlier bind
        // (or a resend) recorded it under a synthetic ID.
        let recorded = self
            .session
            .protocol_ids
            .iter()
            .find(|(_, proto)| proto.as_str() == proto_id)
            .map(|(app_id, _)| *app_id);
        let mut failed = None;
        let mut rebind: Option<(usize, u64)> = None;
        if let Some(session) = &mut self.session.live {
            if let Some(entry) = session.messages.get_mut(&chat_id) {
                let exact = entry.iter().position(|row| {
                    row.1.id == mid
                        && row.1.is_mine()
                        && matches!(row.1.delivery, Some(Delivery::Sending | Delivery::Failed))
                });
                let by_record = recorded.and_then(|app_id| {
                    entry.iter().position(|row| {
                        row.1.id == app_id
                            && row.1.is_mine()
                            && row.1.delivery == Some(Delivery::Sending)
                    })
                });
                // Oldest by stored timestamp, the ordering the
                // legacy success bind used.
                let oldest = entry
                    .iter()
                    .enumerate()
                    .filter(|item| {
                        item.1 .1.delivery == Some(Delivery::Sending) && item.1 .1.is_mine()
                    })
                    .min_by_key(|item| item.1 .0)
                    .map(|(pos, _)| pos);
                if let Some(pos) = exact.or(by_record).or(oldest) {
                    let echo = &mut entry[pos].1;
                    let old_id = echo.id;
                    echo.id = mid;
                    echo.delivery = Some(Delivery::Failed);
                    failed = Some(echo.clone());
                    if old_id != mid {
                        rebind = Some((pos, old_id));
                    }
                }
            }
            if let Some((pos, old_id)) = rebind {
                session.reindex_message_id(chat_id, pos, old_id, mid);
                if let Some((ts, id, jid)) = self.chatlist.preview_sources.get(&chat_id).cloned() {
                    if id == old_id {
                        self.chatlist.preview_sources.insert(chat_id, (ts, mid, jid));
                    }
                }
            }
            // The failure is a local outbox transition, archived
            // exactly (Sending and Failed share a rank, so the
            // monotonic receipt path could never record it).
            if failed.is_some() {
                if let Some(store) = &session.store {
                    let _ = store.set_local_delivery(
                        chat_jid,
                        proto_id,
                        backend::DeliveryState::Failed,
                    );
                }
            }
        }
        if failed.is_some() {
            self.session.protocol_ids.insert(mid, proto_id.to_owned());
            if self.chatlist.selected_chat == chat_id {
                self.sync_conversation();
            }
        }
        failed
    }

    /// Restores a failed text send's body into its chat's
    /// composer draft, through the same per-chat draft parking
    /// the composer itself uses (the live draft for the open
    /// chat, the parked map for any other), and persists it the
    /// way a typed draft is persisted. Only an empty draft is
    /// filled: text the user has typed since the send is theirs
    /// and is never clobbered by a late failure.
    pub(crate) fn restore_failed_text_draft(&mut self, chat_id: u64, body: &str) {
        if body.is_empty() {
            return;
        }
        if self.chatlist.selected_chat == chat_id {
            if self.conversation.composer.draft.trim().is_empty() {
                self.conversation.composer.draft = body.to_owned();
                let _ = self.persist_settings();
            }
        } else if self
            .conversation
            .composer
            .chat_drafts
            .get(&chat_id)
            .is_none_or(|draft| draft.trim().is_empty())
        {
            self.conversation.composer.chat_drafts.insert(chat_id, body.to_owned());
            let _ = self.persist_settings();
        }
    }

    /// Warms the backend's send caches for one chat (the
    /// fire-and-forget [`BackendCommand::WarmChatCache`]): a
    /// later send to the chat then skips the preparatory
    /// queries it would otherwise pay inline. Called when a
    /// conversation is opened and for the open chat when a
    /// sync episode begins. No session (demo mode) is a no-op,
    /// and there is no answer event to wait for.
    pub(crate) fn warm_chat_cache(&mut self, chat_id: u64) {
        if let Some(jid) = self.live_jid(chat_id) {
            self.send_backend(BackendCommand::WarmChatCache { chat_jid: jid });
        }
    }

    /// Re-dispatches the send behind one failed echo of the
    /// open chat and flips the echo back to Sending, so the
    /// usual MessageSent bind confirms the retry on the same
    /// bubble. Returns false (and sends nothing) when the
    /// message is not a failed own echo, or its kind carries no
    /// reusable payload: media echoes keep no bytes (the file
    /// would have to be picked again), so they cannot be
    /// re-dispatched honestly from the echo. Interactive
    /// answers are the exception: their wire spec is retained
    /// at answer time (`SessionState::interactive_answers`),
    /// so a failed answer's retry re-dispatches the answer
    /// itself, never its label as a plain text.
    ///
    /// The retry goes out under the echo's OWN protocol ID (the
    /// ID bound when the original send was filed or when its
    /// failure landed), not a fresh one: a failure that landed
    /// after the write (see [`Delivery::Failed`]) is then a
    /// duplicate the recipient dedupes on the ID, not a second
    /// copy of the message. An echo whose ID was never bound
    /// (no failure event ever named it) has nothing to reuse
    /// and is refused rather than resent under a guessed ID.
    pub(crate) fn resend_failed_message(&mut self, msg_id: u64) -> bool {
        let chat_id = self.chatlist.selected_chat;
        let Some(jid) = self.live_jid(chat_id) else {
            return false;
        };
        let Some(msg) = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.messages.get(&chat_id))
            .and_then(|entry| entry.iter().find(|(_, m)| m.id == msg_id))
            .map(|(_, m)| m.clone())
        else {
            return false;
        };
        if msg.delivery != Some(Delivery::Failed) || !msg.is_mine() {
            return false;
        }
        let Some(proto_id) = self.session.protocol_ids.get(&msg_id).cloned() else {
            return false;
        };
        let ephemeral_secs = self.ephemeral_secs_of(chat_id);
        // A comment echo is a Text-kind message whose wire
        // form is the comment send, not a plain text: without
        // its parent linkage a resend would land as an
        // unthreaded chat message. Resolve the parent's
        // protocol identity the same way the original send
        // did; a parent this session cannot name refuses the
        // resend instead of degrading it.
        //
        // Known limitation (CodeRabbit #127, architecture
        // finding): the same-ID duplicate protection the doc
        // above describes for the other kinds does not carry
        // to comments. The library's comments facade mints a
        // fresh wire ID per send and accepts no caller-chosen
        // ID, so a comment retry whose original attempt reached
        // WhatsApp but whose outcome was lost can publish a
        // second comment under the same post. Closing this
        // needs an idempotency key in the library facade; the
        // resend itself stays, because a comment that never
        // left the app (the common failure: rejected, offline)
        // must remain retryable as a comment.
        let comment_resend = match msg.comment_parent {
            Some(parent_app) => {
                let Some(parent_proto) = self.session.protocol_ids.get(&parent_app).cloned() else {
                    return false;
                };
                let parent_sender = self.session.sender_jids.get(&parent_app).cloned();
                let parent_from_me = self
                    .session
                    .live
                    .as_ref()
                    .and_then(|s| s.messages.get(&chat_id))
                    .and_then(|entry| entry.iter().find(|(_, m)| m.id == parent_app))
                    .is_some_and(|(_, m)| m.is_mine());
                Some((parent_proto, parent_sender, parent_from_me))
            }
            None => None,
        };
        // An interactive answer's echo is a plain text
        // message; without the retained spec it would fall
        // into the Text arm below and resend as a plain text,
        // losing the answer's binding to the original.
        let command = if let Some((parent_proto, parent_sender, parent_from_me)) = comment_resend {
            BackendCommand::SendComment {
                chat_jid: jid.clone(),
                send_id: Some(proto_id.clone()),
                parent_id: parent_proto,
                parent_sender_jid: parent_sender,
                parent_from_me,
                body: msg.body.clone(),
            }
        } else if let Some(answer) = self.session.interactive_answers.get(&msg_id) {
            BackendCommand::SendInteractiveResponse {
                chat_jid: jid.clone(),
                send_id: Some(proto_id.clone()),
                message_id: answer.message_id.clone(),
                sender_jid: answer.sender_jid.clone(),
                from_me: false,
                is_list: answer.is_list,
                flavor: answer.flavor,
                choice_index: answer.choice_index,
                choice_id: answer.choice_id.clone(),
                choice_text: answer.choice_text.clone(),
            }
        } else {
            match &msg.kind {
            MessageKind::Text => BackendCommand::SendText {
                chat_jid: jid.clone(),
                send_id: Some(proto_id.clone()),
                body: msg.body.clone(),
                // The quote context is not retained on the echo
                // in wire form, so a resent text goes out plain.
                quoted: None,
                ephemeral_secs,
            },
            MessageKind::Location { name, latitude, longitude } => BackendCommand::SendLocation {
                chat_jid: jid.clone(),
                send_id: Some(proto_id.clone()),
                name: name.clone(),
                latitude: *latitude,
                longitude: *longitude,
                ephemeral_secs,
            },
            MessageKind::Contact { name, phone } => BackendCommand::SendContact {
                chat_jid: jid.clone(),
                send_id: Some(proto_id.clone()),
                name: name.clone(),
                phone: phone.clone(),
                ephemeral_secs,
            },
            _ => return false,
            }
        };
        // Dispatch first: flipping the echo to
        // Sending before the dispatch, through the wrapper
        // that discards the outcome, stranded the echo at
        // Sending forever when the dispatch failed. On
        // failure the echo
        // stays Failed in both layers and can be resent again.
        if !self.send_backend_outcome(command) {
            return true;
        }
        if let Some(session) = &mut self.session.live {
            if let Some(entry) = session.messages.get_mut(&chat_id) {
                if let Some((_, m)) = entry.iter_mut().find(|(_, m)| m.id == msg_id) {
                    m.delivery = Some(Delivery::Sending);
                }
            }
            // The retry is a local transition too: the archived
            // row returns to Sending until the retry resolves.
            if let Some(store) = &session.store {
                let _ = store.set_local_delivery(&jid, &proto_id, backend::DeliveryState::Sending);
            }
        }
        self.sync_conversation();
        true
    }
}

#[cfg(test)]
mod qr_gate_tests {
    //! The pairing gate: the connect screen may paint
    //! a QR only from `ConnectQr::Live`, and that state must be
    //! unreachable without a pairable session holding a current
    //! server-issued payload. These tests pin the gate and the
    //! payload lifecycle around it (receipt, expiry, clearing on
    //! every session-ending transition). The incident they guard
    //! against: a failed live start (database key unreadable) left
    //! no session, and the connect screen painted a decorative
    //! placeholder code with a waiting-for-scan status; WhatsApp's
    //! scanner ignored it completely because it encoded nothing.

    use super::*;
    use crate::state::{App, Args};

    pub(super) fn app() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the gate tests own the state
        // from here.
        app.session.live = None;
        app.session.live_mode = false;
        app.session.live_start_error = None;
        (app, ctx)
    }

    pub(super) fn session(status: LinkStatus, with_payload: bool) -> LiveSession {
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
        let (_evt_tx, evt_rx) = std::sync::mpsc::channel::<BackendEvent>();
        let mut session = LiveSession {
            saved_contacts: std::collections::HashMap::new(),
            saved_contact_forms: std::collections::HashMap::new(),
            retired_contact_forms: std::collections::HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            sync_finishing: false,
            chat_positions: std::collections::HashMap::new(),
            roster_generation: 0,
            archive_starred_generation: 0,
            channels: BackendChannels { commands: cmd_tx, events: evt_rx },
            status,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            passkey: None,
            passkey_ceremony: Default::default(),
            account: String::new(),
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
            store: None,
            pending_archive: None,
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake: false,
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
        };
        if with_payload {
            session.qr = Some(backend::qr_matrix("ref,noise,identity,adv,1").unwrap());
            session.qr_expires_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        }
        session
    }

    #[test]
    pub(super) fn no_session_and_no_error_is_demo() {
        let (app, _ctx) = app();
        assert!(matches!(app.connect_qr(), ConnectQr::Demo));
    }

    #[test]
    pub(super) fn failed_start_is_reported_not_painted() {
        let (mut app, _ctx) = app();
        app.session.live_start_error = Some("the database key could not be read".to_owned());
        match app.connect_qr() {
            ConnectQr::StartFailed(message) => {
                assert!(message.contains("database key"));
            }
            _ => panic!("a failed start must surface as StartFailed"),
        }
    }

    #[test]
    pub(super) fn failed_start_beats_a_leftover_session() {
        // A restart that aborts on the key leaves the previous
        // session struct in place; the newest fact is the failure,
        // and the gate must not resurrect the old payload.
        let (mut app, _ctx) = app();
        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        app.session.live_start_error = Some("the database key could not be read".to_owned());
        assert!(matches!(app.connect_qr(), ConnectQr::StartFailed(_)));
    }

    #[test]
    pub(super) fn pairable_status_without_payload_is_connecting() {
        let (mut app, _ctx) = app();
        app.session.live = Some(session(LinkStatus::Starting, false));
        assert!(matches!(app.connect_qr(), ConnectQr::Connecting));
        app.session.live = Some(session(LinkStatus::WaitingQr, false));
        assert!(matches!(app.connect_qr(), ConnectQr::Connecting));
    }

    #[test]
    pub(super) fn pairable_status_with_payload_is_live() {
        let (mut app, _ctx) = app();
        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        assert!(matches!(app.connect_qr(), ConnectQr::Live(_)));
        app.session.live = Some(session(LinkStatus::CodeReady, true));
        assert!(matches!(app.connect_qr(), ConnectQr::Live(_)));
    }

    #[test]
    pub(super) fn down_session_holding_a_payload_is_never_live() {
        // The pin for the whole gate: whatever a session still
        // holds, a status that cannot pair must not reach the
        // painter. (The lifecycle handlers also clear the payload
        // on these transitions; the gate is the second wall.)
        let (mut app, _ctx) = app();
        for status in [
            LinkStatus::Failed("boom".to_owned()),
            LinkStatus::Lost("gone".to_owned()),
            LinkStatus::Crashed("dead".to_owned()),
            LinkStatus::LoggedOut,
            LinkStatus::Banned(401),
            LinkStatus::Linked,
        ] {
            app.session.live = Some(session(status, true));
            assert!(
                matches!(app.connect_qr(), ConnectQr::Unavailable(_)),
                "status {:?} must not be Live",
                app.session.live.as_ref().unwrap().status
            );
        }
    }

    #[test]
    pub(super) fn qr_event_stores_payload_with_its_validity_window() {
        let (mut app, ctx) = app();
        app.session.live = Some(session(LinkStatus::Starting, false));
        let before = std::time::Instant::now();
        app.apply_event(
            &ctx,
            BackendEvent::QrCode {
                payload: "ref,noise,identity,adv,1".to_owned(),
                valid_for: std::time::Duration::from_secs(60),
            },
        );
        let live = app.session.live.as_ref().unwrap();
        assert_eq!(live.status, LinkStatus::WaitingQr);
        assert!(live.qr.is_some());
        let expires = live.qr_expires_at.expect("the window is stored");
        assert!(expires > before + std::time::Duration::from_secs(50));
        assert!(expires <= before + std::time::Duration::from_secs(61));
    }

    #[test]
    pub(super) fn connection_loss_and_failure_clear_the_payload() {
        let (mut app, ctx) = app();
        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        app.apply_event(&ctx, BackendEvent::ConnectionLost { reason: "stream ended".to_owned() });
        let live = app.session.live.as_ref().unwrap();
        assert!(matches!(live.status, LinkStatus::Lost(_)));
        assert!(live.qr.is_none() && live.qr_expires_at.is_none());

        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        app.apply_event(&ctx, BackendEvent::Error { message: "socket closed".to_owned() });
        let live = app.session.live.as_ref().unwrap();
        assert!(matches!(live.status, LinkStatus::Failed(_)));
        assert!(live.qr.is_none() && live.qr_expires_at.is_none());
    }

    #[test]
    pub(super) fn qr_expired_clears_payload_and_fails_the_attempt() {
        let (mut app, ctx) = app();
        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        app.apply_event(&ctx, BackendEvent::QrExpired);
        let live = app.session.live.as_ref().unwrap();
        assert!(live.qr.is_none() && live.qr_expires_at.is_none());
        assert!(matches!(live.status, LinkStatus::Failed(_)));
    }

    #[test]
    pub(super) fn qr_expired_keeps_a_pairing_code_flow_alive() {
        // The library leaves the connection up when a pair-code
        // flow is outstanding; the on-screen code must survive
        // the QR budget ending.
        let (mut app, ctx) = app();
        let mut s = session(LinkStatus::CodeReady, true);
        s.pair_code = Some("ABCD1234".to_owned());
        app.session.live = Some(s);
        app.apply_event(&ctx, BackendEvent::QrExpired);
        let live = app.session.live.as_ref().unwrap();
        assert!(live.qr.is_none());
        assert_eq!(live.status, LinkStatus::CodeReady);
        assert_eq!(live.pair_code.as_deref(), Some("ABCD1234"));
    }

    #[test]
    pub(super) fn expiry_sweep_drops_only_a_past_due_payload() {
        let (mut app, _ctx) = app();
        let mut stale = session(LinkStatus::WaitingQr, true);
        stale.qr_expires_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
        app.session.live = Some(stale);
        app.sweep_qr_expiry();
        assert!(app.session.live.as_ref().unwrap().qr.is_none());

        app.session.live = Some(session(LinkStatus::WaitingQr, true));
        app.sweep_qr_expiry();
        assert!(app.session.live.as_ref().unwrap().qr.is_some());
    }

    /// Runs one frame whose only input is the
    /// Ctrl+Alt+Shift+N new-group chord.
    fn press_new_group_chord(app: &mut App, ctx: &egui::Context) {
        let chord = egui::Modifiers {
            command: true,
            ctrl: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![
                egui::Event::ModifiersChanged(chord),
                egui::Event::Key {
                    key: egui::Key::N,
                    physical_key: Some(egui::Key::N),
                    pressed: true,
                    repeat: false,
                    modifiers: chord,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.handle_shortcuts(ctx));
        out.textures_delta.clear();
    }

    /// The New Group chord switches screens (it lands on
    /// Chats to open the flow), so while the connect gate
    /// holds it must not fire: on the Connect screen,
    /// unpaired, it would be a back door off the link flow,
    /// the same bypass the gate holds FocusSearch and
    /// OpenSettings for. Once linked, the same chord on the
    /// same screen behaves as usual.
    #[test]
    pub(super) fn new_group_chord_is_held_by_the_connect_gate_until_linked() {
        let (mut app, ctx) = app();
        app.shell.screen = crate::state::Screen::Connect;
        press_new_group_chord(&mut app, &ctx);
        assert_eq!(app.shell.screen, crate::state::Screen::Connect);
        assert!(!app.panels.new_chat.open);
        app.session.live = Some(session(LinkStatus::Linked, false));
        press_new_group_chord(&mut app, &ctx);
        assert_eq!(app.shell.screen, crate::state::Screen::Chats);
        assert!(app.panels.new_chat.open);
        assert_eq!(app.panels.new_chat.step, crate::state::NewChatStep::GroupParticipants);
    }
}

#[cfg(test)]
mod logout_tests {
    use super::*;
    use crate::state::{App, Args, Screen, UiConfirm};

    const CHAT_JID: &str = "6281234567890@s.whatsapp.net";

    /// An app in live mode on a hand-fed backend channel, the
    /// same harness shape as the other live test modules. The
    /// session starts linked on the fake backend; tests that
    /// need the real backend's end-of-run semantics flip
    /// `fake` off, which is the only difference that matters to
    /// the logout paths.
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
        // App::new may have attempted a real live start against
        // this machine's data dir; the harness owns the state
        // from here (the same normalization the gate tests use).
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
            pending_archive: None,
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

    /// A push through the recording append keeps
    /// a completed index truthful: the pushed row resolves at
    /// its position, an absent ID is still proven absent by
    /// the (still complete) index, and the rows before the
    /// push keep their positions.
    #[test]
    pub(super) fn push_message_keeps_a_complete_index_truthful() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let session = app.session.live.as_mut().unwrap();
        session.messages.insert(
            chat_id,
            vec![
                (1_700_000_000, Message::theirs(11, "Sender", "one", "10:00")),
                (1_700_000_060, Message::theirs(12, "Sender", "two", "10:01")),
            ],
        );
        session.rebuild_msg_index(chat_id);
        session.push_message(chat_id, 1_700_000_120, Message::mine(9_000_001, "echo", "…"), None);
        assert_eq!(session.message_position(chat_id, 9_000_001), Some(2));
        assert_eq!(session.message_position(chat_id, 11), Some(0));
        assert_eq!(session.message_position(chat_id, 12), Some(1));
        assert_eq!(
            session.message_position(chat_id, 424_242),
            None,
            "absence is still proven, not scanned into a duplicate-prone miss"
        );
        assert!(
            session.msg_index_complete.contains(&chat_id),
            "an append moves no row, so completeness survives it"
        );
        assert_eq!(session.messages[&chat_id].len(), 3);
    }

    /// The ephemeral index: a push registers its
    /// expiry, a re-note with a new expiry moves the entry, a
    /// drop removes it, and `take_due_ephemeral` hands out
    /// exactly the pairs whose time has come, earliest buckets
    /// first, leaving later ones indexed.
    #[test]
    pub(super) fn ephemeral_index_tracks_push_move_drop_and_due() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let session = app.session.live.as_mut().unwrap();
        let mut timed = Message::mine(9_000_002, "timed", "10:00");
        timed.expires_at = 500;
        session.push_message(chat_id, 1_700_000_000, timed, None);
        session.push_message(
            chat_id,
            1_700_000_060,
            Message::mine(9_000_003, "plain", "10:01"),
            None,
        );
        assert_eq!(session.ephemeral_index.len(), 1, "only the timed message is indexed");
        assert!(session.take_due_ephemeral(499).is_empty(), "nothing is due before its second");
        // A re-note under a later expiry moves the entry.
        session.note_ephemeral(chat_id, 9_000_002, 500, 900);
        assert!(session.take_due_ephemeral(500).is_empty(), "the old bucket no longer holds it");
        // A drop removes the entry wherever it sits.
        session.drop_ephemeral(chat_id, 9_000_002);
        assert!(session.ephemeral_index.is_empty(), "a dropped message leaves no entry");
        // Due pairs come out at their second; later ones stay.
        session.note_ephemeral(chat_id, 9_000_002, 0, 900);
        session.note_ephemeral(chat_id, 9_000_003, 0, 1_200);
        assert_eq!(session.take_due_ephemeral(900), vec![(chat_id, 9_000_002)]);
        assert_eq!(session.ephemeral_index.len(), 1, "the later bucket stays indexed");
        assert_eq!(session.take_due_ephemeral(1_200), vec![(chat_id, 9_000_003)]);
    }

    /// Mirror paging: trimming a chat past the
    /// retention window keeps exactly the newest rows, the
    /// rebuilt index resolves every retained row at its real
    /// position and still proves a trimmed row absent, and
    /// the trimmed rows' companion state (ephemeral entries,
    /// media references) leaves with them. A chat the user
    /// paged is never trimmed.
    #[test]
    pub(super) fn trim_chat_window_keeps_newest_and_a_truthful_index() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let total = MIRROR_RETENTION_BACKGROUND + 10;
        let session = app.session.live.as_mut().unwrap();
        let rows: Vec<(i64, Message)> = (0..total)
            .map(|i| {
                (1_700_000_000 + i as i64, Message::theirs(i as u64 + 1, "Sender", "x", "10:00"))
            })
            .collect();
        session.messages.insert(chat_id, rows);
        session.rebuild_msg_index(chat_id);
        // Companion state on the oldest row: an expiry entry
        // and a media reference, both scoped to that row.
        session.note_ephemeral(chat_id, 1, 0, 500);
        session.photo_refs.insert(
            1,
            backend::PhotoRef {
                direct_path: String::new(),
                media_key: Vec::new(),
                file_sha256: Vec::new(),
                file_enc_sha256: Vec::new(),
                file_length: 0,
            },
        );
        session.trim_chat_window(chat_id, None);
        let kept = &session.messages[&chat_id];
        assert_eq!(
            kept.len(),
            MIRROR_RETENTION_BACKGROUND,
            "exactly the background window is retained"
        );
        assert_eq!(kept.first().map(|(_, m)| m.id), Some(11), "the oldest rows left");
        assert_eq!(kept.last().map(|(_, m)| m.id), Some(total as u64), "the newest stayed");
        let kept_ids: Vec<u64> = kept.iter().map(|(_, m)| m.id).collect();
        for (pos, id) in kept_ids.iter().enumerate() {
            assert_eq!(
                session.message_position(chat_id, *id),
                Some(pos),
                "every retained row resolves at its position"
            );
        }
        assert_eq!(
            session.message_position(chat_id, 1),
            None,
            "a trimmed row is proven absent by the complete index"
        );
        assert!(session.msg_index_complete.contains(&chat_id));
        assert!(session.ephemeral_index.is_empty(), "the trimmed expiry entry is gone");
        assert!(!session.photo_refs.contains_key(&1), "the trimmed reference is gone");
        // A paged chat keeps its extended window whole.
        session.paged_chats.insert(chat_id);
        session.push_message(
            chat_id,
            1_700_100_000,
            Message::mine(9_000_009, "more", "10:09"),
            None,
        );
        assert_eq!(
            session.messages[&chat_id].len(),
            MIRROR_RETENTION_BACKGROUND + 1,
            "a user-extended window is not trimmed back"
        );
    }

    /// Harness: an app whose session has no store
    /// (it is away with a load worker that will never report),
    /// reopen coordinates pointing at a real archive file in a
    /// temp dir, and a pending load stamped as the caller asks.
    /// The load channel's sender comes back with the app: held,
    /// the load looks wedged; dropped, the worker looks dead.
    pub(super) fn app_with_doomed_load(
        expired: bool,
    ) -> (App, std::path::PathBuf, std::sync::mpsc::Sender<ArchiveLoad>) {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let dir = std::env::temp_dir().join(format!(
            "whatsheaven-qc1642-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("archive.db");
        let key = [7u8; 32];
        // Create the archive the reopen must land on, then
        // close it: the reopen has to succeed against the real
        // file, not an in-memory stand-in.
        drop(store::Store::open(&path, &key).unwrap());
        app.session.archive_reopen = Some((path, key));
        app.session.live.as_mut().unwrap().store = None;
        let (load_tx, load_rx) = std::sync::mpsc::channel::<ArchiveLoad>();
        app.session.archive_load = Some(PendingArchiveLoad {
            rx: load_rx,
            gen: app.session.archive_load_gen,
            started: if expired {
                std::time::Instant::now()
                    - (ARCHIVE_LOAD_TIMEOUT + std::time::Duration::from_secs(1))
            } else {
                std::time::Instant::now()
            },
        });
        (app, dir, load_tx)
    }

    /// Watchdog path: a load that outlives the
    /// timeout settles as a failure, the failure stays visible
    /// as start state, and the store is reopened, so a write
    /// that would otherwise be silently skipped for the rest
    /// of the session now lands in the archive.
    #[test]
    pub(super) fn archive_load_watchdog_failure_reopens_the_store_for_writes() {
        let (mut app, dir, _load_tx) = app_with_doomed_load(true);
        app.poll_archive_load();
        assert!(app.session.archive_load.is_none(), "the doomed load is settled");
        assert!(app.session.live_start_error.is_some(), "the failure stays visible as start state");
        let store = app
            .session
            .live
            .as_ref()
            .unwrap()
            .store
            .as_ref()
            .expect("the failure path reopened a store");
        store.set_blocked_chats(&[42]).unwrap();
        assert_eq!(store.blocked_chats().unwrap(), Some(vec![42]), "the write landed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Worker-death path: the channel disconnects
    /// without a snapshot, and the same reopen restores the
    /// session's writes.
    #[test]
    pub(super) fn archive_load_worker_death_reopens_the_store_for_writes() {
        let (mut app, dir, load_tx) = app_with_doomed_load(false);
        drop(load_tx);
        app.poll_archive_load();
        assert!(app.session.archive_load.is_none(), "the dead load is settled");
        assert!(app.session.live_start_error.is_some(), "the failure stays visible as start state");
        let store = app
            .session
            .live
            .as_ref()
            .unwrap()
            .store
            .as_ref()
            .expect("the failure path reopened a store");
        store.set_blocked_chats(&[7]).unwrap();
        assert_eq!(store.blocked_chats().unwrap(), Some(vec![7]), "the write landed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) fn sent_commands(
        cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// Parking the confirmation (what the account menu's Log out
    /// row does) sends nothing, and cancelling it (what the
    /// modal's Cancel, Escape and dim click do) sends nothing
    /// either: the disconnect exists only behind the confirm.
    #[test]
    pub(super) fn asking_and_cancelling_send_no_disconnect() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        assert!(app.can_log_out());
        app.shell.ui_confirm = Some(UiConfirm::LogOut);
        assert!(sent_commands(&cmd_rx).is_empty(), "asking must not send");
        app.shell.ui_confirm = None;
        assert!(sent_commands(&cmd_rx).is_empty(), "cancelling must not send");
        assert!(app.can_log_out(), "the session is untouched");
    }

    /// Confirming sends Disconnect exactly once: the request is
    /// latched on the session, so even a repeat call (a second
    /// confirm landing late) cannot send it again.
    #[test]
    pub(super) fn confirmed_log_out_sends_disconnect_exactly_once() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.log_out();
        let sent = sent_commands(&cmd_rx);
        assert_eq!(sent.len(), 1, "exactly one command: {sent:?}");
        assert!(matches!(sent[0], BackendCommand::Disconnect));
        let session = app.session.live.as_ref().unwrap();
        assert!(session.logout_requested);
        assert!(matches!(session.status, LinkStatus::LoggingOut));
        assert_eq!(app.shell.screen, Screen::Connect);
        assert!(!app.can_log_out(), "no second offer while one is in flight");
        app.log_out();
        assert!(sent_commands(&cmd_rx).is_empty(), "no second disconnect");
    }

    /// Starting a resync sends the command exactly once: the
    /// latch is claimed, so a repeat call while the run is in
    /// flight sends nothing, and the start leaves a Busy notice
    /// standing so the user sees the run begin.
    #[test]
    pub(super) fn resync_sends_once_and_latches_until_the_result() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        assert!(app.can_resync_app_state());
        app.start_app_state_resync();
        let sent = sent_commands(&cmd_rx);
        assert_eq!(sent.len(), 1, "exactly one command: {sent:?}");
        assert!(matches!(sent[0], BackendCommand::ResyncAppState));
        assert!(app.session.live.as_ref().unwrap().app_state_resyncing);
        assert_eq!(app.shell.notice.as_ref().map(|n| n.kind), Some(crate::state::NoticeKind::Busy));
        assert!(!app.can_resync_app_state(), "no second offer while one is running");
        app.start_app_state_resync();
        assert!(sent_commands(&cmd_rx).is_empty(), "no second command while latched");
    }

    /// A session that is not linked has no synced state to
    /// repair, and no session at all is a no-op: neither sends
    /// the resync command.
    #[test]
    pub(super) fn resync_refuses_sessions_that_are_not_linked() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().status = LinkStatus::WaitingQr;
        assert!(!app.can_resync_app_state());
        app.start_app_state_resync();
        assert!(sent_commands(&cmd_rx).is_empty());
        app.session.live = None;
        app.start_app_state_resync();
        assert!(app.session.live.is_none());
    }

    /// A session that lost its connection before ever
    /// linking cannot resync: it never held synced state.
    #[test]
    pub(super) fn resync_refuses_a_lost_session_that_never_linked() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().status = LinkStatus::Lost("gone".to_owned());
        assert!(!app.can_resync_app_state());
    }

    /// A session that linked and then lost its connection
    /// keeps the action: the link record survives the drop.
    #[test]
    pub(super) fn resync_allows_a_lost_session_that_linked_before() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let session = app.session.live.as_mut().unwrap();
        session.status = LinkStatus::Lost("gone".to_owned());
        session.connected_at = Some(1_700_000_000);
        assert!(app.can_resync_app_state());
    }

    /// The completion event releases the latch and replaces
    /// the Busy notice with the success notice: the run the
    /// user started visibly finishes, and the action can run
    /// again.
    #[test]
    pub(super) fn resync_completion_releases_the_latch_and_reports_success() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.start_app_state_resync();
        tx.send(BackendEvent::AppStateResynced).unwrap();
        drain_all(&mut app, &ctx);
        assert!(!app.session.live.as_ref().unwrap().app_state_resyncing);
        assert!(app.can_resync_app_state());
        assert_eq!(app.shell.notice.as_ref().map(|n| n.kind), Some(crate::state::NoticeKind::Info));
        assert_eq!(app.notice_str(), Some("Your account data was refreshed from the server."));
    }

    /// The failure event releases the latch too and surfaces
    /// the backend's words as an Error notice, so a failed run
    /// never leaves the action stuck disabled or the user
    /// without an answer.
    #[test]
    pub(super) fn resync_failure_releases_the_latch_and_reports_the_failure() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.start_app_state_resync();
        tx.send(BackendEvent::AppStateResyncFailed {
            message: "Resyncing account data failed: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(!app.session.live.as_ref().unwrap().app_state_resyncing);
        assert!(app.can_resync_app_state());
        assert_eq!(
            app.shell.notice.as_ref().map(|n| n.kind),
            Some(crate::state::NoticeKind::Error)
        );
        assert!(
            app.notice_str().is_some_and(|s| s.contains("connection lost")),
            "the failure words reach the notice: {:?}",
            app.notice_str()
        );
    }

    /// A session that is not linked has nothing to unlink, and
    /// no session at all is a no-op: neither sends a command.
    #[test]
    pub(super) fn log_out_refuses_sessions_that_are_not_linked() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().status = LinkStatus::WaitingQr;
        assert!(!app.can_log_out());
        app.log_out();
        assert!(sent_commands(&cmd_rx).is_empty());
        app.session.live = None;
        app.log_out();
        assert!(app.session.live.is_none());
    }

    /// The fake backend answers Disconnect with LoggedOut and
    /// keeps running: applying the event shuts the fake down and
    /// tears the session down in the same pass, leaving the app
    /// on the connect screen's logged-out state with the ended
    /// account's data no longer presented.
    #[test]
    pub(super) fn fake_logout_event_tears_the_session_down() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            "fake-1",
            CHAT_JID,
            Some("Sender".to_owned()),
            "hello".to_owned(),
            1_700_000_000,
            false,
        )))
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(!app.chatlist.chats.is_empty(), "the chat mirror is populated");
        app.log_out();
        let _ = sent_commands(&cmd_rx);
        tx.send(BackendEvent::LoggedOut).unwrap();
        drain_all(&mut app, &ctx);
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.iter().any(|c| matches!(c, BackendCommand::Shutdown)),
            "the fake is shut down so its supervisor exits: {sent:?}"
        );
        assert!(app.session.live.is_none(), "the session is dropped");
        assert!(app.session.logged_out);
        assert_eq!(app.shell.screen, Screen::Connect);
        assert!(app.chatlist.chats.is_empty(), "no stale chats presented as live");
        assert!(
            matches!(app.connect_qr(), ConnectQr::LoggedOut),
            "the connect gate shows the logged-out state, not the demo panel"
        );
    }

    /// A logout tears the new-chat panel down with the
    /// session: the panel may be open on the new-group flow
    /// with a draft built from the ended account's roster
    /// (picked participants and their contact snapshots, the
    /// group name, the picker search), and none of it may
    /// survive into the next account that links in this
    /// instance, which would otherwise see the previous
    /// account's picks and could submit their addresses
    /// under its own session.
    #[test]
    pub(super) fn logout_clears_the_new_chat_panel_and_group_draft() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        crate::rich_ui::group_create::start_new_group(&mut app);
        app.panels.groups.create_participants.push(crate::state::NewChatContact {
            name: "Sender".to_owned(),
            phone: "6281234567890".to_owned(),
            username: String::new(),
            chat_id: Some(1),
            jid: CHAT_JID.to_owned(),
            about: String::new(),
        });
        app.panels.groups.create_name = "Draft group".to_owned();
        app.panels.groups.create_search = "sen".to_owned();
        app.panels.groups.create_error = Some("stale error".to_owned());
        app.panels.new_chat.step = crate::state::NewChatStep::GroupInfo;
        app.panels.new_chat.search = "sen".to_owned();
        app.log_out();
        let _ = sent_commands(&cmd_rx);
        tx.send(BackendEvent::LoggedOut).unwrap();
        drain_all(&mut app, &ctx);
        assert!(app.session.live.is_none(), "the session is dropped");
        assert!(!app.panels.new_chat.open, "the panel is closed");
        assert_eq!(app.panels.new_chat.step, crate::state::NewChatStep::Picker);
        assert!(
            app.panels.groups.create_participants.is_empty(),
            "no picked participant survives the logout"
        );
        assert!(app.panels.groups.create_name.is_empty());
        assert!(app.panels.groups.create_search.is_empty());
        assert!(app.panels.groups.create_error.is_none());
        assert!(app.panels.new_chat.search.is_empty());
    }

    /// Logout drops the parked link with the session: a link
    /// parked for the ended account is never retried against
    /// the next one.
    #[test]
    pub(super) fn logout_drops_the_parked_link() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.services.pending_link =
            Some("whatsheaven://chat/6281234567890@s.whatsapp.net".to_owned());
        app.end_live_session();
        assert!(app.session.live.is_none(), "the session is dropped");
        assert!(app.services.pending_link.is_none(), "logout clears the parked link");
    }

    /// A link parked while the session was still starting is
    /// dropped too: the session is already gone, so there is
    /// nothing for the retry to act on.
    #[test]
    pub(super) fn logout_drops_a_link_parked_before_the_session_started() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.session.live = None;
        app.services.pending_link = Some("whatsheaven://join/AbC123xYz9876543210qWe".to_owned());
        app.end_live_session();
        assert!(app.services.pending_link.is_none(), "logout clears the parked link");
    }

    /// Logout drops the inbox files with the session: a link a
    /// second process forwarded but no poll drained yet must
    /// not be taken by the next account's first poll. The
    /// fixture runs against the machine's real data dir, so
    /// the file's presence is retried once before the logout:
    /// a parallel test's poll could consume it first, which
    /// still proves the discard either way.
    #[test]
    pub(super) fn logout_drops_the_forwarded_link_files() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let home = backend::data_dir();
        let _ = crate::deep_link::forward_link(
            &home,
            "whatsheaven://chat/6281234567890@s.whatsapp.net",
        );
        if !crate::deep_link::inbox_has_files(&home) {
            let _ = crate::deep_link::forward_link(
                &home,
                "whatsheaven://chat/6281234567890@s.whatsapp.net",
            );
        }
        app.end_live_session();
        assert!(
            !crate::deep_link::inbox_has_files(&home),
            "logout discards the forwarded link files"
        );
        crate::deep_link::discard_link_inbox(&home);
    }

    /// The real backend reports a deregistration failure AFTER
    /// the LoggedOut event and then ends its run. Both events
    /// are applied before the teardown, so the failure wording
    /// reaches the notice instead of a clean "logged out" claim,
    /// and the closed channel then drops the session.
    #[test]
    pub(super) fn deregistration_failure_is_shown_before_the_teardown() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().fake = false;
        app.log_out();
        tx.send(BackendEvent::LoggedOut).unwrap();
        tx.send(BackendEvent::Error {
            message: "Logging out did not reach the server: offline. \
                      This device may still appear linked on your phone."
                .to_owned(),
        })
        .unwrap();
        drop(tx);
        drain_all(&mut app, &ctx);
        let notice = app.notice_str().unwrap_or_default().to_owned();
        assert!(
            notice.contains("still appear linked on your phone"),
            "the deregistration failure is the visible outcome: {notice}"
        );
        assert!(app.session.live.is_none(), "the ended session is dropped");
        assert!(app.session.logged_out);
        assert_eq!(app.shell.screen, Screen::Connect);
    }

    /// A logout from the phone side carries no local request:
    /// the session stands while the backend is still reporting,
    /// and is torn down when its run ends (the channel closes).
    #[test]
    pub(super) fn phone_side_logout_tears_down_when_the_run_ends() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().fake = false;
        tx.send(BackendEvent::LoggedOut).unwrap();
        drain_all(&mut app, &ctx);
        assert!(app.session.live.is_some(), "no teardown before the run ends");
        drop(tx);
        app.poll_backend(&ctx);
        assert!(app.session.live.is_none());
        assert!(app.session.logged_out);
        assert!(matches!(app.connect_qr(), ConnectQr::LoggedOut));
    }

    /// A closed channel with no logout behind it (the supervisor
    /// gave up after repeated crashes) must not drop the
    /// session: its failure state stays on screen.
    #[test]
    pub(super) fn channel_close_without_logout_keeps_the_session() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.session.live.as_mut().unwrap().fake = false;
        app.session.live.as_mut().unwrap().status =
            LinkStatus::Failed("The connection failed twice and stopped.".to_owned());
        drop(tx);
        app.poll_backend(&ctx);
        assert!(app.session.live.is_some(), "the failure state is kept");
        assert!(!app.session.logged_out);
    }
}

/// How long a deferred archive load may take before the poll
/// treats it as wedged and fails it (see
/// [`App::poll_archive_load`]). Real loads take seconds even on
/// a large archive; this bound exists only so a stuck worker
/// can never trap the session behind held events.
const ARCHIVE_LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// The most messages one staged-apply slice seeds, whatever
/// the clock says: the wall-time budget alone would let a
/// burst of trivial rows run far past a frame's share (the
/// same reasoning as the event drain's MAX_EVENTS_PER_FRAME).
const ARCHIVE_SLICE_MESSAGE_CAP: usize = 512;

mod archive_load;
pub(crate) mod passkey_link;
mod teardown;

#[cfg(test)]
mod start_fresh_tests {
    use super::{move_stranded_data_aside, stranded_files};

    pub(super) fn temp_data_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-start-fresh-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("data dir");
        dir
    }

    /// The inventory is exactly the fail-closed set: both
    /// databases (with sidecars) and the key file. Settings and
    /// other artifacts are not stranded and must not be listed.
    #[test]
    pub(super) fn stranded_files_cover_both_databases_and_the_key_file() {
        let dir = temp_data_dir("inventory");
        std::fs::write(dir.join("archive.db"), b"a").unwrap();
        std::fs::write(dir.join("archive.db-wal"), b"a").unwrap();
        std::fs::write(dir.join("db.key"), b"k").unwrap();
        let account = dir.join("accounts").join("default");
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(account.join("session.db"), b"s").unwrap();
        std::fs::write(dir.join("settings.json"), b"{}").unwrap();
        let names: Vec<String> = stranded_files(&dir)
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert!(names.contains(&"archive.db".to_owned()), "{names:?}");
        assert!(names.contains(&"archive.db-wal".to_owned()), "{names:?}");
        assert!(names.contains(&"db.key".to_owned()), "{names:?}");
        assert!(names.contains(&"accounts/default/session.db".to_owned()), "{names:?}");
        assert!(!names.contains(&"settings.json".to_owned()), "settings stay: {names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The move preserves the data (bytes and layout) inside the
    /// backup folder, leaves unrelated files in place, and
    /// leaves nothing stranded behind, which is what lets the
    /// next key load mint a fresh key.
    #[test]
    pub(super) fn start_fresh_move_keeps_the_data_and_clears_the_way() {
        let dir = temp_data_dir("move");
        std::fs::write(dir.join("archive.db"), b"archive").unwrap();
        std::fs::write(dir.join("db.key"), b"malformed").unwrap();
        let account = dir.join("accounts").join("default");
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(account.join("session.db"), b"session").unwrap();
        std::fs::write(dir.join("settings.json"), b"{}").unwrap();
        let backup = move_stranded_data_aside(&dir).expect("move");
        assert!(backup.starts_with(&dir));
        assert_eq!(std::fs::read(backup.join("archive.db")).unwrap(), b"archive");
        assert_eq!(std::fs::read(backup.join("db.key")).unwrap(), b"malformed");
        assert_eq!(std::fs::read(backup.join("accounts/default/session.db")).unwrap(), b"session");
        assert!(!dir.join("archive.db").exists());
        assert!(!dir.join("db.key").exists());
        assert!(!account.join("session.db").exists());
        assert!(dir.join("settings.json").exists(), "unrelated files stay put");
        assert!(stranded_files(&dir).is_empty(), "nothing stranded remains");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub(super) use archive_load::{archive_slice_len, load_archive_snapshot};

/// One archive snapshot's staged apply, in flight on the
/// session: stage 0 (see [`App::begin_archive_apply`])
/// has installed the store, the chat list and the per-chat
/// metadata; what remains here is the snapshot's messages,
/// seeded chat by chat across frames by
/// [`App::advance_archive_apply`]. The end state of the
/// mirrors matches a wholesale install's, spread over
/// frames so the UI paints between slices, with one deliberate
/// difference: a chat larger than the mirror
/// retention window seeds only its newest rows, and the rest
/// page back from the archive on demand.
pub(crate) struct PendingArchiveApply {
    /// Sender half of the formal pending load's channel (see
    /// `begin_archive_apply`): held, never sent on, so the
    /// channel stays open and silent for exactly the staging's
    /// lifetime and `poll_backend` keeps holding event
    /// application behind it.
    _hold: std::sync::mpsc::Sender<ArchiveLoad>,
    /// Chat JIDs in snapshot order, aligned by index with
    /// [`Self::messages`].
    chat_jids: Vec<String>,
    /// Archived messages per chat, aligned by index with
    /// [`Self::chat_jids`], consumed by cursor as the seeding
    /// advances (`next_chat` / `next_message` are the record
    /// of what has been seeded; seeded vecs are never read
    /// again).
    messages: Vec<Vec<(backend::LiveMessage, i64)>>,
    /// The snapshot's call records, merged into the Calls
    /// panel when the apply finishes.
    call_records: Vec<backend::CallRecord>,
    /// Read failures the snapshot collected, surfaced once
    /// when the apply finishes, in the load's own wording.
    problems: Vec<String>,
    /// Backend commands re-registering archived poll and
    /// event creation secrets, collected while seeding and
    /// sent when the apply finishes (they need the finished
    /// session to send commands through).
    poll_secrets: Vec<BackendCommand>,
    /// Index of the chat currently being seeded.
    next_chat: usize,
    /// Messages of the current chat already seeded.
    next_message: usize,
    /// The current chat's converted rows, accumulated until
    /// the chat completes and they land in the mirror at once.
    current_rows: Vec<(i64, Message)>,
    /// The current chat's position index, built row by row
    /// alongside `current_rows`, so completing a chat costs
    /// one map insert instead of a rebuild pass over its
    /// whole vec.
    current_index: HashMap<u64, usize>,
}

#[cfg(test)]
mod archive_slice_tests {
    //! The staged apply's slice boundary arithmetic:
    //! a slice seeds the rest of a small chat, never more than
    //! the cap in total, and nothing once the cap is spent.

    use super::{archive_slice_len, ARCHIVE_SLICE_MESSAGE_CAP};

    #[test]
    fn an_empty_chat_seeds_nothing() {
        assert_eq!(archive_slice_len(0, 0), 0);
    }

    #[test]
    fn a_chat_within_the_cap_seeds_in_one_slice() {
        assert_eq!(archive_slice_len(3, 0), 3);
        assert_eq!(archive_slice_len(ARCHIVE_SLICE_MESSAGE_CAP, 0), ARCHIVE_SLICE_MESSAGE_CAP);
    }

    #[test]
    fn a_large_chat_is_capped() {
        assert_eq!(archive_slice_len(ARCHIVE_SLICE_MESSAGE_CAP + 1, 0), ARCHIVE_SLICE_MESSAGE_CAP);
        assert_eq!(archive_slice_len(usize::MAX, 0), ARCHIVE_SLICE_MESSAGE_CAP);
    }

    #[test]
    fn messages_seeded_earlier_in_the_slice_consume_the_cap() {
        assert_eq!(archive_slice_len(100, ARCHIVE_SLICE_MESSAGE_CAP - 40), 40);
        assert_eq!(archive_slice_len(10, ARCHIVE_SLICE_MESSAGE_CAP - 40), 10);
    }

    #[test]
    fn a_spent_cap_seeds_nothing_more() {
        assert_eq!(archive_slice_len(100, ARCHIVE_SLICE_MESSAGE_CAP), 0);
        assert_eq!(archive_slice_len(100, ARCHIVE_SLICE_MESSAGE_CAP + 5), 0);
    }
}

#[cfg(test)]
mod archive_apply_tests {
    //! The staged archive apply: stage 0 installs the
    //! chat list while the messages are still staged, slices
    //! seed the messages across polls, queued backend events
    //! stay held until the snapshot is fully installed, and
    //! the finished mirror matches the retention window end
    //! state: a chat larger than the window
    //! seeds only its newest rows.

    use super::logout_tests::live_app;
    use super::*;
    use crate::state::App;

    const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
    const BIG_CHAT_JID: &str = "120363000000001@g.us";
    const EVENT_CHAT_JID: &str = "6281299999999@s.whatsapp.net";
    const SMALL_COUNT: usize = 5;

    fn live_chat(
        jid: &str,
        kind: backend::LiveChatKind,
        title: &str,
        ts: i64,
    ) -> backend::LiveChat {
        backend::LiveChat {
            jid: jid.to_owned(),
            title: title.to_owned(),
            kind,
            preview: String::new(),
            preview_sender: None,
            timestamp: ts,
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
        }
    }

    fn text_messages(chat_jid: &str, count: usize) -> Vec<(backend::LiveMessage, i64)> {
        (0..count)
            .map(|i| {
                (
                    backend::LiveMessage::text(
                        format!("m{i}"),
                        chat_jid,
                        Some("Sender".to_owned()),
                        format!("archived message {i}"),
                        1_700_000_000 + i64::try_from(i).unwrap_or(0) * 60,
                        false,
                    ),
                    0,
                )
            })
            .collect()
    }

    /// A snapshot of two chats, the second larger than one
    /// slice's cap, so the apply provably needs several slices.
    fn snapshot(big_count: usize) -> ArchiveLoad {
        ArchiveLoad {
            store: store::Store::open_in_memory().unwrap(),
            avatars: Vec::new(),
            chats: vec![
                live_chat(CHAT_JID, backend::LiveChatKind::Dm, "Sender", 1_700_000_000),
                live_chat(BIG_CHAT_JID, backend::LiveChatKind::Group, "Group chat", 1_700_000_100),
            ],
            messages: vec![
                text_messages(CHAT_JID, SMALL_COUNT),
                text_messages(BIG_CHAT_JID, big_count),
            ],
            call_records: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// An app whose pending load channel will deliver `load`
    /// on the next poll, on the logout harness's live app.
    fn app_with_snapshot(
        load: ArchiveLoad,
    ) -> (App, egui::Context, std::sync::mpsc::Receiver<BackendCommand>) {
        let (mut app, _tx, ctx, cmd_rx) = live_app();
        let (load_tx, load_rx) = std::sync::mpsc::channel::<ArchiveLoad>();
        app.session.archive_load = Some(PendingArchiveLoad {
            rx: load_rx,
            gen: app.session.archive_load_gen,
            started: std::time::Instant::now(),
        });
        load_tx.send(load).unwrap();
        (app, ctx, cmd_rx)
    }

    /// Drives the staged apply to completion through the poll,
    /// one slice per call, and returns how many slices it took.
    fn drive_apply(app: &mut App) -> usize {
        let mut slices = 0;
        while app.session.live.as_ref().is_some_and(|session| session.pending_archive.is_some()) {
            app.poll_archive_load();
            slices += 1;
            assert!(slices < 1_000, "the staged apply did not terminate");
        }
        slices
    }

    #[test]
    fn stage_zero_installs_the_list_while_messages_are_staged() {
        let big_count = ARCHIVE_SLICE_MESSAGE_CAP + 10;
        let (mut app, _ctx, _cmd_rx) = app_with_snapshot(snapshot(big_count));
        app.poll_archive_load();
        let session = app.session.live.as_ref().unwrap();
        assert!(session.pending_archive.is_some(), "the messages wait in the staging");
        assert!(session.store.is_some(), "the store is installed at stage 0");
        assert!(session.messages.is_empty(), "no chat is seeded yet");
        assert_eq!(app.chatlist.chats.len(), 2, "the chat list is usable from stage 0");
        assert!(app.session.archive_load.is_some(), "the formal load holds events while staging");
    }

    #[test]
    fn staged_apply_matches_the_retention_window_end_state() {
        let big_count = ARCHIVE_SLICE_MESSAGE_CAP + 10;
        let (mut app, _ctx, _cmd_rx) = app_with_snapshot(snapshot(big_count));
        app.poll_archive_load();
        drive_apply(&mut app);
        assert!(app.session.archive_load.is_none(), "the formal load closed at the finish");
        let session = app.session.live.as_mut().unwrap();
        let small_id = jid_id(CHAT_JID);
        let big_id = jid_id(BIG_CHAT_JID);
        assert_eq!(session.messages[&small_id].len(), SMALL_COUNT);
        // The seed applies the background retention tier:
        // an over-window chat seeds only its
        // newest rows; the rest stay in the archive and page
        // back on demand.
        let big_rows = &session.messages[&big_id];
        assert_eq!(big_rows.len(), MIRROR_RETENTION_BACKGROUND, "the big chat seeds its window");
        assert_eq!(
            big_rows.first().unwrap().1.body,
            format!("archived message {}", big_count - MIRROR_RETENTION_BACKGROUND),
            "the window starts at the oldest retained message"
        );
        assert_eq!(big_rows.last().unwrap().1.body, format!("archived message {}", big_count - 1));
        assert!(
            session.msg_index_complete.contains(&small_id),
            "the small chat's index is complete"
        );
        assert!(session.msg_index_complete.contains(&big_id), "the big chat's index is complete");
        let last_big = message_id(BIG_CHAT_JID, &format!("m{}", big_count - 1));
        assert_eq!(
            session.message_position(big_id, last_big),
            Some(MIRROR_RETENTION_BACKGROUND - 1),
            "the last row sits at the window's last position"
        );
        assert_eq!(app.chatlist.selected_chat, small_id, "the finish selects the first chat");
        assert_eq!(
            app.conversation.conversation.len(),
            SMALL_COUNT,
            "the open conversation is synced"
        );
    }

    /// M-1: the archive-side expiry pass runs when the
    /// staged apply finishes, so a restart purges a row whose
    /// timer ran out while the app was away, with no sync
    /// event involved. The construction strands three starred
    /// disappearing messages outside the seed window (the chat
    /// holds 300 rows; the window keeps the newest 250): one
    /// expired and unkept, one expired but kept, one still
    /// within its timer. Only the first may go.
    #[test]
    fn finish_purges_stranded_expired_rows_from_the_archive() {
        let store = store::Store::open_in_memory().unwrap();
        store
            .upsert_chat(&live_chat(
                BIG_CHAT_JID,
                backend::LiveChatKind::Group,
                "Group chat",
                1_700_000_100,
            ))
            .unwrap();
        let mut rows: Vec<(backend::LiveMessage, i64)> = Vec::new();
        let mut expired = backend::LiveMessage::text(
            "m0",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "expired stranded secret",
            1_700_000_000,
            false,
        );
        expired.expires_at = 1_700_000_500;
        rows.push((expired, store::FLAG_STARRED));
        let mut kept = backend::LiveMessage::text(
            "m1",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "kept stranded secret",
            1_700_000_060,
            false,
        );
        kept.expires_at = 1_700_000_500;
        rows.push((kept, store::FLAG_STARRED | store::FLAG_KEPT));
        let mut fresh = backend::LiveMessage::text(
            "m2",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "fresh stranded secret",
            1_700_000_120,
            false,
        );
        fresh.expires_at = 4_000_000_000;
        rows.push((fresh, store::FLAG_STARRED));
        for i in 3..300usize {
            rows.push((
                backend::LiveMessage::text(
                    format!("m{i}"),
                    BIG_CHAT_JID,
                    Some("Sender".to_owned()),
                    format!("archived message {i}"),
                    1_700_000_180 + i64::try_from(i).unwrap_or(0) * 60,
                    false,
                ),
                0,
            ));
        }
        for (msg, flags) in &rows {
            store.upsert_message(msg, *flags).unwrap();
        }
        let load = load_archive_snapshot(store);
        let (mut app, _ctx, _cmd_rx) = app_with_snapshot(load);
        app.poll_archive_load();
        drive_apply(&mut app);

        {
            let session = app.session.live.as_ref().unwrap();
            let store = session.store.as_ref().unwrap();
            let archived = store.messages(BIG_CHAT_JID).unwrap();
            assert_eq!(archived.len(), 299, "exactly the one due row was purged");
            assert!(
                archived.iter().all(|(m, _)| m.id != "m0"),
                "the expired unkept row is gone from the archive"
            );
            assert!(archived.iter().any(|(m, _)| m.id == "m1"), "the kept row survives its timer");
            assert!(archived.iter().any(|(m, _)| m.id == "m2"), "the unexpired row survives");
            assert!(
                store.search_messages("expired stranded secret", 10).unwrap().is_empty(),
                "search no longer finds the purged body"
            );
            assert!(
                session.archive_starred_generation > 0,
                "the purge moved the archive starred generation"
            );
            // The mirror seeded only the window, so none of
            // the three stranded rows is in it: the panel
            // assertions below read the archive alone.
            let big_id = jid_id(BIG_CHAT_JID);
            assert_eq!(session.messages[&big_id].len(), MIRROR_RETENTION_BACKGROUND);
        }
        let memo = app.starred_view();
        let panel_ids: Vec<u64> = memo.entries.iter().map(|(_, _, m)| m.id).collect();
        assert!(
            !panel_ids.contains(&message_id(BIG_CHAT_JID, "m0")),
            "the rebuilt panel drops the purged row"
        );
        assert!(
            panel_ids.contains(&message_id(BIG_CHAT_JID, "m1")),
            "the rebuilt panel keeps the kept star"
        );
        assert!(
            panel_ids.contains(&message_id(BIG_CHAT_JID, "m2")),
            "the rebuilt panel keeps the fresh star"
        );
    }

    /// Seeds a saved download and a cached playback file for
    /// one message in the real data dir, under the stem the
    /// removal helpers match, and returns their paths. Any
    /// leftover from an earlier run is removed first.
    fn seed_media_files(
        chat_jid: &str,
        message_id: &str,
    ) -> (std::path::PathBuf, std::path::PathBuf) {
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

    /// At the seed-completion site, the
    /// finish pass purges a stranded expired row from the
    /// archive, and the row's saved download and cached
    /// playback file go with it. The
    /// kept and unexpired stranded rows keep their files.
    #[test]
    fn finish_removes_stranded_expired_rows_media_files() {
        let store = store::Store::open_in_memory().unwrap();
        store
            .upsert_chat(&live_chat(
                BIG_CHAT_JID,
                backend::LiveChatKind::Group,
                "Group chat",
                1_700_000_100,
            ))
            .unwrap();
        let mut rows: Vec<(backend::LiveMessage, i64)> = Vec::new();
        let mut expired = backend::LiveMessage::text(
            "d0",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "expired stranded secret",
            1_700_000_000,
            false,
        );
        expired.expires_at = 1_700_000_500;
        rows.push((expired, store::FLAG_STARRED));
        let mut kept = backend::LiveMessage::text(
            "d1",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "kept stranded secret",
            1_700_000_060,
            false,
        );
        kept.expires_at = 1_700_000_500;
        rows.push((kept, store::FLAG_STARRED | store::FLAG_KEPT));
        let mut fresh = backend::LiveMessage::text(
            "d2",
            BIG_CHAT_JID,
            Some("Sender".to_owned()),
            "fresh stranded secret",
            1_700_000_120,
            false,
        );
        fresh.expires_at = 4_000_000_000;
        rows.push((fresh, store::FLAG_STARRED));
        for i in 3..300usize {
            rows.push((
                backend::LiveMessage::text(
                    format!("m{i}"),
                    BIG_CHAT_JID,
                    Some("Sender".to_owned()),
                    format!("archived message {i}"),
                    1_700_000_180 + i64::try_from(i).unwrap_or(0) * 60,
                    false,
                ),
                0,
            ));
        }
        for (msg, flags) in &rows {
            store.upsert_message(msg, *flags).unwrap();
        }
        let (d0_download, d0_cache) = seed_media_files(BIG_CHAT_JID, "d0");
        let (d1_download, d1_cache) = seed_media_files(BIG_CHAT_JID, "d1");
        let (d2_download, d2_cache) = seed_media_files(BIG_CHAT_JID, "d2");
        let load = load_archive_snapshot(store);
        let (mut app, _ctx, _cmd_rx) = app_with_snapshot(load);
        app.poll_archive_load();
        drive_apply(&mut app);

        assert!(!d0_download.exists(), "the purged row's saved download is removed");
        assert!(!d0_cache.exists(), "the purged row's cached playback file is removed");
        assert!(d1_download.exists() && d1_cache.exists(), "the kept row's files survive");
        assert!(d2_download.exists() && d2_cache.exists(), "the unexpired row's files survive");
        let session = app.session.live.as_ref().unwrap();
        let store = session.store.as_ref().unwrap();
        assert_eq!(store.messages(BIG_CHAT_JID).unwrap().len(), 299, "the due row was purged");
        // Leave no seeded files behind for other tests.
        backend::remove_download_for_message(&backend::data_dir(), BIG_CHAT_JID, "d1");
        backend::remove_download_for_message(&backend::data_dir(), BIG_CHAT_JID, "d2");
    }

    #[test]
    fn staged_apply_spreads_over_slices_when_the_seed_exceeds_the_cap() {
        // Three chats of 300 archived rows each: every chat
        // seeds its 250-row window, so the seed totals 750
        // against the per-slice cap of 512 and the apply needs
        // at least two slices by the slice arithmetic alone,
        // whatever the wall clock does.
        let jids = [CHAT_JID, BIG_CHAT_JID, "120363000000002@g.us"];
        let load = ArchiveLoad {
            store: store::Store::open_in_memory().unwrap(),
            avatars: Vec::new(),
            chats: jids
                .iter()
                .enumerate()
                .map(|(i, jid)| {
                    live_chat(
                        jid,
                        backend::LiveChatKind::Group,
                        "Group chat",
                        1_700_000_000 + i64::try_from(i).unwrap_or(0),
                    )
                })
                .collect(),
            messages: jids.iter().map(|jid| text_messages(jid, 300)).collect(),
            call_records: Vec::new(),
            problems: Vec::new(),
        };
        let (mut app, _ctx, _cmd_rx) = app_with_snapshot(load);
        app.poll_archive_load();
        let slices = drive_apply(&mut app);
        assert!(slices >= 2, "an over-cap seed takes several slices, took {slices}");
        let session = app.session.live.as_ref().unwrap();
        for jid in jids {
            assert_eq!(
                session.messages[&jid_id(jid)].len(),
                MIRROR_RETENTION_BACKGROUND,
                "each chat seeds its window"
            );
        }
    }

    #[test]
    fn queued_events_apply_only_after_the_snapshot_is_fully_installed() {
        let big_count = ARCHIVE_SLICE_MESSAGE_CAP + 10;
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let (load_tx, load_rx) = std::sync::mpsc::channel::<ArchiveLoad>();
        app.session.archive_load = Some(PendingArchiveLoad {
            rx: load_rx,
            gen: app.session.archive_load_gen,
            started: std::time::Instant::now(),
        });
        load_tx.send(snapshot(big_count)).unwrap();
        tx.send(BackendEvent::ChatUpsert(live_chat(
            EVENT_CHAT_JID,
            backend::LiveChatKind::Dm,
            "Queued",
            1_700_000_200,
        )))
        .unwrap();
        // The snapshot lands and the staging runs slice by
        // slice; for as long as any of it is outstanding, the
        // queued event must not apply.
        for _ in 0..1_000 {
            app.poll_backend(&ctx);
            let staging =
                app.session.live.as_ref().is_some_and(|session| session.pending_archive.is_some());
            if !staging {
                break;
            }
            assert!(
                !app.chatlist.chats.iter().any(|chat| chat.id == jid_id(EVENT_CHAT_JID)),
                "the queued event applied before the snapshot was fully installed"
            );
        }
        assert!(
            app.session.live.as_ref().is_some_and(|session| session.pending_archive.is_none()),
            "the staged apply finished"
        );
        // With the snapshot installed, the held event applies,
        // in order, on a following poll.
        for _ in 0..512 {
            app.poll_backend(&ctx);
            if app.chatlist.chats.iter().any(|chat| chat.id == jid_id(EVENT_CHAT_JID)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            app.chatlist.chats.iter().any(|chat| chat.id == jid_id(EVENT_CHAT_JID)),
            "the queued event applied once the staging finished"
        );
    }

    #[test]
    pub(super) fn a_logout_on_a_dead_channel_leaves_the_session_untouched() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        assert!(app.can_log_out(), "control: the linked session can log out");
        drop(cmd_rx);
        app.log_out();
        assert!(app.can_log_out(), "a logout that never left can be re-issued");
        assert!(
            matches!(app.session.live.as_ref().unwrap().status, LinkStatus::Linked),
            "the session stays linked when the disconnect never left"
        );
    }
}
