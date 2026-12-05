//! The message write path and message reads. This module
//! is the single owner of the message write path (the drain
//! path): every write of a message row lands here.

use super::*;

mod batch_write;

impl Store {
    /// Inserts or replaces a message row. `flags` is a bitfield of
    /// the `FLAG_*` constants (deleted, starred, pinned states).
    /// On a rewrite the stored word is the floor: bits the row
    /// already carries survive a rewrite whose word lacks them,
    /// so changing a bit after the fact goes through
    /// [`Store::update_message_flag`], never through a rewrite
    /// with a partial word.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn upsert_message(&self, msg: &LiveMessage, flags: i64) -> Result<(), StoreError> {
        self.note_revision();
        Self::write_message(&self.conn, msg, flags)?;
        self.note_write_commit();
        Ok(())
    }

    /// Parses one message row's rich payload. A payload that
    /// does not decode is a loud failure, never a silent
    /// default: treating it as empty would erase the row's
    /// references and thumbnails on the next rewrite.
    pub(crate) fn parse_message_data(
        text: &str,
        chat_jid: &str,
        id: &str,
    ) -> Result<MessageData, StoreError> {
        serde_json::from_str(text).map_err(|_| StoreError::CorruptData {
            chat_jid: chat_jid.to_owned(),
            id: id.to_owned(),
        })
    }

    /// The flag word the archive holds for one message, or
    /// 0 when it holds no row: the archive is the keep
    /// state of record, and a caller whose session flag map
    /// has no entry for the message (it was never seeded
    /// this session, or the retention trim took it) reads
    /// the word here instead of assuming none.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn message_flags(&self, chat_jid: &str, id: &str) -> Result<i64, StoreError> {
        Self::read_message_flags(&self.conn, chat_jid, id)
    }

    /// Reads one message row's stored flag word, or 0 when
    /// the row does not exist.
    fn read_message_flags(conn: &Connection, chat_jid: &str, id: &str) -> Result<i64, StoreError> {
        use rusqlite::OptionalExtension;
        // Cached statement: this read runs once per message
        // write and once per app-side flag fold, so re-parsing
        // the SQL on every call was a measurable share of a
        // history-sync burst's cost (see the first-sync profile
        // on t3z4/fix-first-sync).
        let mut stmt =
            conn.prepare_cached("SELECT flags FROM messages WHERE chat_jid = ?1 AND id = ?2")?;
        let flags: Option<i64> =
            stmt.query_row(params![chat_jid, id], |row| row.get(0)).optional()?;
        Ok(flags.unwrap_or(0))
    }

    /// Reads and parses one message row's rich payload, or
    /// `None` when the row does not exist or carries none.
    fn read_message_data(
        conn: &Connection,
        chat_jid: &str,
        id: &str,
    ) -> Result<Option<MessageData>, StoreError> {
        use rusqlite::OptionalExtension;
        // Cached statement, like `read_message_flags`: this
        // read runs on every message write.
        let mut stmt =
            conn.prepare_cached("SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2")?;
        let data_text: Option<String> = stmt
            .query_row(params![chat_jid, id], |row| row.get::<_, Option<String>>(0))
            .optional()?
            .flatten();
        match data_text {
            Some(text) => Ok(Some(Self::parse_message_data(&text, chat_jid, id)?)),
            None => Ok(None),
        }
    }

    /// The single-row write behind [`Store::upsert_message`] and
    /// [`Store::upsert_messages`], against any connection handle
    /// (the store's own, or a transaction borrowing it).
    fn write_message(conn: &Connection, msg: &LiveMessage, flags: i64) -> Result<(), StoreError> {
        // A view-once message's caption is part of its sealed
        // payload: the live mirror keeps it (the viewer shows it
        // with the media itself), but the archive must not. A
        // view-once row is stored with an empty body and an
        // empty kind caption; the kind and the view-once flag
        // survive, so after a restart the message still renders
        // as the view-once placeholder, with no caption left to
        // leak. Rows written before this rule are scrubbed by
        // the one-time pass in `init` (they are identifiable:
        // the flag is part of the stored data).
        let stored_kind = match &msg.kind {
            backend::LiveMessageKind::Text => None,
            backend::LiveMessageKind::Media { media, seconds, size_bytes, .. } if msg.view_once => {
                Some(backend::LiveMessageKind::Media {
                    media: *media,
                    caption: String::new(),
                    seconds: *seconds,
                    size_bytes: *size_bytes,
                })
            }
            other => Some(other.clone()),
        };
        let stored_body = if msg.view_once { "" } else { msg.body.as_str() };
        // A poll's tallies, my votes and per-voter ballots are
        // aggregated state the app builds from vote events; a
        // re-delivered creation payload always carries zero
        // counts and no ballots, so letting it overwrite the row
        // would erase every vote the poll has collected. When the
        // stored row already holds this poll, its tally state and
        // ballots survive the rewrite (the creation's own fields
        // still refresh), and a secret or creator the rewrite
        // does not carry falls back to the stored one.
        let mut stored_kind = stored_kind;
        // One fetch of the stored row serves every merge leg
        // below (thumbnail preservation, delivery floor, flag
        // floor, poll and event merges): this write used to run
        // a separate SELECT for the payload and another for the
        // flag word on every row, and a history-sync burst pays
        // that per message. A corrupt stored payload fails
        // the rewrite before any leg runs (see below), so the
        // legs can each read the row as they need it.
        let (existing_text, stored_flags) = {
            use rusqlite::OptionalExtension;
            let mut stmt = conn.prepare_cached(
                "SELECT data, flags FROM messages WHERE chat_jid = ?1 AND id = ?2",
            )?;
            let row: Option<(Option<String>, i64)> = stmt
                .query_row(params![msg.chat_jid, msg.id], |row| {
                    Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
                })
                .optional()?;
            match row {
                Some((text, flags)) => (text, flags),
                None => (None, 0),
            }
        };
        let parse_existing = |text: &str| Self::parse_message_data(text, &msg.chat_jid, &msg.id);
        existing_text.as_deref().map(parse_existing).transpose()?; // a corrupt stored payload refuses the rewrite: replaying it as text would silently erase what it held
                                                                   // A fetched poster lands in the archive through
                                                                   // set_video_thumbnail, not through the message mirror
                                                                   // (whose thumbnail field stays empty for a video whose
                                                                   // payload carried none). A later rewrite of the row (a
                                                                   // reaction, an edit) must not erase the poster the fetch
                                                                   // archived: when the incoming message carries no
                                                                   // thumbnail, the stored one survives.
        let preserved_thumbnail = if msg.video_thumbnail.is_none()
            && matches!(
                msg.kind,
                backend::LiveMessageKind::Media { media: backend::MediaKind::Video, .. }
            ) {
            match &existing_text {
                Some(text) => parse_existing(text)?.video_thumbnail,
                None => None,
            }
        } else {
            None
        };
        // Delivery is synced state: a rewrite carrying a lesser
        // (or no) state must never lower what the archive knows.
        let stored_delivery = existing_text
            .as_deref()
            .and_then(|text| parse_existing(text).ok())
            .and_then(|data| data.delivery);
        let delivery = backend::DeliveryState::max_opt(msg.delivery, stored_delivery);
        // The flag word is floored by the stored word the same
        // way. The bits are user state the archive holds (a
        // star, a pin, a keep, a deletion), and the word a
        // caller passes is resolved from the caller's own view:
        // for a message the session no longer retains, that
        // view is the flag map's empty base, zero. Writing the
        // zero wholesale would silently clear bits the stored
        // row carries, including bits the incoming message
        // does not even model (no LiveMessage field carries
        // the keep state, so every rewrite of a kept row would
        // unkeep it). Callers that mean to change a bit do it
        // through `update_message_flag`, one bit at a time, so
        // the floor costs no legitimate clear; it closes the
        // entry-less clobber.
        let flags = flags | stored_flags;
        let mut poll_ballots: Vec<(String, Vec<usize>)> = msg.poll_ballots.clone();
        let existing_poll = if matches!(stored_kind, Some(backend::LiveMessageKind::Poll { .. })) {
            match &existing_text {
                Some(text) => Some(parse_existing(text)?).filter(|data| {
                    matches!(data.kind, Some(backend::LiveMessageKind::Poll { .. }))
                }),
                None => None,
            }
        } else {
            None
        };
        if let Some(existing) = &existing_poll {
            if let (
                Some(backend::LiveMessageKind::Poll {
                    options: old_options,
                    my_votes: old_mine,
                    ..
                }),
                Some(backend::LiveMessageKind::Poll { options, my_votes, .. }),
            ) = (&existing.kind, &mut stored_kind)
            {
                if options.len() == old_options.len() {
                    *options = old_options.clone();
                }
                *my_votes = old_mine.clone();
            }
            poll_ballots = existing.poll_ballots.clone();
        }
        // Events merge like polls: a rewrite of the creation
        // (a history re-sync, an echo) carries no responses, so
        // the archived tallies, my answer and the ballots are
        // the state of record and survive it.
        let mut event_ballots: Vec<(String, backend::EventRsvp)> = msg.event_ballots.clone();
        let existing_event = if matches!(stored_kind, Some(backend::LiveMessageKind::Event { .. }))
        {
            match &existing_text {
                Some(text) => Some(parse_existing(text)?).filter(|data| {
                    matches!(data.kind, Some(backend::LiveMessageKind::Event { .. }))
                }),
                None => None,
            }
        } else {
            None
        };
        if let Some(existing) = &existing_event {
            if let (
                Some(backend::LiveMessageKind::Event {
                    going: old_going,
                    maybe: old_maybe,
                    not_going: old_not_going,
                    my_rsvp: old_mine,
                    ..
                }),
                Some(backend::LiveMessageKind::Event { going, maybe, not_going, my_rsvp, .. }),
            ) = (&existing.kind, &mut stored_kind)
            {
                *going = *old_going;
                *maybe = *old_maybe;
                *not_going = *old_not_going;
                *my_rsvp = *old_mine;
            }
            event_ballots = existing.event_ballots.clone();
        }
        // Reactions merge like polls: a rewrite of the creation
        // (a history re-sync, a receipt-driven re-upsert) carries
        // no reactions, because reactions arrive as their own
        // updates and are archived through
        // `set_message_reactions`. Letting the rewrite's empty
        // summary overwrite the row would erase every reaction
        // the message has collected, so the archived summary
        // survives a rewrite that states none; a rewrite that
        // states one (a channel aggregate) wins, and my own
        // reaction falls back to the stored one the same way.
        let stored_reactions = Self::read_message_data(conn, &msg.chat_jid, &msg.id).ok().flatten();
        let reactions = if msg.reactions.is_empty() {
            stored_reactions.as_ref().map(|data| data.reactions.clone()).unwrap_or_default()
        } else {
            msg.reactions.clone()
        };
        let my_reaction = msg
            .my_reaction
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.my_reaction.clone()));
        // Media re-download references merge the same way: they
        // are extracted from the original wire payload, and a
        // rewrite of the creation whose payload is incomplete
        // (the extractors refuse a partial reference) carries
        // none. Letting the rewrite's empty reference overwrite
        // the row would erase the only archived copy, and the
        // media would be stranded in every later session with
        // "no stored download reference", so a reference the
        // rewrite does not carry falls back to the stored one;
        // a reference it does carry (a re-delivered payload)
        // wins. The view-once spends are unaffected: they clear
        // through `clear_*_ref`, not through a rewrite, and a
        // view-once upsert never carries a reference at all.
        let photo_ref = msg
            .photo_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.photo_ref.clone()));
        let voice_ref = msg
            .voice_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.voice_ref.clone()));
        let video_ref = msg
            .video_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.video_ref.clone()));
        let poster_ref = msg
            .poster_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.poster_ref.clone()));
        let sticker_ref = msg
            .sticker_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.sticker_ref.clone()));
        let document_ref = msg
            .document_ref
            .clone()
            .or_else(|| stored_reactions.as_ref().and_then(|data| data.document_ref.clone()));
        let data = MessageData {
            kind: stored_kind,
            sender_jid: msg.sender_jid.clone(),
            reactions,
            my_reaction,
            quoted_sender: msg.quoted_sender.clone(),
            quoted_body: msg.quoted_body.clone(),
            link_preview: msg.link_preview.clone(),
            edited: msg.edited,
            forwarded: msg.forwarded,
            forwarding_score: msg.forwarding_score,
            view_once: msg.view_once,
            photo_ref,
            voice_ref,
            video_ref,
            video_thumbnail: msg.video_thumbnail.clone().or(preserved_thumbnail),
            poster_ref,
            video_width: msg.video_width,
            video_height: msg.video_height,
            voice_waveform: msg.voice_waveform.clone(),
            mentions: msg.mentions.clone(),
            photo_thumbnail: msg.photo_thumbnail.clone(),
            sticker_ref,
            gif_playback: msg.gif_playback,
            sticker_animated: msg.sticker_animated,
            sticker_lottie: msg.sticker_lottie,
            sticker_thumbnail: msg.sticker_thumbnail.clone(),
            document_ref,
            document_name: msg.document_name.clone(),
            document_page_count: msg.document_page_count,
            document_thumbnail: msg.document_thumbnail.clone(),
            location_thumbnail: msg.location_thumbnail.clone(),
            verified_name: msg.sender_verified_name.clone(),
            delivery,
            poll_secret: msg
                .poll_secret
                .clone()
                .or_else(|| existing_poll.as_ref().and_then(|data| data.poll_secret.clone())),
            poll_creator: msg
                .poll_creator
                .clone()
                .or_else(|| existing_poll.as_ref().and_then(|data| data.poll_creator.clone())),
            poll_ballots,
            event_secret: msg
                .event_secret
                .clone()
                .or_else(|| existing_event.as_ref().and_then(|data| data.event_secret.clone())),
            event_creator: msg
                .event_creator
                .clone()
                .or_else(|| existing_event.as_ref().and_then(|data| data.event_creator.clone())),
            event_ballots,
            comment_parent_id: msg.comment_parent_id.clone().or_else(|| {
                stored_reactions.as_ref().and_then(|data| data.comment_parent_id.clone())
            }),
        };
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let search_text = search_text_value(stored_body, &data);
        // Cached statement: this is the largest SQL text in the
        // store and it runs once per message write; re-parsing
        // it on every row was the single biggest measured share
        // of a history-sync burst's store cost.
        let mut stmt = conn.prepare_cached(
        "INSERT INTO messages (chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at, search_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(chat_jid, id) DO UPDATE SET
                sender = CASE WHEN excluded.sender IS NOT NULL
                                   AND (length(excluded.sender) >= 9 AND excluded.sender NOT GLOB '*[^0-9]*')
                                   AND messages.sender IS NOT NULL
                                   AND NOT (length(messages.sender) >= 9 AND messages.sender NOT GLOB '*[^0-9]*')
                              THEN messages.sender ELSE excluded.sender END,
                body = excluded.body,
                timestamp = excluded.timestamp,
                from_me = excluded.from_me,
                data = excluded.data,
                flags = excluded.flags,
                expires_at = excluded.expires_at,
                search_text = excluded.search_text",
    )?;
        stmt.execute(params![
            msg.chat_jid,
            msg.id,
            msg.sender,
            stored_body,
            msg.timestamp,
            i64::from(msg.from_me),
            data_json,
            flags,
            msg.expires_at,
            search_text,
        ])?;
        Ok(())
    }

    /// Deletes one stored message. Returns whether a row
    /// existed. The deletion is physical, not just logical:
    /// `secure_delete` zeroes the freed page in the database
    /// file, and the WAL is truncated so the frames written
    /// before the deletion do not keep the body for the rest
    /// of the session. (The freed page itself is dropped by
    /// the next mass deletion's VACUUM.) Single deletions like
    /// a delete-for-me landing from another device take this
    /// path; the disappearing-messages expiry pass removes its
    /// whole catch through [`Store::delete_messages`] instead,
    /// so a pass pays one commit and one reclaim, not one per
    /// message.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_message(&self, chat_jid: &str, id: &str) -> Result<bool, StoreError> {
        self.note_revision();
        let changed = self.conn.execute(
            "DELETE FROM messages WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id],
        )?;
        if changed > 0 {
            self.checkpoint_truncate()?;
        }
        Ok(changed > 0)
    }

    /// Deletes many stored messages, given as (chat JID,
    /// message id) pairs, in a single transaction, and
    /// reclaims what they freed (WAL truncation plus VACUUM;
    /// see [`Store::delete_chat`] for why mass deletions pay
    /// for the rewrite). Returns how many rows existed. An
    /// empty batch is a no-op, matching
    /// [`Store::upsert_messages`].
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_messages(&self, keys: &[(String, String)]) -> Result<usize, StoreError> {
        self.note_revision();
        if keys.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut deleted = 0;
        for (chat_jid, id) in keys {
            deleted += tx.execute(
                "DELETE FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
            )?;
        }
        tx.commit()?;
        if deleted > 0 {
            self.reclaim_deleted()?;
        }
        Ok(deleted)
    }

    /// Deletes every stored message whose disappearing timer
    /// has run out: `expires_at` set and at or before `now`
    /// (Unix seconds, the same clock
    /// [`core::model::Message::is_expired`] reads), with the
    /// kept bit clear. A kept message is the
    /// one exemption the feature itself defines: its owner
    /// chose to keep it past its timer, so it survives until
    /// they remove it.
    ///
    /// This pass is the archive-side half of expiry. The app's
    /// expiry mechanisms work from the session mirror, so a row
    /// the mirror no longer retains (older than the seed and
    /// retention window) is registered nowhere and no mirror
    /// check can ever reach it; left to those mechanisms alone
    /// it would stay in the archive, readable in every
    /// archive-fed surface, for as long as the archive lives.
    /// Deleting by the row's own stamp here makes the archive
    /// honor the timer on its own, independent of what any
    /// session happens to hold. A pass that removed anything
    /// reclaims the freed space like the other mass deletions:
    /// an expired body lingering in a free page would not be
    /// expiry. Returns the removed rows' (chat JID, message
    /// id) pairs: deleting a row is only half of expiry, and
    /// the caller removes each row's saved download and
    /// cached playback file by the identity returned here.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_expired_messages(&self, now: u64) -> Result<Vec<(String, String)>, StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        let mut removed: Vec<(String, String)> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT chat_jid, id FROM messages
                 WHERE expires_at != 0 AND expires_at <= ?1 AND (flags & ?2) = 0",
            )?;
            let rows = stmt
                .query_map(params![i64::try_from(now).unwrap_or(i64::MAX), FLAG_KEPT], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
            for row in rows {
                removed.push(row?);
            }
        }
        for (chat_jid, id) in &removed {
            tx.execute(
                "DELETE FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
            )?;
        }
        tx.commit()?;
        if !removed.is_empty() {
            self.reclaim_deleted_or_log("expiring messages");
        }
        Ok(removed)
    }

    /// Deletes a chat's stored messages while keeping the chat
    /// row itself. A chat cleared on another device empties
    /// here the way it empties there: `up_to` bounds the clear
    /// to messages stamped at or before it (Unix seconds;
    /// `None` clears everything), and `keep_starred` spares
    /// rows whose flags carry [`FLAG_STARRED`], the clearing
    /// device's keep-starred choice. Returns the removed
    /// rows' message ids: the caller removes each row's
    /// saved download and cached playback file by the
    /// identity returned here. A clear
    /// that removed anything reclaims the freed space like
    /// [`Store::delete_chat`] does.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_chat_messages(
        &self,
        chat_jid: &str,
        keep_starred: bool,
        up_to: Option<i64>,
    ) -> Result<Vec<String>, StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        let mut removed: Vec<String> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id FROM messages
                 WHERE chat_jid = ?1
                   AND (?2 IS NULL OR timestamp <= ?2)
                   AND (?3 = 0 OR (flags & ?4) = 0)",
            )?;
            let rows = stmt.query_map(
                params![chat_jid, up_to, i64::from(keep_starred), FLAG_STARRED],
                |row| row.get::<_, String>(0),
            )?;
            for row in rows {
                removed.push(row?);
            }
        }
        tx.execute(
            "DELETE FROM messages
             WHERE chat_jid = ?1
               AND (?2 IS NULL OR timestamp <= ?2)
               AND (?3 = 0 OR (flags & ?4) = 0)",
            params![chat_jid, up_to, i64::from(keep_starred), FLAG_STARRED],
        )?;
        tx.commit()?;
        if !removed.is_empty() {
            self.reclaim_deleted_or_log("clearing chat messages");
        }
        Ok(removed)
    }

    /// Updates ONLY the flags bitfield of one stored message.
    /// Returns whether a row existed. This is the only correct way
    /// to star/pin/flag a message after the fact: a full re-upsert
    /// would have to rebuild the row from the UI model, which does
    /// not carry every stored field (a re-upsert would zero
    /// timestamps and erase quote, preview
    /// and view-once data).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_message_flags(
        &self,
        chat_jid: &str,
        id: &str,
        flags: i64,
    ) -> Result<bool, StoreError> {
        self.note_revision();
        let changed = self.conn.execute(
            "UPDATE messages SET flags = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, flags],
        )?;
        self.note_write_commit();
        Ok(changed > 0)
    }

    /// Applies a single flag bit to a stored row, leaving the
    /// rest of its flag word exactly as stored. The word a row
    /// carries is the archive's own record; a caller whose view
    /// of the word is partial (the app session's flag map holds
    /// no entry for a message its mirror no longer retains) must
    /// change one bit through here rather than rewrite a word
    /// it derived from that partial view, which would silently
    /// drop every other bit the row carries.
    /// Returns whether a row matched.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn update_message_flag(
        &self,
        chat_jid: &str,
        id: &str,
        bit: i64,
        on: bool,
    ) -> Result<bool, StoreError> {
        self.note_revision();
        let changed = if on {
            self.conn.execute(
                "UPDATE messages SET flags = flags | ?3 WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id, bit],
            )?
        } else {
            self.conn.execute(
                "UPDATE messages SET flags = flags & ~?3 WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id, bit],
            )?
        };
        self.note_write_commit();
        Ok(changed > 0)
    }

    /// Drops the stored photo reference of one message, leaving
    /// the rest of the row untouched. This is how a view-once
    /// photo's re-download capability ends: the reference is what
    /// makes the bytes fetchable, so once the single view has
    /// been spent the archive must not keep a way back to them.
    /// A message without a reference (or no such message) is a
    /// quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn clear_photo_ref(&self, chat_jid: &str, id: &str) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.photo_ref.is_none() && data.photo_thumbnail.is_none() {
            return Ok(());
        }
        data.photo_ref = None;
        // The thumbnail is part of the same sealed payload as
        // the reference: a spent view-once photo keeps neither.
        data.photo_thumbnail = None;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Replaces one poll's aggregated tally state: the per-option
    /// counts and my votes inside its stored kind, plus the
    /// per-voter ballots beside it. This is how a vote the app
    /// aggregated (from a backend vote event or a local vote)
    /// becomes durable without rewriting the whole message row.
    /// A message that is not an archived poll (or does not exist)
    /// is a quiet no-op. `counts` is in option order; a count list
    /// whose length disagrees with the poll's options is refused
    /// the same quiet way, since it cannot belong to this poll.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_poll_tally(
        &self,
        chat_jid: &str,
        id: &str,
        counts: &[u32],
        my_votes: &[usize],
        ballots: &[(String, Vec<usize>)],
    ) -> Result<(), StoreError> {
        let Some(mut data) = Self::read_message_data(&self.conn, chat_jid, id)? else {
            return Ok(());
        };
        let Some(backend::LiveMessageKind::Poll { options, my_votes: mine, .. }) = &mut data.kind
        else {
            return Ok(());
        };
        if counts.len() != options.len() {
            return Ok(());
        }
        for (entry, count) in options.iter_mut().zip(counts) {
            entry.1 = *count;
        }
        *mine = my_votes.to_vec();
        data.poll_ballots = ballots.to_vec();
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        self.note_write_commit();
        Ok(())
    }

    /// Records an event's aggregated state in the archive: the
    /// tallies, my own response, and the per-responder ballots
    /// they were computed from. The event counterpart of
    /// [`Store::set_poll_tally`], with the same contract: a
    /// message that is not an archived event is left alone.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    #[allow(clippy::too_many_arguments)]
    pub fn set_event_tally(
        &self,
        chat_jid: &str,
        id: &str,
        going: u32,
        maybe: u32,
        not_going: u32,
        my_rsvp: Option<backend::EventRsvp>,
        ballots: &[(String, backend::EventRsvp)],
    ) -> Result<(), StoreError> {
        let Some(mut data) = Self::read_message_data(&self.conn, chat_jid, id)? else {
            return Ok(());
        };
        let Some(backend::LiveMessageKind::Event {
            going: g,
            maybe: m,
            not_going: n,
            my_rsvp: mine,
            ..
        }) = &mut data.kind
        else {
            return Ok(());
        };
        *g = going;
        *m = maybe;
        *n = not_going;
        *mine = my_rsvp;
        data.event_ballots = ballots.to_vec();
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        self.note_write_commit();
        Ok(())
    }

    /// Replaces the descriptive fields of one stored event
    /// (an edit or a cancellation landing from the wire, or my
    /// own confirmed edit), leaving its tallies, my response
    /// and its ballots untouched. The body column and its
    /// search text move with the fields: the body is the
    /// event's preview text, so a rename or cancellation that
    /// left it stale would keep previewing and searching the
    /// pre-edit name after a restart. A message without any
    /// (or no such message) is a quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    #[allow(clippy::too_many_arguments)]
    pub fn set_event_fields(
        &self,
        chat_jid: &str,
        id: &str,
        name: &str,
        description: &str,
        start_time: i64,
        end_time: i64,
        location: &str,
        join_link: &str,
        scheduled_call: bool,
        extra_guests: bool,
        canceled: bool,
        body: &str,
    ) -> Result<(), StoreError> {
        let Some(mut data) = Self::read_message_data(&self.conn, chat_jid, id)? else {
            return Ok(());
        };
        let Some(backend::LiveMessageKind::Event {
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
        }) = &mut data.kind
        else {
            return Ok(());
        };
        *n = name.to_owned();
        *d = description.to_owned();
        *s = start_time;
        *e = end_time;
        *l = location.to_owned();
        *j = join_link.to_owned();
        *sc = scheduled_call;
        *eg = extra_guests;
        *c = canceled;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let search_text = search_text_value(body, &data);
        self.conn.execute(
            "UPDATE messages SET body = ?3, data = ?4, search_text = ?5 \
             WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, body, data_json, search_text],
        )?;
        Ok(())
    }

    /// Drops the stored video reference, thumbnail and poster
    /// reference of one message, leaving the rest of the row
    /// untouched. This is how a view-once video's re-download
    /// capability ends: the reference is what makes the bytes
    /// fetchable, and the thumbnail and poster are real frames
    /// of the sealed content, so once the single view has been
    /// spent the archive must keep none of them. A message
    /// without any (or no such message) is a quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn clear_video_ref(&self, chat_jid: &str, id: &str) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.video_ref.is_none() && data.video_thumbnail.is_none() && data.poster_ref.is_none() {
            return Ok(());
        }
        data.video_ref = None;
        data.video_thumbnail = None;
        data.poster_ref = None;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Clears one view-once voice message's re-download
    /// reference (and its waveform) from the archive when its
    /// single play has been spent: the reference is what makes
    /// the bytes fetchable, and the waveform is the sealed
    /// audio's own shape, so once the play has been spent the
    /// archive must keep neither. A message without any (or no
    /// such message) is a quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn clear_voice_ref(&self, chat_jid: &str, id: &str) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.voice_ref.is_none() && data.voice_waveform.is_none() {
            return Ok(());
        }
        data.voice_ref = None;
        data.voice_waveform = None;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Clears one view-once sticker message's re-download
    /// reference from the archive when its single view has been
    /// spent. A message without one (or no such message) is a
    /// quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn clear_sticker_ref(&self, chat_jid: &str, id: &str) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.sticker_ref.is_none() {
            return Ok(());
        }
        data.sticker_ref = None;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Clears one view-once document message's re-download
    /// reference from the archive. A message without one (or no
    /// such message) is a quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn clear_document_ref(&self, chat_jid: &str, id: &str) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.document_ref.is_none() {
            return Ok(());
        }
        data.document_ref = None;
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Stores fetched poster bytes as one message's video
    /// thumbnail, leaving the rest of the row untouched. The
    /// poster a video's payload did not embed is downloaded on
    /// demand; archiving it with the message means later
    /// sessions present the video's own frame without fetching
    /// again, exactly like an embedded thumbnail. A message
    /// that is not archived is a quiet no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_video_thumbnail(
        &self,
        chat_jid: &str,
        id: &str,
        thumbnail: &[u8],
    ) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        if data.video_thumbnail.as_deref() == Some(thumbnail) {
            return Ok(());
        }
        data.video_thumbnail = Some(thumbnail.to_vec());
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Replaces the CDN path of a message's archived media
    /// reference (photo, voice, video, or sticker, whichever it
    /// carries) with a fresh one. The media-retry flow returns a
    /// new path when the author's device re-uploads expired
    /// media; persisting it means later sessions download
    /// directly instead of recovering again. A message without
    /// a reference, or one that is not archived, is a no-op.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn update_media_direct_path(
        &self,
        chat_jid: &str,
        id: &str,
        direct_path: &str,
    ) -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let data_text: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let Some(data_text) = data_text else { return Ok(()) };
        let mut data: MessageData = Self::parse_message_data(&data_text, chat_jid, id)?;
        let mut changed = false;
        if let Some(reference) = &mut data.photo_ref {
            reference.direct_path = direct_path.to_owned();
            changed = true;
        }
        if let Some(reference) = &mut data.voice_ref {
            reference.direct_path = direct_path.to_owned();
            changed = true;
        }
        if let Some(reference) = &mut data.video_ref {
            reference.direct_path = direct_path.to_owned();
            changed = true;
        }
        if let Some(reference) = &mut data.sticker_ref {
            reference.direct_path = direct_path.to_owned();
            changed = true;
        }
        if !changed {
            return Ok(());
        }
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?3 WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id, data_json],
        )?;
        Ok(())
    }

    /// Whether a message is archived under this chat and ID.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn has_message(&self, chat_jid: &str, id: &str) -> Result<bool, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE chat_jid = ?1 AND id = ?2",
            params![chat_jid, id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// All archived messages of one chat, oldest first, each with
    /// its flags bitfield.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn messages(&self, chat_jid: &str) -> Result<Vec<(LiveMessage, i64)>, StoreError> {
        Ok(self.messages_reporting(chat_jid)?.0)
    }

    /// The newest archived message in a chat and its flags,
    /// if any: the preview recompute for a chat the mirror
    /// holds no row for reads the newest rows instead of the
    /// whole chat. Rows whose payload does not decode are
    /// skipped, the [`Store::messages_reporting`] convention,
    /// so a corrupt newest row cannot erase the preview of
    /// the survivor under it. The flags ride along because
    /// the preview must honor the deleted tombstone, whose
    /// body column still carries the revoked text. Ties on
    /// the stamp break by row id, the order
    /// [`Store::messages_reporting`] sorts by.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn newest_message(&self, chat_jid: &str) -> Result<Option<(LiveMessage, i64)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at
             FROM messages WHERE chat_jid = ?1 ORDER BY timestamp DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![chat_jid], Self::message_row)?;
        for row in rows {
            let (msg, flags) = row?;
            if msg.sender_jid.as_deref() != Some("\u{1}corrupt") {
                return Ok(Some((msg, flags)));
            }
        }
        Ok(None)
    }

    /// Converts one messages-table row (the column order every
    /// message SELECT in this module uses) into the message and
    /// its flags. A row whose rich payload does not decode is
    /// marked by a sentinel sender JID the callers filter out:
    /// the row is skipped, never silently emptied.
    fn message_row(row: &rusqlite::Row<'_>) -> Result<(LiveMessage, i64), rusqlite::Error> {
        let chat_jid: String = row.get(0)?;
        let row_id: String = row.get(1)?;
        let data_text: Option<String> = row.get(6)?;
        let data: MessageData = match data_text.as_deref() {
            Some(text) => match Self::parse_message_data(text, &chat_jid, &row_id) {
                Ok(data) => data,
                Err(_) => MessageData {
                    sender_jid: Some("\u{1}corrupt".to_owned()),
                    ..MessageData::default()
                },
            },
            None => MessageData::default(),
        };
        let mut msg = LiveMessage::text(
            row_id,
            chat_jid,
            row.get(2)?,
            row.get::<_, String>(3)?,
            row.get(4)?,
            row.get::<_, i64>(5)? != 0,
        );
        msg.kind = data.kind.unwrap_or(backend::LiveMessageKind::Text);
        msg.sender_jid = data.sender_jid;
        msg.reactions = data.reactions;
        msg.my_reaction = data.my_reaction;
        msg.quoted_sender = data.quoted_sender;
        msg.quoted_body = data.quoted_body;
        msg.link_preview = data.link_preview;
        msg.edited = data.edited;
        msg.forwarded = data.forwarded;
        msg.forwarding_score = data.forwarding_score;
        msg.view_once = data.view_once;
        msg.photo_ref = data.photo_ref;
        msg.voice_ref = data.voice_ref;
        msg.video_ref = data.video_ref;
        msg.video_thumbnail = data.video_thumbnail;
        msg.poster_ref = data.poster_ref;
        msg.video_width = data.video_width;
        msg.video_height = data.video_height;
        msg.voice_waveform = data.voice_waveform;
        msg.mentions = data.mentions;
        msg.photo_thumbnail = data.photo_thumbnail;
        msg.sticker_ref = data.sticker_ref;
        msg.gif_playback = data.gif_playback;
        msg.sticker_animated = data.sticker_animated;
        msg.sticker_lottie = data.sticker_lottie;
        msg.sticker_thumbnail = data.sticker_thumbnail;
        msg.document_ref = data.document_ref;
        msg.document_name = data.document_name;
        msg.document_page_count = data.document_page_count;
        msg.document_thumbnail = data.document_thumbnail;
        msg.location_thumbnail = data.location_thumbnail;
        msg.sender_verified_name = data.verified_name;
        msg.delivery = data.delivery;
        msg.poll_secret = data.poll_secret;
        msg.poll_creator = data.poll_creator;
        msg.poll_ballots = data.poll_ballots;
        msg.event_secret = data.event_secret;
        msg.event_creator = data.event_creator;
        msg.event_ballots = data.event_ballots;
        msg.comment_parent_id = data.comment_parent_id;
        msg.expires_at = row.get(8)?;
        let flags: i64 = row.get(7)?;
        Ok((msg, flags))
    }

    /// One bounded page of a chat's archived messages strictly
    /// before a boundary row, newest page last: the rows the
    /// in-RAM mirror pages in when the user scrolls past the
    /// retained window. The boundary is the
    /// (timestamp, id) pair the full read orders by, so a page
    /// never repeats the boundary row and never skips a row
    /// that shares its timestamp. Served by the
    /// (chat_jid, timestamp) index with a hard LIMIT per
    /// window, so the cost is the page, not the chat. Rows
    /// whose rich payload does not decode are skipped, as in
    /// [`Store::messages`]: windows keep fetching below the
    /// last row seen until `limit` valid rows are collected
    /// or the rows run out, so a corrupt row cannot shorten
    /// the page. Returned in ascending order, ready to prepend.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn messages_before(
        &self,
        chat_jid: &str,
        before_ts: i64,
        before_id: &str,
        limit: usize,
    ) -> Result<Vec<(LiveMessage, i64)>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut cursor_ts = before_ts;
        let mut cursor_id = before_id.to_owned();
        loop {
            let remaining = limit - out.len();
            if remaining == 0 {
                break;
            }
            let mut stmt = self.conn.prepare(
                "SELECT chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at
                 FROM messages WHERE chat_jid = ?1
                   AND (timestamp < ?2 OR (timestamp = ?2 AND id < ?3))
                 ORDER BY timestamp DESC, id DESC LIMIT ?4",
            )?;
            let rows = stmt.query_map(
                params![chat_jid, cursor_ts, cursor_id.as_str(), remaining as i64],
                Self::message_row,
            )?;
            let mut seen = 0usize;
            let mut last: Option<(i64, String)> = None;
            for row in rows {
                let (msg, flags) = row?;
                seen += 1;
                last = Some((msg.timestamp, msg.id.clone()));
                if msg.sender_jid.as_deref() == Some("\u{1}corrupt") {
                    continue;
                }
                out.push((msg, flags));
            }
            match last {
                Some((ts, id)) if seen == remaining => {
                    cursor_ts = ts;
                    cursor_id = id;
                }
                _ => break,
            }
        }
        out.reverse();
        Ok(out)
    }

    /// [`Store::messages`] with the load report: the IDs of
    /// rows whose rich payload did not decode. Those rows are
    /// skipped (the rest of the chat loads), and the caller
    /// surfaces the loss instead of the archive silently
    /// coming back short.
    pub fn messages_reporting(&self, chat_jid: &str) -> Result<MessagesReport, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at
             FROM messages WHERE chat_jid = ?1 ORDER BY timestamp ASC, id ASC",
        )?;
        let mut skipped: Vec<String> = Vec::new();
        let rows = stmt.query_map(params![chat_jid], Self::message_row)?;
        let mut out = Vec::new();
        for row in rows {
            let (msg, flags) = row?;
            if msg.sender_jid.as_deref() == Some("\u{1}corrupt") {
                skipped.push(msg.id.clone());
                continue;
            }
            out.push((msg, flags));
        }
        Ok((out, skipped))
    }

    /// Sets one message's archived delivery state, monotonically:
    /// a lesser state never overwrites a greater one. Used by the
    /// live receipt path, which advances ticks without a full
    /// message rewrite.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a corrupt payload.
    pub fn set_message_delivery(
        &self,
        chat_jid: &str,
        id: &str,
        delivery: backend::DeliveryState,
    ) -> Result<bool, StoreError> {
        let written = Self::write_message_delivery(&self.conn, chat_jid, id, delivery)?;
        if written {
            self.note_write_commit();
        }
        Ok(written)
    }

    /// Re-keys one archived message row from `old_id` to
    /// `new_id`: a send whose wire ID the library assigned (a
    /// channel comment) files its pending archive row under the
    /// app-minted ID, and the confirmation naming the assigned
    /// ID migrates the row, so the pending row does not stay
    /// `Sending` forever under a name nothing will ever use.
    /// When a row already exists under `new_id` (the backend's
    /// own upsert of the confirmed message landed first), the
    /// stale minted row is deleted instead, but its flags are
    /// carried to the confirmed row first: a star or pin the
    /// user set on the pending send was written under the
    /// minted ID, and deleting the row without its flags
    /// would silently drop the user's mark at confirmation.
    /// Returns false when no row sits under `old_id`.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn rekey_message(
        &self,
        chat_jid: &str,
        old_id: &str,
        new_id: &str,
    ) -> Result<bool, StoreError> {
        if old_id == new_id {
            return Ok(false);
        }
        let target_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid = ?1 AND id = ?2)",
            params![chat_jid, new_id],
            |row| row.get(0),
        )?;
        let changed = if target_exists {
            self.conn.execute(
                "UPDATE messages SET flags = flags | COALESCE((SELECT flags FROM messages WHERE chat_jid = ?1 AND id = ?2), 0) WHERE chat_jid = ?1 AND id = ?3",
                params![chat_jid, old_id, new_id],
            )?;
            self.conn.execute(
                "DELETE FROM messages WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, old_id],
            )?
        } else {
            self.conn.execute(
                "UPDATE messages SET id = ?3 WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, old_id, new_id],
            )?
        };
        if changed > 0 {
            self.note_write_commit();
            // The row's identity is content: a search or reload
            // keyed on the old ID no longer finds it, and the
            // duplicate-drop removes a row outright, so a
            // successful rekey advances the content revision
            // like the other renames do.
            self.note_revision();
            return Ok(true);
        }
        Ok(false)
    }

    /// Sets one archived message's body and edited mark: an
    /// edit that lands after the message's upsert was
    /// archived updates the row in place, so a restart
    /// reloads the edited body instead of silently
    /// reverting to the pre-edit one. Returns false when
    /// the message has no archived row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a corrupt payload.
    pub fn set_message_body(
        &self,
        chat_jid: &str,
        id: &str,
        body: &str,
    ) -> Result<bool, StoreError> {
        self.note_revision();
        let written = Self::write_message_body(&self.conn, chat_jid, id, body)?;
        if written {
            self.note_write_commit();
        }
        Ok(written)
    }

    /// Sets one archived message's reaction summary and my own
    /// reaction: reactions arrive as their own updates, never on
    /// a message upsert, so this is the only path that archives
    /// them; without it a restart reloads the message with no
    /// reactions no matter how many it collected. The summary is
    /// written exactly (an empty summary clears the row's
    /// reactions: the last actor removing theirs is a real
    /// state, not silence). Returns false when the message has
    /// no archived row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a corrupt payload.
    pub fn set_message_reactions(
        &self,
        chat_jid: &str,
        id: &str,
        reactions: &[(String, u32)],
        my_reaction: Option<&str>,
    ) -> Result<bool, StoreError> {
        self.note_revision();
        let written =
            Self::write_message_reactions(&self.conn, chat_jid, id, reactions, my_reaction)?;
        if written {
            self.note_write_commit();
        }
        Ok(written)
    }

    /// Sets one message's archived delivery state EXACTLY,
    /// without the monotonic rule of [`Store::set_message_delivery`]:
    /// the caller is the app's own outbox recording a LOCAL
    /// transition of its own echo (Sending to Failed when a send
    /// is reported failed, Failed back to Sending on a resend).
    /// Both states share rank 0 because neither is evidence
    /// about the server, so the monotonic merge can never move
    /// between them; synced evidence (receipts, upserts) keeps
    /// going through the monotonic path, which advances a row
    /// out of either local state the moment it lands. A row
    /// already carrying a confirmed state (Sent or above) is
    /// never lowered by this setter: a late local transition
    /// must not erase evidence that already arrived.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a corrupt payload.
    pub fn set_local_delivery(
        &self,
        chat_jid: &str,
        id: &str,
        delivery: backend::DeliveryState,
    ) -> Result<bool, StoreError> {
        let mut data = match Self::read_message_data(&self.conn, chat_jid, id)? {
            Some(data) => data,
            None => {
                let exists: bool = self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid = ?1 AND id = ?2)",
                    params![chat_jid, id],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(false);
                }
                MessageData::default()
            }
        };
        if data.delivery.is_some_and(|d| d.rank() >= backend::DeliveryState::Sent.rank()) {
            return Ok(false);
        }
        if data.delivery == Some(delivery) {
            return Ok(false);
        }
        data.delivery = Some(delivery);
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "UPDATE messages SET data = ?1 WHERE chat_jid = ?2 AND id = ?3",
            params![data_json, chat_jid, id],
        )?;
        self.note_write_commit();
        Ok(true)
    }

    /// Advances many messages' delivery states in a single
    /// transaction: the batched counterpart of
    /// [`Store::set_message_delivery`], with the same monotonic
    /// per-row rule. A receipt burst can carry hundreds of ids;
    /// paying one SQLCipher commit per id made receipts the
    /// most expensive event in a sync. Returns how
    /// many rows actually advanced.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_message_deliveries(
        &self,
        writes: &[(String, String, backend::DeliveryState)],
    ) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut advanced = 0usize;
        for (chat_jid, id, delivery) in writes {
            if Self::write_message_delivery(&tx, chat_jid, id, *delivery)? {
                advanced += 1;
            }
        }
        tx.commit()?;
        self.note_write_commit();
        Ok(advanced)
    }

    /// The one delivery write behind both setters: reads the
    /// row's payload, refuses a state that would not advance it
    /// (delivery is monotonic), and writes the advanced payload
    /// back. Returns whether a row was written.
    fn write_message_delivery(
        conn: &Connection,
        chat_jid: &str,
        id: &str,
        delivery: backend::DeliveryState,
    ) -> Result<bool, StoreError> {
        let mut data = match Self::read_message_data(conn, chat_jid, id)? {
            Some(data) => data,
            None => {
                // A plain-text row carries no payload yet; the
                // message exists, so start one for it. A missing
                // row is not an error, just nothing to advance.
                let exists: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid = ?1 AND id = ?2)",
                    params![chat_jid, id],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(false);
                }
                MessageData::default()
            }
        };
        if backend::DeliveryState::max_opt(data.delivery, Some(delivery)) == data.delivery {
            return Ok(false);
        }
        data.delivery = Some(delivery);
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        conn.execute(
            "UPDATE messages SET data = ?1 WHERE chat_jid = ?2 AND id = ?3",
            params![data_json, chat_jid, id],
        )?;
        Ok(true)
    }

    fn write_message_reactions(
        conn: &Connection,
        chat_jid: &str,
        id: &str,
        reactions: &[(String, u32)],
        my_reaction: Option<&str>,
    ) -> Result<bool, StoreError> {
        let mut data = match Self::read_message_data(conn, chat_jid, id)? {
            Some(data) => data,
            None => {
                // The same plain-row case as the body writer:
                // the message exists but carries no payload yet.
                // A missing row is not an error, just nothing to
                // update.
                let exists: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid = ?1 AND id = ?2)",
                    params![chat_jid, id],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(false);
                }
                MessageData::default()
            }
        };
        if data.reactions == reactions && data.my_reaction.as_deref() == my_reaction {
            return Ok(false);
        }
        data.reactions = reactions.to_vec();
        data.my_reaction = my_reaction.map(ToOwned::to_owned);
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let changed = conn.execute(
            "UPDATE messages SET data = ?1 WHERE chat_jid = ?2 AND id = ?3",
            params![data_json, chat_jid, id],
        )?;
        Ok(changed > 0)
    }

    fn write_message_body(
        conn: &Connection,
        chat_jid: &str,
        id: &str,
        body: &str,
    ) -> Result<bool, StoreError> {
        let mut data = match Self::read_message_data(conn, chat_jid, id)? {
            Some(data) => data,
            None => {
                // The same plain-row case as the delivery
                // writer: the message exists but carries no
                // payload yet. A missing row is not an error,
                // just nothing to update.
                let exists: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid = ?1 AND id = ?2)",
                    params![chat_jid, id],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(false);
                }
                MessageData::default()
            }
        };
        data.edited = true;
        if data.kind == Some(backend::LiveMessageKind::Unavailable) {
            // A body write is an edit landing: the message's
            // content is known now, so a placeholder row heals
            // into the text message it turns out to be.
            data.kind = Some(backend::LiveMessageKind::Text);
        }
        let data_json = serde_json::to_string(&data).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let search_text = search_text_value(body, &data);
        let changed = conn.execute(
        "UPDATE messages SET body = ?1, data = ?2, search_text = ?3 WHERE chat_jid = ?4 AND id = ?5",
        params![body, data_json, search_text, chat_jid, id],
    )?;
        Ok(changed > 0)
    }

    /// Every starred message in the archive, across all chats,
    /// newest first: the Starred panel's live data source. Rows
    /// are returned with their flags so the caller can filter
    /// and render exactly as the per-chat loads do.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn starred_messages(&self) -> Result<Vec<(LiveMessage, i64)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at
             FROM messages WHERE flags & ?1 != 0 ORDER BY timestamp DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![FLAG_STARRED], Self::message_row)?;
        let mut out = Vec::new();
        for row in rows {
            let (msg, flags) = row?;
            if msg.sender_jid.as_deref() != Some("\u{1}corrupt") {
                out.push((msg, flags));
            }
        }
        Ok(out)
    }
}
