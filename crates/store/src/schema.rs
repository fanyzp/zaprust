//! Schema versioning and migrations for the archive,
//! plus the open path and the one-time maintenance passes
//! that run against a freshly opened archive.

use super::*;

impl Store {
    /// Opens (or creates) the encrypted archive at `path` and runs
    /// migrations. A plaintext archive left by an older build is
    /// converted in place first (see [`encrypt_file_in_place`]).
    /// The first open under a build with physical deletion also
    /// runs the one-time freelist purge described in the crate
    /// docs; later opens skip it.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures (including a wrong `key`,
    /// which SQLCipher reports as an unreadable database) or a
    /// too-new schema.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            // A directory failure is an I/O failure, not a SQL
            // conversion error: the old mapping made the
            // user-facing string blame the database format for
            // what was a filesystem problem.
            std::fs::create_dir_all(parent).map_err(StoreError::Io)?;
        }
        encrypt_file_in_place(path, key)?;
        let conn = Connection::open(path)?;
        apply_key(&conn, key)?;
        Self::init(conn)
    }

    /// Opens a throwaway in-memory archive (tests, previews).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    pub(crate) fn init(conn: Connection) -> Result<Self, StoreError> {
        // secure_delete is per-connection, and this connection
        // is the only one the store ever uses, so setting it
        // here covers every delete the archive performs: freed
        // pages are zeroed as they are freed, instead of keeping
        // the deleted rows' bytes until the page happens to be
        // reused.
        //
        // cache_size is a deliberate residency decision:
        // the archive's page cache is capped
        // at 64 MiB (the negative form counts KiB) instead of
        // inheriting whatever default the library ships, so
        // the store's share of the process footprint is a
        // chosen bound. 64 MiB keeps the hot index and recent
        // message pages resident for archives that grow to
        // hundreds of MiB; the sync replay harness guards the
        // timing.
        //
        // synchronous = NORMAL is the standard WAL trade:
        // the database stays consistent after a crash (it
        // cannot corrupt the archive), and SQLite only syncs
        // at checkpoints instead of on every commit. An OS
        // crash or power loss can lose the most recently
        // committed transactions that had not yet been synced
        // at a checkpoint. That is acceptable here because
        // this archive is a companion cache whose source of
        // truth is the WhatsApp server, so history re-syncs.
        conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON; PRAGMA cache_size = -65536; PRAGMA synchronous = NORMAL;",
    )?;
        let store = Self {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate()?;
        store.purge_freelist_once()?;
        store.scrub_view_once_captions_once()?;
        store.prune_unbounded_tables()?;
        Ok(store)
    }

    /// Bounds the two tables that otherwise grow forever:
    /// avatar rows are one full picture per identity,
    /// and the calls table accretes one row per call. Aged
    /// NEGATIVE avatar rows (no bytes: a "no picture" answer)
    /// older than 30 days are dropped; the app re-asks on its
    /// own 24-hour negative rule anyway, so nothing current is
    /// lost. Positive rows stay: they are the offline picture
    /// cache. Call history is capped at the newest 1,000 rows,
    /// far beyond what the Calls panel can show.
    fn prune_unbounded_tables(&self) -> Result<(), StoreError> {
        let cutoff = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
            - 30 * 86_400;
        self.conn.execute(
            "DELETE FROM avatars WHERE bytes IS NULL AND fetched_at > 0 AND fetched_at < ?1",
            params![cutoff],
        )?;
        self.conn.execute(
        "DELETE FROM calls WHERE id NOT IN (SELECT id FROM calls ORDER BY started_at DESC, id DESC LIMIT 1000)",
        [],
    )?;
        Ok(())
    }

    /// The one-time purge of free pages accumulated before
    /// `secure_delete` was enabled: archives written by older
    /// builds deleted rows logically only, so their bodies can
    /// still sit in the file's free pages (ciphertext, but
    /// recoverable by anyone holding file and key together).
    /// VACUUM drops every free page, so one pass clears them
    /// all. Gated on the [`FREELIST_PURGED_KEY`] flag in
    /// `store_meta`: the flag is written after the purge, so
    /// the purge runs exactly once per archive and a crash
    /// mid-purge retries on the next open instead of marking
    /// work done that never happened.
    fn purge_freelist_once(&self) -> Result<(), StoreError> {
        let done: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM store_meta WHERE key = ?1)",
            params![FREELIST_PURGED_KEY],
            |row| row.get(0),
        )?;
        if done {
            return Ok(());
        }
        self.reclaim_deleted()?;
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, '1')",
            params![FREELIST_PURGED_KEY],
        )?;
        Ok(())
    }

    /// The one-time scrub of view-once captions archived by
    /// builds that still stored them: those builds wrote the
    /// caption into the message row's body and kind payload, so
    /// it survived restarts indefinitely, defeating the
    /// sender's view-once intent. The rows are identifiable
    /// (the view-once flag is part of the stored data), so the
    /// scrub empties body and kind caption on exactly those
    /// rows, and recomputes the preview of every chat whose
    /// newest message is view-once: under the old builds that
    /// preview was the caption itself. `secure_delete` zeroes
    /// the freed pages as the rows are rewritten, and the WAL
    /// is truncated afterwards. Gated on the
    /// [`VIEW_ONCE_CAPTIONS_SCRUBBED_KEY`] flag, written after
    /// the scrub completes; the scrub is idempotent, so a crash
    /// mid-scrub simply retries on the next open.
    pub(crate) fn scrub_view_once_captions_once(&self) -> Result<(), StoreError> {
        let done: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM store_meta WHERE key = ?1)",
            params![VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
            |row| row.get(0),
        )?;
        if done {
            return Ok(());
        }
        // Archives converge from states the ladder itself did
        // not produce (see the migration steps): a hand-built or
        // partial file can lack the messages table entirely, in
        // which case there is nothing to scrub.
        let has_messages: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'messages')",
            [],
            |row| row.get(0),
        )?;
        if !has_messages {
            self.conn.execute(
                "INSERT INTO store_meta (key, value) VALUES (?1, '1')",
                params![VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
            )?;
            return Ok(());
        }
        let rows: Vec<(String, String, i64, String, Option<String>)> = {
            let mut stmt =
                self.conn.prepare("SELECT chat_jid, id, timestamp, body, data FROM messages")?;
            let mapped = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?;
            mapped.collect::<Result<_, _>>()?
        };
        // The newest message of each chat, in the same order
        // `messages` reads them (timestamp, then id): the chat
        // preview derives from it, so it decides whether the
        // stored preview can be a leaked caption.
        let mut newest: std::collections::HashMap<&str, (i64, &str, bool)> =
            std::collections::HashMap::new();
        let mut scrubbed_any = false;
        let tx = self.conn.unchecked_transaction()?;
        for (chat_jid, id, timestamp, body, data_text) in &rows {
            let decoded = Self::scrub_row_data(data_text.as_deref(), chat_jid, id);
            Self::track_scrub_newest(
                &mut newest,
                chat_jid,
                *timestamp,
                id,
                decoded.as_ref().is_none_or(|d| d.view_once),
            );
            // An undecodable row is skipped for the scrub
            // itself, never a reason to abort it (see
            // scrub_row_data).
            let Some(data) = decoded else {
                continue;
            };
            if !data.view_once {
                continue;
            }
            let mut data = data;
            let mut changed = !body.is_empty();
            if let Some(backend::LiveMessageKind::Media { caption, .. }) = &mut data.kind {
                if !caption.is_empty() {
                    caption.clear();
                    changed = true;
                }
            }
            if changed {
                let data_json = serde_json::to_string(&data).map_err(|e| {
                    StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
                })?;
                let search_text = search_text_value("", &data);
                tx.execute(
                "UPDATE messages SET body = '', data = ?3, search_text = ?4 WHERE chat_jid = ?1 AND id = ?2",
                params![chat_jid, id, data_json, search_text],
            )?;
                scrubbed_any = true;
            }
        }
        let previews_updated = Self::apply_scrub_previews(&tx, &newest)?;
        tx.commit()?;
        // The checkpoint is what physically drops the old
        // page images: a preview-only change (a corrupt
        // newest row whose caption lived in chats.preview)
        // needs it just as much as a message rewrite does.
        if scrubbed_any || previews_updated {
            self.checkpoint_truncate()?;
        }
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, '1')",
            params![VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
        )?;
        Ok(())
    }

    /// Physically removes what deletions freed: truncates the
    /// WAL (its frames still carry pre-delete page images) and
    /// VACUUMs, which rebuilds the database file from live
    /// pages only and drops every free page. VACUUM rewrites
    /// the whole encrypted file, so it is tied to mass
    /// deletions (a chat deleted or cleared, an expiry batch)
    /// and to the one-time purge, never to single-row deletes;
    /// those rely on `secure_delete` zeroing plus the WAL
    /// truncation in [`Store::delete_message`].
    /// Reclaims after a committed mass deletion whose caller
    /// must report the removed keys either way: a reclaim
    /// failure is logged, never propagated over the keys, or
    /// the caller could not delete the removed rows' saved
    /// downloads and cached playback files. The freed pages
    /// stay for the next successful reclaim.
    pub(crate) fn reclaim_deleted_or_log(&self, context: &str) {
        if let Err(err) = self.reclaim_deleted() {
            eprintln!("reclaim after {context} failed: {err}");
        }
    }

    /// One scrub row's payload: `None` for a row whose
    /// payload no longer decodes. The bulk read already skips
    /// such a row, so nothing readable can leak from it, and
    /// one corrupt row must not abort the scrub (and with it
    /// the archive open that runs it) or lock the user out of
    /// every other chat. The skip is logged by identity so
    /// the loss stays visible.
    /// Records one row in the scrub's newest-message-per-chat
    /// decision. Every row takes part, decodable or not: the
    /// preview derives from the newest row, so a corrupt
    /// newest row must not let an older row's preview stand
    /// in for it. The caller passes an undecodable row's flag
    /// as view-once (its kind is unknown; the privacy-safe
    /// direction is that a possibly leaked caption is
    /// hidden, never kept).
    fn track_scrub_newest<'a>(
        newest: &mut std::collections::HashMap<&'a str, (i64, &'a str, bool)>,
        chat_jid: &'a str,
        timestamp: i64,
        id: &'a str,
        view_once: bool,
    ) {
        let entry = newest.entry(chat_jid).or_insert((timestamp, id, false));
        if (timestamp, id) >= (entry.0, entry.1) {
            *entry = (timestamp, id, view_once);
        }
    }

    /// Replaces the stored preview of every chat whose
    /// newest message is (or may be) view-once with the
    /// view-once placeholder, so no sealed caption survives
    /// in the chat list.
    fn apply_scrub_previews(
        tx: &rusqlite::Transaction,
        newest: &std::collections::HashMap<&str, (i64, &str, bool)>,
    ) -> Result<bool, StoreError> {
        let mut updated = false;
        for (chat_jid, (_, _, view_once)) in newest {
            if *view_once {
                tx.execute(
                    "UPDATE chats SET preview = ?2 WHERE jid = ?1",
                    params![chat_jid, core::model::VIEW_ONCE_PREVIEW],
                )?;
                updated = true;
            }
        }
        Ok(updated)
    }

    fn scrub_row_data(text: Option<&str>, chat_jid: &str, id: &str) -> Option<MessageData> {
        match text {
            None => Some(MessageData::default()),
            Some(text) => match Self::parse_message_data(text, chat_jid, id) {
                Ok(data) => Some(data),
                Err(err) => {
                    eprintln!("view-once caption scrub: skipping undecodable message {id} in chat {chat_jid}: {err}");
                    None
                }
            },
        }
    }

    pub(crate) fn reclaim_deleted(&self) -> Result<(), StoreError> {
        self.checkpoint_truncate()?;
        self.conn.execute_batch("VACUUM;")?;
        self.checkpoint_truncate()?;
        Ok(())
    }

    /// Flushes the WAL into the database file and truncates
    /// the WAL to zero length, so frames written before a
    /// deletion do not linger for the rest of the session.
    pub(crate) fn checkpoint_truncate(&self) -> Result<(), StoreError> {
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// The schema version stored in the database file.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self.conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Applies migrations until the schema reaches
    /// [`SCHEMA_VERSION`]. Idempotent, and tolerant of a file
    /// whose recorded version disagrees with its actual tables:
    /// each step converges from any partial state instead of
    /// failing on its own already-applied effects.
    ///
    /// # Errors
    /// [`StoreError::SchemaTooNew`] if the file is ahead of this
    /// build; [`StoreError::Sqlite`] on migration failures.
    pub fn migrate(&self) -> Result<(), StoreError> {
        let mut version = self.schema_version()?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::SchemaTooNew { found: version, supported: SCHEMA_VERSION });
        }
        while version < SCHEMA_VERSION {
            // Each step's DDL and its version bump commit together:
            // a crash mid-migration can no longer leave a
            // half-migrated file at the old version.
            let tx = self.conn.unchecked_transaction()?;
            match version {
                0 => {
                    // IF NOT EXISTS (and the per-column checks in
                    // the ALTER steps below): a file whose
                    // user_version disagrees with its tables, like
                    // a pre-versioning archive that already has
                    // them, must converge instead of failing every
                    // launch with "table already exists".
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS chats (
                            jid TEXT PRIMARY KEY,
                            title TEXT NOT NULL,
                            kind TEXT NOT NULL,
                            preview TEXT NOT NULL DEFAULT '',
                            preview_sender TEXT,
                            timestamp INTEGER NOT NULL DEFAULT 0,
                            unread INTEGER NOT NULL DEFAULT 0
                        );
                        CREATE TABLE IF NOT EXISTS messages (
                            chat_jid TEXT NOT NULL,
                            id TEXT NOT NULL,
                            sender TEXT,
                            body TEXT NOT NULL,
                            timestamp INTEGER NOT NULL,
                            from_me INTEGER NOT NULL DEFAULT 0,
                            PRIMARY KEY (chat_jid, id)
                        );
                        CREATE INDEX IF NOT EXISTS idx_messages_chat_time
                            ON messages (chat_jid, timestamp);",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 1;")?;
                }
                1 => {
                    // v2: rich payloads (kind/reactions/quote/preview
                    // as JSON) + a flags bitfield (AI-generated,
                    // deleted-by-sender, deleted).
                    add_column_if_missing(
                        &tx,
                        "messages",
                        "data",
                        "ALTER TABLE messages ADD COLUMN data TEXT",
                    )?;
                    add_column_if_missing(
                        &tx,
                        "messages",
                        "flags",
                        "ALTER TABLE messages ADD COLUMN flags INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 2;")?;
                }
                2 => {
                    // v3 originally created the agent platform
                    // tables (memory_chunks, reminders). Those
                    // features were retired and v7 drops the
                    // tables, so this step no longer creates them;
                    // archives that already carry them lose them
                    // at the v7 step.
                    tx.execute_batch("PRAGMA user_version = 3;")?;
                }
                3 => {
                    // v4: chat list state (archived / pinned) that
                    // the chat-actions surface writes through.
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "archived",
                        "ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0",
                    )?;
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "pinned",
                        "ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 4;")?;
                }
                4 => {
                    // v5: disappearing messages. The per-chat
                    // timer lives on the chat row; each message
                    // carries the unix second at which it expires
                    // (0 = never), computed by the backend from
                    // the wire expiration.
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "ephemeral_secs",
                        "ALTER TABLE chats ADD COLUMN ephemeral_secs INTEGER NOT NULL DEFAULT 0",
                    )?;
                    add_column_if_missing(
                        &tx,
                        "messages",
                        "expires_at",
                        "ALTER TABLE messages ADD COLUMN expires_at INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 5;")?;
                }
                5 => {
                    // v6: chat mute joins archive and pin in the
                    // archive, so a muted chat stays muted across
                    // restarts (it previously lived only in the
                    // running app's memory).
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "muted",
                        "ALTER TABLE chats ADD COLUMN muted INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 6;")?;
                }
                6 => {
                    // v7: the retired agent platform tables go
                    // away. Archives written by builds that still
                    // created them (schema v3 to v6) may carry
                    // both tables; fresh archives never had them.
                    tx.execute_batch(
                        "DROP TABLE IF EXISTS memory_chunks;
                         DROP TABLE IF EXISTS reminders;",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 7;")?;
                }
                7 => {
                    // v8: the store_meta key/value table. Its
                    // first resident records that the one-time
                    // freelist purge has run (see
                    // FREELIST_PURGED_KEY); the purge itself
                    // cannot live in this ladder because VACUUM
                    // is not allowed inside a transaction, so it
                    // runs from the open path after migration.
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS store_meta (
                            key TEXT PRIMARY KEY,
                            value TEXT NOT NULL
                        );",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 8;")?;
                }
                8 => {
                    // v9: the call history. One row per completed
                    // call, keyed by the protocol call id: a call
                    // reported twice (its end event and a
                    // missed-call event) is stored once. The rows
                    // are metadata only (peer, direction, outcome,
                    // duration); call media is never recorded.
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS calls (
                            id INTEGER PRIMARY KEY AUTOINCREMENT,
                            call_id TEXT NOT NULL UNIQUE,
                            chat_jid TEXT NOT NULL,
                            video INTEGER NOT NULL DEFAULT 0,
                            outgoing INTEGER NOT NULL DEFAULT 0,
                            missed INTEGER NOT NULL DEFAULT 0,
                            duration_secs INTEGER NOT NULL DEFAULT 0,
                            started_at INTEGER NOT NULL DEFAULT 0
                        );
                        CREATE INDEX IF NOT EXISTS idx_calls_started
                            ON calls (started_at);",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 9;")?;
                }
                9 => {
                    // v10: per-chat favorites. The flag gets its
                    // own column with dedicated accessors
                    // (`set_chat_favorite` / `chat_favorites`)
                    // and deliberately stays out of the column
                    // lists `upsert_chat` and `chats` use: no
                    // chat-list sync write can ever carry, and
                    // therefore can never wipe, a favorite flag.
                    // (The set itself is the account's, synced
                    // from the phone's app state since v1.6.7;
                    // this column is its local persistence.)
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "favorite",
                        "ALTER TABLE chats ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 10;")?;
                }
                10 => {
                    // v11: profile pictures. One row per identity
                    // (contact, group, community): the picture
                    // bytes when the identity has one, or a
                    // negative row (bytes NULL) when it has none
                    // or privacy refused, so a launch does not
                    // re-ask the server for every initial disc.
                    // fetched_at (unix seconds) ages negatives
                    // out; positives are refreshed by the wire's
                    // picture-change events, not by age.
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS avatars (
                            jid TEXT PRIMARY KEY,
                            picture_id TEXT,
                            bytes BLOB,
                            fetched_at INTEGER NOT NULL DEFAULT 0
                        );",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 11;")?;
                }
                11 => {
                    // v12: the end of a timed mute (unix
                    // seconds, 0 = no timed end) joins the mute
                    // flag, so a mute with a deadline survives a
                    // restart and can lift itself when it passes.
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "mute_until",
                        "ALTER TABLE chats ADD COLUMN mute_until INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 12;")?;
                }
                12 => {
                    // v13: the chat-lock flag joins the other
                    // chat-actions state on the chat row, so a
                    // locked chat stays locked (and hidden)
                    // across restarts.
                    add_column_if_missing(
                        &tx,
                        "chats",
                        "locked",
                        "ALTER TABLE chats ADD COLUMN locked INTEGER NOT NULL DEFAULT 0",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 13;")?;
                }
                13 => {
                    // v14: labels and synced business quick
                    // replies. Both are account state that
                    // app-state sync replays at link time; the
                    // tables are their local persistence, so
                    // the sets render at launch and a change
                    // made offline-visible survives a restart
                    // like every other synced chat state.
                    // Quick reply keywords ride as a JSON
                    // array in one column: they are a small
                    // ordered list, never queried by content.
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS labels (
                            id TEXT PRIMARY KEY,
                            name TEXT NOT NULL DEFAULT '',
                            color INTEGER NOT NULL DEFAULT 0,
                            predefined_id INTEGER
                        );
                        CREATE TABLE IF NOT EXISTS chat_labels (
                            label_id TEXT NOT NULL,
                            chat_jid TEXT NOT NULL,
                            PRIMARY KEY (label_id, chat_jid)
                        );
                        CREATE TABLE IF NOT EXISTS message_labels (
                            label_id TEXT NOT NULL,
                            chat_jid TEXT NOT NULL,
                            message_id TEXT NOT NULL,
                            PRIMARY KEY (label_id, chat_jid, message_id)
                        );
                        CREATE TABLE IF NOT EXISTS quick_replies (
                            id TEXT PRIMARY KEY,
                            shortcut TEXT NOT NULL DEFAULT '',
                            message TEXT NOT NULL DEFAULT '',
                            keywords TEXT NOT NULL DEFAULT '[]',
                            count INTEGER NOT NULL DEFAULT 0
                        );",
                    )?;
                    tx.execute_batch("PRAGMA user_version = 14;")?;
                }
                14 => {
                    // v15: an indexed sender identity for
                    // messages. rename_sender matched rows with
                    // json_extract over the payload, which no
                    // index can serve, so every naming in a sync
                    // burst paid a full messages scan:
                    // the receipts and namings phase of a sync
                    // apply was dominated by those scans. The
                    // column is GENERATED from the payload rather
                    // than stored: every write path that rewrites
                    // the payload (reactions, polls, delivery,
                    // the view-once wipe) then keeps it correct
                    // without having to maintain a copy, and
                    // existing rows are covered with no backfill
                    // pass because the value derives from the
                    // payload already on disk. The index build is
                    // the one pass over the table; renames after
                    // it are index lookups.
                    // The json_valid guard keeps the archive's
                    // corruption contract: a row whose payload is
                    // malformed JSON indexes as NULL instead of
                    // making every insert and index build fail
                    // with "malformed JSON" (json_extract raises
                    // on malformed input; the CASE never reaches
                    // it for such rows).
                    add_column_if_missing(
                        &tx,
                        "messages",
                        "sender_jid",
                        "ALTER TABLE messages ADD COLUMN sender_jid TEXT
                         GENERATED ALWAYS AS (
                             CASE WHEN json_valid(data)
                             THEN json_extract(data, '$.sender_jid') END
                         ) VIRTUAL",
                    )?;
                    // The index follows the column: a file with
                    // no messages table (see add_column_if_missing)
                    // has nothing to index, and CREATE INDEX on a
                    // missing table fails the migration.
                    let messages_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_master
                         WHERE type = 'table' AND name = 'messages')",
                        [],
                        |row| row.get(0),
                    )?;
                    if messages_exists {
                        tx.execute_batch(
                            "CREATE INDEX IF NOT EXISTS idx_messages_sender_jid
                                ON messages (sender_jid);",
                        )?;
                    }
                    tx.execute_batch("PRAGMA user_version = 15;")?;
                }
                15 => {
                    // v16: the denormalized search column.
                    // Search used to decode and lowercase every
                    // row's payload on the draw path; the column
                    // holds each row's lowercased searchable text
                    // (see `searchable_text`), computed at write
                    // time, so search is a substring scan over the
                    // column alone. Existing rows are backfilled
                    // here in the same transaction: a payload that
                    // does not decode gets the empty string, the
                    // corrupt-row convention search follows when
                    // it skips such rows.
                    add_column_if_missing(
                        &tx,
                        "messages",
                        "search_text",
                        "ALTER TABLE messages ADD COLUMN search_text TEXT NOT NULL DEFAULT ''",
                    )?;
                    let messages_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_master
                         WHERE type = 'table' AND name = 'messages')",
                        [],
                        |row| row.get(0),
                    )?;
                    if messages_exists {
                        let rows: Vec<(String, String, String, Option<String>)> = {
                            let mut stmt =
                                tx.prepare("SELECT chat_jid, id, body, data FROM messages")?;
                            let mapped = stmt.query_map([], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                    row.get::<_, Option<String>>(3)?,
                                ))
                            })?;
                            mapped.collect::<Result<_, _>>()?
                        };
                        for (chat_jid, id, body, data_text) in &rows {
                            let value = match data_text {
                                None => search_text_value(body, &MessageData::default()),
                                Some(text) => serde_json::from_str::<MessageData>(text)
                                    .map(|data| search_text_value(body, &data))
                                    .unwrap_or_default(),
                            };
                            tx.execute(
                                "UPDATE messages SET search_text = ?3
                                 WHERE chat_jid = ?1 AND id = ?2",
                                params![chat_jid, id, value],
                            )?;
                        }
                    }
                    tx.execute_batch("PRAGMA user_version = 16;")?;
                }
                16 => {
                    // v17: the expiry pass filters on
                    // expires_at, which no index covered, so
                    // every pass scanned the whole archive even
                    // when nothing was due. The partial index
                    // holds only timed rows, so a pass with
                    // nothing due reads an empty index instead.
                    // A partial or hand-repaired archive can
                    // claim v16 while its messages table predates
                    // the expires_at column; the column probe
                    // covers the missing-table case too (it reads
                    // zero rows then), and the index is skipped
                    // instead of failing the open.
                    let expires_column_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('messages')
                         WHERE name = 'expires_at')",
                        [],
                        |row| row.get(0),
                    )?;
                    if expires_column_exists {
                        tx.execute_batch(
                            "CREATE INDEX IF NOT EXISTS idx_messages_expires_at
                                ON messages (expires_at) WHERE expires_at != 0;",
                        )?;
                    }
                    tx.execute_batch("PRAGMA user_version = 17;")?;
                }
                _ => return Err(StoreError::BadSchemaVersion(version)),
            }
            tx.commit()?;
            version = self.schema_version()?;
        }
        Ok(())
    }
}

/// Runs one `ALTER TABLE ... ADD COLUMN` unless the table
/// already has the column.
///
/// Migration steps must converge from states the ladder itself
/// did not produce: a file whose `user_version` disagrees with
/// its actual tables (a pre-versioning archive, a downgraded or
/// hand-repaired file) would otherwise fail every launch with
/// "duplicate column name" and never open again. The version
/// bookkeeping stays honest: the step still records its version
/// bump in the same transaction, it just tolerates its own
/// effects already being present.
fn add_column_if_missing(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    column: &str,
    ddl: &str,
) -> Result<(), StoreError> {
    // A table the ladder never created for this file (an
    // archive from before the table existed, carried forward
    // by version bumps alone) has no column to add: the step
    // is moot for it, and the ALTER would fail the whole
    // migration with "no such table".
    let table_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        rusqlite::params![table],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(());
    }
    let exists = {
        // table_xinfo, not table_info: table_info hides
        // generated columns, so a step adding one (v15) would
        // look unapplied forever and die on its own column.
        let mut stmt = tx.prepare(&format!("PRAGMA table_xinfo({table})"))?;
        let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
        names.collect::<Result<Vec<String>, _>>()?
    };
    if !exists.iter().any(|name| name == column) {
        tx.execute_batch(ddl)?;
    }
    Ok(())
}
