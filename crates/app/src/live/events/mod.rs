//! The inbound path: draining backend events each frame and
//! applying them to the mirror (chat upserts, renames, call
//! recording), plus conversation re-sync.

use super::*;

/// One archived message row for the reported-messages list:
/// protocol id, sender address, sender display name, own flag, body.
type ReportedArchiveRow = (String, Option<String>, Option<String>, bool, String);

/// Splits one receipt's protocol IDs into the chunk this frame
/// applies and the remainder: a single receipt can name
/// thousands of messages, and applying them all inside one event
/// call ignored the frame budget entirely. The caller re-queues
/// the remainder at the front of the event queue as a continuation
/// of the same receipt, so the drain's budget check runs between
/// chunks and no newer event overtakes the rest of the receipt.
/// Both parts keep the original order.
fn split_receipt_ids(message_ids: Vec<String>, cap: usize) -> (Vec<String>, Vec<String>) {
    if message_ids.len() > cap {
        let mut ids = message_ids;
        let rest = ids.split_off(cap);
        (ids, rest)
    } else {
        (message_ids, Vec::new())
    }
}

/// Groups one report's form map into persons: canonical
/// key -> the entry's forms (the canonical JID itself and each alternate form the report paired with it), sorted.
/// The flat map already carries the grouping (every form of
/// an entry maps to the entry's canonical key); this
/// recovers it, because the comparisons the report pair
/// supports are between entries, not between individual
/// forms: a form that changed person without ever being
/// absent is invisible in the flat maps and plain in the
/// groupings (in the old report the form sat in its owner's
/// entry; in the new one it sits in a different entry, while
/// the owner's stable form sits in the owner's new entry).
fn forms_by_person(
    forms: &std::collections::HashMap<String, String>,
) -> std::collections::HashMap<String, Vec<String>> {
    let mut people: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (form, canonical) in forms {
        people.entry(canonical.clone()).or_default().push(form.clone());
    }
    for entry_forms in people.values_mut() {
        entry_forms.sort();
    }
    people
}

/// Where one person's old entry stands in the new report,
/// as the canonical key of their entry there, when the
/// evidence settles it. The entry holding the person's LID
/// form settles it on its own: a LID is never recycled, so
/// the entry that holds it is the person's continuation.
/// With no LID form in play, the surviving forms settle it
/// when they agree on one canonical key, discounting a
/// surviving form whose new entry carries a LID form the
/// old entry did not have (that form's holder is identified
/// as a different person, so it cannot speak for where this
/// person stands). Contradictory or absent evidence
/// settles nothing.
fn person_continuation(
    entry_forms: &[String],
    new_forms: &std::collections::HashMap<String, String>,
    new_people: &std::collections::HashMap<String, Vec<String>>,
) -> Option<String> {
    if let Some(target) = entry_forms
        .iter()
        .filter(|form| form.ends_with("@lid"))
        .find_map(|form| new_forms.get(form))
    {
        return Some(target.clone());
    }
    let mut targets: Vec<String> = Vec::new();
    for form in entry_forms {
        let Some(owner) = new_forms.get(form) else {
            continue;
        };
        let holder_is_someone_else = new_people.get(owner).is_some_and(|holder_forms| {
            holder_forms.iter().any(|held| held.ends_with("@lid") && !entry_forms.contains(held))
        });
        if !holder_is_someone_else && !targets.contains(owner) {
            targets.push(owner.clone());
        }
    }
    if targets.len() == 1 {
        targets.into_iter().next()
    } else {
        None
    }
}

/// The form retirements one saved-contacts report works
/// over the previous one, as (retired form, canonical key
/// the person stands under now) pairs, learned at entry
/// granularity: each form of each old entry is read against
/// where its person's entry stands in the new report (see
/// [`person_continuation`]). A form absent from the new
/// report has retired when its person stands somewhere in
/// it, and follows them there. A form present in the new
/// report under a different person's entry than its
/// person's continuation has changed hands inside the one
/// step between the reports (the number was recycled to a
/// new saved contact in the same step that moved its old
/// owner), and it follows its old owner exactly as an
/// absent form does: the stored entries naming it were
/// written for the old owner. A form whose person stands
/// nowhere in the new report has not retired but vanished,
/// and nothing follows it: there is no one for a stored
/// entry naming it to follow to.
fn retired_follows(
    old_forms: &std::collections::HashMap<String, String>,
    new_forms: &std::collections::HashMap<String, String>,
) -> Vec<(String, String)> {
    let new_people = forms_by_person(new_forms);
    let mut follows = Vec::new();
    for entry_forms in forms_by_person(old_forms).into_values() {
        let continuation = person_continuation(&entry_forms, new_forms, &new_people);
        for form in &entry_forms {
            match new_forms.get(form) {
                None => {
                    if let Some(target) = &continuation {
                        follows.push((form.clone(), target.clone()));
                    }
                }
                Some(owner) => {
                    let Some(target) = &continuation else {
                        continue;
                    };
                    if target != owner {
                        follows.push((form.clone(), target.clone()));
                    }
                }
            }
        }
    }
    follows
}

/// The forms one saved-contacts report proves changed
/// hands from an owner who left the saved set, as bare form
/// strings. The old entry carried a LID form and no LID
/// form of it survives in the new report (a LID is never
/// recycled, so its absence is the owner leaving, not
/// moving), while the form itself stands in the new report
/// under an entry that carries its own LID form, a
/// different identified person. No follow can be learned
/// for such a form (its owner stands nowhere in the new
/// report), so a stored entry naming it names nobody now:
/// the heals drop it rather than let it resolve through
/// the current form map to the form's new holder. A form
/// whose new holder carries no LID form is not provable
/// either way (the holder may be the same person whose
/// pairing the book has not relearned), so it is left
/// alone: the evidence boundary of this learning.
fn orphaned_forms(
    old_forms: &std::collections::HashMap<String, String>,
    new_forms: &std::collections::HashMap<String, String>,
) -> Vec<String> {
    let new_people = forms_by_person(new_forms);
    let mut orphans = Vec::new();
    for entry_forms in forms_by_person(old_forms).into_values() {
        let carried_lid = entry_forms.iter().any(|form| form.ends_with("@lid"));
        let lid_survives = entry_forms
            .iter()
            .filter(|form| form.ends_with("@lid"))
            .any(|form| new_forms.contains_key(form));
        if !carried_lid || lid_survives {
            continue;
        }
        for form in &entry_forms {
            let Some(owner) = new_forms.get(form) else {
                continue;
            };
            let holder_identified = new_people
                .get(owner)
                .is_some_and(|holder_forms| holder_forms.iter().any(|held| held.ends_with("@lid")));
            if holder_identified {
                orphans.push(form.clone());
            }
        }
    }
    orphans
}

mod calls;
mod groups;
mod messages;
mod profile;
mod sync;

#[cfg(test)]
mod burst_drain_tests;
#[cfg(test)]
mod chat_state_routing_tests;
#[cfg(test)]
mod media_landing_tests;

impl crate::state::App {
    /// Records the call on screen at a session boundary (the
    /// backend crashed, or the session is being torn down):
    /// no end event can ever arrive for it now, so without
    /// this the call leaves no history entry at all. The
    /// record is the one the normal end path would have
    /// written, built from the call's tracked state at its
    /// last reported duration. A call with no chat behind it
    /// (a call-link join) records nothing, the same exclusion
    /// the end path applies.
    pub(super) fn record_active_call_at_boundary(&mut self) {
        let Some(call) = &self.calls.active else {
            return;
        };
        let (call_id, chat_id, seconds) = (call.call_id.clone(), call.chat_id, call.seconds);
        let Some(chat_jid) =
            self.session.live.as_ref().and_then(|session| session.jids.get(&chat_id)).cloned()
        else {
            return;
        };
        calls::record_ended_call(self, &call_id, &chat_jid, seconds);
    }

    /// Rebuilds the rendered conversation from the live mirror.
    /// Inside an event batch the rebuild is deferred to the end of
    /// the batch (see [`EventBatch`]): a burst touching the open
    /// chat would otherwise pay a full clone of the conversation
    /// per event. Nothing renders mid-batch, so the deferred
    /// rebuild is indistinguishable from the immediate one.
    pub(crate) fn sync_conversation(&mut self) {
        if self.session.event_batch.active {
            self.session.event_batch.conversation_dirty = true;
            return;
        }
        self.sync_conversation_now();
    }

    /// The immediate conversation rebuild behind
    /// [`App::sync_conversation`].
    pub(super) fn sync_conversation_now(&mut self) {
        if !self.session.live_mode {
            return;
        }
        let msgs = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.messages.get(&self.chatlist.selected_chat))
            .map(|v| v.iter().map(|(_, m)| m.clone()).collect())
            .unwrap_or_default();
        self.conversation.conversation = msgs;
    }

    /// Drains backend events and applies them, in budgeted
    /// batches. Called every frame. Events are applied strictly
    /// in arrival order and none are dropped: whatever does not
    /// fit this frame's budget stays in `event_queue`, and a
    /// repaint is requested so the queue keeps draining on the
    /// following frames without waiting for user input.
    pub(crate) fn poll_backend(&mut self, ctx: &egui::Context) {
        // The deferred startup archive load settles first
        // while it is in flight, the top-up
        // below still drains the backend channel into the queue
        // (so the backend never blocks on a full channel), but
        // the application block holds. The snapshot must land
        // on an untouched mirror, and no event may write to the
        // archive while its store is away with the load worker.
        self.poll_archive_load();
        // The sync row's quiet-window fallback: the library's
        // completion event covers the offline drain, and a
        // catch-up can end without one (a reconnect with an
        // empty backlog produces no end marker), which used to
        // latch the row forever. After a long quiet the row
        // retires, but the session does not count as synced:
        // only a real completion latches that.
        let mut retire_sync_row = false;
        if let Some(session) = &mut self.session.live {
            if session.syncing {
                // Sync honesty: the quiet fallback
                // may only retire the visual row after a long
                // quiet (real inter-chunk gaps run minutes on a
                // populated roster). It never latches
                // synced_once: only a real completion event may
                // do that. The bound is unconditional:
                // activity is stamped only by sync-bearing
                // events, so 180 s past the last one the episode
                // is over by definition, and letting an unrelated
                // event backlog or a pending batch flush hold
                // the row made the bound defeatable by the very
                // traffic a sync generates.
                let quiet = session
                    .sync_last_activity
                    .is_some_and(|last| last.elapsed() > std::time::Duration::from_secs(180));
                if quiet {
                    session.syncing = false;
                    session.sync_last_activity = None;
                    // The fallback is not a completion: no 100
                    // and no completion hold may survive it, and
                    // a stale stamp must not clamp the next
                    // episode's reports.
                    session.sync_percent = None;
                    session.sync_completed_at = None;
                    session.sync_finishing = false;
                    retire_sync_row = true;
                }
            }
        }
        if retire_sync_row {
            // The sync sort cadence may have skipped the chat
            // list's sort during the episode: with the
            // episode over, the list settles into the same final
            // order an every-flush sort would have produced.
            self.sort_live_chats_now();
            if let Some(session) = &mut self.session.live {
                session.rebuild_chat_positions(&self.chatlist.chats);
            }
        }
        // Top the queue up from the channel. Moving an event is
        // cheap; applying it is what costs, and that is budgeted
        // below. A closed channel is remembered for this frame:
        // the backend's run has ended, and once everything it
        // queued has been applied a logged-out session is torn
        // down (see `end_live_session`). std's channel returns
        // every queued event before reporting the closure, so
        // nothing the backend said is lost by tearing down after
        // the drain.
        let mut backend_gone = false;
        if let Some(session) = &self.session.live {
            // Intake is capped per frame at the same bound the
            // apply budget uses: a burst larger than the frame
            // can apply stays in the channel for the next frame
            // instead of being moved wholesale into the queue,
            // so the top-up itself can never stall the frame.
            let mut taken = 0usize;
            loop {
                if taken >= MAX_EVENTS_PER_FRAME {
                    break;
                }
                match session.channels.events.try_recv() {
                    Ok(event) => {
                        self.session.event_queue.push_back(event);
                        taken += 1;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        backend_gone = true;
                        break;
                    }
                }
            }
        }
        if self.session.archive_load.is_none()
            && (!self.session.event_queue.is_empty() || self.session.event_batch.flush_pending)
        {
            // An unfinished flush from an earlier frame resumes
            // before any newer event is applied: its
            // side effects belong to the older batch, and letting
            // a newer batch's writes land first would reorder
            // them. While the flush is still pending the queue
            // waits, however much budget is left.
            if self.session.event_batch.flush_pending {
                self.finish_event_batch();
            }
            if !self.session.event_batch.flush_pending && !self.session.event_queue.is_empty() {
                // The drain's budget clock starts here, after
                // the resumed flush: the flush bills its own
                // budget (see finish_event_batch), and charging
                // its time to the drain as well would shrink
                // every batch that follows a deferred flush to
                // a handful of events, multiplying the per-batch
                // fixed costs (transactions, sorts, rebuilds)
                // the batching exists to amortize.
                let started = std::time::Instant::now();
                let mut applied = 0usize;
                self.session.event_batch.active = true;
                while let Some(event) = self.session.event_queue.pop_front() {
                    self.trace_event(&event);
                    // An interruption ends the finishing phase
                    // with the episode it belonged to, so the
                    // interruption event itself must not re-enter
                    // it through the note below.
                    let interruption = matches!(event, BackendEvent::SyncInterrupted);
                    self.apply_event(ctx, event);
                    // Every event applied while the reported
                    // progress sits at its ceiling is finishing
                    // work (see `note_sync_work_applied`): the
                    // sync tail is receipts, messages and
                    // history chunks, not only the app-state
                    // patches that used to be the sole trigger,
                    // so the note belongs here at the drain, the
                    // one point every applied event passes.
                    if !interruption {
                        if let Some(session) = &mut self.session.live {
                            session.note_sync_work_applied();
                        }
                    }
                    applied += 1;
                    // At least one event always applies, so a single
                    // slow event can never starve the queue.
                    if applied >= MAX_EVENTS_PER_FRAME || started.elapsed() >= EVENT_FRAME_BUDGET {
                        break;
                    }
                }
                self.finish_event_batch();
            }
            if !self.session.event_queue.is_empty() || self.session.event_batch.flush_pending {
                ctx.request_repaint();
            }
        }
        // A closed channel after a logout means the session is
        // over: drop it so the app returns to a start-fresh
        // connect state instead of holding a dead session it can
        // never re-link from. A closure with no logout (the
        // supervisor gave up after repeated crashes) keeps the
        // session and its failure state on screen. A flush still
        // pending holds unapplied side effects of the session's
        // last events, so the teardown waits for it too.
        if backend_gone
            && self.session.event_queue.is_empty()
            && !self.session.event_batch.flush_pending
        {
            let ended_by_logout = self.session.live.as_ref().is_some_and(|session| {
                session.logout_requested || matches!(session.status, LinkStatus::LoggedOut)
            });
            if ended_by_logout {
                self.end_live_session();
            }
        }
        // QR payloads die on the validity window the library
        // reported with them; drop an expired one so a dead code
        // is never presented as scannable (the same discipline as
        // the pairing-code sweep below).
        self.sweep_qr_expiry();
        // The presence watch follows the open conversation (and
        // the group member fetch that feeds its header count);
        // reconciling it here, once per frame, covers every
        // selection path without each one having to know.
        self.sync_presence_watch();
        // Pairing codes die after about three minutes. Clear an
        // expired code and return the panel to the request form so a
        // dead code is never presented as live.
        if let Some(session) = &mut self.session.live {
            let expired = session.pair_code.is_some()
                && session.pair_code_at.is_some_and(|at| at.elapsed() > PAIR_CODE_TTL);
            if expired {
                session.pair_code = None;
                session.pair_code_at = None;
                if !session.status.is_linked() {
                    self.session.pair_code_shown = false;
                    // The sweep is the code's expiry teardown:
                    // the status leaves CodeReady with the
                    // code, back to the pre-code waiting state,
                    // or the status line keeps announcing a
                    // code that no longer exists. Only the
                    // CodeReady status is the sweep's to write:
                    // a code held under a terminal status (a
                    // crash, say) expires without rewriting
                    // that status or its summary.
                    if matches!(session.status, LinkStatus::CodeReady) {
                        session.status = LinkStatus::WaitingQr;
                    }
                    self.shell.notice = Some(Notice::info(
                        "That pairing code expired. Request a new one.".to_owned(),
                    ));
                }
            }
        }
        if let Some(id) = self.chatlist.pending_select_chat {
            // The deferred selection resolves only to the exact
            // chat id it was given. There is deliberately no
            // fallback: an earlier version treated a small id as
            // a 1-based index into the chat list, which silently
            // opened an unrelated chat when the requested one
            // never arrived. An id that never
            // resolves simply stays pending.
            if self.chatlist.chats.iter().any(|c| c.id == id) {
                self.chatlist.pending_select_chat = None;
                self.select_chat_now(id);
            }
        }
    }

    /// Notes one app-state patch event (an archive, pin, mute,
    /// star or read-state change) landing, for the sync row's
    /// finishing phase (see [`LiveSession::sync_finishing`]):
    /// the session method holds the rule; this is the patch
    /// arms' one shared call.
    fn note_sync_finishing_patch(&mut self) {
        if let Some(session) = &mut self.session.live {
            session.note_app_state_patch();
        }
    }

    /// Runs the side effects one event batch deferred (see
    /// [`EventBatch`]): sort each touched chat's messages once,
    /// flush the batch's archive writes in a single transaction,
    /// sort the chat list once, and rebuild the open conversation
    /// once. Runs before anything renders, so the state the user
    /// sees after a burst is exactly the state the old per-event
    /// application produced.
    ///
    /// The flush itself is budgeted: it used to run
    /// unconditionally after the budgeted drain, so one frame
    /// could still pay every sort and transaction a burst had
    /// queued. The steps now run as a resumable sequence (see
    /// [`FlushStep`]) under the same [`EVENT_FRAME_BUDGET`] as
    /// event application, checked between work units: one chat's
    /// sort, one store transaction group, one row of a per-row
    /// step. When the budget is spent the flush stops where it
    /// is and stays pending in the batch; the next frame's drain
    /// resumes it before applying any newer event, so a later
    /// batch never overtakes an unfinished flush and every side
    /// effect lands in the old order, just spread over more
    /// frames. At least one work unit always runs per call, so a
    /// single expensive unit can never starve the flush.
    pub(super) fn finish_event_batch(&mut self) {
        if !self.session.event_batch.active && !self.session.event_batch.flush_pending {
            return;
        }
        let started = std::time::Instant::now();
        let mut units = 0usize;
        // The budget gate between work units: the first unit of
        // a call always runs (the starvation rule above), later
        // units run only while the frame budget lasts.
        macro_rules! budget_spent {
            () => {
                units > 0 && started.elapsed() >= EVENT_FRAME_BUDGET
            };
        }
        // Stops this call mid-flush: the batch keeps its cursor
        // and its remaining queues, marked pending so the next
        // drain resumes it before any newer event.
        macro_rules! defer_flush {
            () => {{
                self.session.event_batch.flush_pending = true;
                return;
            }};
        }
        loop {
            match self.session.event_batch.flush_step {
                FlushStep::SortMessages => {
                    while let Some(chat_id) =
                        self.session.event_batch.unsorted_chats.iter().next().copied()
                    {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        self.session.event_batch.unsorted_chats.remove(&chat_id);
                        // The trim records the drained rows'
                        // flag words into the batch's snapshot:
                        // their archive writes are still queued
                        // for this flush's write step, which
                        // resolves a drained row's flags from the
                        // snapshot, not from the flag map the
                        // trim empties. The map is
                        // taken out for the length of the session
                        // borrow and put back after.
                        let mut trimmed_flags =
                            std::mem::take(&mut self.session.event_batch.trimmed_flags);
                        if let Some(session) = &mut self.session.live {
                            if let Some(entry) = session.messages.get_mut(&chat_id) {
                                entry.sort_by_key(|(ts, _)| *ts);
                            }
                            // The vec is sorted and final for this
                            // batch: (re)build its position index
                            // so the next upserts find their rows
                            // in O(1).
                            session.rebuild_msg_index(chat_id);
                            // The batch may have grown the vec
                            // past the retention window:
                            // trim here, after this step's store
                            // writes are already queued from the
                            // untrimmed rows, so the archive keeps
                            // every message the mirror drops.
                            session.trim_chat_window(chat_id, Some(&mut trimmed_flags));
                        }
                        self.session.event_batch.trimmed_flags = trimmed_flags;
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::ChatUpserts;
                }
                FlushStep::ChatUpserts => {
                    if !self.session.event_batch.chat_upserts.is_empty() {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        let queued = std::mem::take(&mut self.session.event_batch.chat_upserts);
                        if let Some(session) = &mut self.session.live {
                            if session.store.is_some() {
                                // Chat rows first, before the batch's
                                // message upserts, preserving the
                                // order the old immediate writes
                                // produced. Repeated upserts of one
                                // chat collapse to the last queued
                                // row.
                                let mut latest: HashMap<String, LiveChat> = HashMap::new();
                                let mut order: Vec<String> = Vec::new();
                                for chat in queued {
                                    if !latest.contains_key(&chat.jid) {
                                        order.push(chat.jid.clone());
                                    }
                                    latest.insert(chat.jid.clone(), chat);
                                }
                                let mut rows: Vec<LiveChat> = order
                                    .into_iter()
                                    .filter_map(|jid| latest.remove(&jid))
                                    .collect();
                                // A chat deleted later in this
                                // batch is already gone from the
                                // session's JID map, and its
                                // archive row went with the
                                // delete's own immediate write:
                                // its queued row must not
                                // re-insert it here.
                                rows.retain(|row| session.jids.contains_key(&jid_id(&row.jid)));
                                // A rename that landed later in this
                                // batch (a heal, a confirmed group
                                // subject) wrote the store directly
                                // and updated the mirror, but the
                                // queued copy still carries the
                                // older title: resolve titles from
                                // the mirror at flush time, exactly
                                // as the message flags below are
                                // resolved, so the archive row ends
                                // where event order says it should.
                                // The preview fields resolve the
                                // same way: the collapse above keeps
                                // the last queued row, which may be
                                // a stale upsert whose preview the
                                // mirror rejected, and stamping the
                                // row with the chat's current
                                // activity stamp lets the archive
                                // adopt the preview the mirror
                                // actually shows instead of the
                                // stale one, or none at all when
                                // the stale row's own stamp falls
                                // under the archive's stamp gate
                                // and the fresh row was collapsed
                                // away.
                                // The mirror lookup goes through the
                                // session's chat position map
                                // instead of a scan per row.
                                // It runs before the store borrow
                                // below: the lookup repairs the map
                                // and needs the session mutably.
                                for row in &mut rows {
                                    let chat_id = jid_id(&row.jid);
                                    if let Some(pos) =
                                        session.chat_position(&self.chatlist.chats, chat_id)
                                    {
                                        row.title = self.chatlist.chats[pos].title.clone();
                                        row.preview = self.chatlist.chats[pos].preview.clone();
                                        row.preview_sender =
                                            self.chatlist.chats[pos].preview_sender.clone();
                                        // The flag fields resolve
                                        // from the mirror too: a
                                        // chat action taken while
                                        // this flush was deferred
                                        // writes the mirror and the
                                        // archive directly, and the
                                        // queued snapshot would
                                        // revert it here.
                                        row.archived = self.chatlist.chats[pos].archived;
                                        row.locked = self.chatlist.chats[pos].locked;
                                        row.pinned = self.chatlist.chats[pos].pinned;
                                        row.ephemeral_secs =
                                            self.chatlist.chats[pos].ephemeral_secs;
                                        row.muted = self.chatlist.chats[pos].muted;
                                        row.mute_until =
                                            i64::try_from(self.chatlist.chats[pos].mute_until)
                                                .unwrap_or(0);
                                        // The unread count resolves
                                        // the same way: a read-state
                                        // change in the window wrote
                                        // the mirror and the archive
                                        // directly, and the store's
                                        // stamp guard passes on the
                                        // re-stamped row below, so
                                        // the snapshot's frozen count
                                        // would revert it.
                                        row.unread = self.chatlist.chats[pos].unread;
                                    }
                                    if let Some(stamp) = session.times.get(&chat_id) {
                                        row.timestamp = *stamp;
                                    }
                                }
                                if let Some(store) = &session.store {
                                    if let Err(e) = store.upsert_chats(&rows) {
                                        tracing::warn!(
                                            "chat row flush failed for {} rows: {e}",
                                            rows.len()
                                        );
                                    }
                                }
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::Favorites;
                }
                FlushStep::Favorites => {
                    // After the chat upserts above: the favorite
                    // writer UPDATEs the chat row, so its row must
                    // exist first (a first link can deliver the
                    // roster and the favorites in one batch). One
                    // store call per row, so the budget is checked
                    // per row and the rest stays queued.
                    let writes = std::mem::take(&mut self.session.event_batch.favorite_writes);
                    let mut rest = writes.into_iter();
                    let mut stopped = false;
                    while !rest.as_slice().is_empty() {
                        if budget_spent!() {
                            stopped = true;
                            break;
                        }
                        let (jid, favorite) = rest.next().expect("the queue was checked");
                        // A toggle taken while this flush was
                        // deferred already wrote the mirror and
                        // the archive directly: the queued value
                        // is a snapshot, so the write resolves
                        // from the mirror like the ChatUpserts
                        // step above.
                        let favorite = self
                            .chatlist
                            .chats
                            .iter()
                            .find(|c| self.live_jid(c.id).as_deref() == Some(jid.as_str()))
                            .map_or(favorite, |c| c.favorite);
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                let _ = store.set_chat_favorite(&jid, favorite);
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.favorite_writes = rest.collect();
                    if stopped {
                        defer_flush!();
                    }
                    self.session.event_batch.flush_step = FlushStep::StoreWrites;
                }
                FlushStep::StoreWrites => {
                    if !self.session.event_batch.store_writes.is_empty() {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        let queued = std::mem::take(&mut self.session.event_batch.store_writes);
                        if let Some(session) = &mut self.session.live {
                            if let Some(store) = &session.store {
                                // Repeated upserts of one message
                                // inside the batch collapse to the
                                // newest copy. Flags are read from
                                // the flag map as it stands now, so
                                // a star or revoke applied later in
                                // the batch is part of the stored
                                // row, with one exception: a message
                                // this flush's trim already drained
                                // has no map entry left, so its word
                                // comes from the trim's snapshot,
                                // taken at drain time when the map
                                // still held every in-batch change
                                // The word is resolved
                                // once per message id and shared by
                                // every queued copy of it: the
                                // snapshot is consumed by the
                                // resolution, so a second copy
                                // resolving on its own would fall
                                // through to the emptied map and
                                // store 0 over the first copy's
                                // word. Delivery advances
                                // the batch applied after an upsert
                                // (a receipt in the same burst) live
                                // in the mirror, not in the upsert
                                // copy the batch recorded; overlay
                                // them so the flush cannot write a
                                // stale tick state over the receipt's
                                // own store write. The overlay is
                                // recorded incrementally where each
                                // advance happens, so the flush no
                                // longer rescans the whole mirror to
                                // rebuild it.
                                let mut latest: HashMap<u64, (LiveMessage, i64)> = HashMap::new();
                                let mut order: Vec<u64> = Vec::new();
                                let mut resolved_flags: HashMap<u64, i64> = HashMap::new();
                                for mut msg in queued {
                                    let mid = message_id(&msg.chat_jid, &msg.id);
                                    if !latest.contains_key(&mid) {
                                        order.push(mid);
                                    }
                                    if let Some(d) =
                                        self.session.event_batch.delivery_overlay.get(&mid)
                                    {
                                        msg.delivery =
                                            backend::DeliveryState::max_opt(msg.delivery, Some(*d));
                                    }
                                    let flags = match resolved_flags.get(&mid) {
                                        Some(word) => *word,
                                        None => {
                                            let word = match self
                                                .session
                                                .event_batch
                                                .trimmed_flags
                                                .remove(&mid)
                                            {
                                                Some(word) => {
                                                    // A keep can land
                                                    // after the drain
                                                    // the
                                                    // snapshot predates
                                                    // it, so a snapshot
                                                    // word without the
                                                    // keep bit takes the
                                                    // bit from the live
                                                    // word, as the
                                                    // fold does.
                                                    if word & store::FLAG_KEPT == 0 {
                                                        match session.flags.get(&mid) {
                                                            Some(live) => {
                                                                word | (live & store::FLAG_KEPT)
                                                            }
                                                            None => word,
                                                        }
                                                    } else {
                                                        word
                                                    }
                                                }
                                                None => {
                                                    session.flags.get(&mid).copied().unwrap_or(0)
                                                }
                                            };
                                            resolved_flags.insert(mid, word);
                                            word
                                        }
                                    };
                                    latest.insert(mid, (msg, flags));
                                }
                                let rows: Vec<(LiveMessage, i64)> = order
                                    .into_iter()
                                    .filter_map(|mid| latest.remove(&mid))
                                    .collect();
                                let mut recheck_jids: Vec<&str> = Vec::new();
                                for (msg, _) in &rows {
                                    if !recheck_jids.contains(&msg.chat_jid.as_str()) {
                                        recheck_jids.push(msg.chat_jid.as_str());
                                    }
                                }
                                if let Err(error) = store.upsert_messages(&rows) {
                                    self.surface_archive_write_failure(&error);
                                }
                                // One preview recheck per chat
                                // lands with the deferred writes
                                // below: an upsert that is older
                                // than a newer archive-only row
                                // takes the preview at apply time,
                                // and only the archive, read after
                                // these writes land, can give it
                                // back.
                                for jid in recheck_jids {
                                    self.session.event_batch.deferred_writes.push(
                                        DeferredStoreWrite::PreviewRecheck {
                                            chat_jid: jid.to_owned(),
                                        },
                                    );
                                }
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::DeliveryWrites;
                }
                FlushStep::DeliveryWrites => {
                    if !self.session.event_batch.delivery_writes.is_empty() {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        let queued = std::mem::take(&mut self.session.event_batch.delivery_writes);
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                // After the upserts, so a receipt for
                                // a message this same batch filed
                                // lands on the row the flush just
                                // wrote. Repeated advances of one
                                // message collapse to the strongest
                                // state (the store write is monotonic
                                // anyway; collapsing just skips the
                                // dead reads).
                                let mut latest: HashMap<(String, String), backend::DeliveryState> =
                                    HashMap::new();
                                let mut order: Vec<(String, String)> = Vec::new();
                                for (chat_jid, pid, state) in queued {
                                    let key = (chat_jid, pid);
                                    if !latest.contains_key(&key) {
                                        order.push(key.clone());
                                    }
                                    let entry = latest.entry(key).or_insert(state);
                                    *entry =
                                        backend::DeliveryState::max_opt(Some(*entry), Some(state))
                                            .unwrap_or(state);
                                }
                                let rows: Vec<(String, String, backend::DeliveryState)> = order
                                    .into_iter()
                                    .filter_map(|key| {
                                        latest.remove(&key).map(|state| (key.0, key.1, state))
                                    })
                                    .collect();
                                let _ = store.set_message_deliveries(&rows);
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::PollTallies;
                }
                FlushStep::PollTallies => {
                    // After the upserts, per the batch contract: a
                    // tally for a poll created in this same batch
                    // lands on the row the flush just wrote. One
                    // store call per tally, budgeted per tally.
                    let writes = std::mem::take(&mut self.session.event_batch.poll_tally_writes);
                    let mut rest = writes.into_iter();
                    let mut stopped = false;
                    while !rest.as_slice().is_empty() {
                        if budget_spent!() {
                            stopped = true;
                            break;
                        }
                        let tally = rest.next().expect("the queue was checked");
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                let _ = store.set_poll_tally(
                                    &tally.chat_jid,
                                    &tally.message_id,
                                    &tally.counts,
                                    &tally.my_votes,
                                    &tally.ballots,
                                );
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.poll_tally_writes = rest.collect();
                    if stopped {
                        defer_flush!();
                    }
                    self.session.event_batch.flush_step = FlushStep::EventTallies;
                }
                FlushStep::EventTallies => {
                    // Same contract as the poll tallies above:
                    // after the upserts, last snapshot wins.
                    let writes = std::mem::take(&mut self.session.event_batch.event_tally_writes);
                    let mut rest = writes.into_iter();
                    let mut stopped = false;
                    while !rest.as_slice().is_empty() {
                        if budget_spent!() {
                            stopped = true;
                            break;
                        }
                        let tally = rest.next().expect("the queue was checked");
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                let _ = store.set_event_tally(
                                    &tally.chat_jid,
                                    &tally.message_id,
                                    tally.going,
                                    tally.maybe,
                                    tally.not_going,
                                    tally.my_rsvp,
                                    &tally.ballots,
                                );
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.event_tally_writes = rest.collect();
                    if stopped {
                        defer_flush!();
                    }
                    self.session.event_batch.flush_step = FlushStep::ChatRows;
                }
                FlushStep::ChatRows => {
                    if !self.session.event_batch.chat_rows_dirty.is_empty() {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        let dirty = std::mem::take(&mut self.session.event_batch.chat_rows_dirty);
                        if let Some(session) = &mut self.session.live {
                            if session.store.is_some() {
                                // Written from the mirror as it
                                // stands now, so the stored count is
                                // the badge the list shows after the
                                // whole batch, whatever order the
                                // increments and read changes arrived
                                // in. A chat the batch went on to
                                // delete is no longer in the list and
                                // is skipped: its rows are already
                                // gone. One transaction for the whole
                                // set. The mirror lookup
                                // goes through the session's chat
                                // position map instead of a scan per
                                // row; it runs before the
                                // store borrow below because the
                                // lookup repairs the map and needs
                                // the session mutably.
                                let mut rows: Vec<LiveChat> = Vec::new();
                                for chat_id in &dirty {
                                    let Some(pos) =
                                        session.chat_position(&self.chatlist.chats, *chat_id)
                                    else {
                                        continue;
                                    };
                                    let Some(jid) = session.jids.get(chat_id) else {
                                        continue;
                                    };
                                    let ts = session.times.get(chat_id).copied().unwrap_or(0);
                                    // The batch flush is a
                                    // write-through like any other:
                                    // the row carries the
                                    // community parentage the
                                    // session knows
                                    // resolved here
                                    // because the flush holds the
                                    // session mutably.
                                    let mut row = chat_to_live(&self.chatlist.chats[pos], jid, ts);
                                    if let Some(parent_id) =
                                        self.session.chat_parents.get(chat_id).copied()
                                    {
                                        row.is_parent = parent_id == *chat_id;
                                        row.parent_jid = session.jids.get(&parent_id).cloned();
                                    }
                                    rows.push(row);
                                }
                                if !rows.is_empty() {
                                    if let Some(store) = &session.store {
                                        let _ = store.upsert_chats(&rows);
                                    }
                                }
                            }
                        }
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::DeferredWrites;
                }
                FlushStep::DeferredWrites => {
                    // Last, after every upsert above: these UPDATE
                    // rows the batch may have only just created, in
                    // the order their events arrived. One store
                    // call per write, budgeted per write.
                    //
                    // The sender renames among them land as ONE
                    // batched call first: the old flush
                    // paid one store transaction per naming, and a
                    // sync burst resolves hundreds. A rename touches
                    // only sender labels and chat preview senders,
                    // never the fields the other deferred writes
                    // own, so collecting the renames ahead of the
                    // rest (which keep their event order) changes
                    // no outcome; repeated renames of one sender
                    // keep their order inside the batch call.
                    if self
                        .session
                        .event_batch
                        .deferred_writes
                        .iter()
                        .any(|w| matches!(w, DeferredStoreWrite::RenameSender { .. }))
                    {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        let mut renames: Vec<(String, String)> = Vec::new();
                        let mut others: Vec<DeferredStoreWrite> = Vec::new();
                        for write in std::mem::take(&mut self.session.event_batch.deferred_writes) {
                            match write {
                                DeferredStoreWrite::RenameSender { sender_jid, name } => {
                                    renames.push((sender_jid, name));
                                }
                                other => others.push(other),
                            }
                        }
                        self.session.event_batch.deferred_writes = others;
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                let _ = store.rename_senders(&renames);
                            }
                        }
                        units += 1;
                    }
                    let writes = std::mem::take(&mut self.session.event_batch.deferred_writes);
                    let mut rest = writes.into_iter();
                    let mut stopped = false;
                    // Chats whose edited fields or bodies
                    // this pass lands for a message the mirror
                    // holds no current copy of, plus the chats
                    // the StoreWrites step marked for a
                    // recheck, deduplicated: their chat-row
                    // previews are recomputed below, once the
                    // writes they depend on are in the archive
                    let mut preview_recompute_chats: Vec<u64> = Vec::new();
                    while !rest.as_slice().is_empty() {
                        if budget_spent!() {
                            stopped = true;
                            break;
                        }
                        let write = rest.next().expect("the queue was checked");
                        if let Some(session) = &self.session.live {
                            if let Some(store) = &session.store {
                                match write {
                                    DeferredStoreWrite::RenameSender { sender_jid, name } => {
                                        // The renames were collected
                                        // into the batch call above, so
                                        // this arm only covers a rename
                                        // queued after that collection
                                        // (a refill while the flush sat
                                        // pending). Re-queue it: the
                                        // flush's end-of-pass check
                                        // runs this step again and its
                                        // batch call applies it.
                                        self.session.event_batch.deferred_writes.push(
                                            DeferredStoreWrite::RenameSender { sender_jid, name },
                                        );
                                    }
                                    DeferredStoreWrite::SetEventFields {
                                        chat_jid,
                                        message_id,
                                        name,
                                        description,
                                        start_time,
                                        end_time,
                                        location,
                                        join_link,
                                        scheduled_call,
                                        extra_guests,
                                        canceled,
                                        body,
                                    } => {
                                        let _ = store.set_event_fields(
                                            &chat_jid,
                                            &message_id,
                                            &name,
                                            &description,
                                            start_time,
                                            end_time,
                                            &location,
                                            &join_link,
                                            scheduled_call,
                                            extra_guests,
                                            canceled,
                                            &body,
                                        );
                                        let edited_chat = jid_id(&chat_jid);
                                        let edited_mid =
                                            crate::live::message_id(&chat_jid, &message_id);
                                        // The gate judges the
                                        // mirror row's content,
                                        // not just its presence:
                                        // a same-batch pre-edit
                                        // upsert of the edited
                                        // message puts the mid in
                                        // the mirror without the
                                        // edit, and presence
                                        // alone would cancel the
                                        // recompute the preview
                                        // is owed.
                                        let mirror_stale = session
                                            .messages
                                            .get(&edited_chat)
                                            .and_then(|msgs| {
                                                msgs.iter().find(|(_, m)| m.id == edited_mid)
                                            })
                                            .is_none_or(|(_, m)| {
                                                m.body != body
                                                    || !matches!(
                                                        &m.kind,
                                                        core::model::MessageKind::Event {
                                                            name: n,
                                                            description: d,
                                                            start_time: s,
                                                            end_time: e,
                                                            location: l,
                                                            join_link: j,
                                                            scheduled_call: sc,
                                                            extra_guests: eg,
                                                            canceled: c,
                                                            ..
                                                        } if *n == name
                                                            && *d == description
                                                            && *s == start_time
                                                            && *e == end_time
                                                            && *l == location
                                                            && *j == join_link
                                                            && *sc == scheduled_call
                                                            && *eg == extra_guests
                                                            && *c == canceled
                                                    )
                                            });
                                        if mirror_stale
                                            && !preview_recompute_chats.contains(&edited_chat)
                                        {
                                            preview_recompute_chats.push(edited_chat);
                                        }
                                    }
                                    DeferredStoreWrite::SetMessageBody {
                                        chat_jid,
                                        message_id,
                                        body,
                                    } => {
                                        let _ =
                                            store.set_message_body(&chat_jid, &message_id, &body);
                                        let edited_chat = jid_id(&chat_jid);
                                        let edited_mid =
                                            crate::live::message_id(&chat_jid, &message_id);
                                        // The same content rule
                                        // as the event fields
                                        // above: the recompute is
                                        // owed when the mirror
                                        // holds no row for the
                                        // edited message, or the
                                        // row it holds still
                                        // carries the pre-edit
                                        // body.
                                        let mirror_stale = session
                                            .messages
                                            .get(&edited_chat)
                                            .and_then(|msgs| {
                                                msgs.iter().find(|(_, m)| m.id == edited_mid)
                                            })
                                            .is_none_or(|(_, m)| m.body != body);
                                        if mirror_stale
                                            && !preview_recompute_chats.contains(&edited_chat)
                                        {
                                            preview_recompute_chats.push(edited_chat);
                                        }
                                    }
                                    DeferredStoreWrite::SetMessageReactions {
                                        chat_jid,
                                        message_id,
                                        reactions,
                                        my_reaction,
                                    } => {
                                        let _ = store.set_message_reactions(
                                            &chat_jid,
                                            &message_id,
                                            &reactions,
                                            my_reaction.as_deref(),
                                        );
                                    }
                                    DeferredStoreWrite::PreviewRecheck { chat_jid } => {
                                        // The batch's upserts
                                        // for this chat have
                                        // landed: if the
                                        // archive's newest row is
                                        // newer than every row
                                        // the mirror holds and
                                        // is not itself mirrored,
                                        // an older upsert in
                                        // this batch took a
                                        // preview that belongs
                                        // to that row (item
                                        // 277's lone-upsert leg).
                                        let recheck_chat = jid_id(&chat_jid);
                                        let newest =
                                            store.newest_message(&chat_jid).ok().flatten().filter(
                                                |(m, _)| {
                                                    m.sender_jid.as_deref() != Some("\u{1}corrupt")
                                                },
                                            );
                                        if let Some((newest, _)) = newest {
                                            let newest_mid =
                                                crate::live::message_id(&chat_jid, &newest.id);
                                            let (mirrored, mirror_max) = session
                                                .messages
                                                .get(&recheck_chat)
                                                .map_or((false, None), |msgs| {
                                                    (
                                                        msgs.iter()
                                                            .any(|(_, m)| m.id == newest_mid),
                                                        msgs.iter().map(|(ts, _)| *ts).max(),
                                                    )
                                                });
                                            if !mirrored
                                                && mirror_max.is_none_or(|ts| newest.timestamp > ts)
                                                && !preview_recompute_chats.contains(&recheck_chat)
                                            {
                                                preview_recompute_chats.push(recheck_chat);
                                            }
                                        }
                                    }
                                    DeferredStoreWrite::MediaDirectPath {
                                        chat_jid,
                                        message_id,
                                        direct_path,
                                    } => {
                                        let _ = store.update_media_direct_path(
                                            &chat_jid,
                                            &message_id,
                                            &direct_path,
                                        );
                                    }
                                    DeferredStoreWrite::VideoThumbnail {
                                        chat_jid,
                                        message_id,
                                        bytes,
                                    } => {
                                        let _ = store.set_video_thumbnail(
                                            &chat_jid,
                                            &message_id,
                                            &bytes,
                                        );
                                    }
                                }
                            }
                        }
                        units += 1;
                    }
                    // Renames re-queued by the defensive arm above
                    // stay ahead of the unprocessed rest, matching
                    // this step's renames-first order.
                    let mut remaining =
                        std::mem::take(&mut self.session.event_batch.deferred_writes);
                    remaining.extend(rest);
                    self.session.event_batch.deferred_writes = remaining;
                    // The edits this pass landed (an
                    // EventEdited apply or an EventEditFailed
                    // rollback alike: both defer SetEventFields,
                    // and a MessageEdited apply defers
                    // SetMessageBody) move their chats' previews
                    // only now that the archive body carries the
                    // edited fields. apply_event_edit could not
                    // refresh them when the edit applied: inside
                    // the batch its archive refresh is gated off,
                    // because the write had not landed yet, and
                    // this flush's ChatRows step already ran on
                    // the pre-edit row. Following the
                    // MessageEdited discipline, a chat whose
                    // edited message the mirror does not hold
                    // with the edited content takes its preview
                    // from the archive's newest row; the refresh
                    // dirties the chat row, and the flush's
                    // end-of-pass check runs ChatRows again for
                    // it, so the archived preview moves too. A
                    // chat whose edited message is mirrored with
                    // the edited content already took its
                    // preview from the mirror when the edit
                    // applied, so only the stale or unmirrored
                    // edits were collected above: a mirror
                    // holding some other row for the chat does
                    // not cancel the refresh it is owed. The
                    // recheck markers the StoreWrites step
                    // queued collect under the same rule: the
                    // archive's newest row, when the mirror
                    // cannot name it, is the preview's source.
                    for chat_id in preview_recompute_chats {
                        self.refresh_preview_from_archive(chat_id);
                    }
                    if stopped {
                        defer_flush!();
                    }
                    self.session.event_batch.flush_step = FlushStep::SortChats;
                }
                FlushStep::SortChats => {
                    if self.session.event_batch.chats_dirty
                        || self.session.event_batch.force_chat_sort
                    {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        // During a sync episode the full sort runs
                        // on a cadence instead of every flush
                        // a
                        // completion in this batch forces it, and
                        // outside an episode every flush sorts as
                        // before.
                        let syncing = self.session.live.as_ref().is_some_and(|s| s.syncing);
                        let (run, next) = chat_sort_cadence(
                            syncing,
                            self.session.event_batch.force_chat_sort,
                            self.session.event_batch.flushes_since_sort,
                        );
                        self.session.event_batch.flushes_since_sort = next;
                        if run {
                            self.sort_live_chats_now();
                            // The sort just rewrote every position
                            // in the list: rebuild the position map
                            // from the final order.
                            if let Some(session) = &mut self.session.live {
                                session.rebuild_chat_positions(&self.chatlist.chats);
                            }
                        }
                        self.session.event_batch.chats_dirty = false;
                        self.session.event_batch.force_chat_sort = false;
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::Conversation;
                }
                FlushStep::Conversation => {
                    if self.session.event_batch.conversation_dirty {
                        if budget_spent!() {
                            defer_flush!();
                        }
                        self.sync_conversation_now();
                        self.session.event_batch.conversation_dirty = false;
                        units += 1;
                    }
                    self.session.event_batch.flush_step = FlushStep::Done;
                }
                FlushStep::Done => {
                    // While the flush sat pending between frames
                    // the batch stayed active, so a side path may
                    // have queued fresh work into a step the
                    // cursor already passed. That work belongs to
                    // this flush's order, not the next batch's:
                    // run the sequence again for it instead of
                    // dropping it with the reset. The budget gate
                    // inside each step bounds the extra pass like
                    // any other.
                    if self.session.event_batch.has_queued_work() {
                        self.session.event_batch.flush_step = FlushStep::SortMessages;
                    } else {
                        break;
                    }
                }
            }
        }
        // The flush ran to completion: reset the batch for the
        // next drain. Only the sort cadence counter carries over;
        // it is bookkeeping across batches, not flush work.
        let cadence = self.session.event_batch.flushes_since_sort;
        self.session.event_batch = EventBatch::default();
        self.session.event_batch.flushes_since_sort = cadence;
    }

    pub(super) fn apply_event(&mut self, ctx: &egui::Context, event: BackendEvent) {
        // The dispatch is split per domain family in the
        // submodules: each handler claims its own variants and
        // hands the rest back. The sets are disjoint and cover
        // every variant; a variant nobody claims is a bug, and
        // the assertion in the last leg is its tripwire (the
        // per-family matches cannot be exhaustive by
        // construction).
        let Some(event) = sync::try_apply(self, ctx, event) else {
            return;
        };
        let Some(event) = messages::try_apply(self, ctx, event) else {
            return;
        };
        let Some(event) = groups::try_apply(self, ctx, event) else {
            return;
        };
        let Some(event) = profile::try_apply(self, ctx, event) else {
            return;
        };
        if let Some(event) = calls::try_apply(self, ctx, event) {
            debug_assert!(false, "unhandled backend event in the dispatch: {event:?}");
            let _ = event;
        }
    }

    /// Applies a resolved display name for a chat (identity
    /// healing from the backend: a contact update, a group
    /// subject, a LID-to-phone mapping). A heal rename applies
    /// only where the title is still a raw identifier or the
    /// chat's own formatted phone number, so memory and disk
    /// only ever move upward from an identifier. An authoritative
    /// rename (the server stated the chat's current name: a
    /// saved contact renamed on a device, a group subject
    /// change) replaces a resolved title outright; without it
    /// the first name a chat ever resolved would be frozen
    /// forever, and real renames would never land.
    pub(super) fn apply_chat_renamed(&mut self, chat_jid: &str, title: &str, authoritative: bool) {
        if title.is_empty() || is_unresolved_identifier(title) {
            return;
        }
        if let Some(session) = &mut self.session.live {
            if let Some(store) = &session.store {
                if authoritative {
                    let _ = store.rename_chat_authoritative(chat_jid, title);
                } else {
                    let _ = store.rename_chat(chat_jid, title);
                }
            }
            // A direct chat's title is the contact's name: it
            // joins the name directory under the chat's JID.
            // Only direct chats feed the person directory: a
            // channel's healed name is not a person, and letting
            // it in would let a channel title answer for a
            // mention or a sender later.
            let is_dm = chat_jid.ends_with("@s.whatsapp.net") || chat_jid.ends_with("@lid");
            if is_dm {
                session.names.insert(chat_jid.to_owned(), title.to_owned());
            }
        }
        let id = jid_id(chat_jid);
        let mut renamed = false;
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == id) {
            let healable = chat.title.is_empty()
                || is_unresolved_identifier(&chat.title)
                || is_formatted_phone(&chat.title);
            if authoritative || healable {
                // A rename that lands is a roster change
                // re-stating the current title is not.
                renamed = chat.title != title;
                chat.title = title.to_owned();
            }
        }
        if renamed {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
    }

    /// Records one message's author JID in both directions of
    /// the sender index: the forward map answers
    /// "who wrote this message", the inverse map answers "which
    /// messages did this sender write" without a scan.
    pub(crate) fn note_sender_jid(&mut self, msg_id: u64, jid: &str) {
        if let Some(old) = self.session.sender_jids.get(&msg_id) {
            if old != jid {
                let old = old.clone();
                if let Some(set) = self.session.sender_msgs.get_mut(&old) {
                    set.remove(&msg_id);
                }
            }
        }
        self.session.sender_jids.insert(msg_id, jid.to_owned());
        self.session.sender_msgs.entry(jid.to_owned()).or_default().insert(msg_id);
    }

    /// Drops one message from both directions of the sender
    /// index (the message is being forgotten).
    pub(crate) fn drop_sender_jid(&mut self, msg_id: u64) {
        if let Some(old) = self.session.sender_jids.remove(&msg_id) {
            if let Some(set) = self.session.sender_msgs.get_mut(&old) {
                set.remove(&msg_id);
            }
        }
    }

    /// Applies a resolved display name for one sender: stored
    /// message labels and previews that still show the sender's
    /// raw identifier are rewritten in the archive and in memory.
    /// Labels that already hold a name are never touched.
    pub(super) fn apply_sender_named(&mut self, sender_jid: &str, name: &str) {
        // A phone-formatted name learned for a LID identity is
        // the session learning that identity's LID-to-phone
        // mapping. A picture negative recorded while the mapping
        // was unknown may be a LID-form miss rather than a true
        // absence, so it is dropped: the next paint retries the
        // fetch, which now resolves under the phone form.
        if sender_jid.ends_with("@lid") && is_formatted_phone(name) {
            let has_negative = self
                .session
                .live
                .as_ref()
                .is_some_and(|session| session.avatar_missing.contains_key(sender_jid));
            if has_negative {
                self.drop_avatar(sender_jid);
            }
        }
        // Every learned name joins the name directory first
        // (mention resolution reads it), whether or not any
        // stored label still needs the rewrite below.
        if let Some(session) = &mut self.session.live {
            if !name.is_empty() && !is_unresolved_identifier(name) {
                session.names.insert(sender_jid.to_owned(), name.to_owned());
            }
        }
        let raw = sender_jid.split('@').next().unwrap_or(sender_jid);
        if !is_unresolved_identifier(raw) {
            return;
        }
        // The masked form of the same identifier is the same
        // unresolved placeholder: a label still showing
        // either form is this sender's to rewrite.
        let masked = masked_identifier(sender_jid);
        // The rename UPDATEs message rows; rows this same batch
        // filed are not in the archive yet, so the write always
        // defers to the batch flush, after their upserts, where
        // every rename queued in the batch lands as one
        // rename_senders call.
        self.session.event_batch.deferred_writes.push(DeferredStoreWrite::RenameSender {
            sender_jid: sender_jid.to_owned(),
            name: name.to_owned(),
        });
        if !self.session.event_batch.active {
            // Event application outside a drain (a direct apply
            // in tests) has no flush coming: run the batch flush
            // now, so the rename lands at this same point the old
            // immediate write landed.
            self.session.event_batch.active = true;
            self.finish_event_batch();
        }
        if let Some(session) = &mut self.session.live {
            // Only this sender's messages can carry the label.
            // The inverse sender index names them directly, and
            // the per-chat position index locates each one, so
            // the rewrite touches exactly the sender's rows
            // instead of scanning every mirrored message
            // Entries seeded into the forward map
            // without the inverse (test fixtures) fall back to
            // the scan, so no label can be missed.
            let mut targets: std::collections::HashSet<u64> =
                self.session.sender_msgs.get(sender_jid).cloned().unwrap_or_default();
            if targets.is_empty() {
                targets = self
                    .session
                    .sender_jids
                    .iter()
                    .filter(|(_, jid)| jid.as_str() == sender_jid)
                    .map(|(msg_id, _)| *msg_id)
                    .collect();
            }
            if !targets.is_empty() {
                // Locate through the position index first,
                // validating each cached position against the
                // row itself; anything the index cannot place
                // (its chat's index was invalidated) is found by
                // the fallback scan below.
                let mut located: Vec<(u64, usize)> = Vec::new();
                let mut unlocated: std::collections::HashSet<u64> = targets.clone();
                for (chat_id, index) in &session.msg_index {
                    for msg_id in &targets {
                        if let Some(pos) = index.get(msg_id) {
                            if session
                                .messages
                                .get(chat_id)
                                .and_then(|entry| entry.get(*pos))
                                .is_some_and(|(_, m)| m.id == *msg_id)
                            {
                                located.push((*chat_id, *pos));
                                unlocated.remove(msg_id);
                            }
                        }
                    }
                }
                for (chat_id, pos) in located {
                    if let Some((_, msg)) =
                        session.messages.get_mut(&chat_id).and_then(|entry| entry.get_mut(pos))
                    {
                        if msg.sender.as_deref() == Some(raw)
                            || msg.sender.as_deref() == Some(masked.as_str())
                        {
                            msg.sender = Some(name.to_owned());
                        }
                    }
                }
                if !unlocated.is_empty() {
                    for list in session.messages.values_mut() {
                        for (_, msg) in list.iter_mut() {
                            if unlocated.contains(&msg.id)
                                && (msg.sender.as_deref() == Some(raw)
                                    || msg.sender.as_deref() == Some(masked.as_str()))
                            {
                                msg.sender = Some(name.to_owned());
                            }
                        }
                    }
                }
            }
        }
        // The preview sender is a search input, so a chat row
        // whose sender label this rename rewrites is a roster
        // change: a search over the old label must
        // stop matching, and over the new one start.
        let mut sender_rewritten = false;
        for chat in self.chatlist.chats.iter_mut() {
            if chat.preview_sender.as_deref() == Some(raw)
                || chat.preview_sender.as_deref() == Some(masked.as_str())
            {
                chat.preview_sender = Some(name.to_owned());
                sender_rewritten = true;
            }
        }
        if sender_rewritten {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
    }

    pub(crate) fn apply_chat_upsert(&mut self, live: &LiveChat) {
        if self.panels.groups.create_pending && live.kind == LiveChatKind::Group {
            // The answering upsert for the in-flight CreateGroup
            // (P2-31): the group exists now, so the Busy banner
            // becomes the Info outcome.
            self.panels.groups.create_pending = false;
            self.shell.notice = Some(Notice::info(crate::i18n::t("notice.group_created")));
        }
        if live.jid == "status@broadcast" {
            // The status broadcast address is not a chat (see
            // apply_message_upsert's guard): no source may
            // materialize it as one.
            return;
        }
        if live.kind == LiveChatKind::Broadcast {
            // A broadcast list is not an openable conversation
            // on a linked device (the backend drops it too):
            // no source, live or archived, may surface it as
            // a chat row.
            return;
        }
        let id = jid_id(&live.jid);
        // A history upsert's unread count is the payload's own
        // seed: record the chat as seeded so its history
        // messages do not increment the badge a second time
        // when they file.
        if live.from_history {
            if let Some(session) = &mut self.session.live {
                session.seeded_unread.insert(id);
            }
        }
        // The disappearing timer is the one field a message-arrival
        // upsert cannot know (the wire does not carry it there), so
        // an upsert reporting "off" must not erase a timer this
        // client already knows about. Timer changes have their own
        // authoritative path (DisappearingChanged events and the
        // archive); this merge only protects the stored value, and
        // the merged row is what reaches the archive.
        let mut merged = live.clone();
        if merged.ephemeral_secs == 0 {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.ephemeral_secs = known.ephemeral_secs;
            }
        }
        // Same protection for mute: an arrival upsert reports
        // `false` without knowing better, so it must not unmute
        // a chat this client knows is muted. Server-side mute
        // changes have their own authoritative path
        // (MuteChanged events); this merge only protects the
        // stored value, exactly as for the timer above.
        if !merged.muted {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.muted = known.muted;
            }
        }
        // The mute's end time gets the same protection, and
        // without it the protection above was a trap: an
        // arrival upsert reports mute_until 0 ("no end"),
        // the merge kept `muted` but zeroed the end, and a
        // timed mute silently became a permanent one. Only a
        // live timed mute is preserved (a known end already in
        // the past is spent either way), and real unmutes and
        // re-mutes arrive through MuteChanged, never through
        // this merge.
        if merged.mute_until == 0 {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                let now = i64::try_from(unix_now_secs()).unwrap_or(0);
                let known_until = i64::try_from(known.mute_until).unwrap_or(0);
                if known.muted && known_until > now {
                    merged.mute_until = known_until;
                }
            }
        }
        // Same protection for pin and archive: an arrival upsert
        // reports `false` for both without knowing better, so it
        // must not unpin or unarchive a chat this client knows
        // is pinned or archived. Server-side changes have their
        // own authoritative path (PinChanged / ArchiveChanged
        // events); this merge only protects the stored value. An
        // upsert that does know the state (the fake's chat-action
        // and LeaveGroup echoes carry its full state) still
        // lands, because the protection only ever preserves a
        // known `true` against a reported `false`.
        if !merged.pinned {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.pinned = known.pinned;
            }
        }
        // Same protection for lock: arrival upserts never carry
        // it, so an uninformed `false` must not unlock a chat
        // this client knows is locked. LockChanged is the
        // authoritative path; the fake's lock echoes carry the
        // full state and still land.
        if !merged.locked {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.locked = known.locked;
            }
        }
        if !merged.archived {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.archived = known.archived;
            }
        }
        // Same protection for the unread count: a message-arrival
        // upsert reports 0 without knowing the count (the wire
        // does not carry it there), so it must not reset a count
        // this client already knows. Message upserts own the
        // increments, and read state has its own authoritative
        // path (ChatReadChanged events, which set the count
        // outright, to 0 included); this merge only protects the
        // known value. An upsert that does report a count (the
        // fake's initial chat list carries the real counts)
        // still lands, because the protection only ever
        // preserves a known count against a reported 0.
        // A history upsert is the exception, under two
        // guards. The payload must actually have carried the
        // count: a history conversation that omits its count
        // reports 0 without knowing it, exactly like an
        // arrival upsert, and an on-demand page's
        // conversations are not roster-grade. And the
        // upsert must not be older than the chat's known
        // activity stamp: the archive adopts a count only
        // from a row at least as new as the stored one, so
        // an older snapshot moving the mirror alone would
        // split the two layers. Under both guards a reported
        // history 0 is a real zero (the chat was read on
        // another device while this client was closed) and
        // clears a mirrored count the protection would
        // otherwise keep forever. A
        // carried count that fails the freshness guard is
        // no adoption at all, nonzero included: the known
        // count stands, because a later archive write
        // stamped with the chat's current activity stamp
        // would otherwise cement the stale count. The same
        // holds for a stale count an upsert carries without
        // reporting it: an unreported count is the sender's
        // silence, not a measurement (an upsert that knows
        // its count reports it), so when the upsert is older
        // than the chat's known activity its nonzero value
        // is an echo of an earlier snapshot and never
        // replaces the known count either.
        let history_authoritative = live.from_history
            && live.unread_reported
            && self.session.live.as_ref().is_none_or(|session| {
                session.times.get(&id).is_none_or(|known| live.timestamp >= *known)
            });
        let stale_carried = live.from_history && live.unread_reported && !history_authoritative;
        let known_unread = self.chatlist.chats.iter().find(|c| c.id == id).map(|c| c.unread);
        let unreported_carried = !live.unread_reported
            && merged.unread != 0
            && self.session.live.as_ref().is_some_and(|session| {
                session.times.get(&id).is_some_and(|known| {
                    // An echo from before the known activity
                    // never replaces the known count (item
                    // 59). Stamps are second-granular and the
                    // session stamp is a monotonic max, so an
                    // echo of a snapshot taken before
                    // same-second arrivals stamps EQUAL to
                    // the known activity, not older: at an
                    // equal stamp the stale shape is a
                    // regression, a carried count below the
                    // known one. An equal-stamp
                    // increase is a live adoption the roster
                    // suites rely on, and a fresh carry
                    // stamps strictly newer; both adopt.
                    live.timestamp < *known
                        || (live.timestamp == *known
                            && known_unread.is_some_and(|k| merged.unread < k))
                })
            });
        if (merged.unread == 0 && !history_authoritative) || stale_carried || unreported_carried {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.unread = known.unread;
            }
        }
        // Same protection for the preview: a stale upsert
        // (an older page, a replayed chunk) carries the
        // preview of its own moment. The archive's stamp
        // gate cannot be trusted to reject it, because the
        // stored row's stamp can lag the session's (the
        // mirror preview and the activity stamp can move
        // ahead of the stored row), so a stale stamp can
        // still clear the stored one.
        // Restoring the known preview here, before the store
        // write and the batch queue below, keeps every write
        // of this row carrying the preview the mirror shows.
        let stale_upsert = self.session.live.as_ref().is_some_and(|session| {
            session.times.get(&id).is_some_and(|known| live.timestamp < *known)
        });
        if stale_upsert {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                merged.preview = known.preview.clone();
                merged.preview_sender = known.preview_sender.clone();
            }
        }
        // Same protection for the title, in the identifier
        // direction: a message-arrival upsert titles its chat
        // with the raw identifier (the wire carries no subject
        // or contact name on that path), so a raw incoming title
        // must never stamp over a title this client has already
        // resolved, in the mirror or in the archive. A resolved
        // incoming title always lands: it is how renames and
        // healing arrive. Without this, the most active group
        // reverted to its raw JID on every new message, because
        // live traffic re-stamped it faster than healing could
        // land (the v1.6.6 live retest defect).
        if is_unresolved_identifier(&merged.title) {
            if let Some(known) = self.chatlist.chats.iter().find(|c| c.id == id) {
                if !known.title.is_empty() && !is_unresolved_identifier(&known.title) {
                    merged.title = known.title.clone();
                }
            }
        }
        // Same protection in the saved-name direction: a direct
        // chat whose contact name the session directory already
        // knows (learned from a history payload, a contact
        // update, or a rename) keeps that name over an arrival
        // upsert's lesser title. An arrival titles its chat from
        // the sender's current push name, and a push name must
        // never downgrade a saved name; the backend resolves its
        // own titles through its identity book, and this is the
        // same rule on the host side for upserts from any source.
        if live.kind == LiveChatKind::Dm {
            if let Some(session) = &self.session.live {
                if let Some(name) = session.names.get(&live.jid) {
                    if !name.is_empty() && !is_unresolved_identifier(name) {
                        merged.title = name.clone();
                    }
                }
            }
        }
        // Community structure rides the same upsert: a parent
        // maps to itself, a linked subgroup to its parent, and
        // the community tag is the parent's title once known.
        if merged.is_parent {
            self.session.chat_parents.insert(id, id);
        }
        if let Some(parent) = &merged.parent_jid {
            self.session.chat_parents.insert(id, jid_id(parent));
        }
        // The activity stamp this chat carried before the
        // upsert, read before the session bookkeeping below
        // overwrites it: the list order sorts on the stamp, so
        // a moved stamp is a roster change even when every
        // display field of the merged row matches the old one.
        let prev_timestamp = self.session.live.as_ref().and_then(|s| s.times.get(&id).copied());
        if let Some(session) = &mut self.session.live {
            if session.store.is_some() {
                if self.session.event_batch.active {
                    // Queued, not written: the batch flush writes
                    // the merged rows in one transaction instead
                    // of one commit per upsert.
                    self.session.event_batch.chat_upserts.push(merged.clone());
                } else if let Some(store) = &session.store {
                    let _ = store.upsert_chat(&merged);
                }
            }
            session.jids.insert(id, merged.jid.clone());
            // The activity stamp is monotonic, like the
            // archive's own stamp (write_chat takes the MAX):
            // a stale upsert (an older page, a replayed
            // chunk) must not move it backward, or the
            // freshness guard above would compare against a
            // stamp the archive no longer holds and the two
            // could split on the unread count.
            let stamp = prev_timestamp.map_or(merged.timestamp, |prev| prev.max(merged.timestamp));
            session.times.insert(id, stamp);
        }
        // An insert, or a merge that moves any field the chat
        // filter reads, is a roster change: the title
        // (search), the preview and its sender (search), the
        // unread count (the Unread filter), the archived,
        // locked and pinned flags (their filters and the
        // pinned-first partition), the kind (the kind filters)
        // and the activity stamp (the list order). A merge
        // that restates every one of them is not a change, so
        // identical re-deliveries keep the filtered views
        // cached.
        let roster_changed = if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == id)
        {
            let fresh = to_chat(&merged);
            // The preview fields name the chat's newest
            // activity: a stale upsert (an older page, a
            // replayed chunk) carries the preview of its own
            // moment, which the archive's stamp gate rejects,
            // so the mirror keeps the known ones. Taking them
            // anyway would let a later write-through, stamped
            // with the chat's current activity stamp, cement
            // the old preview into the archive past that gate.
            let stale = prev_timestamp.is_some_and(|prev| merged.timestamp < prev);
            let changed = chat.title != fresh.title
                || (!stale
                    && (chat.preview != fresh.preview
                        || chat.preview_sender != fresh.preview_sender
                        || chat.time != fresh.time))
                || chat.unread != fresh.unread
                || chat.archived != fresh.archived
                || chat.pinned != fresh.pinned
                || chat.locked != fresh.locked
                || chat.kind != fresh.kind
                || prev_timestamp.is_some_and(|prev| prev != merged.timestamp);
            chat.title = fresh.title;
            if !stale {
                chat.preview = fresh.preview;
                chat.preview_sender = fresh.preview_sender;
                chat.time = fresh.time;
            }
            chat.unread = fresh.unread;
            // These take the merged values, so the protection
            // above (known state survives an uninformed upsert)
            // reaches the mirror too, while an informed upsert
            // still lands. Dropping them here once made
            // phone-side archive/pin (and the fake's LeaveGroup)
            // invisible until restart.
            chat.archived = fresh.archived;
            chat.pinned = fresh.pinned;
            chat.locked = fresh.locked;
            chat.ephemeral_secs = fresh.ephemeral_secs;
            chat.muted = fresh.muted;
            // The mute's end time rides with the flag: copying
            // one without the other leaves the mirror holding
            // a stale end, and the batch flush persists the
            // mirror, so a timed mute could become indefinite
            // (or an ended one revive).
            chat.mute_until = fresh.mute_until;
            changed
        } else {
            // An append moves no other row, so the position map
            // learns the new chat's position directly.
            let pos = self.chatlist.chats.len();
            self.chatlist.chats.push(to_chat(&merged));
            if let Some(session) = &mut self.session.live {
                session.chat_positions.insert(id, pos);
            }
            true
        };
        if roster_changed {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        // The community tag is the parent community's title:
        // the parent's own tag is its title, a linked subgroup
        // takes its parent's title once the parent is known,
        // and a parent landing now retags its known children.
        if merged.is_parent && !is_unresolved_identifier(&merged.title) {
            if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == id) {
                chat.community = Some(merged.title.clone());
            }
            let children: Vec<u64> = self
                .session
                .chat_parents
                .iter()
                .filter(|(_, parent)| **parent == id)
                .map(|(child, _)| *child)
                .collect();
            for child in children {
                if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == child) {
                    chat.community = Some(merged.title.clone());
                }
            }
        }
        if let Some(parent) = &merged.parent_jid {
            let pid = jid_id(parent);
            let tag = self
                .chatlist
                .chats
                .iter()
                .find(|c| c.id == pid)
                .map(|c| c.title.clone())
                .filter(|t| !t.is_empty() && !is_unresolved_identifier(t));
            if let Some(tag) = tag {
                if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == id) {
                    chat.community = Some(tag);
                }
            }
        }
        self.sort_live_chats();
        // A session that started on an empty archive has no
        // selection: the session-start pick found no chat and
        // left the sentinel, and every conversation sync keys
        // on the raw selection id, so the first chat's header
        // (the shell's fallback) would sit over a stream that
        // never loads and never marks read. The first chat to
        // land becomes the open conversation, the same pick
        // session start makes from a populated archive, with
        // the same no-read-marking semantics (selection alone
        // never marks anything read; engagement does).
        if self.chatlist.selected_chat == 0 {
            if let Some(first) = self.chatlist.chats.first().map(|c| c.id) {
                self.switch_composer_chat(0, first);
                self.chatlist.selected_chat = first;
                self.sync_conversation();
            }
        }
    }
}
