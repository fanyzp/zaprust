//! Chat actions taken from menus and panels: favorites,
//! clear and delete, mute durations, contact cards, channel
//! paging and the new-chat lookup.

use super::*;

pub(crate) mod username_lookup;

/// A picker row's second line, from a cached About: its
/// line breaks become spaces, the rest of the text
/// preserved. The row's snippet slot is single-line, so
/// a multiline About would paint outside its row; the
/// cache itself keeps the full text for the profile dock.
fn picker_about_line(about: &str) -> String {
    about.lines().collect::<Vec<_>>().join(" ").trim().to_owned()
}

impl crate::state::App {
    /// Applies a favorite toggle for one chat: the mirror flips at once, in live mode the flag is written through to the
    /// archive so it survives restarts, and the change goes out through the backend as a chat action: favorites are an
    /// account property carried by one app-state record holding the complete list, which the backend rewrites with this
    /// chat added or removed (refusing, as a ChatActionFailed, when this session has not received the account's
    /// favorites sync yet, so a rewrite can never drop favorites set on other devices). The confirming report is the
    /// FavoritesSync the rewrite echoes back as; a ChatActionFailed restores the flag from the pending
    /// snapshot. In demo mode there is no session and no archive: the toggle is the in-memory fixture flip only,
    /// like every other demo interaction.
    pub(crate) fn apply_favorite(&mut self, chat_id: u64, favorite: bool) {
        if !super::favorites::begin_favorite_toggle(self, chat_id, favorite) {
            return;
        }
        // The favorite flag is the Favorites filter's input,
        // so a toggle that flips the list row is a roster
        // change.
        let mut flipped = false;
        if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            flipped = c.favorite != favorite;
            c.favorite = favorite;
        }
        if flipped {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        if let Some(c) = self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id) {
            c.favorite = favorite;
        }
        if let Some(session) = &self.session.live {
            if self.session.event_batch.active {
                // Same rule as apply_favorites_sync: the chat
                // row may still be queued in this batch, and
                // set_chat_favorite UPDATEs the row, so writing
                // now would land nowhere. Queue the write; the
                // batch flush applies it after the chat upserts.
                if let Some(jid) = session.jids.get(&chat_id) {
                    self.session.event_batch.favorite_writes.push((jid.clone(), favorite));
                }
            } else if let (Some(store), Some(jid)) = (&session.store, session.jids.get(&chat_id)) {
                let _ = store.set_chat_favorite(jid, favorite);
            }
        }
    }

    /// Applies the archive's recorded favorite flags to the chat mirror. The chat conversion cannot carry them (the
    /// synced chat row has no favorite field), so a live session overlays them from the archive's own record when it loads
    /// the chat list; every chat the archive does not flag is set unfavorited, so the mirror never inherits a flag from
    /// anywhere else (least of all from demo fixtures).
    pub(crate) fn apply_stored_favorites(&mut self) {
        let favorites: std::collections::HashSet<u64> = self
            .session
            .live
            .as_ref()
            .and_then(|session| session.store.as_ref())
            .and_then(|store| store.chat_favorites().ok())
            .map(|jids| jids.iter().map(|j| jid_id(j)).collect())
            .unwrap_or_default();
        // Any row whose flag actually flips is a roster
        // change: the Favorites filter reads it.
        let mut flipped = false;
        for chat in &mut self.chatlist.chats {
            let favorite = favorites.contains(&chat.id);
            flipped = flipped || chat.favorite != favorite;
            chat.favorite = favorite;
        }
        if flipped {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        if let Some(c) = self.conversation.detached_chat.as_mut() {
            c.favorite = favorites.contains(&c.id);
        }
    }

    /// Adopts the phone's synced favorite set: the list the
    /// backend reports is complete, so every chat not in it is
    /// unfavorited. The mirror and the archive are both updated
    /// (the archive through the same per-chat accessor the local
    /// toggle uses).
    pub(crate) fn apply_favorites_sync(&mut self, chat_jids: &[String]) {
        // The sync adopts the complete set, so any
        // favorite action of mine still unsettled is
        // settled by it, whichever device sent it.
        self.conversation.pending_favorites.clear();
        let favorites: std::collections::HashSet<u64> =
            chat_jids.iter().map(|j| jid_id(j)).collect();
        // Any row whose flag actually flips is a roster
        // change: the Favorites filter reads it.
        let mut flipped = false;
        for chat in &mut self.chatlist.chats {
            let favorite = favorites.contains(&chat.id);
            flipped = flipped || chat.favorite != favorite;
            chat.favorite = favorite;
        }
        if flipped {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        if let Some(c) = self.conversation.detached_chat.as_mut() {
            c.favorite = favorites.contains(&c.id);
        }
        if let Some(session) = &self.session.live {
            let writes: Vec<(String, bool)> = session
                .jids
                .iter()
                .map(|(id, jid)| (jid.clone(), favorites.contains(id)))
                .collect();
            if self.session.event_batch.active {
                // The chat rows these flags belong to may still
                // be queued in this very batch (a first link
                // delivers the roster and the favorites together):
                // set_chat_favorite UPDATEs the row, so writing
                // now would land nowhere. The batch flush applies
                // the flags after the chat upserts.
                self.session.event_batch.favorite_writes.extend(writes);
            } else if let Some(store) = &session.store {
                for (jid, favorite) in &writes {
                    let _ = store.set_chat_favorite(jid, *favorite);
                }
            }
        }
    }

    /// Inserts the placeholder for a message the wire could not
    /// decrypt (its failure mode said to show one), but only
    /// when the message is genuinely absent: a stored or
    /// in-memory copy always wins, and a later successful
    /// decryption upserts the real message over the placeholder
    /// through the normal path.
    pub(crate) fn apply_message_unavailable(
        &mut self,
        chat_jid: &str,
        proto_id: &str,
        sender_jid: Option<String>,
        from_me: bool,
        timestamp: i64,
    ) {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, proto_id);
        if let Some(session) = &self.session.live {
            if session
                .messages
                .get(&chat_id)
                .is_some_and(|rows| rows.iter().any(|(_, m)| m.id == mid))
            {
                return;
            }
            if let Some(store) = &session.store {
                if store.has_message(chat_jid, proto_id).unwrap_or(false) {
                    return;
                }
            }
        } else {
            return;
        }
        let sender_name = sender_jid.as_deref().and_then(|jid| {
            self.session.live.as_ref().and_then(|s| s.names_resolve(jid).map(str::to_owned))
        });
        // The placeholder is its own kind, never a fake text
        // message: it carries no body, so nothing downstream
        // can quote, copy, search, or preview it as content.
        // Every surface that shows it derives the standard
        // sentence from the kind.
        let mut placeholder = backend::LiveMessage::text(
            proto_id.to_owned(),
            chat_jid.to_owned(),
            sender_name,
            String::new(),
            timestamp,
            from_me,
        );
        placeholder.kind = backend::LiveMessageKind::Unavailable;
        self.apply_message_upsert(&placeholder);
    }

    /// Applies a chat lock or unlock: locally at once (the
    /// chat leaves or re-enters the ordinary lists
    /// immediately), and through the backend in live mode,
    /// where the lock state syncs to the account like archive
    /// and pin do. The confirming report is LockChanged; a
    /// ChatActionFailed for the action restores the flag from
    /// the pending snapshot (design standard section 27).
    pub(crate) fn apply_lock_chat(&mut self, chat_id: u64, locked: bool) {
        let in_chats = self.chatlist.chats.iter().any(|c| c.id == chat_id);
        let was_locked = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .or_else(|| self.conversation.detached_chat.as_ref().filter(|c| c.id == chat_id))
            .map_or(locked, |c| c.locked);
        if locked == was_locked {
            return;
        }
        // Dispatch first: the flip below and its
        // archive write-through are durable, while the
        // failure event that would roll them back can only
        // answer a command that left.
        if in_chats && self.session.live.is_some() {
            if let Some(jid) = self.live_jid(chat_id) {
                use backend::{BackendCommand, ChatAction};
                if !self.send_backend_outcome(BackendCommand::ChatAction {
                    chat_jid: jid,
                    action: if locked { ChatAction::Lock } else { ChatAction::Unlock },
                }) {
                    return;
                }
            }
        }
        if self.session.live.is_some() {
            self.conversation.pending_lock_actions.entry(chat_id).or_insert(was_locked);
        }
        if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            c.locked = locked;
        } else if let Some(c) = self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id)
        {
            c.locked = locked;
        }
        // The locked flag is a filter input: the optimistic
        // flip (the early return above guarantees it is one)
        // is a roster change.
        if in_chats {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        // Write the new state through to the archive, the same
        // write the confirmed path performs (a no-op without a
        // live session, like the sibling actions).
        if in_chats {
            self.persist_chat_row(chat_id);
        }
    }

    /// The lock entry point the menus call. Locking with no
    /// code set first runs the create-code prompt: the folder
    /// the chat is about to join is gated by that code, and an
    /// ungated folder never exists. Unlocking never asks for
    /// the code: the menu is only reachable where the chat is
    /// already visible.
    pub(crate) fn request_lock_chat(&mut self, chat_id: u64, locked: bool) {
        if locked && self.session.lock_code.is_none() {
            self.open_code_prompt(crate::state::CodePrompt::CreateThenLock(chat_id));
            return;
        }
        self.apply_lock_chat(chat_id, locked);
    }

    /// Opens the code prompt fresh: empty fields, no stale
    /// error.
    pub(crate) fn open_code_prompt(&mut self, prompt: crate::state::CodePrompt) {
        self.session.code_prompt = Some(prompt);
        self.session.code_entry.clear();
        self.session.code_entry_repeat.clear();
        self.session.code_error = None;
    }

    /// Closes the code prompt and wipes the typed code.
    pub(crate) fn close_code_prompt(&mut self) {
        self.session.code_prompt = None;
        self.session.code_entry.clear();
        self.session.code_entry_repeat.clear();
        self.session.code_error = None;
    }

    /// Enters the locked-chats folder: the screen opens
    /// either way, but its body stays behind the gate until
    /// the code passes, so this raises the prompt (the entry
    /// form, or the create form when no code exists yet).
    pub(crate) fn request_locked_folder(&mut self) {
        self.shell.screen = crate::state::Screen::Locked;
        self.chatlist.filter = core::filter::ChatFilter::Locked;
        if !self.session.folder_unlocked {
            self.open_code_prompt(if self.session.lock_code.is_some() {
                crate::state::CodePrompt::OpenFolder
            } else {
                crate::state::CodePrompt::CreateThenFolder
            });
        }
    }

    /// Submits the open code prompt: verifies the entered
    /// code, or creates the code from the create form, then
    /// performs the action the prompt was opened for. A
    /// failed submit keeps the prompt open with its inline
    /// error.
    pub(crate) fn submit_code_prompt(&mut self) {
        let Some(prompt) = self.session.code_prompt.clone() else {
            return;
        };
        match prompt {
            crate::state::CodePrompt::OpenFolder => {
                if self
                    .session
                    .lock_code
                    .as_ref()
                    .is_some_and(|c| c.verify(&self.session.code_entry))
                {
                    self.session.folder_unlocked = true;
                    self.close_code_prompt();
                } else {
                    self.session.code_error = Some(crate::state::CodeError::Wrong);
                }
            }
            crate::state::CodePrompt::CreateThenFolder
            | crate::state::CodePrompt::CreateThenLock(_) => {
                if self.session.code_entry.chars().count() < core::lockcode::MIN_CODE_LEN {
                    self.session.code_error = Some(crate::state::CodeError::TooShort);
                    return;
                }
                if self.session.code_entry != self.session.code_entry_repeat {
                    self.session.code_error = Some(crate::state::CodeError::Mismatch);
                    return;
                }
                self.session.lock_code =
                    Some(core::lockcode::LockCode::new(&self.session.code_entry));
                let _ = self.persist_settings();
                match prompt {
                    crate::state::CodePrompt::CreateThenFolder => {
                        self.session.folder_unlocked = true;
                    }
                    crate::state::CodePrompt::CreateThenLock(chat_id) => {
                        self.apply_lock_chat(chat_id, true);
                    }
                    crate::state::CodePrompt::OpenFolder => {}
                }
                self.close_code_prompt();
            }
        }
    }

    /// Applies archive/pin/mute state to one chat: locally at once,
    /// and through the backend in live mode (the archive store is
    /// written by the same path, so the state survives restarts).
    pub(crate) fn apply_chat_action(
        &mut self,
        chat_id: u64,
        archived: bool,
        pinned: bool,
        muted: bool,
    ) {
        let in_chats = self.chatlist.chats.iter().any(|c| c.id == chat_id);
        let (was_archived, was_pinned, was_muted, was_mute_until) = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .or_else(|| self.conversation.detached_chat.as_ref().filter(|c| c.id == chat_id))
            .map_or((archived, pinned, muted, 0), |c| {
                (c.archived, c.pinned, c.muted, c.mute_until)
            });
        // Dispatch first: the flips below and
        // their archive write-through are durable, while the
        // failure events that would roll them back can only
        // answer commands that left. Every changed action
        // must leave before any of them applies.
        // The backend dispatch below only runs for a chat
        // found in the list: in live mode the detached slot
        // is always None, and the guard makes that explicit.
        if in_chats && self.session.live.is_some() {
            if let Some(jid) = self.live_jid(chat_id) {
                use backend::{BackendCommand, ChatAction};
                let mut actions = Vec::new();
                if archived != was_archived {
                    actions.push(if archived {
                        ChatAction::Archive
                    } else {
                        ChatAction::Unarchive
                    });
                }
                if pinned != was_pinned {
                    actions.push(if pinned { ChatAction::Pin } else { ChatAction::Unpin });
                }
                if muted != was_muted {
                    actions.push(if muted { ChatAction::Mute } else { ChatAction::Unmute });
                }
                for action in actions {
                    if !self.send_backend_outcome(BackendCommand::ChatAction {
                        chat_jid: jid.clone(),
                        action,
                    }) {
                        return;
                    }
                }
            }
        }
        // Snapshot the pre-action state per field group, so a
        // ChatActionFailed can restore exactly the fields its
        // action owns. First change wins: a second action on the
        // same group while the first is unsettled rolls back to
        // the state before both, the last server-known state.
        if self.session.live.is_some() {
            let snap =
                (was_archived, was_pinned, was_muted, i64::try_from(was_mute_until).unwrap_or(0));
            if archived != was_archived {
                self.conversation.pending_chat_actions.entry((chat_id, "archive")).or_insert(snap);
            }
            if pinned != was_pinned {
                self.conversation.pending_chat_actions.entry((chat_id, "pin")).or_insert(snap);
            }
            if muted != was_muted {
                self.conversation.pending_chat_actions.entry((chat_id, "mute")).or_insert(snap);
            }
        }
        if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            c.archived = archived;
            c.pinned = pinned;
            c.muted = muted;
            // This path only ever sets an indefinite mute or an
            // unmute; a timed mute goes through apply_mute_for.
            // Either way any previous timed end is spent.
            c.mute_until = 0;
        } else if let Some(c) = self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id)
        {
            // The detached announcement chat lives outside the
            // chat list, so the header menu actions fall back to
            // it instead of silently doing nothing.
            c.archived = archived;
            c.pinned = pinned;
            c.muted = muted;
            c.mute_until = 0;
        }
        // The archive and pin flags are filter inputs: an
        // optimistic flip of either is a roster change,
        // or the filtered views would keep serving
        // the pre-action membership until some unrelated event
        // invalidated them.
        if in_chats && (archived != was_archived || pinned != was_pinned) {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        // Write the new list state through to the archive. Only
        // a chat found in the list reaches this write-through;
        // the detached fallback above is a local-only mutation.
        let snapshot = if in_chats {
            self.session.live.as_ref().and_then(|session| {
                let jid = session.jids.get(&chat_id)?.clone();
                let ts = session.times.get(&chat_id).copied().unwrap_or(0);
                let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id)?.clone();
                Some((chat, jid, ts))
            })
        } else {
            None
        };
        if let (Some((chat, jid, ts)), Some(session)) = (snapshot, &self.session.live) {
            if let Some(store) = &session.store {
                let _ = store.upsert_chat(&self.chat_row_to_live(&chat, &jid, ts));
            }
        }
    }

    /// Marks a chat as unread (design standard section 24):
    /// the badge appears at once and persists through the
    /// archive, and the wire state follows through the chat
    /// actions facade (the read-state action with read =
    /// false), never through the receipt path, which would
    /// tell the sender their messages were read. Demo mode
    /// applies the same local change with no command behind it.
    pub(crate) fn mark_chat_unread(&mut self, chat_id: u64) {
        let current = self.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(0, |c| c.unread);
        // Dispatch first: the badge below
        // persists through the archive, while the failure
        // event that would roll it back can only answer a
        // command that left.
        if self.session.live.is_some() {
            if let Some(jid) = self.live_jid(chat_id) {
                if !self.send_backend_outcome(BackendCommand::MarkChatUnread { chat_jid: jid }) {
                    return;
                }
            }
        }
        if self.session.live.is_some() {
            self.conversation.pending_unread.entry(chat_id).or_insert(current);
        }
        self.apply_chat_read_changed(chat_id, false, current);
    }

    /// Clears a chat's messages (design standard section 24),
    /// after the confirmation modal. In live mode the command
    /// goes first and NOTHING is deleted locally yet: the local
    /// apply is the confirming ChatCleared report's, through
    /// the same adoption an inbound clear takes, and a
    /// ClearChatFailed leaves every message in place. A clear
    /// whose local half ran before its outcome existed could
    /// destroy the archive copy of messages the server still
    /// holds; that trade is never made. `keep_starred` is the
    /// modal's checkbox choice, honored on both sides.
    pub(crate) fn clear_chat(&mut self, chat_id: u64, keep_starred: bool) {
        if let Some(jid) = self.live_jid(chat_id) {
            // Dispatch first: the pending clear and
            // the Busy notice arm only on success.
            if !self.send_backend_outcome(BackendCommand::ClearChat { chat_jid: jid, keep_starred })
            {
                return;
            }
            self.conversation.pending_clears.insert(chat_id, keep_starred);
            self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.clearing_chat")));
        } else if !self.session.live_mode {
            // Demo mode: the chat's messages live in the model
            // itself; the same keep-starred rule applies.
            if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.retain(|m| keep_starred && m.starred);
                chat.preview = String::new();
            }
            if self.chatlist.selected_chat == chat_id {
                self.conversation.conversation.retain(|m| keep_starred && m.starred);
            }
        }
    }

    /// Deletes a chat (design standard section 24), after the
    /// confirmation modal. Live mode follows the same rule as
    /// clear: the command goes first, the local removal is the
    /// confirming ChatDeleted report's, and a DeleteChatFailed
    /// leaves the chat fully in place.
    pub(crate) fn delete_chat(&mut self, chat_id: u64) {
        if let Some(jid) = self.live_jid(chat_id) {
            // Dispatch first: the pending delete and
            // the Busy notice arm only on success.
            if !self.send_backend_outcome(BackendCommand::DeleteChat { chat_jid: jid }) {
                return;
            }
            self.conversation.pending_chat_deletes.insert(chat_id);
            self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.deleting_chat")));
        } else if self.session.live_mode {
            // A live session whose address book does not know
            // this chat: nothing to delete against, and no
            // silent pretend-delete.
        } else {
            // Demo mode: the chat exists only locally.
            self.chatlist.chats.retain(|c| c.id != chat_id);
            if self.chatlist.selected_chat == chat_id {
                self.chatlist.selected_chat = 0;
            }
        }
    }

    /// Applies one of the mute duration choices (design
    /// standard section 24): 8 hours, 1 week, or always. The
    /// mirror updates at once with the end the wire will carry;
    /// the per-second tick lifts a timed mute when its end
    /// passes, and the archive row persists both fields. No UI
    /// caller today (see [`MuteChoice`]): the mute tests drive
    /// it, and the info-panel work owns its future entry point.
    #[allow(dead_code)]
    pub(crate) fn apply_mute_for(&mut self, chat_id: u64, choice: MuteChoice) {
        let now = unix_now_secs();
        let (until, action) = match choice {
            MuteChoice::Hours8 => {
                let until = now + 8 * 3_600;
                (
                    until,
                    ChatAction::MuteUntil(i64::try_from(until).unwrap_or(0).saturating_mul(1000)),
                )
            }
            MuteChoice::Week => {
                let until = now + 7 * 86_400;
                (
                    until,
                    ChatAction::MuteUntil(i64::try_from(until).unwrap_or(0).saturating_mul(1000)),
                )
            }
            MuteChoice::Always => (0, ChatAction::Mute),
        };
        // Dispatch first: the mirror move below
        // persists through the archive, while the failure
        // event that would roll it back can only answer a
        // command that left.
        if self.session.live.is_some() {
            if let Some(jid) = self.live_jid(chat_id) {
                if !self.send_backend_outcome(BackendCommand::ChatAction { chat_jid: jid, action })
                {
                    return;
                }
            }
        }
        // The mute snapshot a ChatActionFailed restores,
        // taken before the mirror moves (see apply_chat_action).
        if self.session.live.is_some() {
            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == chat_id) {
                let snap =
                    (c.archived, c.pinned, c.muted, i64::try_from(c.mute_until).unwrap_or(0));
                self.conversation.pending_chat_actions.entry((chat_id, "mute")).or_insert(snap);
            }
        }
        if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            c.muted = true;
            c.mute_until = until;
        }
        if let Some(c) = self.conversation.detached_chat.as_mut().filter(|c| c.id == chat_id) {
            c.muted = true;
            c.mute_until = until;
        }
        self.persist_chat_row(chat_id);
    }

    /// Sends a contact card into a chat (design standard
    /// section 24). Live mode goes through the backend's
    /// generic send under a protocol ID minted here, with
    /// the local echo every other live send files: the
    /// backend's upsert for the same message replaces the
    /// echo when it arrives. An unminted send would leave
    /// its confirmation nothing to bind to, and the
    /// confirmation fallback would bind another send's
    /// pending echo instead. Demo mode appends the card
    /// locally, the way the demo's other sends land.
    pub(crate) fn send_contact_card(&mut self, chat_id: u64, name: &str, phone: &str) {
        if self.session.live.is_some() {
            if let Some(jid) = self.live_jid(chat_id) {
                let ephemeral_secs = self
                    .chatlist
                    .chats
                    .iter()
                    .find(|c| c.id == chat_id)
                    .map_or(0, |c| c.ephemeral_secs);
                let proto_id = backend::mint_message_id();
                let dispatched = self.send_backend_outcome(BackendCommand::SendContact {
                    chat_jid: jid.clone(),
                    send_id: Some(proto_id.clone()),
                    name: name.to_owned(),
                    phone: phone.to_owned(),
                    ephemeral_secs,
                });
                self.echo_live_media(
                    chat_id,
                    MessageKind::Contact { name: name.to_owned(), phone: phone.to_owned() },
                    name,
                    &proto_id,
                );
                if !dispatched {
                    self.fail_chat_sending_echo(&jid, &proto_id);
                }
                if dispatched {
                    // Busy while the send is in flight;
                    // on a dispatch failure the error notice
                    // send_backend_outcome set must stand: no
                    // event can arrive to clear a Busy for a
                    // command that never left.
                    self.shell.notice =
                        Some(Notice::busy(crate::i18n::t("notice.sending_contact")));
                }
            }
        } else if !self.session.live_mode {
            // Demo mode: append the card locally, the shape the
            // demo's other sends take (the location send in
            // attach.rs is the model).
            self.conversation.sent_counter += 1;
            let (stamp, expires_at) = self.demo_send_stamp();
            let msg = Message {
                kind: MessageKind::Contact { name: name.to_owned(), phone: phone.to_owned() },
                expires_at,
                ..Message::mine(900 + self.conversation.sent_counter, name.to_owned(), stamp)
            };
            if self.chatlist.selected_chat == chat_id {
                self.conversation.conversation.push(msg.clone());
            }
            if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(msg);
                chat.sync_preview_from_last();
            }
        }
    }

    /// The live JID for a chat id, when known.
    pub(crate) fn live_jid(&self, chat_id: u64) -> Option<String> {
        self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned())
    }

    /// Asks the phone for the page of history older than the
    /// oldest message on hand for one chat (design standard
    /// section 22). The anchor is the oldest archived message:
    /// its protocol identity, direction and timestamp are what
    /// the phone pages from. Firing marks the chat Fetching
    /// (the stream's loading row keys off it) and disarms the
    /// scroll trigger; the outcome events move the state from
    /// there. A chat that cannot be anchored (nothing archived
    /// yet) is left idle and disarmed, never marked fetching
    /// for a request that was not sent.
    /// Asks the backend for one page of a channel's history
    /// (the newest page when `before` is None, else the page
    /// older than that server ID), under the channel_history
    /// latch: a page already in flight is never duplicated,
    /// and an exhausted channel is never re-asked.
    pub(crate) fn fetch_channel_page(&mut self, jid: &str, before: Option<u64>) {
        let chat_id = jid_id(jid);
        let idle = self.session.live.as_ref().is_some_and(|session| {
            !matches!(
                session.channel_history.get(&chat_id),
                Some(HistoryFetch::Fetching) | Some(HistoryFetch::Exhausted)
            )
        });
        if !idle {
            return;
        }
        if self.send_backend_outcome(BackendCommand::FetchChannelHistory {
            jid: jid.to_owned(),
            count: 30,
            before,
        }) {
            if let Some(session) = &mut self.session.live {
                session.channel_history.insert(chat_id, HistoryFetch::Fetching);
            }
        }
    }

    /// Opens a channel's backend record: live updates are
    /// armed (the backend dedupes repeat watches) and, while
    /// the channel's history state is idle, its newest page
    /// is fetched, because the roster only carries the latest
    /// post. Called from chat selection for channel chats.
    pub(crate) fn open_channel(&mut self, chat_id: u64) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        // The role drives the composer; if this channel's
        // metadata has not landed yet, ask for the list that
        // carries it.
        let meta_missing =
            self.session.live.as_ref().is_some_and(|s| !s.channel_meta.contains_key(&jid));
        if meta_missing && self.send_backend_outcome(BackendCommand::FetchChannels) {
            if let Some(session) = &mut self.session.live {
                session.channels_list_requested = true;
            }
        }
        // The list-grade metadata is not the per-channel
        // answer: its follower count can land
        // as zero and would be displayed as fact forever,
        // because nothing ever refreshed it. Opening a channel
        // therefore also asks for the per-channel metadata,
        // once per session per channel; the ChannelInfoFetched
        // apply path writes it into channel_meta, so the
        // header upgrades to the fetched count.
        let info_unrequested =
            self.session.live.as_ref().is_some_and(|s| !s.channel_info_requested.contains(&jid));
        if info_unrequested
            && self.send_backend_outcome(BackendCommand::FetchChannelInfo { jid: jid.clone() })
        {
            if let Some(session) = &mut self.session.live {
                session.channel_info_requested.insert(jid.clone());
            }
        }
        self.send_backend(BackendCommand::WatchChannel { jid: jid.clone() });
        let idle =
            self.session.live.as_ref().is_some_and(|s| !s.channel_history.contains_key(&chat_id));
        if idle {
            self.fetch_channel_page(&jid, None);
        }
    }

    /// The stream's scroll-to-top trigger for a channel: the
    /// page older than the oldest server ID on hand. Channels
    /// page on server IDs, not protocol anchors, so this is
    /// separate from the chat history path.
    pub(crate) fn request_older_channel_page(&mut self, chat_id: u64) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let before = self.session.live.as_ref().and_then(|s| {
            s.server_ids.keys().filter(|(cid, _)| *cid == chat_id).map(|(_, sid)| *sid).min()
        });
        self.fetch_channel_page(&jid, before);
    }

    /// Applies one channel live-update counter payload: the
    /// update is resolved by (chat, server ID), its reaction
    /// counts are replaced, and its poll tallies are matched
    /// back to option names by their protocol hash. Counters
    /// for an update this session has not loaded change
    /// nothing; the next history fetch carries the same
    /// numbers from the server's record.
    pub(crate) fn apply_channel_counters(&mut self, counters: &backend::LiveChannelCounters) {
        use sha2::Digest as _;
        let chat_id = jid_id(&counters.jid);
        let Some(mid) = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.server_ids.get(&(chat_id, counters.server_id)).copied())
        else {
            return;
        };
        let mut changed = false;
        if let Some(session) = &mut self.session.live {
            if let Some(msgs) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = msgs.iter_mut().find(|(_, m)| m.id == mid) {
                    msg.reactions = counters.reactions.clone();
                    if let core::model::MessageKind::Poll { options, .. } = &mut msg.kind {
                        for (hash, count) in &counters.poll_votes {
                            for (name, votes) in options.iter_mut() {
                                if sha2::Sha256::digest(name.as_bytes()).as_slice()
                                    == hash.as_slice()
                                {
                                    *votes = *count;
                                }
                            }
                        }
                    }
                    changed = true;
                }
            }
        }
        if changed && self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Sets my selection on a channel poll message in the
    /// session store and, when it is the open conversation,
    /// the visible copy: the rollback half of the channel
    /// vote pair. Tallies move by the difference between the
    /// current selection and the one being restored, the
    /// same arithmetic a fresh vote applies.
    pub(crate) fn set_poll_my_votes(&mut self, chat_id: u64, msg_id: u64, votes: &[usize]) {
        fn apply(msg: &mut Message, votes: &[usize]) {
            if let MessageKind::Poll { options, my_votes, .. } = &mut msg.kind {
                for (idx, (_, count)) in options.iter_mut().enumerate() {
                    let was = my_votes.contains(&idx);
                    let now = votes.contains(&idx);
                    if now && !was {
                        *count = count.saturating_add(1);
                    } else if was && !now {
                        *count = count.saturating_sub(1);
                    }
                }
                *my_votes = votes.to_vec();
            }
        }
        if let Some(session) = &mut self.session.live {
            if let Some(msgs) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = msgs.iter_mut().find(|(_, m)| m.id == msg_id) {
                    apply(msg, votes);
                }
            }
        }
        if self.chatlist.selected_chat == chat_id {
            if let Some(msg) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
                apply(msg, votes);
            }
        }
    }

    /// Pages one older slice of a chat's history from the
    /// archive store into the mirror: the retained
    /// window grows at the front by up to [`MIRROR_PAGE`] rows
    /// strictly older than the oldest row currently mirrored.
    /// Returns how many rows were prepended. The chat joins
    /// `paged_chats`, so the retention trim leaves its extended
    /// window alone for the rest of the session, and a short
    /// or empty page latches `paged_to_start`, so later
    /// scroll-to-top triggers go straight to the phone fetch
    /// instead of re-reading a page that cannot exist.
    ///
    /// The paged rows get the archive seed's full treatment
    /// (`seed_archived_message`: protocol IDs, media
    /// references, ballots, poll and event secret
    /// re-registration), because a row the user can scroll to
    /// must be as actionable as one the startup seed filed.
    /// Rows already mirrored are filtered out by ID: the
    /// store orders by (timestamp, id) and the mirror by
    /// timestamp alone, so a same-timestamp row can straddle
    /// the boundary in both.
    pub(crate) fn load_older_from_store(&mut self, chat_id: u64) -> usize {
        let boundary = self.session.live.as_ref().and_then(|session| {
            let jid = session.jids.get(&chat_id)?.clone();
            let (oldest_ts, oldest_pid) = match session.messages.get(&chat_id) {
                Some(rows) if !rows.is_empty() => {
                    let (ts, m) = rows.first()?;
                    // A mirrored row without a protocol ID
                    // (a local system notice) cannot name the
                    // boundary: fall back to its timestamp with
                    // an ID that sorts after every real one, so
                    // the page covers its whole timestamp and
                    // the ID filter below drops the duplicates.
                    let pid = self
                        .session
                        .protocol_ids
                        .get(&m.id)
                        .cloned()
                        .unwrap_or_else(|| "\u{10ffff}".to_owned());
                    (*ts, pid)
                }
                // Nothing mirrored yet: the page is the
                // archive's newest slice, bounded by a
                // timestamp no real row reaches.
                _ => (i64::MAX, String::new()),
            };
            Some((jid, oldest_ts, oldest_pid))
        });
        let Some((jid, before_ts, before_pid)) = boundary else {
            return 0;
        };
        let page = self.session.live.as_ref().and_then(|session| {
            session.store.as_ref()?.messages_before(&jid, before_ts, &before_pid, MIRROR_PAGE).ok()
        });
        let Some(page) = page else {
            return 0;
        };
        let page_len = page.len();
        let Some(mut session) = self.session.live.take() else {
            return 0;
        };
        session.paged_chats.insert(chat_id);
        if page_len < MIRROR_PAGE {
            session.paged_to_start.insert(chat_id);
        }
        let existing: std::collections::HashSet<u64> = session
            .messages
            .get(&chat_id)
            .map(|rows| rows.iter().map(|(_, m)| m.id).collect())
            .unwrap_or_default();
        let mut poll_secrets: Vec<BackendCommand> = Vec::new();
        let mut prepended: Vec<(i64, Message)> = Vec::new();
        for (row, flags) in &page {
            let app_id = message_id(&row.chat_jid, &row.id);
            if existing.contains(&app_id) {
                continue;
            }
            self.seed_archived_message(&mut session, row, *flags, &mut poll_secrets);
            let converted = to_message_with_flags(row, *flags);
            session.seed_ephemeral(chat_id, converted.id, converted.expires_at);
            prepended.push((row.timestamp, converted));
        }
        let count = prepended.len();
        if count > 0 {
            let mut merged = prepended;
            if let Some(old) = session.messages.remove(&chat_id) {
                merged.extend(old);
            }
            // The store page is (timestamp, id) ordered and
            // the old vec is timestamp ordered; a stable sort
            // by timestamp alone merges the two honestly.
            merged.sort_by_key(|(ts, _)| *ts);
            session.messages.insert(chat_id, merged);
            session.rebuild_msg_index(chat_id);
        }
        self.session.live = Some(session);
        for cmd in poll_secrets {
            self.send_backend(cmd);
        }
        if count > 0 && self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
        count
    }

    /// Pages a chat's whole archived history into the mirror:
    /// the full-history consumers that read the conversation
    /// (export, the profile dock's counts and gallery, in-chat
    /// search) call this first, so what they present is the
    /// archive's history, not the retained window.
    /// Bounded by the store itself: the loop ends when a page
    /// comes back short, which `load_older_from_store`
    /// latches, and each iteration either prepends a full
    /// page or stops.
    pub(crate) fn page_chat_fully(&mut self, chat_id: u64) {
        loop {
            let done =
                self.session.live.as_ref().is_some_and(|s| s.paged_to_start.contains(&chat_id));
            if done || self.load_older_from_store(chat_id) == 0 {
                return;
            }
        }
    }

    pub(crate) fn request_older_page(&mut self, chat_id: u64) {
        if let Some(session) = &mut self.session.live {
            session.history_armed.remove(&chat_id);
        }
        let anchor = self.session.live.as_ref().and_then(|session| {
            let jid = session.jids.get(&chat_id)?.clone();
            let store = session.store.as_ref()?;
            let rows = store.messages(&jid).ok()?;
            rows.into_iter()
                .min_by_key(|(m, _)| m.timestamp)
                .map(|(m, _)| (jid, m.id, m.from_me, m.timestamp))
        });
        let Some((chat_jid, oldest_message_id, oldest_from_me, oldest_ts)) = anchor else {
            return;
        };
        // The Fetching latch arms only when the command
        // actually left: it clears only in the
        // fetch's event arms, which a dead channel can never
        // produce, and the stream refuses to re-ask while it
        // stands.
        if self.send_backend_outcome(BackendCommand::FetchOlderMessages {
            chat_jid,
            oldest_message_id,
            oldest_from_me,
            oldest_timestamp_ms: oldest_ts.saturating_mul(1000),
        }) {
            if let Some(session) = &mut self.session.live {
                session.history.insert(chat_id, HistoryFetch::Fetching);
            }
        }
    }

    /// Starts the new-chat dialog's lookup for the number as
    /// typed (design standard section 23). The dialog tracks
    /// the in-flight input so a late outcome for a replaced
    /// input is ignored by the event handlers.
    pub(crate) fn start_new_chat_lookup(&mut self) {
        let phone = self.panels.new_chat.phone.trim().to_owned();
        if phone.is_empty() || self.panels.new_chat.checking.is_some() {
            return;
        }
        self.panels.new_chat.not_found = None;
        self.panels.new_chat.error = None;
        if self.send_backend_outcome(BackendCommand::LookupContact { phone: phone.clone() }) {
            self.panels.new_chat.checking = Some(phone);
        }
    }

    /// A number lookup resolved to a person (design standard
    /// section 23): the conversation opens. One person, one
    /// chat: when the roster already holds a chat under either
    /// of the person's address forms, that chat is selected
    /// as-is (its known title stands; the lookup never renames
    /// a chat the session already knows). Otherwise the
    /// resolved chat enters through the normal upsert path and
    /// is selected, and its picture is asked for through the
    /// avatar pipeline.
    pub(crate) fn apply_contact_resolved(
        &mut self,
        chat: backend::LiveChat,
        alt_jid: Option<String>,
    ) {
        self.panels.new_chat.clear_lookup_state();
        let target = self.resolve_contact_chat(&chat, alt_jid.as_deref());
        // A locked target stays behind the locked folder's
        // gate, exactly as the contact list treats it: the
        // lookup must not route around the gate by opening
        // the chat directly. The dialog closes with no
        // selection made; the chat opens from the folder
        // once the folder itself is unlocked.
        let target_locked = chat.locked
            || self.chatlist.chats.iter().find(|c| c.id == target).is_some_and(|c| c.locked);
        self.close_new_chat();
        if target_locked && !self.session.folder_unlocked {
            return;
        }
        self.select_chat_now(target);
    }

    /// Closes the new-chat popup and resets it to a fresh picker:
    /// no half-typed form, no stale lookup outcome, no half-built
    /// group draft, and an in-flight check or save abandoned (their
    /// outcome events key off the tracked inputs, which this
    /// clears, so a late answer changes nothing).
    pub(crate) fn close_new_chat(&mut self) {
        self.panels.new_chat.open = false;
        crate::rich_ui::group_create::reset_group_draft(self);
        self.panels.new_chat.step = crate::state::NewChatStep::Picker;
        self.panels.new_chat.search.clear();
        self.panels.new_chat.phone.clear();
        self.panels.new_chat.clear_lookup_state();
        self.panels.new_chat.first_name.clear();
        self.panels.new_chat.surname.clear();
        self.panels.new_chat.also_save = true;
        self.panels.new_chat.saving = None;
        self.panels.new_chat.save_error = None;
    }

    /// The new-chat popup's contact list: every person the
    /// user can start a chat with, merged from the roster's
    /// direct chats and the session's saved contacts, sorted
    /// by name. A roster chat and a saved contact for the
    /// same person merge into one row (the saved name wins,
    /// it is the name the user chose); a saved contact with
    /// no chat yet resolves through the lookup path on
    /// click. The self chat is not a row here (the popup
    /// paints it as its own entry), and locked chats stay
    /// behind the locked folder's gate, as everywhere else.
    pub(crate) fn new_chat_contacts(&self) -> Vec<crate::state::NewChatContact> {
        let own_jids = self.own_jids();
        let own: Vec<&str> = own_jids.iter().map(String::as_str).collect();
        let session = self.session.live.as_ref();
        let mut out: Vec<crate::state::NewChatContact> = Vec::new();
        // Canonical saved-contact keys the roster pass has
        // already represented, so the saved pass does not
        // add the same person twice.
        let mut represented: std::collections::HashSet<String> = std::collections::HashSet::new();
        // Identities of locked direct chats (their own JID
        // and their canonical saved-contact key): the saved
        // pass must not reintroduce a locked person as a
        // lookup row, or the picker would route around the
        // locked folder's gate.
        let mut locked_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        // Canonical key -> phone-number form, for contacts
        // keyed by a non-number address (their number still
        // searches and dials). Both passes below read it.
        let mut phone_forms: std::collections::HashMap<&str, &str> =
            std::collections::HashMap::new();
        if let Some(s) = session {
            for (form, canonical) in &s.saved_contact_forms {
                if form.ends_with("@s.whatsapp.net") {
                    phone_forms.insert(canonical.as_str(), form.as_str());
                }
            }
        }
        for chat in &self.chatlist.chats {
            if chat.kind != core::model::ChatKind::Dm {
                continue;
            }
            let jid = session.and_then(|s| s.jids.get(&chat.id)).map(String::as_str);
            if chat.locked {
                if let (Some(jid), Some(s)) = (jid, session) {
                    locked_keys.insert(jid.to_owned());
                    if let Some(canonical) = s.saved_contact_forms.get(jid) {
                        locked_keys.insert(canonical.clone());
                    }
                }
                continue;
            }
            if crate::chat_list::is_self_chat(chat, &own, jid, &self.own_display_name()) {
                continue;
            }
            if let Some(jid) = jid {
                if let Some(s) = session {
                    if let Some(canonical) = s.saved_contact_forms.get(jid) {
                        represented.insert(canonical.clone());
                    }
                    represented.insert(jid.to_owned());
                }
            }
            let saved_name = session.and_then(|s| {
                let direct = jid.and_then(|j| s.saved_contacts.get(j));
                let via_form = jid
                    .and_then(|j| s.saved_contact_forms.get(j))
                    .and_then(|canonical| s.saved_contacts.get(canonical));
                direct.or(via_form)
            });
            let name = saved_name.cloned().unwrap_or_else(|| chat.title.clone());
            let phone = match jid {
                Some(j) if j.ends_with("@s.whatsapp.net") => {
                    j.split('@').next().unwrap_or("").to_owned()
                }
                Some(j) => {
                    // The chat is addressed by a non-number
                    // JID: the number lives on the saved
                    // contact's canonical form, or on a number
                    // form that maps to this JID as canonical.
                    let via_canonical = session
                        .and_then(|s| s.saved_contact_forms.get(j))
                        .filter(|c| c.ends_with("@s.whatsapp.net"))
                        .map(|c| c.split('@').next().unwrap_or("").to_owned());
                    via_canonical
                        .or_else(|| {
                            phone_forms.get(j).map(|f| f.split('@').next().unwrap_or("").to_owned())
                        })
                        .unwrap_or_default()
                }
                None => String::new(),
            };
            // The About line rides the session's About
            // cache, resolved like the saved name above:
            // the chat's own address first, then its
            // canonical saved-contact form, folded to one
            // line: the row's snippet slot is single-line.
            let about = jid
                .and_then(|j| self.session.contact_about.get(j))
                .or_else(|| {
                    jid.and_then(|j| session.and_then(|s| s.saved_contact_forms.get(j)))
                        .and_then(|canonical| self.session.contact_about.get(canonical))
                })
                .map(|about| picker_about_line(about))
                .unwrap_or_default();
            out.push(crate::state::NewChatContact {
                name,
                phone,
                username: String::new(),
                chat_id: Some(chat.id),
                jid: jid.map(str::to_owned).unwrap_or_default(),
                about,
            });
        }
        if let Some(s) = session {
            for (jid, name) in &s.saved_contacts {
                if represented.contains(jid) || locked_keys.contains(jid) {
                    continue;
                }
                let phone = if jid.ends_with("@s.whatsapp.net") {
                    jid.split('@').next().unwrap_or("").to_owned()
                } else if let Some(form) = phone_forms.get(jid.as_str()) {
                    form.split('@').next().unwrap_or("").to_owned()
                } else {
                    String::new()
                };
                out.push(crate::state::NewChatContact {
                    name: name.clone(),
                    phone,
                    username: String::new(),
                    chat_id: None,
                    jid: jid.clone(),
                    about: self
                        .session
                        .contact_about
                        .get(jid)
                        .map(|about| picker_about_line(about))
                        .unwrap_or_default(),
                });
            }
        }
        out.sort_by(|a, b| {
            a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.phone.cmp(&b.phone))
        });
        out
    }

    /// Asks the backend (once per contact per session) for
    /// the picker contacts' About texts, in one bulk fetch:
    /// the native picker rows carry the person's About as
    /// their second line, and the data exists only behind
    /// the user-info query. The marks ride the picker's own
    /// bulk set, never the profile panel's: a failed bulk
    /// fetch must not spend the dock's fetch-once mark for
    /// the session. A contact the dock already asked about
    /// is skipped too: its single answer fills the same
    /// cache the rows read. A dispatch that never left
    /// releases its bulk marks, like the dock's own
    /// dispatch does. Called from the pickers' draw, the
    /// verified-badge precedent.
    pub(crate) fn ensure_picker_abouts(&mut self) {
        if !self.session.live_mode {
            return;
        }
        let mut missing: Vec<String> = Vec::new();
        for contact in self.new_chat_contacts() {
            if contact.jid.is_empty()
                || !contact.about.is_empty()
                || self.session.contact_about_requested.contains(&contact.jid)
            {
                continue;
            }
            if self.session.contact_about_bulk_requested.insert(contact.jid.clone()) {
                missing.push(contact.jid);
            }
        }
        if missing.is_empty() {
            return;
        }
        let sent = self.send_backend_outcome(backend::BackendCommand::FetchContactsAbout {
            jids: missing.clone(),
        });
        if !sent {
            for jid in &missing {
                self.session.contact_about_bulk_requested.remove(jid);
            }
        }
    }

    /// Opens the chat for one picker contact row: an
    /// existing roster chat is selected directly; a saved
    /// contact with no chat yet goes through the number
    /// lookup, whose resolution opens the chat (the popup
    /// stays open meanwhile and shows the check's state).
    pub(crate) fn open_new_chat_contact(&mut self, contact: &crate::state::NewChatContact) {
        if let Some(id) = contact.chat_id {
            self.close_new_chat();
            self.select_chat_now(id);
            return;
        }
        if contact.phone.is_empty() {
            return;
        }
        self.panels.new_chat.phone = contact.phone.clone();
        self.start_new_chat_lookup();
    }

    /// Opens the self chat from the popup's own entry: the
    /// roster's self chat when one exists, else a lookup of
    /// the account's own number through the same path a
    /// contact takes.
    pub(crate) fn open_new_chat_self(&mut self) {
        let own_jids = self.own_jids();
        let own: Vec<&str> = own_jids.iter().map(String::as_str).collect();
        let own_name = self.own_display_name();
        let found = self.chatlist.chats.iter().find(|chat| {
            let jid =
                self.session.live.as_ref().and_then(|s| s.jids.get(&chat.id)).map(String::as_str);
            crate::chat_list::is_self_chat(chat, &own, jid, &own_name)
        });
        if let Some(chat) = found {
            // A locked self chat stays behind the locked
            // folder's gate: the popup does not open it, and
            // the number lookup below must not route around
            // the gate either.
            if chat.locked {
                return;
            }
            let id = chat.id;
            self.close_new_chat();
            self.select_chat_now(id);
            return;
        }
        if let Some(pn) = own_jids.iter().find(|j| j.ends_with("@s.whatsapp.net")) {
            self.panels.new_chat.phone = pn.split('@').next().unwrap_or("").to_owned();
            self.start_new_chat_lookup();
        }
    }

    /// The new-contact form's Message action: start a chat
    /// with the number without saving anything, through the
    /// same lookup a picker row uses.
    pub(crate) fn do_new_contact_message(&mut self) {
        if self.panels.new_chat.saving.is_some() {
            return;
        }
        self.panels.new_chat.save_error = None;
        self.start_new_chat_lookup();
    }

    /// The new-contact form's Save contact action: dispatch
    /// the save with the names as collected (the full name is
    /// the first name and surname joined, the pair the
    /// contact mutation carries). The save's outcome event
    /// drives what happens next: a landed save continues
    /// into the number lookup that opens the chat; a failure
    /// stays in the form with the reason inline.
    pub(crate) fn do_new_contact_save(&mut self) {
        if self.panels.new_chat.saving.is_some() || self.panels.new_chat.checking.is_some() {
            return;
        }
        let first = self.panels.new_chat.first_name.trim().to_owned();
        if first.is_empty() {
            self.panels.new_chat.save_error =
                Some(crate::i18n::t("chats.save_name_required").clone());
            return;
        }
        let phone = self.panels.new_chat.phone.trim().to_owned();
        if phone.is_empty() {
            return;
        }
        let surname = self.panels.new_chat.surname.trim();
        let full_name =
            if surname.is_empty() { first.clone() } else { format!("{first} {surname}") };
        self.panels.new_chat.save_error = None;
        self.panels.new_chat.error = None;
        self.panels.new_chat.not_found = None;
        self.panels.new_chat.save_seq += 1;
        let request_id = self.panels.new_chat.save_seq;
        if self.send_backend_outcome(backend::BackendCommand::SaveContact {
            phone: phone.clone(),
            full_name,
            first_name: first,
            save_on_primary: self.panels.new_chat.also_save,
            request_id,
        }) {
            self.panels.new_chat.saving = Some((phone, request_id));
        }
    }

    /// A contact save landed (the ContactSaved handler): the
    /// form continues into the number lookup that opens the
    /// chat, so saving and starting the chat read as one
    /// action, as the form's button promises.
    pub(crate) fn apply_contact_saved(&mut self, phone: &str, request_id: u64) {
        if self.panels.new_chat.saving.as_ref().map(|(p, id)| (p.as_str(), *id))
            != Some((phone, request_id))
        {
            return;
        }
        self.panels.new_chat.saving = None;
        self.panels.new_chat.save_error = None;
        self.start_new_chat_lookup();
    }
}

/// One dialpad key press applied to the number being typed:
/// a digit appends, `+` starts the international form (it is
/// only meaningful at the head, so a press anywhere else, or
/// a second one, changes nothing), and `<` is the backspace
/// key (it removes the last character, a no-op when empty).
/// Pure over the string so the keypad's behavior is testable
/// without a frame.
pub(crate) fn dialpad_press(phone: &mut String, key: &str) {
    match key {
        "<" => {
            phone.pop();
        }
        "+" => {
            if phone.is_empty() {
                phone.push('+');
            }
        }
        digit => phone.push_str(digit),
    }
}

/// Whether the dialpad's typed number may start a chat: at
/// least seven digits (any `+` or formatting does not count),
/// the same threshold the panel's Enter confirm and the
/// picker's number-to-form handoff both use.
pub(crate) fn dialpad_can_submit(phone: &str) -> bool {
    phone.chars().filter(char::is_ascii_digit).count() >= 7
}

/// Filters the new-chat popup's contact list by the search
/// text: a case-insensitive name substring, or a digit
/// substring of the number when the query carries digits
/// (so typing a number fragment finds the person by number,
/// as the official pickers do). An empty query keeps the
/// whole list.
pub(crate) fn filter_new_chat_contacts(
    contacts: &[crate::state::NewChatContact],
    query: &str,
) -> Vec<crate::state::NewChatContact> {
    let query = query.trim();
    if query.is_empty() {
        return contacts.to_vec();
    }
    let needle = query.to_lowercase();
    let digits: String = query.chars().filter(char::is_ascii_digit).collect();
    contacts
        .iter()
        .filter(|c| {
            c.name.to_lowercase().contains(&needle)
                || (!c.username.is_empty()
                    && c.username.to_lowercase().contains(needle.trim_start_matches('@')))
                || (!digits.is_empty() && c.phone.contains(&digits))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod channel_tests {
    use super::*;
    use crate::state::{App, Args};

    const CHANNEL_JID: &str = "10000000003@newsletter";
    pub(super) const OWN_JID: &str = "10000000008@newsletter";

    /// An app in live mode on a hand-fed backend channel, the
    /// same harness shape as the other live test modules.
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

    pub(super) fn sent_commands(
        cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    pub(super) fn channel_chat(jid: &str, title: &str) -> BackendEvent {
        BackendEvent::ChatUpsert(LiveChat {
            jid: jid.to_owned(),
            title: title.to_owned(),
            kind: LiveChatKind::Channel,
            preview: String::new(),
            preview_sender: None,
            timestamp: 1_700_000_100,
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

    pub(super) fn channel_meta(jid: &str, role: backend::LiveChannelRole) -> backend::LiveChannel {
        backend::LiveChannel {
            jid: jid.to_owned(),
            name: "City News".to_owned(),
            description: "City news and events".to_owned(),
            followers: 12_483,
            verified: true,
            role,
            muted: false,
            follower_muted: false,
            invite_code: Some("CityNewsDemo".to_owned()),
            created_at: 1_680_000_000,
        }
    }

    /// Files the channel's chat row and opens it; returns the
    /// chat id. Opening sends the watch and first history
    /// page commands, which the command receiver holds.
    pub(super) fn open_channel(
        app: &mut App,
        tx: &std::sync::mpsc::Sender<BackendEvent>,
        ctx: &egui::Context,
        jid: &str,
    ) -> u64 {
        tx.send(channel_chat(jid, "City News")).unwrap();
        drain_all(app, ctx);
        let chat_id = jid_id(jid);
        app.select_chat_now(chat_id);
        chat_id
    }

    pub(super) fn poll_message() -> LiveMessage {
        let mut msg = LiveMessage::text(
            "fake-ch-4",
            CHANNEL_JID,
            Some("City News".to_owned()),
            "",
            1_699_995_000,
            false,
        );
        msg.server_id = Some(104);
        msg.kind = backend::LiveMessageKind::Poll {
            question: "Should the night market run every weekend?".to_owned(),
            options: vec![("Every weekend".to_owned(), 412), ("Once a month".to_owned(), 187)],
            multiple: false,
            my_votes: Vec::new(),
            correct: None,
        };
        msg
    }

    pub(super) fn mirror_message(app: &App, chat_id: u64, mid: u64) -> Message {
        app.session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&chat_id)
            .unwrap()
            .iter()
            .find(|(_, m)| m.id == mid)
            .unwrap()
            .1
            .clone()
    }

    /// The subscribed list caches metadata by JID, and the
    /// history latch settles: an unfinished page returns the
    /// chat to idle, an exhausted one latches.
    #[test]
    pub(super) fn channels_listed_caches_meta_and_history_latch_settles() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = open_channel(&mut app, &tx, &ctx, CHANNEL_JID);
        assert_eq!(
            app.session.live.as_ref().unwrap().channel_history.get(&chat_id),
            Some(&HistoryFetch::Fetching),
            "opening a channel starts its first history page"
        );
        tx.send(BackendEvent::ChannelsListed {
            channels: vec![channel_meta(CHANNEL_JID, backend::LiveChannelRole::Follower)],
        })
        .unwrap();
        tx.send(BackendEvent::ChannelHistoryFetched {
            jid: CHANNEL_JID.to_owned(),
            added: 5,
            end_of_history: false,
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        let session = app.session.live.as_ref().unwrap();
        assert_eq!(
            session.channel_meta.get(CHANNEL_JID).map(|m| m.followers),
            Some(12_483),
            "the metadata is cached by JID"
        );
        assert!(
            !session.channel_history.contains_key(&chat_id),
            "an unfinished page returns the latch to idle"
        );
        app.fetch_channel_page(CHANNEL_JID, Some(102));
        tx.send(BackendEvent::ChannelHistoryFetched {
            jid: CHANNEL_JID.to_owned(),
            added: 1,
            end_of_history: true,
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            app.session.live.as_ref().unwrap().channel_history.get(&chat_id),
            Some(&HistoryFetch::Exhausted),
            "the last page latches the history as exhausted"
        );
    }

    /// Opening a channel asks for the
    /// per-channel metadata once per session, even when the
    /// list-grade metadata is already cached, and the fetched
    /// answer replaces the cached entry, so a list-grade
    /// follower count of zero upgrades to the real count.
    #[test]
    pub(super) fn opening_a_channel_fetches_its_info_once_and_the_answer_upgrades_meta() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        // List-grade metadata lands first, carrying a zero
        // follower count.
        let mut stale = channel_meta(CHANNEL_JID, backend::LiveChannelRole::Follower);
        stale.followers = 0;
        tx.send(BackendEvent::ChannelsListed { channels: vec![stale] }).unwrap();
        let chat_id = open_channel(&mut app, &tx, &ctx, CHANNEL_JID);
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.contains(&BackendCommand::FetchChannelInfo { jid: CHANNEL_JID.to_owned() }),
            "the open fetches per-channel info despite the cached meta: {sent:?}"
        );
        // A second open in the same session does not ask again.
        app.open_channel(chat_id);
        let sent = sent_commands(&cmd_rx);
        assert!(
            !sent.contains(&BackendCommand::FetchChannelInfo { jid: CHANNEL_JID.to_owned() }),
            "the info fetch is once per session per channel: {sent:?}"
        );
        // The fetched answer writes into channel_meta.
        tx.send(BackendEvent::ChannelInfoFetched {
            info: backend::LiveChannelInfo {
                channel: channel_meta(CHANNEL_JID, backend::LiveChannelRole::Follower),
                admin_count: None,
                follower_names: Vec::new(),
            },
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            app.session.live.as_ref().unwrap().channel_meta.get(CHANNEL_JID).map(|m| m.followers),
            Some(12_483),
            "the per-channel answer replaces the list-grade count"
        );
    }

    /// A live counter payload resolves its update by server
    /// ID and replaces the reaction counts and the poll
    /// tallies (matched back to options by protocol hash).
    #[test]
    pub(super) fn channel_counters_apply_by_server_id() {
        use sha2::Digest as _;
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = open_channel(&mut app, &tx, &ctx, CHANNEL_JID);
        tx.send(BackendEvent::MessageUpsert(poll_message())).unwrap();
        drain_all(&mut app, &ctx);
        let mid = message_id(CHANNEL_JID, "fake-ch-4");
        let hash = |name: &str| -> [u8; 32] { sha2::Sha256::digest(name.as_bytes()).into() };
        tx.send(BackendEvent::ChannelCountersUpdated {
            counters: backend::LiveChannelCounters {
                jid: CHANNEL_JID.to_owned(),
                server_id: 104,
                reactions: vec![("👍".to_owned(), 3)],
                poll_votes: vec![(hash("Every weekend"), 413), (hash("Once a month"), 187)],
            },
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        let msg = mirror_message(&app, chat_id, mid);
        assert_eq!(msg.reactions, vec![("👍".to_owned(), 3)], "the counts are replaced");
        match &msg.kind {
            MessageKind::Poll { options, .. } => {
                assert_eq!(options[0].1, 413, "the hash-matched tally moved");
                assert_eq!(options[1].1, 187, "the other tally is untouched");
            }
            other => panic!("expected the poll, got {other:?}"),
        }
        let visible =
            app.conversation.conversation.iter().find(|m| m.id == mid).expect("the poll is open");
        assert_eq!(visible.reactions, vec![("👍".to_owned(), 3)], "the open view follows");
    }

    /// A channel poll vote is optimistic and keyed by server
    /// ID; its failure restores the previous selection and
    /// tallies, and speaks through the banner.
    #[test]
    pub(super) fn channel_poll_vote_failure_rolls_back() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let chat_id = open_channel(&mut app, &tx, &ctx, CHANNEL_JID);
        tx.send(BackendEvent::MessageUpsert(poll_message())).unwrap();
        drain_all(&mut app, &ctx);
        let mid = message_id(CHANNEL_JID, "fake-ch-4");
        let _ = sent_commands(&cmd_rx);
        app.vote_poll(mid, 0);
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.iter().any(|c| matches!(c, BackendCommand::VoteChannelPoll { server_id: 104, options, .. } if options == &vec!["Every weekend".to_owned()])),
            "the vote goes out as option names on the server ID: {sent:?}"
        );
        let msg = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        match &msg.kind {
            MessageKind::Poll { options, my_votes, .. } => {
                assert_eq!(my_votes, &vec![0], "the optimistic ballot shows");
                assert_eq!(options[0].1, 413, "the optimistic tally moved");
            }
            other => panic!("expected the poll, got {other:?}"),
        }
        tx.send(BackendEvent::ChannelPollVoteFailed {
            jid: CHANNEL_JID.to_owned(),
            server_id: 104,
            message: "That vote could not be sent: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        let msg = mirror_message(&app, chat_id, mid);
        match &msg.kind {
            MessageKind::Poll { options, my_votes, .. } => {
                assert!(my_votes.is_empty(), "the ballot is restored");
                assert_eq!(options[0].1, 412, "the tally is restored");
            }
            other => panic!("expected the poll, got {other:?}"),
        }
        assert_eq!(
            app.shell.notice.as_ref().map(|n| n.kind),
            Some(crate::state::NoticeKind::Error),
            "the failure reaches the banner"
        );
    }

    /// A channel reaction sends the channel command with the
    /// update's server ID; its failure restores the previous
    /// reaction state.
    #[test]
    pub(super) fn channel_reaction_failure_rolls_back() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let chat_id = open_channel(&mut app, &tx, &ctx, CHANNEL_JID);
        let mut msg = LiveMessage::text(
            "fake-ch-1",
            CHANNEL_JID,
            Some("City News".to_owned()),
            "Morning briefing",
            1_699_900_000,
            false,
        );
        msg.server_id = Some(101);
        msg.reactions = vec![("👍".to_owned(), 14)];
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
        drain_all(&mut app, &ctx);
        let mid = message_id(CHANNEL_JID, "fake-ch-1");
        let _ = sent_commands(&cmd_rx);
        app.apply_reaction(mid, "❤️");
        let sent = sent_commands(&cmd_rx);
        assert!(
            sent.iter().any(|c| matches!(c, BackendCommand::ReactToChannelUpdate { server_id: 101, emoji, .. } if emoji == "❤️")),
            "the reaction goes out on the server ID: {sent:?}"
        );
        assert_eq!(app.conversation.my_reactions.get(&mid).map(String::as_str), Some("❤️"));
        tx.send(BackendEvent::ChannelReactionFailed {
            jid: CHANNEL_JID.to_owned(),
            server_id: 101,
            message: "That reaction could not be sent: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(!app.conversation.my_reactions.contains_key(&mid), "my reaction is rolled back");
        let msg = mirror_message(&app, chat_id, mid);
        assert_eq!(msg.reactions, vec![("👍".to_owned(), 14)], "the counts are restored");
    }

    /// Following from the panel's preview card caches the
    /// followed metadata and clears the panel notice; a
    /// lookup failure lands in the panel, in place.
    #[test]
    pub(super) fn channel_follow_and_lookup_failure_lands_in_the_panel() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.panels.channel_lookup_submitted = Some("invite-code".to_owned());
        tx.send(BackendEvent::ChannelLookupFailed {
            message: "That channel could not be found. Check the link and try again.".to_owned(),
            code: "invite-code".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(app.panels.channel_found.is_none(), "no card for a failed lookup");
        assert!(
            app.panels
                .channel_panel_notice
                .as_deref()
                .is_some_and(|n| n.contains("could not be found")),
            "the failure is stated in the panel: {:?}",
            app.panels.channel_panel_notice
        );
        tx.send(BackendEvent::ChannelFound {
            channel: channel_meta(CHANNEL_JID, backend::LiveChannelRole::Guest),
            code: "invite-code".to_owned(),
        })
        .unwrap();
        tx.send(BackendEvent::ChannelFollowed {
            channel: channel_meta(CHANNEL_JID, backend::LiveChannelRole::Follower),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(app.panels.channel_panel_notice.is_none(), "the follow clears the panel notice");
        assert_eq!(
            app.panels.channel_found.as_ref().map(|c| c.role),
            Some(backend::LiveChannelRole::Follower),
            "the card flips to following"
        );
    }

    /// A late answer for a superseded lookup restores
    /// nothing, while the current query's answer still
    /// lands, and a stale failure leaves the current
    /// card alone.
    #[test]
    pub(super) fn channel_found_ignores_a_late_answer_for_a_superseded_lookup() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.panels.channel_lookup_submitted = Some("invite-a".to_owned());
        app.panels.channel_lookup_submitted = Some("invite-b".to_owned());
        tx.send(BackendEvent::ChannelFound {
            channel: channel_meta(CHANNEL_JID, backend::LiveChannelRole::Guest),
            code: "invite-a".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(
            app.panels.channel_found.is_none(),
            "a late answer for a superseded lookup restores nothing"
        );
        tx.send(BackendEvent::ChannelFound {
            channel: channel_meta(CHANNEL_JID, backend::LiveChannelRole::Guest),
            code: "invite-b".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            app.panels.channel_found_query.as_deref(),
            Some("invite-b"),
            "the card records the query it answers"
        );
        assert!(app.panels.channel_found.is_some(), "the current query's answer lands");
        tx.send(BackendEvent::ChannelLookupFailed {
            message: "No channel was found for that link.".to_owned(),
            code: "invite-a".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(
            app.panels.channel_found.is_some(),
            "a stale failure leaves the current card alone"
        );
    }

    /// A failed channel list ends the Find page's loading
    /// state: before the fix the skeleton kept drawing
    /// until the three-second timeout even though the
    /// error was already stated in the panel.
    #[test]
    pub(super) fn channel_list_failure_ends_the_find_loading_state() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        app.panels.channel_find_loading = true;
        tx.send(BackendEvent::ChannelsListFailed {
            message: "Loading the channel list failed: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(!app.panels.channel_find_loading, "the failure settles the loading state");
        assert!(
            app.panels.channel_panel_notice.is_some(),
            "the error is still stated in the panel"
        );
    }

    /// Rows 103/126: the folder gate. A wrong code keeps the
    /// folder shut with the inline error and the prompt open
    /// for another try; the right code opens it.
    #[test]
    pub(super) fn code_prompt_gates_the_locked_folder() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.session.lock_code = Some(core::lockcode::LockCode::new("2468"));
        app.session.code_prompt = Some(crate::state::CodePrompt::OpenFolder);
        app.session.code_entry = "0000".to_owned();
        app.submit_code_prompt();
        assert!(!app.session.folder_unlocked, "a wrong code keeps the folder shut");
        assert_eq!(app.session.code_error, Some(crate::state::CodeError::Wrong));
        assert!(app.session.code_prompt.is_some(), "the prompt stays for another try");
        app.session.code_entry = "2468".to_owned();
        app.submit_code_prompt();
        assert!(app.session.folder_unlocked, "the right code opens the folder");
        assert!(app.session.code_prompt.is_none());
    }

    /// Rows 103/126: creating the code from the folder prompt
    /// refuses a short code inline, then sets the code and
    /// opens the folder.
    #[test]
    pub(super) fn code_prompt_create_flow_sets_the_code() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.session.code_prompt = Some(crate::state::CodePrompt::CreateThenFolder);
        app.session.code_entry = "12".to_owned();
        app.session.code_entry_repeat = "12".to_owned();
        app.submit_code_prompt();
        assert_eq!(app.session.code_error, Some(crate::state::CodeError::TooShort));
        assert!(app.session.lock_code.is_none());
        app.session.code_entry = "2468".to_owned();
        app.session.code_entry_repeat = "2469".to_owned();
        app.submit_code_prompt();
        assert_eq!(app.session.code_error, Some(crate::state::CodeError::Mismatch));
        assert!(app.session.lock_code.is_none());
        app.session.code_entry_repeat = "2468".to_owned();
        app.submit_code_prompt();
        assert!(app.session.lock_code.is_some(), "the matching code is set");
        assert!(app.session.folder_unlocked, "and the folder opens");
    }

    /// Row 126: the lock code and the app lock flag survive
    /// the settings document round trip, and a stored app
    /// lock arms the lock screen at load.
    #[test]
    pub(super) fn lock_settings_survive_the_round_trip() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        app.session.lock_code = Some(core::lockcode::LockCode::new("2468"));
        app.session.app_lock_enabled = true;
        let doc = app.settings_json();
        let (mut fresh, _tx2, _ctx2, _rx2) = live_app();
        fresh.apply_settings_document(&doc);
        assert!(
            fresh.session.lock_code.as_ref().is_some_and(|c| c.verify("2468")),
            "the digest round-trips and still verifies"
        );
        assert!(fresh.session.app_lock_enabled);
        assert!(fresh.session.app_locked_now, "the app lock arms at load");
        assert!(fresh.settings_json().get("lock_salt").is_some());
        assert!(
            fresh.settings_json().get("lock_hash").and_then(|v| v.as_str()).is_some(),
            "the document carries the digest, never the code"
        );
    }

    /// The spell check keys are live again (the native
    /// client's Chats panel carries the toggle, so the
    /// removal is reversed): a settings document written
    /// before the removal, carrying `spell_check` and
    /// `spell_personal`, applies both and the next save
    /// writes them back. A document from the removal era
    /// itself, which carries neither key, loads with the
    /// defaults (spell check on, an empty dictionary), and
    /// the chat settings keys restored alongside the toggle
    /// default the same way.
    #[test]
    pub(super) fn spell_keys_apply_again_and_removal_era_documents_load() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let doc = serde_json::json!({
            "spell_check": false,
            "spell_personal": ["whatsheaven", "folk"],
            "enter_sends": false,
        });
        app.apply_settings_document(&doc);
        assert!(!app.settings.enter_sends, "the keys this build knows still apply");
        assert!(!app.settings.spell_check, "the pre-removal spell choice applies again");
        assert_eq!(app.settings.spell_personal, ["whatsheaven", "folk"]);
        assert_eq!(app.settings.spell_personal_text, "whatsheaven, folk");
        let saved = app.settings_json();
        assert_eq!(saved["spell_check"], serde_json::json!(false));
        assert_eq!(saved["spell_personal"], serde_json::json!(["whatsheaven", "folk"]));
        // The removal-era document: no spell keys at all.
        let (mut fresh, _tx2, _ctx2, _rx2) = live_app();
        fresh.apply_settings_document(&serde_json::json!({ "enter_sends": false }));
        assert!(fresh.settings.spell_check, "an absent spell key defaults to on");
        assert!(fresh.settings.spell_personal.is_empty());
        assert!(fresh.settings.replace_emoticons, "an absent emoticon key defaults to on");
        assert!(fresh.settings.animated_autoplay, "an absent autoplay key defaults to on");
        let saved = fresh.settings_json();
        assert_eq!(saved["spell_check"], serde_json::json!(true));
        assert_eq!(saved["replace_emoticons"], serde_json::json!(true));
        assert_eq!(saved["animated_autoplay"], serde_json::json!(true));
    }

    /// Mirror paging: with the archive holding 450
    /// rows and the mirror only the newest 50 (the retained
    /// window after a trim), each load_older call prepends one
    /// bounded page in ascending order, the boundary row never
    /// duplicates, and once the archive's start is reached the
    /// latch is set and further calls prepend nothing.
    #[test]
    pub(super) fn load_older_from_store_prepends_pages_in_order() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let jid = "12345@s.whatsapp.net";
        let chat_id = jid_id(jid);
        let live_row = |i: i64| {
            LiveMessage::text(
                format!("m{i}"),
                jid,
                Some("Ana".to_owned()),
                "x",
                1_700_000_000 + i,
                false,
            )
        };
        for i in 401..=450 {
            let row = live_row(i);
            app.session.protocol_ids.insert(message_id(jid, &row.id), row.id.clone());
        }
        {
            let session = app.session.live.as_mut().unwrap();
            let store = session.store.as_ref().unwrap();
            for i in 1..=450 {
                store.upsert_message(&live_row(i), 0).unwrap();
            }
            session.jids.insert(chat_id, jid.to_owned());
            let rows: Vec<(i64, Message)> = (401..=450)
                .map(|i| {
                    let row = live_row(i);
                    (row.timestamp, to_message_with_flags(&row, 0))
                })
                .collect();
            session.messages.insert(chat_id, rows);
            session.rebuild_msg_index(chat_id);
        }
        assert_eq!(app.load_older_from_store(chat_id), 200, "one bounded page");
        assert_eq!(app.load_older_from_store(chat_id), 200, "the next page back");
        assert_eq!(app.load_older_from_store(chat_id), 0, "the archive is exhausted");
        let session = app.session.live.as_mut().unwrap();
        assert!(session.paged_to_start.contains(&chat_id), "exhaustion is latched");
        assert!(session.paged_chats.contains(&chat_id), "the window counts as extended");
        let rows = &session.messages[&chat_id];
        assert_eq!(rows.len(), 450, "the whole archive is mirrored, once each");
        let unique: std::collections::HashSet<u64> = rows.iter().map(|(_, m)| m.id).collect();
        assert_eq!(unique.len(), 450, "the boundary rows never duplicated");
        assert!(
            rows.windows(2).all(|w| w[0].0 < w[1].0),
            "the merged vec stays in ascending timestamp order"
        );
        assert_eq!(rows.first().map(|(_, m)| m.id), Some(message_id(jid, "m1")));
        assert_eq!(rows.last().map(|(_, m)| m.id), Some(message_id(jid, "m450")));
        let ids: Vec<u64> = rows.iter().map(|(_, m)| m.id).collect();
        for (pos, id) in ids.iter().enumerate() {
            assert_eq!(
                session.message_position(chat_id, *id),
                Some(pos),
                "the rebuilt index resolves every paged row"
            );
        }
    }
}

#[cfg(test)]
mod new_chat_tests {
    use super::*;
    use crate::state::{App, Args, NewChatContact};

    fn contact(name: &str, phone: &str, chat_id: Option<u64>) -> NewChatContact {
        NewChatContact {
            name: name.to_owned(),
            phone: phone.to_owned(),
            username: String::new(),
            chat_id,
            jid: String::new(),
            about: String::new(),
        }
    }

    /// The picker About flow end to end on the harness:
    /// ensure_picker_abouts dispatches one bulk fetch for
    /// the roster addresses not yet asked about, a second
    /// call asks nothing while the first is in flight, and
    /// the ContactsAbout answer lands in the session cache
    /// the picker rows read.
    #[test]
    fn picker_abouts_fetch_once_and_fill_the_rows() {
        let (mut app, evt_tx, ctx, cmd_rx) = super::channel_tests::live_app();
        let jid = "15550101@s.whatsapp.net";
        let chat_id = crate::live::jid_id(jid);
        let mut chat = core::model::demo_chats()
            .into_iter()
            .find(|c| c.kind == core::model::ChatKind::Dm)
            .expect("the demo seed carries a DM");
        chat.id = chat_id;
        chat.title = "Picker Person".to_owned();
        app.chatlist.chats = vec![chat];
        app.session.live.as_mut().unwrap().jids.insert(chat_id, jid.to_owned());
        app.ensure_picker_abouts();
        let mut commands = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            commands.push(cmd);
        }
        assert!(
            commands.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::FetchContactsAbout { jids } if jids == &vec![jid.to_owned()]
            )),
            "one bulk fetch for the roster: {commands:?}"
        );
        app.ensure_picker_abouts();
        assert!(cmd_rx.try_recv().is_err(), "the in-flight ask is not repeated");
        evt_tx
            .send(BackendEvent::ContactsAbout {
                abouts: vec![(jid.to_owned(), "At the gym".to_owned())],
            })
            .unwrap();
        app.poll_backend(&ctx);
        let contacts = app.new_chat_contacts();
        let person = contacts
            .iter()
            .find(|c| c.name == "Picker Person")
            .expect("the seeded DM is a picker contact");
        assert_eq!(person.about, "At the gym");
    }

    /// A failed picker bulk About fetch must not spend the
    /// profile dock's fetch-once mark (CodeRabbit Major on
    /// PR #235): the dock dispatches its single
    /// FetchContactAbout only when
    /// contact_about_requested.insert(jid) is true, so a
    /// bulk failure that leaves the mark standing blocks
    /// the dock's About fetch for the session.
    #[test]
    fn picker_about_failure_leaves_the_profile_fetch_open() {
        let (mut app, evt_tx, ctx, cmd_rx) = super::channel_tests::live_app();
        let jid = "15550101@s.whatsapp.net";
        let chat_id = crate::live::jid_id(jid);
        let mut chat = core::model::demo_chats()
            .into_iter()
            .find(|c| c.kind == core::model::ChatKind::Dm)
            .expect("the demo seed carries a DM");
        chat.id = chat_id;
        chat.title = "Picker Person".to_owned();
        app.chatlist.chats = vec![chat];
        app.session.live.as_mut().unwrap().jids.insert(chat_id, jid.to_owned());
        app.ensure_picker_abouts();
        let mut commands = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            commands.push(cmd);
        }
        assert!(
            commands.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::FetchContactsAbout { jids } if jids == &vec![jid.to_owned()]
            )),
            "one bulk fetch for the roster: {commands:?}"
        );
        evt_tx
            .send(BackendEvent::ContactsAboutFailed { message: "the lookup failed".to_owned() })
            .unwrap();
        app.poll_backend(&ctx);
        // The dock gate, probed directly: insert is true
        // exactly when the dock would still dispatch its
        // single fetch for this contact.
        assert!(
            app.session.contact_about_requested.insert(jid.to_owned()),
            "a failed picker bulk fetch blocks the profile dock's About fetch for the session"
        );
        app.session.contact_about_requested.remove(jid);
        // The picker's own bulk mark stands, so the picker
        // does not re-ask on every frame.
        assert!(
            app.session.contact_about_bulk_requested.contains(jid),
            "the failed bulk ask stays asked once per session for the picker"
        );
        app.ensure_picker_abouts();
        assert!(cmd_rx.try_recv().is_err(), "the failed bulk ask is not repeated");
    }

    /// A multiline About reaches the picker row as one
    /// line (CodeRabbit Minor on PR #235): the row's
    /// snippet slot is single-line, so interior line
    /// breaks become spaces and the rest of the text is
    /// preserved.
    #[test]
    fn picker_about_is_single_line() {
        let (mut app, _evt_tx, _ctx, _cmd_rx) = super::channel_tests::live_app();
        let jid = "15550101@s.whatsapp.net";
        let chat_id = crate::live::jid_id(jid);
        let mut chat = core::model::demo_chats()
            .into_iter()
            .find(|c| c.kind == core::model::ChatKind::Dm)
            .expect("the demo seed carries a DM");
        chat.id = chat_id;
        chat.title = "Picker Person".to_owned();
        app.chatlist.chats = vec![chat];
        app.session.live.as_mut().unwrap().jids.insert(chat_id, jid.to_owned());
        app.session
            .contact_about
            .insert(jid.to_owned(), "First line\nsecond line\r\nthird line".to_owned());
        let contacts = app.new_chat_contacts();
        let person = contacts
            .iter()
            .find(|c| c.name == "Picker Person")
            .expect("the seeded DM is a picker contact");
        assert_eq!(person.about, "First line second line third line");
    }

    /// The picker search matches names case-insensitively
    /// and numbers by any digit fragment, and an empty query
    /// keeps the whole list in order.
    #[test]
    fn picker_filter_matches_names_and_number_fragments() {
        let list = vec![
            contact("Emma Wilson", "10000000007", None),
            contact("Mike Johnson", "10000000004", Some(4)),
            contact("Sarah Miller", "10000000001", Some(1)),
        ];
        assert_eq!(filter_new_chat_contacts(&list, "").len(), 3, "empty keeps all");
        assert_eq!(filter_new_chat_contacts(&list, "  ").len(), 3, "blank keeps all");
        let by_name = filter_new_chat_contacts(&list, "WILSON");
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].name, "Emma Wilson");
        let by_number = filter_new_chat_contacts(&list, "0004");
        assert_eq!(by_number.len(), 1);
        assert_eq!(by_number[0].name, "Mike Johnson");
        let formatted = filter_new_chat_contacts(&list, "+1 (000) 000-0007");
        assert_eq!(formatted.len(), 1, "formatting strips to the digit fragment");
        assert_eq!(formatted[0].name, "Emma Wilson");
        assert!(filter_new_chat_contacts(&list, "nobody").is_empty());
    }

    /// The demo roster feeds the picker: direct chats only,
    /// each carrying its chat id for a direct select, sorted
    /// by name, with no person listed twice.
    #[test]
    fn picker_list_comes_from_the_demo_roster_dms() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::for_test(), &ctx);
        app.session.live = None;
        app.session.live_mode = false;
        let contacts = app.new_chat_contacts();
        assert!(!contacts.is_empty(), "the demo roster has people");
        let mut seen = std::collections::HashSet::new();
        for row in &contacts {
            let id = row.chat_id.expect("a demo row is a roster chat");
            assert!(seen.insert(id), "no chat listed twice");
            let chat =
                app.chatlist.chats.iter().find(|c| c.id == id).expect("the row's chat exists");
            assert_eq!(chat.kind, core::model::ChatKind::Dm, "direct chats only");
            assert!(!chat.locked, "locked chats stay behind their gate");
        }
        let names: Vec<String> = contacts.iter().map(|c| c.name.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "the list is sorted by name");
    }

    /// Dialpad digit entry: keys append in press order, the
    /// same string the panel's input shows and Enter submits.
    #[test]
    fn dialpad_digits_append_in_order() {
        let mut phone = String::new();
        for key in ["6", "2", "8", "1", "2", "3", "4"] {
            dialpad_press(&mut phone, key);
        }
        assert_eq!(phone, "6281234");
    }

    /// Dialpad backspace removes the last character and is a
    /// no-op on an empty number.
    #[test]
    fn dialpad_backspace_pops_and_stops_at_empty() {
        let mut phone = "62".to_owned();
        dialpad_press(&mut phone, "<");
        assert_eq!(phone, "6");
        dialpad_press(&mut phone, "<");
        assert_eq!(phone, "");
        dialpad_press(&mut phone, "<");
        assert_eq!(phone, "", "backspace on empty changes nothing");
    }

    /// Dialpad plus handling: a leading plus is kept, a plus
    /// after any character (or a second plus) is ignored, so
    /// the typed number carries at most the one head plus.
    #[test]
    fn dialpad_plus_only_leads() {
        let mut phone = String::new();
        dialpad_press(&mut phone, "+");
        assert_eq!(phone, "+");
        dialpad_press(&mut phone, "+");
        assert_eq!(phone, "+", "a second plus changes nothing");
        dialpad_press(&mut phone, "6");
        dialpad_press(&mut phone, "+");
        assert_eq!(phone, "+6", "a plus after digits changes nothing");
    }

    /// The submit threshold: seven digits submit, six do not,
    /// and the leading plus or formatting never counts.
    #[test]
    fn dialpad_submit_needs_seven_digits() {
        assert!(!dialpad_can_submit(""));
        assert!(!dialpad_can_submit("123456"));
        assert!(!dialpad_can_submit("+12345"));
        assert!(dialpad_can_submit("1234567"));
        assert!(dialpad_can_submit("+62 812-3456"), "formatting does not count, digits do");
    }
}

#[cfg(test)]
mod channel_admin_tests;
