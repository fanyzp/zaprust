//! Business surfaces' live wiring (parity P10): the apply
//! side of the backend's business, label and quick-reply
//! events, the user actions that send the matching commands,
//! and the archive write-through that makes the synced sets
//! survive a restart.
//!
//! Discipline, per the design standard: label and quick
//! reply saves and toggles apply optimistically with a
//! pending snapshot and roll back on the family's typed
//! failure event; deletions wait for their ack (the
//! clear-chat discipline), because the sync echo of a delete
//! is indistinguishable from another device's. Fetches answer
//! with typed Fetched/Failed pairs and are never optimistic.

use super::*;
use crate::state::{OrderDialog, OrderDialogState};

/// The cutoff a fresh removal of `filehash` is recorded
/// with: the newest archived occurrence's timestamp when
/// the archive scan holds the sticker, so the removal
/// covers the occurrences the archive knows and no more;
/// `now` when it holds none, so occurrences that arrive
/// later through history sync still land on the right
/// side of the removal (their timestamps predate the
/// arrival; a later use postdates it).
fn recent_removal_cutoff(
    scan: &[(String, backend::StickerRef, i64)],
    filehash: &str,
    now: i64,
) -> i64 {
    scan.iter().find(|(hash, _, _)| hash == filehash).map_or(now, |(_, _, ts)| *ts)
}

/// Whether the synced removal of `filehash` suppresses
/// its newest archived occurrence at `newest_ts`: the
/// removal covers occurrences at or before its cutoff,
/// and a use after the cutoff is recent again
pub(crate) fn recent_sticker_suppressed(
    removals: &std::collections::HashMap<String, i64>,
    filehash: &str,
    newest_ts: i64,
) -> bool {
    removals.get(filehash).is_some_and(|cutoff| newest_ts <= *cutoff)
}

impl crate::state::App {
    /// Loads the persisted label and quick-reply sets from
    /// the archive at live start: the launch seed the sync
    /// events then correct. The synced sticker sets load here
    /// too, on the same discipline: they are archive-persisted
    /// account sets the sync events keep current.
    pub(super) fn load_business_archive(&mut self, store: &store::Store) {
        let labels_loaded = match store.labels() {
            Ok(labels) => {
                self.panels.business.labels = labels;
                true
            }
            Err(_) => false,
        };
        if let Ok(rows) = store.chat_labels() {
            for (label_id, chat_jid) in rows {
                self.panels.business.chat_labels.entry(chat_jid).or_default().insert(label_id);
            }
        }
        if let Ok(rows) = store.message_labels() {
            for (label_id, chat_jid, message_id) in rows {
                self.panels
                    .business
                    .message_labels
                    .entry((chat_jid, message_id))
                    .or_default()
                    .insert(label_id);
            }
        }
        // Associations whose label no longer exists leave
        // with the load: an archive written before the
        // deletion guard can hold them, and no surface can
        // remove an association for a label that is not
        // there. The prune runs only when the definitions
        // load succeeded: on its error the label list is
        // empty for a reason that says nothing about the
        // associations, and pruning against it would delete
        // every one of them from the archive.
        if labels_loaded {
            let defined: std::collections::HashSet<&str> =
                self.panels.business.labels.iter().map(|l| l.id.as_str()).collect();
            let mut orphan_chats: Vec<(String, String)> = Vec::new();
            for (chat_jid, set) in &mut self.panels.business.chat_labels {
                set.retain(|label_id| {
                    let keep = defined.contains(label_id.as_str());
                    if !keep {
                        orphan_chats.push((label_id.clone(), chat_jid.clone()));
                    }
                    keep
                });
            }
            for (label_id, chat_jid) in orphan_chats {
                let _ = store.set_chat_label(&label_id, &chat_jid, false);
            }
            let mut orphan_messages: Vec<(String, String, String)> = Vec::new();
            for ((chat_jid, message_id), set) in &mut self.panels.business.message_labels {
                set.retain(|label_id| {
                    let keep = defined.contains(label_id.as_str());
                    if !keep {
                        orphan_messages.push((
                            label_id.clone(),
                            chat_jid.clone(),
                            message_id.clone(),
                        ));
                    }
                    keep
                });
            }
            for (label_id, chat_jid, message_id) in orphan_messages {
                let _ = store.set_message_label(&label_id, &chat_jid, &message_id, false);
            }
        }
        if let Ok(replies) = store.quick_replies() {
            self.panels.business.quick_replies = replies;
        }
        if let Ok(favorites) = store.sticker_favorites() {
            self.session.synced_sticker_favorites = favorites.into_iter().collect();
        }
        if let Ok(removals) = store.recent_sticker_removal_cutoffs() {
            // A cutoff stored before cutoffs existed is
            // unresolved: resolve it against the archive
            // scan the way a fresh removal resolves, and
            // write the resolved map back so the migration
            // happens once.
            let scan = store.sticker_refs_by_filehash().unwrap_or_default();
            let now = i64::try_from(unix_now_secs()).unwrap_or(0);
            let mut migrated = false;
            for (hash, cutoff) in removals {
                let cutoff = match cutoff {
                    Some(cutoff) => cutoff,
                    None => {
                        migrated = true;
                        recent_removal_cutoff(&scan, &hash, now)
                    }
                };
                self.session.synced_recent_sticker_removals.insert(hash, cutoff);
            }
            if migrated {
                self.persist_recent_sticker_removals(store);
            }
        }
    }

    /// Writes the removal map through to the archive in
    /// stored (sorted) order, so the persisted copy always
    /// mirrors the in-memory one.
    fn persist_recent_sticker_removals(&self, store: &store::Store) {
        let mut removals: Vec<(String, i64)> = self
            .session
            .synced_recent_sticker_removals
            .iter()
            .map(|(hash, cutoff)| (hash.clone(), *cutoff))
            .collect();
        removals.sort();
        let _ = store.set_recent_sticker_removal_cutoffs(&removals);
    }

    fn business_store(&self) -> Option<&store::Store> {
        self.session.live.as_ref().and_then(|s| s.store.as_ref())
    }

    // Stickers: sync adoption

    /// Adopts one synced sticker-favorite change: the set is
    /// the picker's Favorites section membership, and every
    /// change writes through to the archive, so a restart
    /// shows the same set the sync last reported.
    pub(super) fn apply_sticker_favorite_changed(&mut self, filehash: String, favorite: bool) {
        if favorite {
            self.session.synced_sticker_favorites.insert(filehash);
        } else {
            self.session.synced_sticker_favorites.remove(&filehash);
        }
        if let Some(store) = self.business_store() {
            let favorites: Vec<String> =
                self.session.synced_sticker_favorites.iter().cloned().collect();
            let _ = store.set_sticker_favorites(&favorites);
        }
    }

    /// Adopts one synced recent-sticker removal: the
    /// filehash joins the persisted removal map with the
    /// cutoff its occurrences are judged against, so
    /// the removal suppresses the uses that predate it and
    /// a later use revives the sticker in Recents. A repeat
    /// removal keeps the later cutoff: it covers at least
    /// everything the earlier one did.
    pub(super) fn apply_recent_sticker_removed(&mut self, filehash: String) {
        let now = i64::try_from(unix_now_secs()).unwrap_or(0);
        let cutoff = self
            .business_store()
            .and_then(|store| store.sticker_refs_by_filehash().ok())
            .map_or(now, |scan| recent_removal_cutoff(&scan, &filehash, now));
        let entry = self.session.synced_recent_sticker_removals.entry(filehash).or_insert(cutoff);
        *entry = (*entry).max(cutoff);
        if let Some(store) = self.business_store() {
            self.persist_recent_sticker_removals(store);
        }
    }

    // Labels: sync adoption

    /// Adopts one label definition report: a save, a rename
    /// or recolor from any device, a deletion, or one line of
    /// the pairing-time full sync. Also settles a pending own
    /// save for the same label: the sync state is the truth
    /// either way.
    pub(super) fn apply_label_edited(
        &mut self,
        label_id: String,
        name: Option<String>,
        color: Option<i32>,
        predefined_id: Option<i32>,
        deleted: bool,
    ) {
        self.panels.business.pending_label_saves.remove(&label_id);
        if self
            .panels
            .business
            .label_editor
            .as_ref()
            .is_some_and(|f| f.id.as_deref() == Some(&label_id))
        {
            self.panels.business.label_editor = None;
            self.panels.business.label_editor_error = None;
        }
        if deleted {
            self.remove_label_everywhere(&label_id);
            return;
        }
        self.panels.business.deleted_label_ids.remove(&label_id);
        let label = backend::LiveLabel {
            id: label_id.clone(),
            name: name.unwrap_or_default(),
            color: color.unwrap_or(0),
            predefined_id,
        };
        match self.panels.business.labels.iter_mut().find(|l| l.id == label_id) {
            Some(slot) => *slot = label.clone(),
            None => self.panels.business.labels.push(label.clone()),
        }
        if let Some(store) = self.business_store() {
            let _ = store.set_label(&label);
        }
    }

    /// Removes a label and every association it had, from the
    /// mirror and the archive. Shared by the sync deletion
    /// report and the delete ack. The id is tombstoned here,
    /// on the shared path, so a late association report is
    /// refused whichever of the two reported the deletion.
    fn remove_label_everywhere(&mut self, label_id: &str) {
        self.panels.business.deleted_label_ids.insert(label_id.to_owned());
        // The editor for the deleted label closes with it,
        // on this shared path: a save submitted from a stale
        // editor would recreate the label server-side (the
        // backend maps a save for an unknown id to a create).
        if self
            .panels
            .business
            .label_editor
            .as_ref()
            .is_some_and(|f| f.id.as_deref() == Some(label_id))
        {
            self.panels.business.label_editor = None;
            self.panels.business.label_editor_error = None;
        }
        self.panels.business.labels.retain(|l| l.id != label_id);
        for set in self.panels.business.chat_labels.values_mut() {
            set.remove(label_id);
        }
        for set in self.panels.business.message_labels.values_mut() {
            set.remove(label_id);
        }
        if self.panels.business.label_filter.as_deref() == Some(label_id) {
            self.panels.business.label_filter = None;
        }
        // In-flight own actions for the label die with it:
        // a failure landing after the deletion must find
        // no snapshot to roll back over it.
        self.panels.business.pending_label_saves.remove(label_id);
        self.panels.business.pending_chat_labels.retain(|(id, _), _| id.as_str() != label_id);
        self.panels.business.pending_message_labels.retain(|(id, _, _), _| id.as_str() != label_id);
        if let Some(store) = self.business_store() {
            let _ = store.delete_label(label_id);
        }
    }

    /// Adopts one chat-label association report and settles a
    /// pending own toggle for the same pair.
    pub(super) fn apply_chat_label_changed(
        &mut self,
        label_id: String,
        chat_jid: String,
        labeled: bool,
    ) {
        self.panels.business.pending_chat_labels.remove(&(label_id.clone(), chat_jid.clone()));
        if labeled && self.panels.business.deleted_label_ids.contains(&label_id) {
            return;
        }
        set_association(
            &mut self.panels.business.chat_labels,
            chat_jid.clone(),
            &label_id,
            labeled,
        );
        if let Some(store) = self.business_store() {
            let _ = store.set_chat_label(&label_id, &chat_jid, labeled);
        }
    }

    /// Adopts one message-label association report and
    /// settles a pending own toggle for the same triple.
    pub(super) fn apply_message_label_changed(
        &mut self,
        label_id: String,
        chat_jid: String,
        message_id: String,
        labeled: bool,
    ) {
        self.panels.business.pending_message_labels.remove(&(
            label_id.clone(),
            chat_jid.clone(),
            message_id.clone(),
        ));
        if labeled && self.panels.business.deleted_label_ids.contains(&label_id) {
            return;
        }
        set_association(
            &mut self.panels.business.message_labels,
            (chat_jid.clone(), message_id.clone()),
            &label_id,
            labeled,
        );
        if let Some(store) = self.business_store() {
            let _ = store.set_message_label(&label_id, &chat_jid, &message_id, labeled);
        }
    }

    /// Rolls one failed label action back to its pending
    /// snapshot and says so: the optimistic apply is undone
    /// exactly, never approximated.
    pub(super) fn apply_label_action_failed(
        &mut self,
        action: backend::LabelAction,
        message: String,
    ) {
        match action {
            backend::LabelAction::Save { label_id, .. } => {
                if let Some(previous) = self.panels.business.pending_label_saves.remove(&label_id) {
                    if !self.panels.business.deleted_label_ids.contains(&label_id) {
                        match previous {
                            Some(label) => {
                                match self
                                    .panels
                                    .business
                                    .labels
                                    .iter_mut()
                                    .find(|l| l.id == label_id)
                                {
                                    Some(slot) => *slot = label,
                                    None => self.panels.business.labels.push(label),
                                }
                            }
                            None => self.panels.business.labels.retain(|l| l.id != label_id),
                        }
                    }
                }
                if self.panels.business.label_editor.is_some()
                    && !self.panels.business.deleted_label_ids.contains(&label_id)
                {
                    self.panels.business.label_editor_error = Some(message.clone());
                    self.panels.business.label_editor_error_reportable = true;
                }
            }
            backend::LabelAction::SetChat { label_id, chat_jid, .. } => {
                if let Some(was) = self
                    .panels
                    .business
                    .pending_chat_labels
                    .remove(&(label_id.clone(), chat_jid.clone()))
                {
                    if !self.panels.business.deleted_label_ids.contains(&label_id) {
                        set_association(
                            &mut self.panels.business.chat_labels,
                            chat_jid,
                            &label_id,
                            was,
                        );
                    }
                }
            }
            backend::LabelAction::SetMessage { label_id, chat_jid, message_id, .. } => {
                if let Some(was) = self.panels.business.pending_message_labels.remove(&(
                    label_id.clone(),
                    chat_jid.clone(),
                    message_id.clone(),
                )) {
                    if !self.panels.business.deleted_label_ids.contains(&label_id) {
                        set_association(
                            &mut self.panels.business.message_labels,
                            (chat_jid, message_id),
                            &label_id,
                            was,
                        );
                    }
                }
            }
        }
        self.shell.notice = Some(crate::state::Notice::error(message));
    }

    /// The delete ack: the label goes everywhere at once.
    pub(super) fn apply_label_deleted(&mut self, label_id: String) {
        self.remove_label_everywhere(&label_id);
        self.shell.notice = Some(crate::state::Notice::info(crate::i18n::t("labels.deleted")));
    }

    /// A delete the server refused: nothing was applied, so
    /// there is nothing to roll back; the failure is spoken.
    pub(super) fn apply_label_delete_failed(&mut self, message: String) {
        self.shell.notice = Some(crate::state::Notice::error(message));
    }

    // Labels: user actions

    /// Generates an id for a new label or quick reply:
    /// session-unique without a clock read at the call site.
    fn next_business_id(&mut self, prefix: &str) -> String {
        self.panels.business.id_counter += 1;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        format!("{prefix}-{stamp}-{}", self.panels.business.id_counter)
    }

    /// Submits the label editor: validates, applies at once
    /// with a snapshot, and sends the save. The editor stays
    /// open until the sync echo settles it or the failure
    /// lands inline.
    pub(crate) fn submit_label_editor(&mut self) {
        let (draft_name, draft_id, color) = match &self.panels.business.label_editor {
            Some(form) => (form.name.clone(), form.id.clone(), form.color),
            None => return,
        };
        let name = draft_name.trim().to_owned();
        if name.is_empty() {
            self.panels.business.label_editor_error = Some(crate::i18n::t("labels.name_required"));
            self.panels.business.label_editor_error_reportable = false;
            return;
        }
        let (id, is_new) = match draft_id {
            Some(id) => (id, false),
            None => (self.next_business_id("label"), true),
        };
        // Dispatch first: the apply below is
        // local state the failure event would roll back,
        // and that event can only answer a command that
        // left.
        if !self.send_backend_outcome(backend::BackendCommand::SaveLabel {
            label_id: id.clone(),
            name: name.clone(),
            color,
        }) {
            return;
        }
        let label =
            backend::LiveLabel { id: id.clone(), name: name.clone(), color, predefined_id: None };
        let previous = self.panels.business.labels.iter().find(|l| l.id == id).cloned();
        if !is_new {
            if let Some(slot) = self.panels.business.labels.iter_mut().find(|l| l.id == id) {
                slot.name = name.clone();
                slot.color = color;
            }
        } else {
            self.panels.business.labels.push(label);
        }
        // The first in-flight save's snapshot stands: a
        // second submit from the still-open editor
        // must not overwrite it with the optimistic value,
        // or a double failure restores the rejected edit.
        self.panels.business.pending_label_saves.entry(id.clone()).or_insert(previous);
        self.panels.business.label_editor_error = None;
        if let Some(form) = &mut self.panels.business.label_editor {
            form.id = Some(id.clone());
        }
    }

    /// Asks for the delete confirmation for one label.
    pub(crate) fn request_delete_label(&mut self, label_id: &str) {
        let name = self
            .panels
            .business
            .labels
            .iter()
            .find(|l| l.id == label_id)
            .map_or_else(|| label_id.to_owned(), |l| l.name.clone());
        self.shell.ui_confirm =
            Some(crate::state::UiConfirm::DeleteLabel { label_id: label_id.to_owned(), name });
    }

    /// Sends the confirmed label deletion. Nothing is applied
    /// locally: the ack (or the sync deletion report) removes
    /// the label.
    pub(crate) fn delete_label_confirmed(&mut self, label_id: &str) {
        self.send_backend(backend::BackendCommand::DeleteLabel { label_id: label_id.to_owned() });
    }

    /// Toggles one label on one chat: optimistic, with the
    /// previous state snapshotted for the failure rollback.
    pub(crate) fn set_chat_label(&mut self, label_id: &str, chat_id: u64, labeled: bool) {
        let Some(chat_jid) = self.live_jid(chat_id) else { return };
        let was = self
            .panels
            .business
            .chat_labels
            .get(&chat_jid)
            .is_some_and(|set| set.contains(label_id));
        if was == labeled {
            return;
        }
        // Dispatch first, the label editor's
        // discipline.
        if !self.send_backend_outcome(backend::BackendCommand::SetChatLabel {
            label_id: label_id.to_owned(),
            chat_jid: chat_jid.clone(),
            labeled,
        }) {
            return;
        }
        self.panels
            .business
            .pending_chat_labels
            .entry((label_id.to_owned(), chat_jid.clone()))
            .or_insert(was);
        set_association(&mut self.panels.business.chat_labels, chat_jid, label_id, labeled);
    }

    /// Toggles one label on one message: optimistic, like the
    /// chat toggle. The message is addressed by its protocol
    /// id, resolved from the session's binding.
    pub(crate) fn set_message_label(
        &mut self,
        label_id: &str,
        chat_id: u64,
        msg_id: u64,
        labeled: bool,
    ) {
        let (Some(chat_jid), Some(proto_id)) =
            (self.live_jid(chat_id), self.session.protocol_ids.get(&msg_id).cloned())
        else {
            return;
        };
        let key = (chat_jid.clone(), proto_id.clone());
        let was =
            self.panels.business.message_labels.get(&key).is_some_and(|set| set.contains(label_id));
        if was == labeled {
            return;
        }
        // Dispatch first, the label editor's
        // discipline.
        if !self.send_backend_outcome(backend::BackendCommand::SetMessageLabel {
            label_id: label_id.to_owned(),
            chat_jid: chat_jid.clone(),
            message_id: proto_id.clone(),
            labeled,
        }) {
            return;
        }
        self.panels
            .business
            .pending_message_labels
            .entry((label_id.to_owned(), chat_jid.clone(), proto_id.clone()))
            .or_insert(was);
        set_association(&mut self.panels.business.message_labels, key, label_id, labeled);
    }

    // Quick replies: sync adoption and actions

    /// Adopts one quick reply report (a save from any device,
    /// a deletion, or one line of the full sync) and settles
    /// a pending own save for the same id.
    pub(super) fn apply_quick_reply_edited(
        &mut self,
        reply: backend::LiveQuickReply,
        deleted: bool,
    ) {
        self.panels.business.pending_quick_saves.remove(&reply.id);
        if deleted {
            self.panels.business.quick_replies.retain(|r| r.id != reply.id);
            if let Some(store) = self.business_store() {
                let _ = store.delete_quick_reply(&reply.id);
            }
            return;
        }
        match self.panels.business.quick_replies.iter_mut().find(|r| r.id == reply.id) {
            Some(slot) => *slot = reply.clone(),
            None => self.panels.business.quick_replies.push(reply.clone()),
        }
        if let Some(store) = self.business_store() {
            let _ = store.set_quick_reply(&reply);
        }
    }

    /// Rolls one failed quick reply save back to its snapshot.
    pub(super) fn apply_quick_reply_failed(&mut self, id: String, message: String) {
        if let Some(previous) = self.panels.business.pending_quick_saves.remove(&id) {
            match previous {
                Some(reply) => {
                    match self.panels.business.quick_replies.iter_mut().find(|r| r.id == id) {
                        Some(slot) => *slot = reply,
                        None => self.panels.business.quick_replies.push(reply),
                    }
                }
                None => self.panels.business.quick_replies.retain(|r| r.id != id),
            }
        }
        self.shell.notice = Some(crate::state::Notice::error(message));
    }

    /// The quick reply delete ack.
    pub(super) fn apply_quick_reply_deleted(&mut self, id: String) {
        self.panels.business.quick_replies.retain(|r| r.id != id);
        if let Some(store) = self.business_store() {
            let _ = store.delete_quick_reply(&id);
        }
        self.shell.notice =
            Some(crate::state::Notice::info(crate::i18n::t("business.quick_deleted")));
    }

    /// A quick reply delete the server refused.
    pub(super) fn apply_quick_reply_delete_failed(&mut self, message: String) {
        self.shell.notice = Some(crate::state::Notice::error(message));
    }

    // Business profiles, catalogs, orders: fetches

    /// Asks for one chat's business profile unless it is
    /// already here or on its way. Called when a DM's profile
    /// dock opens.
    pub(crate) fn ensure_business_profile(&mut self, chat_jid: &str) {
        // A recorded failure latches: the caller
        // runs every frame while the dock paints, so an
        // unlatched failure re-dispatched at frame rate.
        // The latch clears when the dock closes, so a
        // reopened dock asks again. The fetching mark arms
        // only on a dispatched outcome.
        if self.session.live.is_none()
            || self.panels.business.profiles.contains_key(chat_jid)
            || self.panels.business.profile_fetching.contains(chat_jid)
            || self.panels.business.profiles_failed.contains_key(chat_jid)
        {
            return;
        }
        if self.send_backend_outcome(backend::BackendCommand::FetchBusinessProfile {
            chat_jid: chat_jid.to_owned(),
        }) {
            self.panels.business.profile_fetching.insert(chat_jid.to_owned());
        } else {
            self.panels
                .business
                .profiles_failed
                .insert(chat_jid.to_owned(), crate::i18n::t("notice.dispatch_failed"));
        }
    }

    /// Adopts one business profile answer.
    pub(super) fn apply_business_profile_fetched(
        &mut self,
        chat_jid: String,
        profile: Option<backend::LiveBusinessProfile>,
    ) {
        self.panels.business.profile_fetching.remove(&chat_jid);
        self.panels.business.profiles_failed.remove(&chat_jid);
        self.panels.business.profiles.insert(chat_jid, profile);
    }

    /// Records one business profile fetch failure.
    pub(super) fn apply_business_profile_fetch_failed(
        &mut self,
        chat_jid: String,
        message: String,
    ) {
        self.panels.business.profile_fetching.remove(&chat_jid);
        self.panels.business.profiles_failed.insert(chat_jid, message);
    }

    /// Opens the dock's catalog view for one business and
    /// starts its first page and collections fetches.
    /// Adopts one catalog page: products append, hidden ones
    /// are dropped at the door (they are merchant-side data,
    /// not customer-facing).
    pub(super) fn apply_catalog_fetched(
        &mut self,
        chat_jid: String,
        products: Vec<backend::LiveProduct>,
        after_cursor: Option<String>,
    ) {
        let state = self.panels.business.catalogs.entry(chat_jid).or_insert_with(|| {
            crate::state::CatalogState {
                products: Vec::new(),
                after: None,
                loading: false,
                failed: None,
                collections: None,
                collections_loading: false,
                landed: false,
            }
        });
        state.loading = false;
        state.failed = None;
        state.landed = true;
        for product in products {
            // A page that answers twice lands once: the same
            // product id never appends again.
            if !product.hidden && !state.products.iter().any(|p| p.id == product.id) {
                state.products.push(product);
            }
        }
        state.after = after_cursor;
    }

    /// Records one catalog page failure.
    pub(super) fn apply_catalog_fetch_failed(&mut self, chat_jid: String, message: String) {
        // The entry is created here too: the
        // openers insert no state, so a first-page failure
        // had nowhere to land and the panel loaded forever.
        let state = self.panels.business.catalogs.entry(chat_jid).or_insert_with(|| {
            crate::state::CatalogState {
                products: Vec::new(),
                after: None,
                loading: false,
                failed: None,
                collections: None,
                collections_loading: false,
                landed: false,
            }
        });
        state.loading = false;
        state.failed = Some(message);
    }

    /// Adopts one collections answer.
    pub(super) fn apply_collections_fetched(
        &mut self,
        chat_jid: String,
        collections: Vec<backend::LiveCollection>,
    ) {
        let state = self.panels.business.catalogs.entry(chat_jid).or_insert_with(|| {
            crate::state::CatalogState {
                products: Vec::new(),
                after: None,
                loading: false,
                failed: None,
                collections: None,
                collections_loading: false,
                landed: false,
            }
        });
        state.collections = Some(collections);
        state.collections_loading = false;
    }

    /// Records one collections failure.
    pub(super) fn apply_collections_fetch_failed(&mut self, chat_jid: String, _message: String) {
        // Same rule as the catalog failure: the
        // entry is created here too, or a collections failure
        // landing before any success is dropped.
        let state = self.panels.business.catalogs.entry(chat_jid).or_insert_with(|| {
            crate::state::CatalogState {
                products: Vec::new(),
                after: None,
                loading: false,
                failed: None,
                collections: None,
                collections_loading: false,
                landed: false,
            }
        });
        state.collections_loading = false;
    }

    /// Ensures one product image is on its way, called by the
    /// catalog tiles that paint it.
    /// Adopts one product image's bytes: decoded here, where
    /// a graphics context exists, like avatar bytes.
    pub(super) fn apply_product_image_bytes(
        &mut self,
        ctx: &egui::Context,
        url: String,
        bytes: Vec<u8>,
    ) {
        let state = match crate::media::decode_photo(ctx, &bytes) {
            Some(tex) => crate::state::ProductImageState::Ready(tex),
            None => crate::state::ProductImageState::Failed,
        };
        self.panels.business.product_images.insert(url, state);
    }

    /// Records one product image failure.
    pub(super) fn apply_product_image_fetch_failed(&mut self, url: String) {
        self.panels.business.product_images.insert(url, crate::state::ProductImageState::Failed);
    }

    /// Opens the order details dialog for one order message
    /// and starts the details fetch. A message whose payload
    /// carried no token cannot authorize a fetch: the dialog
    /// opens on the summary alone and says why there is no
    /// more to load.
    pub(crate) fn open_order_dialog(&mut self, chat_id: u64, msg_id: u64) {
        let Some(chat) = self.conversation.conversation.iter().find(|m| m.id == msg_id) else {
            return;
        };
        let core::model::MessageKind::Order {
            order_id,
            token,
            item_count,
            total_amount_1000,
            currency,
            status,
        } = &chat.kind
        else {
            return;
        };
        let (order_id, token) = (order_id.clone(), token.clone());
        let (item_count, total_amount_1000, currency, status) =
            (*item_count, *total_amount_1000, currency.clone(), status.clone());
        let Some(chat_jid) = self.live_jid(chat_id) else { return };
        // Dispatch first: the Loading state arms
        // only when the fetch actually left, since only its
        // answer events can move the dialog out of Loading.
        // A failed dispatch settles the dialog to Failed.
        let state = if token.is_empty() {
            OrderDialogState::Failed(crate::i18n::t("business.order_no_token"))
        } else if self.send_backend_outcome(backend::BackendCommand::FetchOrderDetails {
            chat_jid: chat_jid.clone(),
            order_id: order_id.clone(),
            token,
        }) {
            OrderDialogState::Loading
        } else {
            OrderDialogState::Failed(crate::i18n::t("notice.dispatch_failed"))
        };
        self.panels.business.order_dialog = Some(OrderDialog {
            chat_jid: chat_jid.clone(),
            order_id: order_id.clone(),
            item_count,
            total_amount_1000,
            currency,
            status,
            state,
        });
    }

    /// Adopts one order details answer, if the dialog it
    /// belongs to is still open on that order.
    pub(super) fn apply_order_details_fetched(
        &mut self,
        chat_jid: String,
        order_id: String,
        order: backend::LiveOrder,
    ) {
        if let Some(dialog) = &mut self.panels.business.order_dialog {
            if dialog.chat_jid == chat_jid && dialog.order_id == order_id {
                dialog.state = OrderDialogState::Loaded(order);
            }
        }
    }

    /// Records one order details failure, same matching.
    pub(super) fn apply_order_details_fetch_failed(
        &mut self,
        chat_jid: String,
        order_id: String,
        message: String,
    ) {
        if let Some(dialog) = &mut self.panels.business.order_dialog {
            if dialog.chat_jid == chat_jid && dialog.order_id == order_id {
                dialog.state = OrderDialogState::Failed(message);
            }
        }
    }

    // Own business profile

    /// Asks for the account's own business profile unless it
    /// is already here. Called when the own profile is
    /// re-read after a save landed.
    pub(crate) fn ensure_own_business_profile(&mut self) {
        // The in-flight flag and the failure latch gate
        // the ask: the caller runs every frame
        // while the settings page paints, so an ungated
        // failure re-dispatched at frame rate.
        if self.session.live.is_none()
            || self.panels.business.own_profile.is_some()
            || self.panels.business.own_profile_fetching
            || self.panels.business.own_profile_failed.is_some()
        {
            return;
        }
        if self.send_backend_outcome(backend::BackendCommand::FetchOwnBusinessProfile) {
            self.panels.business.own_profile_fetching = true;
        } else {
            self.panels.business.own_profile_failed =
                Some(crate::i18n::t("notice.dispatch_failed"));
        }
    }

    /// Adopts the own business profile answer.
    pub(super) fn apply_own_business_fetched(
        &mut self,
        profile: Option<backend::LiveBusinessProfile>,
    ) {
        self.panels.business.own_profile_fetching = false;
        self.panels.business.own_profile_failed = None;
        self.panels.business.own_profile = Some(profile);
    }

    /// Records the own profile fetch failure.
    pub(super) fn apply_own_business_fetch_failed(&mut self, message: String) {
        self.panels.business.own_profile_fetching = false;
        self.panels.business.own_profile_failed = Some(message);
    }

    /// The own profile save landed (a save sent from
    /// another device): the profile is re-read, so the
    /// app shows what the server kept.
    pub(super) fn apply_own_business_saved(&mut self) {
        self.panels.business.own_profile = None;
        self.panels.business.own_profile_failed = None;
        self.shell.notice =
            Some(crate::state::Notice::info(crate::i18n::t("business.profile_saved")));
        self.ensure_own_business_profile();
    }

    /// The own profile save failed (a save sent from
    /// another device): the failure is spoken as a notice.
    pub(super) fn apply_own_business_save_failed(&mut self, message: String) {
        self.shell.notice = Some(crate::state::Notice::error(message));
    }
}

/// Sets or clears one association in a JID-keyed map,
/// dropping empty sets so the maps only carry live pairs.
fn set_association<K: std::hash::Hash + Eq>(
    map: &mut std::collections::HashMap<K, std::collections::HashSet<String>>,
    key: K,
    label_id: &str,
    labeled: bool,
) {
    if labeled {
        map.entry(key).or_default().insert(label_id.to_owned());
    } else if let Some(set) = map.get_mut(&key) {
        set.remove(label_id);
    }
}

/// The slash fragment a quick-reply chooser opens for, in
/// the text up to the caret: the byte index of the slash and
/// the fragment typed after it. A slash starts a fragment
/// only at the start of the text or right after whitespace,
/// and the fragment runs to the end of the given text with
/// no whitespace in it: a slash inside a word, or a fragment
/// the caret has already moved past a space, is plain text.
/// Pure, so the chooser's trigger is testable without a
/// frame.
pub(crate) fn quick_reply_fragment(text: &str) -> Option<(usize, &str)> {
    let slash = text.rfind('/')?;
    let before = &text[..slash];
    if !before.is_empty() && !before.ends_with(char::is_whitespace) {
        return None;
    }
    let fragment = &text[slash + 1..];
    if fragment.contains(char::is_whitespace) {
        return None;
    }
    Some((slash, fragment))
}

/// The synced replies one fragment matches: the replies
/// whose shortcut starts with the fragment or whose keywords
/// start with it, most-used first, capped at six.
pub(crate) fn quick_reply_matches_for(
    replies: &[backend::LiveQuickReply],
    fragment: &str,
) -> Vec<backend::LiveQuickReply> {
    let token = fragment.to_lowercase();
    let mut hits: Vec<backend::LiveQuickReply> = replies
        .iter()
        .filter(|r| {
            r.shortcut.to_lowercase().starts_with(&token)
                || r.keywords.iter().any(|k| k.to_lowercase().starts_with(&token))
        })
        .cloned()
        .collect();
    hits.sort_by_key(|r| std::cmp::Reverse(r.count));
    hits.truncate(6);
    hits
}

/// The composer's quick-reply matches for a draft: the
/// replies for the draft's slash fragment, when the draft
/// ends inside one. Pure, so the popup's behavior is
/// testable without a frame.
pub(crate) fn quick_reply_matches(
    replies: &[backend::LiveQuickReply],
    draft: &str,
) -> Vec<backend::LiveQuickReply> {
    match quick_reply_fragment(draft) {
        Some((_, fragment)) => quick_reply_matches_for(replies, fragment),
        None => Vec::new(),
    }
}

/// The label palette: the wire's color index mapped through
/// core's fixed table (`core::theme::LABEL_PALETTE`, kept in
/// core so its contrast tests can pin every color). Indices
/// outside the table wrap, so a color a newer client chose
/// still paints deterministically.
pub(crate) fn label_color(index: i32) -> core::theme::Rgb {
    let wrapped = usize::try_from(index.rem_euclid(20)).unwrap_or(0);
    core::theme::LABEL_PALETTE[wrapped]
}

/// Formats an amount in thousandths of a currency unit:
/// the currency code, the grouped whole part, and the
/// fraction only when there is one.
pub(crate) fn format_money(amount_1000: i64, currency: &str) -> String {
    let sign = if amount_1000 < 0 { "-" } else { "" };
    let abs = amount_1000.unsigned_abs();
    let whole = abs / 1000;
    let frac = abs % 1000;
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let dec_sep = '.';
    let amount = if frac == 0 {
        grouped
    } else if frac.is_multiple_of(10) {
        format!("{grouped}{dec_sep}{:02}", frac / 10)
    } else {
        format!("{grouped}{dec_sep}{frac:03}")
    };
    if currency.is_empty() {
        format!("{sign}{amount}")
    } else {
        format!("{currency} {sign}{amount}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bare app for the state-machine tests: no live
    /// session, so sends no-op and the store write-through is
    /// skipped; the optimistic bookkeeping is what is under
    /// test.
    fn bare_app() -> crate::state::App {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::state::App::new(crate::state::Args::parse(), &ctx)
    }

    fn a_label(id: &str, name: &str) -> backend::LiveLabel {
        backend::LiveLabel { id: id.into(), name: name.into(), color: 3, predefined_id: None }
    }

    /// The synced sticker sets follow the sync events: a
    /// favorite add and remove move the set, and a repeated
    /// removal is one set member, not a growing log.
    #[test]
    fn sticker_sync_changes_update_the_synced_sets() {
        let mut app = bare_app();
        app.apply_sticker_favorite_changed("hash-a".to_owned(), true);
        app.apply_sticker_favorite_changed("hash-b".to_owned(), true);
        app.apply_sticker_favorite_changed("hash-a".to_owned(), false);
        assert_eq!(
            app.session.synced_sticker_favorites,
            std::collections::HashSet::from(["hash-b".to_owned()])
        );
        app.apply_recent_sticker_removed("hash-c".to_owned());
        app.apply_recent_sticker_removed("hash-c".to_owned());
        assert_eq!(app.session.synced_recent_sticker_removals.len(), 1);
        assert!(app.session.synced_recent_sticker_removals.contains_key("hash-c"));
    }

    /// A removal suppresses the
    /// occurrences at or before its own point, not the
    /// sticker forever: used again after the removal, the
    /// sticker is recent again; never used again, it stays
    /// hidden. The bare app holds no archive, so the
    /// removal's cutoff is its arrival time.
    #[test]
    fn a_removed_sticker_returns_to_recents_when_used_again() {
        let mut app = bare_app();
        app.apply_recent_sticker_removed("hash-c".to_owned());
        let cutoff = app.session.synced_recent_sticker_removals["hash-c"];
        assert!(
            recent_sticker_suppressed(
                &app.session.synced_recent_sticker_removals,
                "hash-c",
                cutoff
            ),
            "the occurrence the removal covered stays hidden"
        );
        assert!(
            recent_sticker_suppressed(
                &app.session.synced_recent_sticker_removals,
                "hash-c",
                cutoff - 60
            ),
            "an earlier occurrence stays hidden"
        );
        assert!(
            !recent_sticker_suppressed(
                &app.session.synced_recent_sticker_removals,
                "hash-c",
                cutoff + 60
            ),
            "a use after the removal is recent again"
        );
        assert!(
            !recent_sticker_suppressed(
                &app.session.synced_recent_sticker_removals,
                "hash-other",
                cutoff
            ),
            "a sticker nobody removed is never suppressed"
        );
    }

    /// The cutoff a removal is recorded
    /// with is the newest archived occurrence when the
    /// archive scan holds the sticker (the removal covers
    /// what the archive knows, whenever those rows
    /// arrived), and the arrival time when it holds none.
    #[test]
    fn a_removal_cutoff_comes_from_the_archive_scan_when_it_can() {
        let reference = backend::StickerRef {
            direct_path: "/sticker".to_owned(),
            media_key: vec![1; 32],
            file_sha256: vec![2; 32],
            file_enc_sha256: vec![3; 32],
            file_length: 100,
        };
        let scan = vec![("hash-a".to_owned(), reference, 1_700_000_000)];
        assert_eq!(recent_removal_cutoff(&scan, "hash-a", 1_800_000_000), 1_700_000_000);
        assert_eq!(recent_removal_cutoff(&scan, "hash-absent", 1_800_000_000), 1_800_000_000);
    }

    /// A label deletion prunes its associations, and an
    /// association report that was already in flight when
    /// the deletion landed must not put them back: the
    /// store has no foreign key to refuse it, and no
    /// surface can remove an association for a label that
    /// is not there. A definition returning for the same
    /// id clears the way again.
    #[test]
    fn a_deleted_label_does_not_take_late_associations() {
        let mut app = bare_app();
        app.apply_label_edited("l1".into(), Some("One".into()), Some(3), None, false);
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        assert!(app.panels.business.chat_labels["123@s.whatsapp.net"].contains("l1"));
        app.apply_label_edited("l1".into(), None, None, None, true);
        assert!(!app.panels.business.chat_labels["123@s.whatsapp.net"].contains("l1"));
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        app.apply_message_label_changed(
            "l1".into(),
            "123@s.whatsapp.net".into(),
            "m1".into(),
            true,
        );
        assert!(
            !app.panels.business.chat_labels["123@s.whatsapp.net"].contains("l1"),
            "the late chat association stays out"
        );
        assert!(
            app.panels.business.message_labels.values().all(|s| !s.contains("l1")),
            "the late message association stays out"
        );
        app.apply_label_edited("l1".into(), Some("One again".into()), Some(3), None, false);
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        assert!(
            app.panels.business.chat_labels["123@s.whatsapp.net"].contains("l1"),
            "a redefined label takes associations again"
        );
    }

    /// The delete ack is the other deletion entry point:
    /// the backend answers a successful own delete with
    /// LabelDeleted alone, no sync deletion report, so the
    /// tombstone has to cover this path too (it lives in
    /// the shared removal), and a late association after
    /// an own delete stays out.
    #[test]
    fn a_deleted_label_ack_does_not_take_late_associations() {
        let mut app = bare_app();
        app.apply_label_edited("l1".into(), Some("One".into()), Some(3), None, false);
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        app.apply_label_deleted("l1".into());
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        app.apply_message_label_changed(
            "l1".into(),
            "123@s.whatsapp.net".into(),
            "m1".into(),
            true,
        );
        assert!(
            !app.panels.business.chat_labels["123@s.whatsapp.net"].contains("l1"),
            "the late chat association stays out after the ack"
        );
        assert!(
            app.panels.business.message_labels.values().all(|s| !s.contains("l1")),
            "the late message association stays out after the ack"
        );
    }

    /// A label action failing after the label was
    /// deleted rolls nothing back: the deletion purged
    /// the pending snapshots, and the rollback refuses a
    /// tombstoned id, so neither the definition nor an
    /// association returns for the rest of the run.
    #[test]
    fn a_failed_action_does_not_resurrect_a_deleted_label() {
        let mut app = bare_app();
        app.apply_label_edited("l1".into(), Some("One".into()), Some(3), None, false);
        app.apply_chat_label_changed("l1".into(), "123@s.whatsapp.net".into(), true);
        // A rename and a toggle are in flight when the
        // delete ack lands.
        app.panels.business.pending_label_saves.insert("l1".into(), Some(a_label("l1", "One")));
        app.panels
            .business
            .pending_chat_labels
            .insert(("l1".into(), "123@s.whatsapp.net".into()), true);
        app.apply_label_deleted("l1".into());
        assert!(
            app.panels.business.pending_label_saves.is_empty(),
            "the save snapshot goes with it"
        );
        assert!(
            app.panels.business.pending_chat_labels.is_empty(),
            "the toggle snapshot goes with it"
        );
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l1".into(), name: "One".into(), color: 3 },
            "nope".into(),
        );
        app.apply_label_action_failed(
            backend::LabelAction::SetChat {
                label_id: "l1".into(),
                chat_jid: "123@s.whatsapp.net".into(),
                labeled: false,
            },
            "nope".into(),
        );
        assert!(
            app.panels.business.labels.iter().all(|l| l.id != "l1"),
            "the definition stays deleted"
        );
        assert!(
            app.panels.business.chat_labels.values().all(|s| !s.contains("l1")),
            "the association stays deleted"
        );
        // A snapshot that somehow outlives the deletion
        // meets the rollback's own tombstone guard.
        app.panels.business.pending_label_saves.insert("l1".into(), Some(a_label("l1", "One")));
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l1".into(), name: "One".into(), color: 3 },
            "nope".into(),
        );
        assert!(
            app.panels.business.labels.iter().all(|l| l.id != "l1"),
            "the guard refuses the restore"
        );
    }

    /// A deletion closes the editor for the deleted
    /// label on both entry points (the sync report clears
    /// it in apply_label_edited; the delete ack must too):
    /// a save submitted from a stale editor would send a
    /// save the backend maps to a create, recreating the
    /// label. An editor open on another label is untouched.
    #[test]
    fn a_deletion_closes_the_editor_for_the_deleted_label() {
        let mut app = bare_app();
        app.apply_label_edited("l1".into(), Some("One".into()), Some(3), None, false);
        app.apply_label_edited("l2".into(), Some("Two".into()), Some(3), None, false);
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l1".into()), name: "One".into(), color: 3 });
        app.panels.business.label_editor_error = Some("stale".into());
        app.apply_label_deleted("l1".into());
        assert!(
            app.panels.business.label_editor.is_none(),
            "the ack closes the deleted label's editor"
        );
        assert!(
            app.panels.business.label_editor_error.is_none(),
            "and its inline error goes with it"
        );
        // The sync-report path behaves the same.
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l2".into()), name: "Two".into(), color: 3 });
        app.apply_label_edited("l2".into(), None, None, None, true);
        assert!(app.panels.business.label_editor.is_none(), "the sync deletion closes it too");
        // An editor open on a surviving label survives an
        // unrelated deletion.
        app.apply_label_edited("l3".into(), Some("Three".into()), Some(3), None, false);
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l3".into()), name: "Three".into(), color: 3 });
        app.apply_label_deleted("l1".into());
        assert!(app.panels.business.label_editor.is_some(), "another label's editor stays open");
    }

    /// A save failing for a label that has since been
    /// deleted must not write its error into an editor
    /// that is still open (for another label): the failed
    /// save's label is tombstoned, so there is no editor
    /// it can belong to. The failure is still spoken as a
    /// notice, and a save failing for a live label still
    /// lands its error in that label's editor.
    #[test]
    fn a_save_failure_for_a_deleted_label_leaves_the_editor_error_alone() {
        let mut app = bare_app();
        app.apply_label_edited("l1".into(), Some("One".into()), Some(3), None, false);
        app.apply_label_edited("l2".into(), Some("Two".into()), Some(3), None, false);
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l2".into()), name: "Two".into(), color: 3 });
        app.apply_label_deleted("l1".into());
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l1".into(), name: "One".into(), color: 3 },
            "nope".into(),
        );
        assert!(
            app.panels.business.label_editor_error.is_none(),
            "no error lands for a tombstoned label"
        );
        assert!(app.shell.notice.is_some(), "the failure is still spoken");
        app.panels.business.pending_label_saves.insert("l2".into(), Some(a_label("l2", "Two")));
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l2".into(), name: "Two".into(), color: 3 },
            "nope".into(),
        );
        assert_eq!(
            app.panels.business.label_editor_error.as_deref(),
            Some("nope"),
            "a live label's error lands"
        );
    }

    /// The load drops associations whose label is not in
    /// the archive: an archive written before the
    /// deletion guard can hold them, and when the
    /// definitions load succeeded an undefined id is an
    /// orphan. Defined labels keep theirs, in the mirror
    /// and the store alike.
    #[test]
    fn the_load_drops_associations_for_labels_that_do_not_exist() {
        let store = store::Store::open_in_memory().unwrap();
        store.set_label(&a_label("kept", "Kept")).unwrap();
        store.set_chat_label("kept", "123@s.whatsapp.net", true).unwrap();
        store.set_chat_label("gone", "123@s.whatsapp.net", true).unwrap();
        store.set_message_label("gone", "123@s.whatsapp.net", "m1", true).unwrap();
        let mut app = bare_app();
        app.load_business_archive(&store);
        assert!(app.panels.business.chat_labels["123@s.whatsapp.net"].contains("kept"));
        assert!(!app.panels.business.chat_labels["123@s.whatsapp.net"].contains("gone"));
        assert!(app.panels.business.message_labels.values().all(|s| !s.contains("gone")));
        assert!(store.chat_labels().unwrap().iter().all(|(l, _)| l != "gone"));
        assert!(store.chat_labels().unwrap().iter().any(|(l, _)| l == "kept"));
        assert!(store.message_labels().unwrap().is_empty());
    }

    #[test]
    fn label_save_failure_restores_the_previous_label() {
        let mut app = bare_app();
        app.panels.business.labels.push(a_label("l1", "Old name"));
        // An edit in flight: the optimistic value is in the
        // list, the previous one is the pending snapshot.
        app.panels.business.labels[0].name = "New name".into();
        app.panels
            .business
            .pending_label_saves
            .insert("l1".into(), Some(a_label("l1", "Old name")));
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l1".into(), name: "New name".into(), color: 3 },
            "nope".into(),
        );
        assert_eq!(app.panels.business.labels[0].name, "Old name");
        assert!(app.panels.business.pending_label_saves.is_empty());
        assert!(app.shell.notice.is_some());
    }

    #[test]
    fn label_create_failure_removes_the_optimistic_label() {
        let mut app = bare_app();
        app.panels.business.labels.push(a_label("l2", "Fresh"));
        app.panels.business.pending_label_saves.insert("l2".into(), None);
        app.apply_label_action_failed(
            backend::LabelAction::Save { label_id: "l2".into(), name: "Fresh".into(), color: 3 },
            "nope".into(),
        );
        assert!(app.panels.business.labels.is_empty());
    }

    #[test]
    fn chat_label_failure_restores_membership() {
        let mut app = bare_app();
        app.panels
            .business
            .chat_labels
            .entry("123@s.whatsapp.net".into())
            .or_default()
            .insert("l1".into());
        app.panels
            .business
            .pending_chat_labels
            .insert(("l1".into(), "123@s.whatsapp.net".into()), false);
        app.apply_label_action_failed(
            backend::LabelAction::SetChat {
                label_id: "l1".into(),
                chat_jid: "123@s.whatsapp.net".into(),
                labeled: true,
            },
            "nope".into(),
        );
        assert!(!app
            .panels
            .business
            .chat_labels
            .get("123@s.whatsapp.net")
            .is_some_and(|set| set.contains("l1")));
    }

    /// a first-page catalog or collections failure
    /// lands on a fresh entry: the openers insert no state,
    /// so a failure arm that only acts on an existing entry
    /// drops the failure and the panel loads forever.
    #[test]
    fn a_first_page_catalog_failure_is_recorded_on_a_fresh_entry() {
        let mut app = bare_app();
        app.apply_catalog_fetch_failed("123@s.whatsapp.net".into(), "boom".into());
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.failed.as_deref(), Some("boom"));
        assert!(!state.loading);
        app.apply_collections_fetch_failed("456@s.whatsapp.net".into(), "bang".into());
        let state = &app.panels.business.catalogs["456@s.whatsapp.net"];
        assert!(state.collections.is_none(), "the failed collections fetch landed no answer");
        assert!(!state.collections_loading, "the failed collections fetch is no longer in flight");
        assert!(state.fetch_plan().1, "the unlanded collections are asked for again on reopen");
    }

    /// two saves submitted from the still-open
    /// label editor, both failing, restore the value from
    /// before the first save: the second submit must not
    /// overwrite the rollback snapshot with its own
    /// optimistic value.
    #[test]
    fn a_double_label_save_failure_restores_the_original() {
        let mut app = bare_app();
        app.panels.business.labels.push(a_label("l1", "One"));
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l1".into()), name: "Two".into(), color: 3 });
        app.submit_label_editor();
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: Some("l1".into()), name: "Three".into(), color: 3 });
        app.submit_label_editor();
        let fail = backend::LabelAction::Save { label_id: "l1".into(), name: "x".into(), color: 3 };
        app.apply_label_action_failed(fail.clone(), "nope".into());
        app.apply_label_action_failed(fail, "nope".into());
        assert_eq!(app.panels.business.labels[0].name, "One");
    }

    /// the same double-save rule for a new label:
    /// both failures remove it entirely instead of leaving
    /// the second submit's optimistic copy behind as a
    /// phantom.
    #[test]
    fn a_double_new_label_save_failure_leaves_no_phantom() {
        let mut app = bare_app();
        app.panels.business.label_editor =
            Some(crate::state::LabelForm { id: None, name: "Fresh".into(), color: 3 });
        app.submit_label_editor();
        let id = app.panels.business.labels[0].id.clone();
        app.panels.business.label_editor = Some(crate::state::LabelForm {
            id: Some(id.clone()),
            name: "Fresher".into(),
            color: 3,
        });
        app.submit_label_editor();
        let fail = backend::LabelAction::Save { label_id: id, name: "x".into(), color: 3 };
        app.apply_label_action_failed(fail.clone(), "nope".into());
        app.apply_label_action_failed(fail, "nope".into());
        assert!(app.panels.business.labels.is_empty(), "no phantom label survives");
    }

    /// a failed first catalog page is retried
    /// when the catalog is reopened. The failure creates
    /// the state entry, and the openers follow the state's
    /// fetch plan, so one transient failure does not trap
    /// the catalog for the session.
    #[test]
    fn a_failed_catalog_fetch_is_retried_when_the_catalog_is_reopened() {
        let mut app = bare_app();
        app.apply_catalog_fetch_failed("123@s.whatsapp.net".into(), "boom".into());
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.failed.as_deref(), Some("boom"));
        assert_eq!(
            state.fetch_plan(),
            (true, true),
            "the failed first page is refetched, and collections that never landed are asked for"
        );
        app.apply_catalog_fetched("123@s.whatsapp.net".into(), Vec::new(), None);
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(
            state.fetch_plan(),
            (false, true),
            "a landed page ends the catalog retry; collections still never landed"
        );
        app.apply_collections_fetched("123@s.whatsapp.net".into(), Vec::new());
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.fetch_plan(), (false, false), "landed collections end that retry too");
    }

    /// the collections leg of the plan: a
    /// collections failure that never landed is retried
    /// on reopen too. The catalog page is landed first,
    /// so the plan's catalog leg is settled and only the
    /// collections leg speaks.
    #[test]
    fn a_failed_collections_fetch_is_retried_when_the_catalog_is_reopened() {
        let mut app = bare_app();
        app.apply_catalog_fetched("123@s.whatsapp.net".into(), Vec::new(), None);
        app.apply_collections_fetch_failed("123@s.whatsapp.net".into(), "boom".into());
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.fetch_plan(), (false, true), "the unlanded collections refetch");
    }

    /// a first page whose fetch died with its session
    /// is asked for again on reopen: the boundary
    /// released its loading flag and recorded no
    /// failure, so an entry whose first page never
    /// landed reads exactly like a landed empty
    /// catalog, and no opener ever refetches it. On
    /// the tree without the landed mark this state's
    /// plan is (false, false) after the release and
    /// the catalog is stranded empty.
    #[test]
    fn a_first_page_that_never_landed_is_refetched_when_the_catalog_is_reopened() {
        let mut app = bare_app();
        // The collections answer lands first (it
        // creates the entry), then the first page's
        // fetch is in flight in the same entry.
        app.apply_collections_fetched("123@s.whatsapp.net".into(), Vec::new());
        app.panels
            .business
            .catalogs
            .get_mut("123@s.whatsapp.net")
            .expect("the collections answer created the entry")
            .loading = true;
        // While the fetch is in flight a reopen asks
        // for nothing (preserved behavior).
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.fetch_plan(), (false, false), "an in-flight first page is not re-asked");
        // The session ends: the boundary releases the
        // loading flag, and no answer ever lands.
        app.release_in_flight_state();
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert!(!state.loading, "control: the boundary released the loading flag");
        assert_eq!(
            state.fetch_plan(),
            (true, false),
            "the never-landed first page is asked for again; the landed collections are not"
        );
        // And a landed empty catalog is not re-asked:
        // the landed mark is what tells the two apart.
        app.apply_catalog_fetched("123@s.whatsapp.net".into(), Vec::new(), None);
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert_eq!(state.fetch_plan(), (false, false), "a landed empty catalog rests");
    }

    /// a first page of only hidden products
    /// lands empty with a surviving cursor; the state must
    /// still offer the next page, whose only route is the
    /// load-more row the catalog body paints from this
    /// predicate.
    #[test]
    fn a_first_catalog_page_of_only_hidden_products_still_offers_the_next_page() {
        let mut app = bare_app();
        app.apply_collections_fetched("123@s.whatsapp.net".into(), Vec::new());
        let hidden = backend::LiveProduct {
            id: "p1".into(),
            name: Some("Secret".into()),
            description: None,
            price_amount_1000: None,
            sale_amount_1000: None,
            price_currency: None,
            availability: None,
            hidden: true,
            image_url: None,
        };
        app.apply_catalog_fetched("123@s.whatsapp.net".into(), vec![hidden], Some("page-2".into()));
        let state = &app.panels.business.catalogs["123@s.whatsapp.net"];
        assert!(state.products.is_empty(), "hidden products are dropped");
        assert_eq!(state.after.as_deref(), Some("page-2"), "the cursor survives");
        assert!(state.offers_next_page(), "the next page stays reachable");
        assert_eq!(state.fetch_plan(), (false, false), "and a reopen refetches nothing");
    }

    /// the quick-reply editor follows the same
    /// double-save rule.
    #[test]
    fn label_echo_settles_the_pending_save() {
        let mut app = bare_app();
        app.panels.business.pending_label_saves.insert("l1".into(), None);
        app.apply_label_edited("l1".into(), Some("Urgent".into()), Some(5), None, false);
        assert_eq!(app.panels.business.labels.len(), 1);
        assert_eq!(app.panels.business.labels[0].color, 5);
        assert!(app.panels.business.pending_label_saves.is_empty());
    }

    #[test]
    fn money_formats_grouped_with_optional_fraction() {
        assert_eq!(format_money(205_000_000, "IDR"), "IDR 205,000");
        assert_eq!(format_money(1_990, "USD"), "USD 1.99");
        assert_eq!(format_money(1_995, "USD"), "USD 1.995");
        assert_eq!(format_money(0, ""), "0");
    }

    #[test]
    fn quick_reply_matches_by_shortcut_prefix_and_keyword() {
        let replies = vec![
            backend::LiveQuickReply {
                id: "1".into(),
                shortcut: "hours".into(),
                message: "We open 8 to 21.".into(),
                keywords: vec!["open".into()],
                count: 4,
            },
            backend::LiveQuickReply {
                id: "2".into(),
                shortcut: "ship".into(),
                message: "Ships today.".into(),
                keywords: vec!["shipping".into(), "delivery".into()],
                count: 9,
            },
        ];
        assert_eq!(quick_reply_matches(&replies, "hours").len(), 0);
        assert_eq!(quick_reply_matches(&replies, "/h").len(), 1);
        assert_eq!(quick_reply_matches(&replies, "/deliv").len(), 1);
        assert_eq!(quick_reply_matches(&replies, "/").len(), 2);
        // Most-used first on the empty token.
        assert_eq!(quick_reply_matches(&replies, "/")[0].shortcut, "ship");
        // A space ends the token: the popup steps aside.
        assert!(quick_reply_matches(&replies, "/h there").is_empty());
    }

    #[test]
    fn quick_reply_fragment_rules() {
        // At the start of the draft.
        assert_eq!(quick_reply_fragment("/h"), Some((0, "h")));
        assert_eq!(quick_reply_fragment("/"), Some((0, "")));
        // After whitespace, mid-draft: the fragment is the
        // token after that slash, not the whole draft.
        assert_eq!(quick_reply_fragment("see you /h"), Some((8, "h")));
        assert_eq!(quick_reply_fragment("one\n/two"), Some((4, "two")));
        // A slash inside a word is plain text.
        assert_eq!(quick_reply_fragment("and/or"), None);
        assert_eq!(quick_reply_fragment("a/b c/d"), None);
        // Whitespace after the slash ends the fragment.
        assert_eq!(quick_reply_fragment("/h there"), None);
        assert_eq!(quick_reply_fragment("ok /h "), None);
        // No slash at all.
        assert_eq!(quick_reply_fragment("hours"), None);
        assert_eq!(quick_reply_fragment(""), None);
    }

    #[test]
    fn quick_reply_matches_mid_draft_fragments() {
        let replies = vec![
            backend::LiveQuickReply {
                id: "1".into(),
                shortcut: "hours".into(),
                message: "We open 8 to 21.".into(),
                keywords: vec!["open".into()],
                count: 4,
            },
            backend::LiveQuickReply {
                id: "2".into(),
                shortcut: "ship".into(),
                message: "Ships today.".into(),
                keywords: vec!["shipping".into(), "delivery".into()],
                count: 9,
            },
        ];
        // The fragment after whitespace filters exactly like
        // the same fragment at the start of the draft.
        assert_eq!(quick_reply_matches(&replies, "hi /h").len(), 1);
        assert_eq!(quick_reply_matches(&replies, "hi /deliv")[0].shortcut, "ship");
        assert_eq!(quick_reply_matches(&replies, "hi /").len(), 2);
        // Keyword matching applies to the fragment, and a
        // fragment that matches nothing yields no chooser.
        assert_eq!(quick_reply_matches(&replies, "hi /open")[0].shortcut, "hours");
        assert!(quick_reply_matches(&replies, "hi /zzz").is_empty());
        assert!(quick_reply_matches(&replies, "and/or").is_empty());
    }

    #[test]
    fn palette_wraps_out_of_range_indices() {
        assert_eq!(label_color(0), label_color(20));
        assert_eq!(label_color(-1), label_color(19));
        assert_ne!(label_color(1), label_color(2));
    }
}
