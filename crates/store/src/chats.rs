//! Chat rows and the chat-adjacent lists stored beside
//! them: renames, favorites, labels, quick replies and the
//! call history.

use super::*;

impl Store {
    /// Inserts or replaces a chat row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    /// The preview group (preview, preview sender, timestamp,
    /// unread) is monotonic in the store itself: an
    /// upsert older than the stored row cannot move the
    /// preview backwards or resurrect a read chat's unread
    /// count, whichever writer produced it. The title guard
    /// above is the same idea for names.
    pub fn upsert_chat(&self, chat: &LiveChat) -> Result<(), StoreError> {
        self.note_revision();
        Self::write_chat(&self.conn, chat)?;
        self.note_write_commit();
        Ok(())
    }

    /// Inserts or replaces many chat rows in a single
    /// transaction: the batched counterpart of
    /// [`Store::upsert_chat`], with the same per-row guards. A
    /// first link delivers around a thousand chat upserts in
    /// one burst; paying one SQLCipher commit per row made the
    /// burst the slowest part of linking.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn upsert_chats(&self, chats: &[LiveChat]) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        for chat in chats {
            Self::write_chat(&tx, chat)?;
        }
        tx.commit()?;
        self.note_write_commit();
        Ok(())
    }

    /// The one chat-row write behind both upserts. The title
    /// guard keeps a resolved title from being stamped over by
    /// an unresolved placeholder (a raw identifier or its
    /// masked form) while letting any real title through.
    fn write_chat(conn: &Connection, chat: &LiveChat) -> Result<(), StoreError> {
        conn.execute(
        "INSERT INTO chats (jid, title, kind, preview, preview_sender, timestamp, unread, archived, pinned, ephemeral_secs, muted, mute_until, locked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(jid) DO UPDATE SET
                title = CASE WHEN ((length(excluded.title) >= 9 AND excluded.title NOT GLOB '*[^0-9]*')
                                    OR excluded.title LIKE '% ••• %'
                                    OR (excluded.title LIKE '+%' AND (excluded.title LIKE '%•%'
                                        OR excluded.title LIKE '%∙%' OR excluded.title LIKE '%․%'
                                        OR excluded.title LIKE '%█%' OR excluded.title LIKE '%·%'
                                        OR excluded.title LIKE '%●%' OR excluded.title LIKE '%∗%')))
                                  AND NOT ((length(chats.title) >= 9 AND chats.title NOT GLOB '*[^0-9]*')
                                           OR chats.title LIKE '% ••• %'
                                           OR (chats.title LIKE '+%' AND (chats.title LIKE '%•%'
                                               OR chats.title LIKE '%∙%' OR chats.title LIKE '%․%'
                                               OR chats.title LIKE '%█%' OR chats.title LIKE '%·%'
                                               OR chats.title LIKE '%●%' OR chats.title LIKE '%∗%')))
                             THEN chats.title ELSE excluded.title END,
                kind = excluded.kind,
                preview = CASE WHEN excluded.timestamp >= chats.timestamp
                               THEN excluded.preview ELSE chats.preview END,
                preview_sender = CASE WHEN excluded.timestamp >= chats.timestamp
                               THEN excluded.preview_sender ELSE chats.preview_sender END,
                timestamp = MAX(chats.timestamp, excluded.timestamp),
                unread = CASE WHEN excluded.timestamp >= chats.timestamp
                               THEN excluded.unread ELSE chats.unread END,
                archived = excluded.archived,
                pinned = excluded.pinned,
                ephemeral_secs = excluded.ephemeral_secs,
                muted = excluded.muted,
                mute_until = excluded.mute_until,
                locked = excluded.locked",
        params![
            chat.jid,
            chat.title,
            kind_str(chat.kind),
            chat.preview,
            chat.preview_sender,
            chat.timestamp,
            i64::from(chat.unread),
            i64::from(chat.archived),
            i64::from(chat.pinned),
            i64::from(chat.ephemeral_secs),
            i64::from(chat.muted),
            chat.mute_until,
            i64::from(chat.locked),
        ],
    )?;
        Ok(())
    }

    /// Applies a resolved display name to a chat whose stored
    /// title is still a raw identifier (or empty, or the chat's
    /// own formatted phone number from the LID-to-phone heal).
    /// Returns whether a row changed. A resolved title is never
    /// overwritten, and a raw identifier is never accepted as the
    /// new title: renames only ever move a title upward from an
    /// identifier or a bare number to a name. The formatted-phone
    /// state counts as healable, not resolved: a chat healed to
    /// "+phone" must still be able to upgrade when the contact's
    /// name arrives later.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn rename_chat(&self, chat_jid: &str, title: &str) -> Result<bool, StoreError> {
        self.note_revision();
        if title.trim().is_empty() || is_unresolved_title(title) {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE chats SET title = ?2 WHERE jid = ?1
             AND (title = ''
                  OR (length(title) >= 9 AND title NOT GLOB '*[^0-9]*')
                  OR title LIKE '% ••• %'
                  OR (title LIKE '+%' AND (title LIKE '%•%' OR title LIKE '%∙%'
                      OR title LIKE '%․%' OR title LIKE '%█%' OR title LIKE '%·%'
                      OR title LIKE '%●%' OR title LIKE '%∗%'))
                  OR (length(title) >= 10 AND title LIKE '+%'
                      AND substr(title, 2) NOT GLOB '*[^0-9]*'))",
            params![chat_jid, title],
        )?;
        self.note_write_commit();
        Ok(changed > 0)
    }

    /// Applies an authoritative rename: the server has stated
    /// the chat's current name (a saved contact renamed on a
    /// device, a group subject change), so the stored title is
    /// replaced outright, resolved titles included. Without this
    /// path the heal guard above would freeze the first name a
    /// chat ever resolved, and real renames would never reach
    /// the archive. An empty or raw-identifier title is still
    /// refused: no authoritative source states those.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn rename_chat_authoritative(
        &self,
        chat_jid: &str,
        title: &str,
    ) -> Result<bool, StoreError> {
        self.note_revision();
        if title.trim().is_empty() || is_unresolved_title(title) {
            return Ok(false);
        }
        let changed = self
            .conn
            .execute("UPDATE chats SET title = ?2 WHERE jid = ?1", params![chat_jid, title])?;
        self.note_write_commit();
        Ok(changed > 0)
    }

    /// Applies a resolved display name to every stored message
    /// whose sender label is still that sender's raw identifier,
    /// across all chats, and to chat previews labelled with the
    /// same raw identifier. Returns how many message rows changed.
    /// Resolved labels are never overwritten, and a raw identifier
    /// is never accepted as the new name.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn rename_sender(&self, sender_jid: &str, name: &str) -> Result<usize, StoreError> {
        self.note_revision();
        self.rename_senders(&[(sender_jid.to_owned(), name.to_owned())])
    }

    /// Applies many sender renames in a single transaction: the
    /// batched counterpart of [`Store::rename_sender`], with the
    /// same per-pair guards. A sync burst resolves hundreds of
    /// sender names at once; one commit for the burst replaces
    /// one commit per naming, and each rename matches through
    /// the `sender_jid` index (schema v15) instead of scanning
    /// the messages table. Returns the total number of message
    /// rows changed across all pairs.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn rename_senders(&self, renames: &[(String, String)]) -> Result<usize, StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = 0usize;
        let mut applied = false;
        for (sender_jid, name) in renames {
            if let Some(rows) = Self::apply_sender_rename(&tx, sender_jid, name)? {
                applied = true;
                changed += rows;
            }
        }
        tx.commit()?;
        if applied {
            self.note_write_commit();
        }
        Ok(changed)
    }

    /// One sender rename against any connection (the store's own
    /// or a batch transaction). Returns `None` when the pair is
    /// refused (an empty name, or a raw identifier offered as the
    /// new name) so the batch caller can tell a refused pair from
    /// an applied one that matched no rows; otherwise returns
    /// how many message rows changed.
    fn apply_sender_rename(
        conn: &Connection,
        sender_jid: &str,
        name: &str,
    ) -> Result<Option<usize>, StoreError> {
        if name.trim().is_empty() || is_unresolved_title(name) {
            return Ok(None);
        }
        // The preview update runs BEFORE the message update
        // below: its identity scope matches the chat's preview
        // label against the sender labels the messages still
        // carry, and the message update rewrites exactly those
        // labels, so after it the match could no longer tell
        // whose preview this is.
        // The preview may carry the sender's raw user part
        // (archives written before the masked fallback), the
        // masked form, the formatted number, or the
        // server-masked form of the number; all are the same
        // unresolved placeholder. The server form is matched
        // by its exact candidates for this sender, never by
        // shape alone; exact text is still not identity (see
        // the scoping below).
        let bare_user = sender_jid.split('@').next().unwrap_or(sender_jid);
        let bare_user = bare_user.split(':').next().unwrap_or(bare_user);
        let formatted = format!("+{bare_user}");
        let raw = sender_jid.split('@').next().unwrap_or(sender_jid);
        let masked = masked_identifier(sender_jid);
        // The candidate match alone is not enough: the masked
        // forms are lossy, so two people can share one, and a
        // table-wide text match would rewrite the other
        // person's previews. The match is therefore scoped by
        // identity: the chat is this sender's own direct chat,
        // or the chat actually holds a message from this sender
        // carrying exactly this preview label. A shared mask in
        // a chat this sender never wrote in (or wrote in under
        // a different label) is not theirs to rename.
        let mut preview_sql = String::from(
        "UPDATE chats SET preview_sender = ?2 WHERE (preview_sender = ?1 OR preview_sender = ?3 OR preview_sender = ?4",
    );
        let mut preview_params: Vec<&str> = vec![raw, name, &masked, &formatted];
        let user = sender_jid.split('@').next().unwrap_or(sender_jid);
        let user = user.split(':').next().unwrap_or(user);
        let candidates = server_masked_candidates(user);
        for (i, candidate) in candidates.iter().enumerate() {
            preview_sql.push_str(&format!(" OR preview_sender = ?{}", i + 5));
            preview_params.push(candidate.as_str());
        }
        let scope_idx = candidates.len() + 5;
        preview_sql.push_str(&format!(
            ") AND (jid = ?{scope_idx} OR EXISTS (SELECT 1 FROM messages \
             WHERE messages.chat_jid = chats.jid AND messages.sender_jid = ?{scope_idx} \
             AND messages.sender = chats.preview_sender))"
        ));
        preview_params.push(sender_jid);
        conn.execute(&preview_sql, rusqlite::params_from_iter(preview_params.iter()))?;
        // The sender_jid column is generated from the payload
        // and indexed (schema v15): this match is an index
        // lookup, where the json_extract form it replaces
        // scanned the whole messages table per naming. The
        // formatted number is in the match set as an exact
        // value: a label already healed to the number (the
        // mapping-learned broadcast writes it) must still give
        // way to a real name, and an exact full number can only
        // ever be this sender.
        let changed = conn.execute(
            "UPDATE messages SET sender = ?2
             WHERE sender_jid = ?1
             AND sender IS NOT NULL
             AND ((length(sender) >= 9 AND sender NOT GLOB '*[^0-9]*')
                  OR sender LIKE '% ••• %'
                  OR sender = ?3
                  OR (sender LIKE '+%' AND (sender LIKE '%•%' OR sender LIKE '%∙%'
                      OR sender LIKE '%․%' OR sender LIKE '%█%' OR sender LIKE '%·%'
                      OR sender LIKE '%●%' OR sender LIKE '%∗%')))",
            params![sender_jid, name, formatted],
        )?;
        Ok(Some(changed))
    }

    /// Deletes one stored chat and all its messages. Returns
    /// whether a chat row existed. A chat deleted on another
    /// device leaves the archive whole: the chat row and its
    /// message rows go in one transaction, so the archive never
    /// holds a chat without its messages or messages without
    /// their chat. When anything was removed, the freed space
    /// is reclaimed (WAL truncation plus VACUUM): a whole chat
    /// is exactly the deletion whose bodies must not linger
    /// in free pages, and it is rare and user-initiated, so
    /// the file rewrite is worth its cost here and only here.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_chat(&self, chat_jid: &str) -> Result<bool, StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        let messages = tx.execute("DELETE FROM messages WHERE chat_jid = ?1", params![chat_jid])?;
        let changed = tx.execute("DELETE FROM chats WHERE jid = ?1", params![chat_jid])?;
        tx.commit()?;
        if messages + changed > 0 {
            self.reclaim_deleted()?;
        }
        Ok(changed > 0)
    }

    /// All archived chats, most recent first.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn chats(&self) -> Result<Vec<LiveChat>, StoreError> {
        let mut stmt = self.conn.prepare(
        "SELECT jid, title, kind, preview, preview_sender, timestamp, unread, archived, pinned, ephemeral_secs, muted, mute_until, locked
             FROM chats ORDER BY timestamp DESC",
    )?;
        let rows = stmt.query_map([], |row| {
            Ok(LiveChat {
                jid: row.get(0)?,
                title: row.get(1)?,
                kind: kind_of(&row.get::<_, String>(2)?),
                preview: row.get(3)?,
                preview_sender: row.get(4)?,
                timestamp: row.get(5)?,
                unread: u32::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
                unread_reported: false,
                archived: row.get::<_, i64>(7)? != 0,
                locked: row.get::<_, i64>(12)? != 0,
                pinned: row.get::<_, i64>(8)? != 0,
                ephemeral_secs: u32::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                muted: row.get::<_, i64>(10)? != 0,
                mute_until: row.get(11)?,
                parent_jid: None,
                is_parent: false,
                from_history: false,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// The JIDs of the chats the user marked as favorites on
    /// this device, in JID order. Favorites are a local app
    /// concept with no server counterpart; the flags live in
    /// their own column (schema v10) that the chat sync paths
    /// never read or write, so this set changes only through
    /// [`Store::set_chat_favorite`].
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn chat_favorites(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT jid FROM chats WHERE favorite != 0 ORDER BY jid")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Sets or clears one chat's favorite flag. A JID with no
    /// archived chat row is a quiet no-op: the flag belongs to
    /// the row, so a chat the archive does not hold cannot be a
    /// favorite (and deleting the chat takes its flag with it).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_chat_favorite(&self, chat_jid: &str, favorite: bool) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE chats SET favorite = ?2 WHERE jid = ?1",
            params![chat_jid, i64::from(favorite)],
        )?;
        Ok(())
    }

    /// Every label definition in the archive (schema v14),
    /// in id order. Labels are account state replayed by
    /// app-state sync at link time; this is their local
    /// persistence, written through by the same events and
    /// confirmed actions that change the app's set.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn labels(&self) -> Result<Vec<backend::LiveLabel>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT id, name, color, predefined_id FROM labels ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(backend::LiveLabel {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                predefined_id: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Inserts or replaces one label definition.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_label(&self, label: &backend::LiveLabel) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO labels (id, name, color, predefined_id) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = ?2, color = ?3, predefined_id = ?4",
            params![label.id, label.name, label.color, label.predefined_id],
        )?;
        Ok(())
    }

    /// Deletes one label definition and every association
    /// it had, the prune the official clients perform when
    /// a label goes away.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_label(&self, label_id: &str) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM chat_labels WHERE label_id = ?1", params![label_id])?;
        self.conn.execute("DELETE FROM message_labels WHERE label_id = ?1", params![label_id])?;
        self.conn.execute("DELETE FROM labels WHERE id = ?1", params![label_id])?;
        Ok(())
    }

    /// Every chat label association, as (label id, chat
    /// JID) pairs in label order.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn chat_labels(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT label_id, chat_jid FROM chat_labels ORDER BY label_id, chat_jid")?;
        let rows =
            stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Sets or clears one chat's label association.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_chat_label(
        &self,
        label_id: &str,
        chat_jid: &str,
        labeled: bool,
    ) -> Result<(), StoreError> {
        if labeled {
            self.conn.execute(
                "INSERT OR IGNORE INTO chat_labels (label_id, chat_jid) VALUES (?1, ?2)",
                params![label_id, chat_jid],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM chat_labels WHERE label_id = ?1 AND chat_jid = ?2",
                params![label_id, chat_jid],
            )?;
        }
        Ok(())
    }

    /// Every message label association, as (label id, chat
    /// JID, message id) triples in label order.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn message_labels(&self) -> Result<Vec<(String, String, String)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT label_id, chat_jid, message_id FROM message_labels
             ORDER BY label_id, chat_jid, message_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Sets or clears one message's label association.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_message_label(
        &self,
        label_id: &str,
        chat_jid: &str,
        message_id: &str,
        labeled: bool,
    ) -> Result<(), StoreError> {
        if labeled {
            self.conn.execute(
                "INSERT OR IGNORE INTO message_labels (label_id, chat_jid, message_id)
                 VALUES (?1, ?2, ?3)",
                params![label_id, chat_jid, message_id],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM message_labels
                 WHERE label_id = ?1 AND chat_jid = ?2 AND message_id = ?3",
                params![label_id, chat_jid, message_id],
            )?;
        }
        Ok(())
    }

    /// Every synced business quick reply in the archive
    /// (schema v14), in id order.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn quick_replies(&self) -> Result<Vec<backend::LiveQuickReply>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, shortcut, message, keywords, count FROM quick_replies ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            let keywords_json: String = row.get(3)?;
            Ok(backend::LiveQuickReply {
                id: row.get(0)?,
                shortcut: row.get(1)?,
                message: row.get(2)?,
                keywords: serde_json::from_str(&keywords_json).unwrap_or_default(),
                count: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Inserts or replaces one quick reply.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_quick_reply(&self, reply: &backend::LiveQuickReply) -> Result<(), StoreError> {
        // Serializing a string list cannot fail in
        // practice; the fallback keeps the write total.
        let keywords_json =
            serde_json::to_string(&reply.keywords).unwrap_or_else(|_| "[]".to_owned());
        self.conn.execute(
            "INSERT INTO quick_replies (id, shortcut, message, keywords, count)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET shortcut = ?2, message = ?3, keywords = ?4, count = ?5",
            params![reply.id, reply.shortcut, reply.message, keywords_json, reply.count],
        )?;
        Ok(())
    }

    /// Deletes one quick reply.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_quick_reply(&self, id: &str) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM quick_replies WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Records one completed call in the call history. The
    /// protocol call ID is unique: recording the same call twice
    /// (its end event and a missed-call event can both report it)
    /// keeps the first record and reports `Ok(None)`. On a fresh
    /// record, returns its archive row ID.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn record_call(&self, record: &backend::CallRecord) -> Result<Option<u64>, StoreError> {
        let changed = self.conn.execute(
            "INSERT OR IGNORE INTO calls
                (call_id, chat_jid, video, outgoing, missed, duration_secs, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                record.call_id,
                record.chat_jid,
                i64::from(record.video),
                i64::from(record.outgoing),
                i64::from(record.missed),
                i64::from(record.duration_secs),
                record.started_at,
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.note_write_commit();
        let rowid = self.conn.last_insert_rowid();
        Ok(u64::try_from(rowid).ok())
    }

    /// The recorded call history, newest first (by ring/placement
    /// time; ties break toward the most recently recorded).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn call_history(&self) -> Result<Vec<backend::CallRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, call_id, chat_jid, video, outgoing, missed, duration_secs, started_at
             FROM calls ORDER BY started_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(backend::CallRecord {
                id: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                call_id: row.get(1)?,
                chat_jid: row.get(2)?,
                video: row.get::<_, i64>(3)? != 0,
                outgoing: row.get::<_, i64>(4)? != 0,
                missed: row.get::<_, i64>(5)? != 0,
                duration_secs: u32::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
                started_at: row.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// A portable JSON export of the whole archive (used by
    /// support exports).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn export_json(&self) -> Result<String, StoreError> {
        let mut chats_json = Vec::new();
        for chat in self.chats()? {
            let mut messages_json = Vec::new();
            for (msg, flags) in self.messages(&chat.jid)? {
                messages_json.push(serde_json::json!({
                    "id": msg.id,
                    "sender": msg.sender,
                    "body": msg.body,
                    "timestamp": msg.timestamp,
                    "from_me": msg.from_me,
                    "flags": flags,
                }));
            }
            chats_json.push(serde_json::json!({
                "jid": chat.jid,
                "title": chat.title,
                "messages": messages_json,
            }));
        }
        serde_json::to_string(&serde_json::json!({ "chats": chats_json }))
            .map_err(|e| StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
    }
}

/// Whether a display string is a raw identifier rather than a
/// name: nine or more characters, all digits. The SQL guards in
/// this module express the same predicate with GLOB; the two must
/// stay in step.
fn is_raw_identifier(text: &str) -> bool {
    text.len() >= 9 && text.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a display string is the masked form of an identifier
/// (see [`masked_identifier`]): an optional `+`, three digits,
/// the bullet separator and the last four digits. Since the
/// backend started masking its unresolved fallbacks,
/// a masked string is a placeholder exactly like the raw form:
/// the guards treat both as "not yet a name", so a chat or a
/// sender labelled with a mask can still heal to a real name.
/// The SQL guards express this as `LIKE '% ••• %'`.
fn is_masked_identifier(text: &str) -> bool {
    let digits = text.strip_prefix('+').unwrap_or(text);
    if let Some((head, tail)) = digits.split_once(" ••• ") {
        if head.len() == 3
            && head.bytes().all(|b| b.is_ascii_digit())
            && tail.len() == 4
            && tail.bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    is_server_masked_phone(text)
}

/// Whether a display string is a server-masked phone number:
/// a `+`, then only digits and mask glyphs, with at least four
/// digits and at least three mask glyphs. This is the shape
/// the WhatsApp server itself gives an unsaved contact in
/// history and participant payloads (country code and the
/// last two digits visible, every middle digit replaced by
/// one mask glyph whose codepoint varies by payload). It is
/// an unresolved placeholder exactly like the local masked
/// form. The SQL guards express it as a `+` prefix plus a
/// mask-glyph LIKE clause (see `rename_chat`).
fn is_server_masked_phone(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('+') else {
        return false;
    };
    let mut digits = 0usize;
    let mut masks = 0usize;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if matches!(c, '•' | '∙' | '․' | '·' | '●' | '∗' | '█') {
            masks += 1;
        } else {
            return false;
        }
    }
    digits >= 4 && masks >= 3
}

/// The exact server-masked forms a JID's user part can wear:
/// the first two and last two digits with every middle digit
/// replaced by one mask glyph, for each glyph spelling the
/// payloads use. Value-matched rewrites (a chat's preview
/// sender) compare against these so one person's mask can
/// never be confused with another's.
fn server_masked_candidates(user: &str) -> Vec<String> {
    if user.len() < 7 || !user.bytes().all(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    ['•', '∙', '․', '█', '·', '●', '∗']
        .into_iter()
        .map(|glyph| {
            format!(
                "+{}{}{}",
                &user[..2],
                glyph.to_string().repeat(user.len() - 4),
                &user[user.len() - 2..]
            )
        })
        .collect()
}

/// Whether a display string is an unresolved placeholder: a raw
/// identifier or its masked form. Renames refuse both as the
/// incoming name and accept both as the state a name may
/// replace.
fn is_unresolved_title(text: &str) -> bool {
    is_raw_identifier(text) || is_masked_identifier(text)
}

/// The masked stand-in for a JID's user part, mirroring the app
/// member-row rule: first three and last four digits with the
/// bullet separator, a `+` only for phone-number JIDs. A user
/// part that is not a long digit string is returned unchanged.
fn masked_identifier(jid: &str) -> String {
    let user = jid.split('@').next().unwrap_or(jid);
    if user.len() < 7 || !user.bytes().all(|b| b.is_ascii_digit()) {
        return user.to_owned();
    }
    let masked = format!("{} ••• {}", &user[..3], &user[user.len() - 4..]);
    if jid.ends_with("@s.whatsapp.net") {
        format!("+{masked}")
    } else {
        masked
    }
}

fn kind_str(kind: LiveChatKind) -> &'static str {
    match kind {
        LiveChatKind::Dm => "dm",
        LiveChatKind::Group => "group",
        LiveChatKind::Channel => "channel",
        LiveChatKind::Broadcast => "broadcast",
    }
}

fn kind_of(s: &str) -> LiveChatKind {
    match s {
        "group" => LiveChatKind::Group,
        "channel" => LiveChatKind::Channel,
        "broadcast" => LiveChatKind::Broadcast,
        _ => LiveChatKind::Dm,
    }
}
