//! Store, WhatsHeaven's own chat archive.
//!
//! The protocol library's session store holds device keys and
//! protocol state only; it is not a chat database. This crate is the
//! app's archive: chats and messages, written through from backend
//! events and loaded on start in live mode.
//!
//! - SQLite via `rusqlite` with the bundled SQLCipher engine
//!   (builds the same on Linux, Windows, and macOS).
//! - Schema versioning via `PRAGMA user_version` with explicit
//!   migrations (see [`migrate`]).
//! - **Encrypted at rest**: the archive
//!   and the protocol library's session store are both SQLCipher
//!   databases under one key whose durable home is an owner-only
//!   key file beside the data, mirrored to the OS keyring (see
//!   [`dbkey`]). Archives written by older, plaintext builds are
//!   converted in place on first open ([`encrypt_file_in_place`]).
//! - **Physical deletion**: connections run
//!   with `secure_delete` on, so a deleted row's content is
//!   zeroed as its page is freed instead of lingering in the
//!   file; mass deletions additionally checkpoint and VACUUM
//!   (see [`Store::delete_chat`]), and a one-time purge on first
//!   open clears the free pages archives accumulated before
//!   this discipline existed (see [`Store::open`]).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt;
use std::path::Path;

pub mod dbkey;

pub use dbkey::load_or_create_key;

use backend::{LiveChat, LiveChatKind, LiveMessage};
use rusqlite::{params, Connection};

/// Errors from the archive store.
#[derive(Debug)]
pub enum StoreError {
    /// Underlying SQLite error.
    Sqlite(rusqlite::Error),
    /// Filesystem error (for example while writing a backup copy).
    Io(std::io::Error),
    /// The database schema is newer than this build understands.
    SchemaTooNew {
        /// The schema version found in the file.
        found: i64,
        /// The newest schema version this build can migrate to.
        supported: i64,
    },
    /// The database carries a schema version this build cannot
    /// interpret at all (negative or otherwise invalid).
    BadSchemaVersion(i64),
    /// One message row's rich payload is not decodable. Named
    /// by chat and message so the failure is diagnosable;
    /// silently treating it as empty would erase the row's
    /// references and thumbnails on the next rewrite.
    CorruptData {
        /// Chat the corrupt row belongs to.
        chat_jid: String,
        /// The corrupt row's message ID.
        id: String,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "archive database error: {e}"),
            Self::Io(e) => write!(f, "archive file error: {e}"),
            Self::BadSchemaVersion(v) => {
                write!(f, "archive schema version {v} is not a version this build understands")
            }
            Self::SchemaTooNew { found, supported } => write!(
                f,
                "archive schema version {found} is newer than this build supports ({supported})"
            ),
            Self::CorruptData { chat_jid, id } => {
                write!(f, "archive message data is corrupt (chat {chat_jid}, message {id})")
            }
        }
    }
}

impl std::error::Error for StoreError {}

/// Applies the SQLCipher key to a fresh connection and proves it
/// by reading the schema: on a wrongly keyed database that read
/// fails, which is exactly the error the caller should surface.
fn apply_key(conn: &Connection, key: &[u8; 32]) -> Result<(), StoreError> {
    conn.execute_batch(&format!("PRAGMA key = \"{}\";", dbkey::key_pragma(key)))?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
    Ok(())
}

/// Converts a plaintext SQLite database file to a SQLCipher
/// database under `key`, in place. A missing file, an empty file,
/// and a file that does not start with the plaintext SQLite header
/// (already encrypted, or not a database at all) are left alone,
/// so callers can run this unconditionally before opening. Used
/// for the archive itself and, by the app, for the protocol
/// session store before the backend opens it.
///
/// # Errors
/// [`StoreError`] on filesystem or SQLite failures during the
/// conversion; the original file is replaced only after the
/// encrypted copy is complete.
pub fn encrypt_file_in_place(path: &Path, key: &[u8; 32]) -> Result<(), StoreError> {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return Ok(());
    };
    let mut header = [0u8; 16];
    let is_plaintext = file.read_exact(&mut header).is_ok() && &header == b"SQLite format 3\0";
    drop(file);
    if !is_plaintext {
        return Ok(());
    }
    let mut tmp_name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    tmp_name.push(".encrypting");
    let tmp = path.with_file_name(tmp_name);
    let _ = std::fs::remove_file(&tmp);
    {
        let conn = Connection::open(path)?;
        // `sqlcipher_export` copies schema and data but not the
        // header's `user_version`, which the archive's migration
        // ladder keys on; carry it across explicitly or a legacy
        // database would restart the ladder from zero and collide
        // with its own tables.
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let escaped = tmp.to_string_lossy().replace('\'', "''");
        conn.execute_batch(&format!(
            "ATTACH DATABASE '{escaped}' AS encrypted KEY \"{}\";",
            dbkey::key_pragma(key)
        ))?;
        conn.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
        conn.execute_batch(&format!("PRAGMA encrypted.user_version = {version};"))?;
        conn.execute_batch("DETACH DATABASE encrypted;")?;
    }
    // The export read the plaintext database through its
    // connection, write-ahead log included; the sidecars of both
    // files are spent once the connections are closed.
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        let _ = std::fs::remove_file(format!("{}{suffix}", tmp.display()));
    }
    std::fs::rename(&tmp, path).map_err(StoreError::Io)?;
    Ok(())
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// The newest schema version this build migrates to.
pub const SCHEMA_VERSION: i64 = 17;

/// `store_meta` key recording that the one-time freelist purge
/// (see [`Store::open`]) has run for this archive. The purge
/// rewrites the whole file, so it must happen exactly once per
/// archive, not on every startup; the flag is written only
/// after the purge completes, so a crash mid-purge simply
/// retries on the next open.
const FREELIST_PURGED_KEY: &str = "freelist_purged";

/// `store_meta` key recording that the one-time view-once
/// caption scrub has run for this archive. Same discipline as
/// [`FREELIST_PURGED_KEY`]: exactly once per archive, flag
/// written only after the scrub completes.
const VIEW_ONCE_CAPTIONS_SCRUBBED_KEY: &str = "view_once_captions_scrubbed";

/// `store_meta` key holding the persisted blocked-chat set (a
/// JSON array of chat ids). The set lives in this encrypted
/// archive rather than in the plaintext settings file: a chat id
/// is a fast non-cryptographic hash of a phone-number JID, and
/// the phone-number space is small enough to reverse by
/// dictionary, so the settings file would hand anyone who copies
/// it the user's blocked phone numbers. The
/// server's blocklist, fetched at every connect, stays the
/// source of truth; this copy only covers the time before that
/// fetch lands.
const BLOCKED_CHATS_KEY: &str = "blocked_chats";

/// The `store_meta` key of the synced sticker favorites set:
/// the filehashes the account's app-state sync marks as
/// favorite stickers, as a JSON array of strings. The set
/// lives in the archive (not the settings file) for the same
/// reason the blocked set does: it is account data the sync
/// owns, persisted beside the messages it describes.
const STICKER_FAVORITES_KEY: &str = "sticker_favorites";

/// The `store_meta` key of the synced recent-sticker removals:
/// the filehashes the app-state sync reports as removed from
/// the recents, as a JSON array of strings. Recents themselves
/// are derived from the archived sticker messages (newest
/// first) minus this set, so only the removals need storing.
const RECENT_STICKER_REMOVALS_KEY: &str = "recent_sticker_removals";

/// Message flag bit 1 was the retired AI-generated marker; the
/// bit stays unassigned so existing archives keep their meaning.
/// Message flag bit: the sender deleted this message for everyone
/// while the archived body was retained locally. No longer set
/// (a revoke now always lands as FLAG_DELETED); the bit stays
/// assigned so existing archives keep their meaning.
pub const FLAG_DELETED_BY_SENDER: i64 = 2;
/// Message flag bit: the message was deleted for everyone and the
/// body replaced by the placeholder.
pub const FLAG_DELETED: i64 = 4;

/// Message flag: I starred this message.
pub const FLAG_STARRED: i64 = 8;

/// Message flag: this message is pinned in its chat.
pub const FLAG_PINNED_MESSAGE: i64 = 16;

/// Message flag: this view-once message has been opened. Once
/// opened it stays opened, so the state is persisted with the
/// message instead of living only in the session.
pub const FLAG_VIEW_ONCE_OPENED: i64 = 32;

/// Message flag: this disappearing message is kept in the chat
/// (keep in chat). A kept message does not disappear when its
/// timer runs out, so the state persists with the message like
/// the star and pin flags.
pub const FLAG_KEPT: i64 = 64;

/// The rich payload of one message, stored as JSON in the
/// `messages.data` column (schema v2). Absence (NULL) means a plain
/// text message with no extras.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct MessageData {
    #[serde(default)]
    kind: Option<backend::LiveMessageKind>,
    /// The author's JID, archived with the message so actions
    /// that must name the author (a group reaction above all)
    /// still work on history after a restart, not only on
    /// messages seen live this session. Rows written before
    /// this field existed read back as None.
    #[serde(default)]
    sender_jid: Option<String>,
    #[serde(default)]
    reactions: Vec<(String, u32)>,
    #[serde(default)]
    my_reaction: Option<String>,
    #[serde(default)]
    quoted_sender: Option<String>,
    #[serde(default)]
    quoted_body: Option<String>,
    #[serde(default)]
    link_preview: Option<backend::LivePreview>,
    #[serde(default)]
    edited: bool,
    #[serde(default)]
    forwarded: bool,
    /// The wire forwarding chain length, archived so the
    /// "Forwarded many times" label survives a restart.
    #[serde(default)]
    forwarding_score: u32,
    #[serde(default)]
    view_once: bool,
    /// A photo's re-download reference, archived with the message
    /// so its bytes stay fetchable in later sessions. Dropped for
    /// a view-once photo once its single view has been spent (see
    /// [`Store::clear_photo_ref`]).
    #[serde(default)]
    photo_ref: Option<backend::PhotoRef>,
    /// A voice message's re-download reference, archived with the
    /// message so the note stays fetchable for playback in later
    /// sessions.
    #[serde(default)]
    voice_ref: Option<backend::VoiceRef>,
    /// A video's re-download reference, archived with the message
    /// so its bytes stay fetchable in later sessions. Dropped for
    /// a view-once video once its single view has been spent (see
    /// [`Store::clear_video_ref`]).
    #[serde(default)]
    video_ref: Option<backend::VideoRef>,
    /// A video's embedded JPEG thumbnail (a real frame of the
    /// video), archived with the message so its bubble and
    /// viewer can present the video's own image in later
    /// sessions without fetching its bytes. Dropped together
    /// with the reference for a view-once video once its view
    /// has been spent.
    #[serde(default)]
    video_thumbnail: Option<Vec<u8>>,
    /// A video's hosted poster reference, archived with the
    /// message so the poster stays fetchable in later sessions
    /// for videos whose payload carried no embedded thumbnail.
    /// Dropped together with the video reference for a view-once
    /// video once its single view has been spent (see
    /// [`Store::clear_video_ref`]): the poster is a real frame
    /// of the sealed content.
    #[serde(default)]
    poster_ref: Option<backend::PosterRef>,
    /// A video's wire-stated frame width, archived with the
    /// message so its tile can take the video's own proportions
    /// in later sessions before any bytes are fetched.
    #[serde(default)]
    video_width: Option<u32>,
    /// A video's wire-stated frame height. See
    /// [`MessageData::video_width`].
    #[serde(default)]
    video_height: Option<u32>,
    /// A voice note's wire waveform bytes, archived with the
    /// message so its bubble renders the sender's own waveform
    /// in later sessions, never a locally invented shape.
    #[serde(default)]
    voice_waveform: Option<Vec<u8>>,
    /// The JIDs the message mentions, archived so the app can
    /// keep resolving them to display names after a restart.
    #[serde(default)]
    mentions: Vec<String>,
    /// A photo's embedded JPEG thumbnail (the photo itself at
    /// preview fidelity), archived like the video thumbnail so
    /// the tile can paint the message's own image in later
    /// sessions without fetching its bytes.
    #[serde(default)]
    photo_thumbnail: Option<Vec<u8>>,
    /// A sticker's re-download reference, archived with the
    /// message so its bytes stay fetchable in later sessions.
    #[serde(default)]
    sticker_ref: Option<backend::StickerRef>,
    /// A video's GIF flag, archived with the message so the
    /// clip still loops in later sessions.
    #[serde(default)]
    gif_playback: bool,
    /// A sticker's animation flags, archived with the message
    /// so its badge stays honest in later sessions.
    #[serde(default)]
    sticker_animated: bool,
    /// A sticker's Lottie flag. See [`MessageData::sticker_animated`].
    #[serde(default)]
    sticker_lottie: bool,
    /// A sticker's embedded static frame, archived with the
    /// message (a Lottie sticker's only picture).
    #[serde(default)]
    sticker_thumbnail: Option<Vec<u8>>,
    /// A document's re-download reference, archived with the
    /// message so a document received in an earlier session
    /// stays downloadable after a restart. Dropped for a
    /// view-once document once its single view has been spent
    /// (see [`Store::clear_document_ref`]).
    #[serde(default)]
    document_ref: Option<backend::DocumentRef>,
    /// A document's own file name, archived with the message
    /// in its own field (the kind's caption slot holds only
    /// the sender's caption).
    #[serde(default)]
    document_name: Option<String>,
    /// A document's stated page count.
    #[serde(default)]
    document_page_count: Option<u32>,
    /// A document's embedded JPEG thumbnail, archived with
    /// the message so its card can present the document's own
    /// preview image in later sessions.
    #[serde(default)]
    document_thumbnail: Option<Vec<u8>>,
    /// A location's embedded map snapshot, archived with the
    /// message so its card can present the place's own picture
    /// in later sessions.
    #[serde(default)]
    location_thumbnail: Option<Vec<u8>>,
    /// A poll's creation secret, archived with the poll so the
    /// app can hand it back to the backend in later sessions
    /// (votes are encrypted under it; without it the poll could
    /// neither be voted on nor tallied after a restart). It sits
    /// in this encrypted archive, never in plaintext settings.
    #[serde(default)]
    poll_secret: Option<Vec<u8>>,
    /// A poll's creator JID, archived alongside the secret (the
    /// vote key derivation needs both).
    #[serde(default)]
    poll_creator: Option<String>,
    /// A poll's latest ballot per voter, `(voter JID, selected
    /// option indices)`, as aggregated by the app. Kept so a
    /// voter's changed vote after a restart replaces their old
    /// ballot instead of counting twice.
    #[serde(default)]
    poll_ballots: Vec<(String, Vec<usize>)>,
    /// An event's creation secret, archived with the event so
    /// the app can hand it back to the backend in later
    /// sessions (responses are encrypted under it; without it
    /// the event could neither be answered nor tallied after a
    /// restart). It sits in this encrypted archive, never in
    /// plaintext settings.
    #[serde(default)]
    event_secret: Option<Vec<u8>>,
    /// An event's creator JID, archived alongside the secret
    /// (the response key derivation needs both).
    #[serde(default)]
    event_creator: Option<String>,
    /// An event's latest response per responder, `(responder
    /// JID, response)`, as aggregated by the app. Kept so a
    /// responder's changed answer after a restart replaces
    /// their old one instead of counting twice.
    #[serde(default)]
    event_ballots: Vec<(String, backend::EventRsvp)>,
    /// The sender's verified business name, when the payload
    /// stated one; the app badges the chat from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verified_name: Option<String>,
    /// Synced delivery state of an outgoing message,
    /// archived so read ticks survive a restart. Merges are
    /// monotonic: a rewrite never lowers it.
    #[serde(default)]
    delivery: Option<backend::DeliveryState>,
}

/// One stored profile picture row: (picture_id, bytes,
/// fetched_at). Bytes are `None` on a negative row (the identity
/// has no picture, or privacy refused it).
pub type AvatarRow = (Option<String>, Option<Vec<u8>>, i64);

/// [`Store::messages_reporting`] result: the decoded rows plus
/// the IDs of rows skipped because their payload was corrupt.
pub type MessagesReport = (Vec<(LiveMessage, i64)>, Vec<String>);

/// One row of the full avatar listing: the identity's JID plus
/// its [`AvatarRow`].
pub type AvatarListing = (String, Option<String>, Option<Vec<u8>>, i64);

/// One hit of the global message search (design standard
/// section 25): an archived message whose visible text matched
/// the query, with the context the result list renders. The
/// body is the message's own text or its media caption; for an
/// unsupported message it is the payload label, the only text
/// that message has.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    /// JID of the chat the message belongs to.
    pub chat_jid: String,
    /// The message's id inside its chat.
    pub message_id: String,
    /// The sender's display name as archived.
    pub sender: String,
    /// The matched text (message body or media caption).
    pub body: String,
    /// Unix seconds.
    pub timestamp: i64,
    /// Whether the account owner sent the message.
    pub from_me: bool,
}

/// The archive store: one SQLite file, versioned schema.
pub struct Store {
    conn: Connection,
    /// Archive write commit units issued so far (see
    /// [`Store::write_commit_count`]).
    write_commits: std::sync::atomic::AtomicU64,
    /// Content revision (see [`Store::revision`]).
    revision: std::sync::atomic::AtomicU64,
}

/// The searchable text of one stored row, under the same
/// rules `search_messages` has always used: a plain text
/// row's body, a photo or video's caption, a document's file
/// name (a nameless document reads as "Document", the name
/// the app conversion gives it), or an unsupported row's body
/// (its payload label, the whole of what it can say). Every
/// other kind has no searchable text.
fn searchable_text(body: &str, data: &MessageData) -> Option<String> {
    match &data.kind {
        None => Some(body.to_owned()),
        Some(backend::LiveMessageKind::Text) => Some(body.to_owned()),
        Some(backend::LiveMessageKind::Media { media: backend::MediaKind::Document, .. }) => Some(
            data.document_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "Document".to_owned()),
        ),
        Some(backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo | backend::MediaKind::Video,
            caption,
            ..
        }) => Some(caption.clone()),
        Some(backend::LiveMessageKind::Media { .. }) => None,
        Some(backend::LiveMessageKind::Unsupported(_)) => Some(body.to_owned()),
        Some(_) => None,
    }
}

/// The stored `search_text` value for one row: its searchable
/// text lowercased, or the empty string when it has none.
fn search_text_value(body: &str, data: &MessageData) -> String {
    searchable_text(body, data).map(|text| text.to_lowercase()).unwrap_or_default()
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

impl Store {
    /// How many archive write commit units this store has issued
    /// on the event-application write paths: one unit per write
    /// statement executed outside an explicit transaction (each
    /// is its own SQLCipher commit), and one unit per batched
    /// call however many rows it carries. The instrumented
    /// methods are the chat and message writers, the delivery,
    /// flag and tally writers, the two renames and the call
    /// recorder; user-action writers (labels, favorites, deletes)
    /// are not counted. The counter exists so sync-burst costs
    /// are measurable in tests and diagnostics instead of argued
    /// about; it is a store-API measure, not a raw SQLite one.
    pub fn write_commit_count(&self) -> u64 {
        self.write_commits.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Records one issued write commit unit (see
    /// [`Store::write_commit_count`]).
    fn note_write_commit(&self) {
        self.write_commits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// The archive's content revision: bumped by every
    /// write that can change what a search over the archive
    /// returns (message and chat writes, renames, flag
    /// writes, deletions), so a reader can key a cache on
    /// the content it actually read instead of on its query
    /// alone. Unlike the write-commit counter above, this
    /// one also counts user-action writers such as deletes:
    /// it versions content, not sync cost.
    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Records one content-changing write (see
    /// [`Store::revision`]).
    fn note_revision(&self) {
        self.revision.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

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

    fn init(conn: Connection) -> Result<Self, StoreError> {
        // secure_delete is per-connection, and this connection
        // is the only one the store ever uses, so setting it
        // here covers every delete the archive performs: freed
        // pages are zeroed as they are freed, instead of keeping
        // the deleted rows' bytes until the page happens to be
        // reused.
        //
        // cache_size is a deliberate residency decision:
        // the archive's page cache is capped
        // at 8 MiB (the negative form counts KiB) instead of
        // inheriting whatever default the library ships, so
        // the store's share of the process footprint is a
        // chosen bound. The working set the sync and paging
        // paths touch is far smaller; the sync replay harness
        // guards the timing.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON; PRAGMA cache_size = -8000;",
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
    fn scrub_view_once_captions_once(&self) -> Result<(), StoreError> {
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
            let data: MessageData = match data_text.as_deref() {
                Some(text) => Self::parse_message_data(text, chat_jid, id)?,
                None => MessageData::default(),
            };
            let entry = newest.entry(chat_jid.as_str()).or_insert((*timestamp, id.as_str(), false));
            if (*timestamp, id.as_str()) >= (entry.0, entry.1) {
                *entry = (*timestamp, id.as_str(), data.view_once);
            }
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
        for (chat_jid, (_, _, view_once)) in &newest {
            if *view_once {
                tx.execute(
                    "UPDATE chats SET preview = ?2 WHERE jid = ?1",
                    params![chat_jid, core::model::VIEW_ONCE_PREVIEW],
                )?;
            }
        }
        tx.commit()?;
        if scrubbed_any {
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
    fn reclaim_deleted(&self) -> Result<(), StoreError> {
        self.checkpoint_truncate()?;
        self.conn.execute_batch("VACUUM;")?;
        self.checkpoint_truncate()?;
        Ok(())
    }

    /// Flushes the WAL into the database file and truncates
    /// the WAL to zero length, so frames written before a
    /// deletion do not linger for the rest of the session.
    fn checkpoint_truncate(&self) -> Result<(), StoreError> {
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
        // The sender_jid column is generated from the payload
        // and indexed (schema v15): this match is an index
        // lookup, where the json_extract form it replaces
        // scanned the whole messages table per naming. The
        // formatted number is in the match set as an exact
        // value: a label already healed to the number (the
        // mapping-learned broadcast writes it) must still give
        // way to a real name, and an exact full number can only
        // ever be this sender.
        let bare_user = sender_jid.split('@').next().unwrap_or(sender_jid);
        let bare_user = bare_user.split(':').next().unwrap_or(bare_user);
        let formatted = format!("+{bare_user}");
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
        // The preview may carry the sender's raw user part
        // (archives written before the masked fallback), the
        // masked form, the formatted number, or the
        // server-masked form of the number; all are the same
        // unresolved placeholder. The server form is matched
        // by its exact candidates for this sender, never by
        // shape alone, so one person's mask cannot be confused
        // with another's.
        let raw = sender_jid.split('@').next().unwrap_or(sender_jid);
        let masked = masked_identifier(sender_jid);
        let mut preview_sql = String::from(
            "UPDATE chats SET preview_sender = ?2 WHERE preview_sender = ?1 OR preview_sender = ?3 OR preview_sender = ?4",
        );
        let mut preview_params: Vec<&str> = vec![raw, name, &masked, &formatted];
        let user = sender_jid.split('@').next().unwrap_or(sender_jid);
        let user = user.split(':').next().unwrap_or(user);
        let candidates = server_masked_candidates(user);
        for (i, candidate) in candidates.iter().enumerate() {
            preview_sql.push_str(&format!(" OR preview_sender = ?{}", i + 5));
            preview_params.push(candidate.as_str());
        }
        conn.execute(&preview_sql, rusqlite::params_from_iter(preview_params.iter()))?;
        Ok(Some(changed))
    }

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

    /// Inserts or replaces many message rows in a single
    /// transaction. A history-sync burst can carry thousands of
    /// upserts; paying one commit per row made the burst the
    /// slowest part of linking. Either every row lands or none
    /// does, matching the all-or-nothing shape callers expect
    /// from a batch.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn upsert_messages(&self, msgs: &[(LiveMessage, i64)]) -> Result<(), StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        for (msg, flags) in msgs {
            Self::write_message(&tx, msg, *flags)?;
        }
        tx.commit()?;
        self.note_write_commit();
        Ok(())
    }

    /// Parses one message row's rich payload. A payload that
    /// does not decode is a loud failure, never a silent
    /// default: treating it as empty would erase the row's
    /// references and thumbnails on the next rewrite.
    fn parse_message_data(text: &str, chat_jid: &str, id: &str) -> Result<MessageData, StoreError> {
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
        // that per message. Each leg below keeps the error
        // behavior it had when it read the row itself: the
        // strict legs fail on a corrupt payload, the delivery
        // leg tolerates it.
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
            photo_ref: msg.photo_ref.clone(),
            voice_ref: msg.voice_ref.clone(),
            video_ref: msg.video_ref.clone(),
            video_thumbnail: msg.video_thumbnail.clone().or(preserved_thumbnail),
            poster_ref: msg.poster_ref.clone(),
            video_width: msg.video_width,
            video_height: msg.video_height,
            voice_waveform: msg.voice_waveform.clone(),
            mentions: msg.mentions.clone(),
            photo_thumbnail: msg.photo_thumbnail.clone(),
            sticker_ref: msg.sticker_ref.clone(),
            gif_playback: msg.gif_playback,
            sticker_animated: msg.sticker_animated,
            sticker_lottie: msg.sticker_lottie,
            sticker_thumbnail: msg.sticker_thumbnail.clone(),
            document_ref: msg.document_ref.clone(),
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
            self.reclaim_deleted()?;
        }
        Ok(removed)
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
            self.reclaim_deleted()?;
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

    /// Stores one identity's profile picture row: the bytes
    /// when the identity has a picture, or `None` bytes for the
    /// negative (no picture, or privacy refused). `fetched_at`
    /// is unix seconds; the app ages negatives out and refetches
    /// them, while positives live until a picture-change event
    /// drops the row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn put_avatar(
        &self,
        jid: &str,
        picture_id: Option<&str>,
        bytes: Option<&[u8]>,
        fetched_at: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO avatars (jid, picture_id, bytes, fetched_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(jid) DO UPDATE SET picture_id = excluded.picture_id,
                bytes = excluded.bytes, fetched_at = excluded.fetched_at",
            params![jid, picture_id, bytes, fetched_at],
        )?;
        Ok(())
    }

    /// One identity's stored profile picture row, if any:
    /// `(picture_id, bytes, fetched_at)`. Bytes are `None` on a
    /// negative row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn avatar(&self, jid: &str) -> Result<Option<AvatarRow>, StoreError> {
        use rusqlite::OptionalExtension;
        let row = self
            .conn
            .query_row(
                "SELECT picture_id, bytes, fetched_at FROM avatars WHERE jid = ?1",
                params![jid],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Every stored profile picture row, for the app's launch
    /// seeding of its avatar cache.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn avatars(&self) -> Result<Vec<AvatarListing>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT jid, picture_id, bytes, fetched_at FROM avatars")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<Vec<u8>>>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Drops one identity's stored profile picture (a
    /// picture-change event made it stale).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_avatar(&self, jid: &str) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM avatars WHERE jid = ?1", params![jid])?;
        Ok(())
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

    /// Global message search over the archive (design standard
    /// section 25): every message, in any chat, whose visible
    /// text contains `query` as a case-insensitive substring,
    /// newest first, at most `limit` hits.
    ///
    /// Only text a reader of the conversation can see counts,
    /// mirroring core's one matcher (`visible_text`): a plain
    /// text message's body, a photo or video's caption, or a
    /// document's file name (a nameless document reads as
    /// "Document", the name the app conversion gives it). Every
    /// other media kind (audio, voice, sticker) has no
    /// searchable text: an audio file's caption slot carries
    /// its format label, not content, and a document never
    /// matches by its caption or body fallback. An unsupported
    /// message is the one exception: its body is its payload
    /// label and that label is the whole of what the message
    /// can say, so it matches on it. Deleted rows and
    /// view-once rows never match either.
    ///
    /// The match runs in SQL over the `search_text` column,
    /// which stores each row's lowercased searchable text from
    /// write time (see `searchable_text`), using `instr` for
    /// exact substring semantics: a zero-hit search decodes no
    /// payloads at all. Only candidate rows are decoded, to
    /// apply the deleted and view-once rules and to build the
    /// hit; a candidate whose payload does not decode is
    /// corrupt and is skipped, like every other reader skips
    /// it, never matched by its body column. Candidates are
    /// walked in result order until `limit` valid hits are
    /// collected or they run out.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT chat_jid, id, sender, body, timestamp, from_me, flags, data
             FROM messages
             WHERE instr(search_text, ?1) > 0
             ORDER BY timestamp DESC, id DESC, chat_jid DESC",
        )?;
        let rows = stmt.query_map(params![needle], |row| {
            let data_text: Option<String> = row.get(7)?;
            let sender: Option<String> = row.get(2)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                sender.unwrap_or_default(),
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)? != 0,
                row.get::<_, i64>(6)?,
                data_text,
            ))
        })?;
        let mut hits = Vec::new();
        for row in rows {
            let (chat_jid, message_id, sender, body, timestamp, from_me, flags, data_text) = row?;
            if flags & FLAG_DELETED != 0 {
                continue;
            }
            let data: MessageData = match data_text.as_deref() {
                None => MessageData::default(),
                Some(text) => match serde_json::from_str(text) {
                    Ok(data) => data,
                    Err(_) => continue,
                },
            };
            if data.view_once {
                continue;
            }
            // A document hit reports its file name as the
            // hit text: that is the text that matched, and
            // the snippet is built from it.
            let hit_body = match &data.kind {
                Some(backend::LiveMessageKind::Media {
                    media: backend::MediaKind::Document,
                    ..
                }) => searchable_text(&body, &data).unwrap_or(body),
                _ => body,
            };
            hits.push(SearchHit {
                chat_jid,
                message_id,
                sender,
                body: hit_body,
                timestamp,
                from_me,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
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

    /// The persisted blocked-chat set (chat ids), or `None` when
    /// no set has ever been stored in this archive. The
    /// distinction matters to the caller: a stored empty set is
    /// the server's word that nothing is blocked, while `None`
    /// means the archive has nothing to say and a legacy copy
    /// elsewhere (the legacy settings file) may still need
    /// migrating in. See [`BLOCKED_CHATS_KEY`] for why the set
    /// lives here and not in the settings file.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value that
    /// is not the JSON array [`Store::set_blocked_chats`] wrote.
    pub fn blocked_chats(&self) -> Result<Option<Vec<u64>>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = ?1",
                params![BLOCKED_CHATS_KEY],
                |row| row.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let ids: Vec<u64> = serde_json::from_str(&raw).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        Ok(Some(ids))
    }

    /// Replaces the persisted blocked-chat set. Called whenever
    /// the set changes locally and whenever the server's
    /// connect-time blocklist is adopted, so the stored copy
    /// always mirrors the last known truth.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_blocked_chats(&self, ids: &[u64]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&ids).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![BLOCKED_CHATS_KEY, raw],
        )?;
        Ok(())
    }

    /// Reads one raw `store_meta` value: the string under
    /// `key`, or `None` when the key was never written.
    fn meta_raw(&self, key: &str) -> Result<Option<String>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM store_meta WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        Ok(raw)
    }

    /// Writes one raw `store_meta` value, replacing what the
    /// key held.
    fn set_meta_raw(&self, key: &str, raw: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, raw],
        )?;
        Ok(())
    }

    /// Reads one string-set value from `store_meta`: the JSON
    /// array under `key`, or an empty vec when the key was
    /// never written. Shared by the synced sticker favorites,
    /// whose callers have no use for the never-written
    /// distinction the blocked set's reader preserves.
    fn meta_string_set(&self, key: &str) -> Result<Vec<String>, StoreError> {
        let Some(raw) = self.meta_raw(key)? else {
            return Ok(Vec::new());
        };
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
    }

    /// Writes one string-set value to `store_meta`, replacing
    /// what the key held.
    fn set_meta_string_set(&self, key: &str, values: &[String]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&values).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.set_meta_raw(key, &raw)
    }

    /// The persisted synced sticker favorites: the filehashes
    /// the app-state sync marks favorite, in stored order.
    /// Empty when no set has ever been stored.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value
    /// that is not the JSON array the setter wrote.
    pub fn sticker_favorites(&self) -> Result<Vec<String>, StoreError> {
        self.meta_string_set(STICKER_FAVORITES_KEY)
    }

    /// Replaces the persisted synced sticker favorites.
    /// Called on every sync-driven change, so the stored copy
    /// always mirrors the last known set.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_sticker_favorites(&self, filehashes: &[String]) -> Result<(), StoreError> {
        self.set_meta_string_set(STICKER_FAVORITES_KEY, filehashes)
    }

    /// The persisted synced recent-sticker removals, as
    /// (filehash, cutoff) pairs: a removal suppresses the
    /// filehash's archived sticker occurrences at or before
    /// its cutoff, and a later occurrence revives the sticker.
    /// A value written before cutoffs
    /// existed is a plain array of filehashes; those entries
    /// read back with a `None` cutoff, for the caller to
    /// resolve against the archive scan. Empty when none have
    /// ever been stored.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value
    /// that is neither the pair array the setter wrote nor
    /// the legacy string array.
    pub fn recent_sticker_removal_cutoffs(&self) -> Result<Vec<(String, Option<i64>)>, StoreError> {
        let Some(raw) = self.meta_raw(RECENT_STICKER_REMOVALS_KEY)? else {
            return Ok(Vec::new());
        };
        let invalid = |what: &str| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_owned()),
            )))
        };
        let value: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let array =
            value.as_array().ok_or_else(|| invalid("the removals value is not an array"))?;
        let mut out = Vec::new();
        for entry in array {
            match entry {
                serde_json::Value::String(hash) => out.push((hash.clone(), None)),
                serde_json::Value::Array(pair) if pair.len() == 2 => {
                    let hash = pair[0]
                        .as_str()
                        .ok_or_else(|| invalid("a removal pair without a filehash"))?;
                    let cutoff = pair[1]
                        .as_i64()
                        .ok_or_else(|| invalid("a removal pair without a cutoff"))?;
                    out.push((hash.to_owned(), Some(cutoff)));
                }
                _ => return Err(invalid("a removal entry of no known shape")),
            }
        }
        Ok(out)
    }

    /// Replaces the persisted synced recent-sticker removals
    /// with the (filehash, cutoff) pairs given.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_recent_sticker_removal_cutoffs(
        &self,
        removals: &[(String, i64)],
    ) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&removals).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.set_meta_raw(RECENT_STICKER_REMOVALS_KEY, &raw)
    }

    /// Every distinct sticker the archive holds a download
    /// reference for, as `(filehash, reference, timestamp)`
    /// rows, newest first: the resolution table behind the
    /// picker's synced Favorites and Recents sections, which
    /// know stickers by filehash while the archive records
    /// references per message. A sticker received more than
    /// once appears once, under its newest message's
    /// reference. Rows whose payload does not parse are
    /// skipped: this scan is a derived index over rows whose
    /// own read paths report corruption loudly, and one bad
    /// row must not empty the index.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn sticker_refs_by_filehash(
        &self,
    ) -> Result<Vec<(String, backend::StickerRef, i64)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT data, timestamp FROM messages \
             WHERE data LIKE '%\"sticker_ref\"%' ORDER BY timestamp DESC",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?)))?;
        let mut out: Vec<(String, backend::StickerRef, i64)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            let (data_text, timestamp) = row?;
            let Some(data_text) = data_text else { continue };
            let Ok(data) = serde_json::from_str::<MessageData>(&data_text) else { continue };
            let Some(reference) = data.sticker_ref else { continue };
            let filehash = core::model::sticker_filehash(&reference.file_sha256);
            if seen.insert(filehash.clone()) {
                out.push((filehash, reference, timestamp));
            }
        }
        Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;
    use backend::fake::{scripted_chats, scripted_messages};

    fn temp_db_path(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-store-test-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("archive.db")
    }

    fn call_record(call_id: &str, started_at: i64) -> backend::CallRecord {
        backend::CallRecord {
            id: 0,
            call_id: call_id.to_owned(),
            chat_jid: "12025550111@s.whatsapp.net".to_owned(),
            video: false,
            outgoing: false,
            missed: true,
            duration_secs: 0,
            started_at,
        }
    }

    /// A malformed label row fails the labels query alone:
    /// the association queries read strings only and keep
    /// working. This independence is why the app's load
    /// prune must never run against a failed labels load.
    #[test]
    fn a_malformed_label_row_fails_only_the_labels_query() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO labels (id, name, color, predefined_id)
                 VALUES ('bad', 'Bad', 'red', NULL)",
                [],
            )
            .unwrap();
        store.set_chat_label("bad", "123@s.whatsapp.net", true).unwrap();
        assert!(store.labels().is_err(), "the typed read rejects the text color");
        assert_eq!(store.chat_labels().unwrap().len(), 1, "the associations still read");
    }

    /// The store's page cache is the deliberate 8 MiB bound
    /// init sets, not the library default.
    #[test]
    fn page_cache_is_the_deliberate_bound() {
        let store = Store::open_in_memory().unwrap();
        let cache_size: i64 =
            store.conn.query_row("PRAGMA cache_size", [], |row| row.get(0)).unwrap();
        assert_eq!(cache_size, -8000, "the cache bound is the chosen 8 MiB");
    }

    /// The call history round-trips every field and reads back
    /// newest first, the order the Calls panel renders.
    #[test]
    fn call_history_round_trips_newest_first() {
        let store = Store::open_in_memory().unwrap();
        let mut connected = call_record("call-old", 1_700_000_000);
        connected.missed = false;
        connected.outgoing = true;
        connected.video = true;
        connected.duration_secs = 125;
        store.record_call(&connected).unwrap();
        store.record_call(&call_record("call-new", 1_700_003_600)).unwrap();
        let history = store.call_history().unwrap();
        assert_eq!(history.len(), 2);
        let newest = &history[0];
        assert_eq!(newest.call_id, "call-new");
        assert!(newest.missed && !newest.outgoing && !newest.video);
        assert_ne!(newest.id, 0, "read-back records carry their row id");
        let oldest = &history[1];
        assert_eq!(oldest.call_id, "call-old");
        assert_eq!(oldest.chat_jid, "12025550111@s.whatsapp.net");
        assert!(oldest.video && oldest.outgoing && !oldest.missed);
        assert_eq!(oldest.duration_secs, 125);
        assert_eq!(oldest.started_at, 1_700_000_000);
    }

    /// A call reported twice (its end event and a missed-call
    /// event) is stored once, under the first record.
    #[test]
    fn record_call_keeps_only_the_first_record_of_a_call() {
        let store = Store::open_in_memory().unwrap();
        let first = store.record_call(&call_record("call-1", 1_700_000_000)).unwrap();
        assert!(first.is_some(), "the first record is stored");
        let mut duplicate = call_record("call-1", 1_700_000_000);
        duplicate.missed = false;
        duplicate.duration_secs = 30;
        let second = store.record_call(&duplicate).unwrap();
        assert!(second.is_none(), "the duplicate is ignored");
        let history = store.call_history().unwrap();
        assert_eq!(history.len(), 1);
        assert!(history[0].missed, "the first record wins");
    }

    /// The history is durable: records written by one open are
    /// read back by the next, so the Calls panel survives an app
    /// restart.
    #[test]
    fn call_history_survives_a_reopen() {
        let path = temp_db_path("calls");
        let _ = std::fs::remove_file(&path);
        let key = [7u8; 32];
        {
            let store = Store::open(&path, &key).unwrap();
            store.record_call(&call_record("call-1", 1_700_000_000)).unwrap();
        }
        let store = Store::open(&path, &key).unwrap();
        let history = store.call_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].call_id, "call-1");
        let _ = std::fs::remove_file(&path);
    }

    /// Favorites round-trip through their dedicated
    /// accessors, and a chat-list sync (which writes rows
    /// through `upsert_chat`, the only chat write the sync
    /// paths have) cannot wipe a flag: the favorite column is
    /// not part of that write, by construction.
    #[test]
    fn chat_favorites_round_trip_and_survive_chat_upserts() {
        let store = Store::open_in_memory().unwrap();
        let chats = scripted_chats();
        for chat in &chats {
            store.upsert_chat(chat).unwrap();
        }
        assert!(store.chat_favorites().unwrap().is_empty(), "nothing is a favorite by default");

        store.set_chat_favorite(&chats[0].jid, true).unwrap();
        store.set_chat_favorite(&chats[2].jid, true).unwrap();
        // JID order, not insertion order.
        let mut expected = vec![chats[0].jid.clone(), chats[2].jid.clone()];
        expected.sort();
        assert_eq!(store.chat_favorites().unwrap(), expected);

        // A re-sync rewrites every chat row (new previews, new
        // timestamps); the favorites must come through intact.
        for chat in &chats {
            let mut resynced = chat.clone();
            resynced.preview = "a newer preview".to_owned();
            resynced.timestamp += 60;
            store.upsert_chat(&resynced).unwrap();
        }
        assert_eq!(store.chat_favorites().unwrap(), expected, "a sync must not wipe favorites");

        store.set_chat_favorite(&chats[0].jid, false).unwrap();
        assert_eq!(store.chat_favorites().unwrap(), vec![chats[2].jid.clone()]);

        // A JID the archive does not hold cannot become a
        // favorite, and setting one is not an error.
        store.set_chat_favorite("0@s.whatsapp.net", true).unwrap();
        assert_eq!(store.chat_favorites().unwrap(), vec![chats[2].jid.clone()]);
    }

    /// The flags are durable state, not session
    /// state: they read back after the archive is closed and
    /// reopened.
    #[test]
    fn chat_favorites_survive_a_reopen() {
        let path = temp_db_path("favorites");
        let _ = std::fs::remove_file(&path);
        let key = [7u8; 32];
        let jid = scripted_chats()[1].jid.clone();
        {
            let store = Store::open(&path, &key).unwrap();
            store.upsert_chat(&scripted_chats()[1]).unwrap();
            store.set_chat_favorite(&jid, true).unwrap();
        }
        let store = Store::open(&path, &key).unwrap();
        assert_eq!(store.chat_favorites().unwrap(), vec![jid]);
        let _ = std::fs::remove_file(&path);
    }

    /// An archive written by the previous build
    /// (schema v9: every current table, no favorite column)
    /// migrates to v10 with its rows intact and no favorites,
    /// and the migrated archive takes flags.
    #[test]
    fn migration_from_v9_adds_an_unset_favorite_column() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE chats (
                jid TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                preview_sender TEXT,
                timestamp INTEGER NOT NULL DEFAULT 0,
                unread INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                ephemeral_secs INTEGER NOT NULL DEFAULT 0,
                muted INTEGER NOT NULL DEFAULT 0,
                mute_until INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                data TEXT,
                flags INTEGER NOT NULL DEFAULT 0,
                expires_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            CREATE TABLE store_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE calls (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                call_id TEXT NOT NULL UNIQUE,
                chat_jid TEXT NOT NULL,
                video INTEGER NOT NULL DEFAULT 0,
                outgoing INTEGER NOT NULL DEFAULT 0,
                missed INTEGER NOT NULL DEFAULT 0,
                duration_secs INTEGER NOT NULL DEFAULT 0,
                started_at INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO chats (jid, title, kind) VALUES ('123@s.whatsapp.net', 'Ana', 'dm');
            PRAGMA user_version = 9;",
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(store.chat_favorites().unwrap().is_empty(), "existing chats start unfavorited");
        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 1, "the v9 row survived the migration");
        assert_eq!(chats[0].title, "Ana");
        store.set_chat_favorite("123@s.whatsapp.net", true).unwrap();
        assert_eq!(store.chat_favorites().unwrap(), vec!["123@s.whatsapp.net".to_owned()]);
    }

    #[test]
    fn encrypted_archive_opens_only_with_its_key() {
        let path = temp_db_path("encrypted");
        let key = [7u8; 32];
        {
            let store = Store::open(&path, &key).unwrap();
            assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        }
        // The file on disk is not a plaintext SQLite database.
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3\0"));
        // The right key reopens it; a wrong key is refused.
        assert!(Store::open(&path, &key).is_ok());
        assert!(Store::open(&path, &[9u8; 32]).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn plaintext_archive_is_converted_on_first_open() {
        let path = temp_db_path("migrate");
        {
            // A legacy plaintext archive with a row of user data.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE legacy (body TEXT); INSERT INTO legacy VALUES ('hello');",
            )
            .unwrap();
        }
        let key = [3u8; 32];
        let store = Store::open(&path, &key).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3\0"));
        // The legacy table survived the conversion, readable only
        // through a keyed connection.
        let conn = Connection::open(&path).unwrap();
        apply_key(&conn, &key).unwrap();
        let body: String = conn.query_row("SELECT body FROM legacy", [], |row| row.get(0)).unwrap();
        assert_eq!(body, "hello");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migration_reaches_current_version_and_is_idempotent() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn migration_converges_when_version_zero_already_has_tables() {
        // A pre-versioning archive: the v1 tables exist but
        // user_version was never stamped, so it reads 0. The
        // ladder must not die on "table already exists"; it adds
        // the missing columns and reaches the current version.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE chats (
                jid TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                preview_sender TEXT,
                timestamp INTEGER NOT NULL DEFAULT 0,
                unread INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            CREATE INDEX idx_messages_chat_time ON messages (chat_jid, timestamp);
            INSERT INTO chats (jid, title, kind) VALUES ('123@s.whatsapp.net', 'Ana', 'dm');",
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        // The converged schema is fully usable and the row kept.
        store.upsert_chat(&scripted_chats()[0]).unwrap();
        let chats = store.chats().unwrap();
        assert!(chats.iter().any(|c| c.title == "Ana"), "pre-existing row survived: {chats:?}");
        store.migrate().unwrap();
    }

    #[test]
    fn migration_converges_when_a_step_was_already_applied() {
        // Version says 3, but the v4 columns are already present
        // (an interrupted or hand-repaired file): the v4 step
        // must not die on "duplicate column name".
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE chats (
                jid TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                preview_sender TEXT,
                timestamp INTEGER NOT NULL DEFAULT 0,
                unread INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                data TEXT,
                flags INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
            ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
            PRAGMA user_version = 3;",
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        store.upsert_chat(&scripted_chats()[0]).unwrap();
    }

    #[test]
    fn chat_and_message_round_trip() {
        let store = Store::open_in_memory().unwrap();
        for chat in scripted_chats() {
            store.upsert_chat(&chat).unwrap();
        }
        for msg in scripted_messages() {
            store.upsert_message(&msg, 0).unwrap();
        }
        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 8);
        assert_eq!(chats[0].jid, scripted_chats()[0].jid, "most recent first");
        let msgs: Vec<LiveMessage> = store
            .messages(backend::fake::FAKE_DM_JID)
            .unwrap()
            .into_iter()
            .map(|(m, _)| m)
            .collect();
        assert_eq!(msgs, scripted_messages());
    }

    /// The forwarding chain count archives with the message,
    /// so the "Forwarded many times" label survives a restart;
    /// a message that was never forwarded reads back as zero.
    #[test]
    fn forwarding_score_round_trips() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut forwarded =
            LiveMessage::text("f1", chat.jid.clone(), None, "passed along", 100, false);
        forwarded.forwarded = true;
        forwarded.forwarding_score = 7;
        store.upsert_message(&forwarded, 0).unwrap();
        let plain = LiveMessage::text("f2", chat.jid.clone(), None, "first hand", 200, false);
        store.upsert_message(&plain, 0).unwrap();
        let msgs: Vec<LiveMessage> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m).collect();
        let fwd = msgs.iter().find(|m| m.id == "f1").expect("forwarded message stored");
        assert!(fwd.forwarded);
        assert_eq!(fwd.forwarding_score, 7);
        let plain = msgs.iter().find(|m| m.id == "f2").expect("plain message stored");
        assert!(!plain.forwarded);
        assert_eq!(plain.forwarding_score, 0);
    }

    #[test]
    fn delivery_state_round_trips_and_never_downgrades() {
        // Delivery is persisted synced state. A
        // Read message reloads as Read, a Sent-only message as
        // Sent, and a later rewrite carrying a lesser state
        // never lowers the archived one.
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut read_msg = LiveMessage::text("d1", chat.jid.clone(), None, "seen", 100, true);
        read_msg.delivery = Some(backend::DeliveryState::Read);
        store.upsert_message(&read_msg, 0).unwrap();
        let mut sent_msg = LiveMessage::text("d2", chat.jid.clone(), None, "sent", 200, true);
        sent_msg.delivery = Some(backend::DeliveryState::Sent);
        store.upsert_message(&sent_msg, 0).unwrap();
        let loaded = store.messages(&chat.jid).unwrap();
        assert_eq!(loaded[0].0.delivery, Some(backend::DeliveryState::Read));
        assert_eq!(loaded[1].0.delivery, Some(backend::DeliveryState::Sent));
        // A re-upsert with a lesser state keeps Read.
        let mut lesser = read_msg.clone();
        lesser.delivery = Some(backend::DeliveryState::Delivered);
        store.upsert_message(&lesser, 0).unwrap();
        // The receipt path advances monotonically too.
        assert!(store.set_message_delivery(&chat.jid, "d2", backend::DeliveryState::Read).unwrap());
        assert!(!store
            .set_message_delivery(&chat.jid, "d2", backend::DeliveryState::Sent)
            .unwrap());
        let loaded = store.messages(&chat.jid).unwrap();
        assert_eq!(loaded[0].0.delivery, Some(backend::DeliveryState::Read));
        assert_eq!(loaded[1].0.delivery, Some(backend::DeliveryState::Read));
    }

    #[test]
    fn newest_message_skips_a_corrupt_row_to_the_survivor() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let survivor = LiveMessage::text(
            "survivor",
            chat.jid.clone(),
            Some("A".into()),
            "survivor text",
            100,
            false,
        );
        store.upsert_message(&survivor, 0).unwrap();
        let newest = LiveMessage::text(
            "newest",
            chat.jid.clone(),
            Some("A".into()),
            "newest text",
            200,
            false,
        );
        store.upsert_message(&newest, 0).unwrap();
        store
            .conn
            .execute("UPDATE messages SET data = 'not-json' WHERE id = 'newest'", [])
            .unwrap();
        // The store's own convention (messages_reporting): the
        // corrupt row is skipped and the survivor remains.
        let (rows, skipped) = store.messages_reporting(&chat.jid).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.id, "survivor");
        assert_eq!(skipped, vec!["newest".to_string()]);
        // The preview recompute's reader follows the same
        // convention instead of handing back the sentinel row.
        let newest_read = store.newest_message(&chat.jid).unwrap();
        assert!(
            newest_read
                .as_ref()
                .is_some_and(|(m, _)| m.id == "survivor" && m.body == "survivor text"),
            "newest_message should skip the corrupt row to the survivor, got: {:?}",
            newest_read.map(|(m, _)| (m.id, m.body, m.sender_jid))
        );
    }

    #[test]
    fn local_outbox_states_round_trip_and_transition_exactly() {
        // A pending echo archived at send time
        // reloads as Sending (never as sent), the local setter
        // moves it to Failed and back (the two states share a
        // rank, so only the exact setter can), synced evidence
        // still advances it monotonically, and the local setter
        // never lowers a confirmed row afterwards.
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut echo = LiveMessage::text("p1", chat.jid.clone(), None, "pending", 100, true);
        echo.delivery = Some(backend::DeliveryState::Sending);
        store.upsert_message(&echo, 0).unwrap();
        let loaded = store.messages(&chat.jid).unwrap();
        assert_eq!(loaded[0].0.delivery, Some(backend::DeliveryState::Sending));
        assert!(store.set_local_delivery(&chat.jid, "p1", backend::DeliveryState::Failed).unwrap());
        let loaded = store.messages(&chat.jid).unwrap();
        assert_eq!(loaded[0].0.delivery, Some(backend::DeliveryState::Failed));
        assert!(store
            .set_local_delivery(&chat.jid, "p1", backend::DeliveryState::Sending)
            .unwrap());
        // Receipt evidence advances the pending row as usual.
        assert!(store
            .set_message_delivery(&chat.jid, "p1", backend::DeliveryState::Delivered)
            .unwrap());
        // And a late local transition cannot lower it again.
        assert!(!store
            .set_local_delivery(&chat.jid, "p1", backend::DeliveryState::Failed)
            .unwrap());
        let loaded = store.messages(&chat.jid).unwrap();
        assert_eq!(loaded[0].0.delivery, Some(backend::DeliveryState::Delivered));
    }

    #[test]
    fn starred_messages_span_all_chats() {
        // The Starred panel's source is the
        // persisted flags across chats, including chats that
        // were never opened.
        let store = Store::open_in_memory().unwrap();
        for chat in scripted_chats() {
            store.upsert_chat(&chat).unwrap();
        }
        let a = LiveMessage::text(
            "sa",
            scripted_chats()[0].jid.clone(),
            Some("A".into()),
            "one",
            100,
            false,
        );
        let b = LiveMessage::text(
            "sb",
            scripted_chats()[1].jid.clone(),
            Some("B".into()),
            "two",
            200,
            false,
        );
        store.upsert_message(&a, FLAG_STARRED).unwrap();
        store.upsert_message(&b, FLAG_STARRED).unwrap();
        let starred = store.starred_messages().unwrap();
        assert_eq!(starred.len(), 2);
        assert_eq!(starred[0].0.id, "sb", "newest first");
        assert_eq!(starred[1].0.id, "sa");
    }

    #[test]
    fn timed_mute_end_round_trips_through_the_archive() {
        // Schema v12: a timed mute's end persists with the mute
        // flag, so the mute survives a restart with its deadline
        // intact (section 24).
        let store = Store::open_in_memory().unwrap();
        let mut chat = scripted_chats()[0].clone();
        chat.muted = true;
        chat.mute_until = 1_700_028_800;
        store.upsert_chat(&chat).unwrap();
        let chats = store.chats().unwrap();
        let read = chats.iter().find(|c| c.jid == chat.jid).unwrap();
        assert!(read.muted);
        assert_eq!(read.mute_until, 1_700_028_800);
    }

    #[test]
    fn locked_flag_round_trips_through_the_archive() {
        // Schema v13: the chat-lock flag persists on the chat
        // row, so a locked chat is still locked (and hidden)
        // after a restart, and an upsert can unlock it again.
        let store = Store::open_in_memory().unwrap();
        let mut chat = scripted_chats()[0].clone();
        chat.locked = true;
        store.upsert_chat(&chat).unwrap();
        let chats = store.chats().unwrap();
        let read = chats.iter().find(|c| c.jid == chat.jid).unwrap();
        assert!(read.locked);
        chat.locked = false;
        store.upsert_chat(&chat).unwrap();
        let chats = store.chats().unwrap();
        let read = chats.iter().find(|c| c.jid == chat.jid).unwrap();
        assert!(!read.locked);
    }

    #[test]
    fn labels_and_quick_replies_round_trip_through_the_archive() {
        // Schema v14: label definitions, their chat and
        // message associations, and the synced quick replies
        // persist, and deleting a label prunes its
        // associations with it.
        let store = Store::open_in_memory().unwrap();
        let label = backend::LiveLabel {
            id: "7".to_owned(),
            name: "Urgent".to_owned(),
            color: 3,
            predefined_id: None,
        };
        store.set_label(&label).unwrap();
        store.set_chat_label("7", "123@s.whatsapp.net", true).unwrap();
        store.set_message_label("7", "123@s.whatsapp.net", "M1", true).unwrap();
        let reply = backend::LiveQuickReply {
            id: "q1".to_owned(),
            shortcut: "hours".to_owned(),
            message: "We are open 8 to 5.".to_owned(),
            keywords: vec!["open".to_owned(), "time".to_owned()],
            count: 2,
        };
        store.set_quick_reply(&reply).unwrap();
        assert_eq!(store.labels().unwrap(), vec![label]);
        assert_eq!(
            store.chat_labels().unwrap(),
            vec![("7".to_owned(), "123@s.whatsapp.net".to_owned())]
        );
        assert_eq!(
            store.message_labels().unwrap(),
            vec![("7".to_owned(), "123@s.whatsapp.net".to_owned(), "M1".to_owned())]
        );
        assert_eq!(store.quick_replies().unwrap(), vec![reply]);
        store.set_chat_label("7", "123@s.whatsapp.net", false).unwrap();
        assert!(store.chat_labels().unwrap().is_empty());
        store.delete_label("7").unwrap();
        assert!(store.labels().unwrap().is_empty());
        assert!(store.message_labels().unwrap().is_empty());
        store.delete_quick_reply("q1").unwrap();
        assert!(store.quick_replies().unwrap().is_empty());
    }

    #[test]
    fn blocked_chats_round_trip_through_the_archive() {
        // The blocked set's persisted home is this encrypted
        // archive: a fresh archive has never
        // stored a set, a stored set reads back exactly, a
        // replacement replaces wholesale, and a stored empty set
        // stays distinguishable from "never stored".
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.blocked_chats().unwrap(), None, "nothing stored yet");
        store.set_blocked_chats(&[11, 22, 33]).unwrap();
        assert_eq!(store.blocked_chats().unwrap(), Some(vec![11, 22, 33]));
        store.set_blocked_chats(&[7]).unwrap();
        assert_eq!(store.blocked_chats().unwrap(), Some(vec![7]), "replacement is wholesale");
        store.set_blocked_chats(&[]).unwrap();
        assert_eq!(
            store.blocked_chats().unwrap(),
            Some(Vec::new()),
            "a stored empty set is a statement, not an absence"
        );
    }

    /// The synced sticker sets persist in the archive: a fresh
    /// archive reads both as empty, a stored set reads back
    /// exactly, and a replacement replaces wholesale.
    #[test]
    fn sticker_sync_sets_round_trip_through_the_archive() {
        let store = Store::open_in_memory().unwrap();
        assert!(store.sticker_favorites().unwrap().is_empty());
        assert!(store.recent_sticker_removal_cutoffs().unwrap().is_empty());
        store.set_sticker_favorites(&["hash-a".to_owned(), "hash-b".to_owned()]).unwrap();
        store.set_recent_sticker_removal_cutoffs(&[("hash-c".to_owned(), 1_700_000_000)]).unwrap();
        assert_eq!(store.sticker_favorites().unwrap(), ["hash-a", "hash-b"]);
        assert_eq!(
            store.recent_sticker_removal_cutoffs().unwrap(),
            [("hash-c".to_owned(), Some(1_700_000_000))],
            "a removal reads back with the cutoff it was stored with"
        );
        store.set_sticker_favorites(&["hash-d".to_owned()]).unwrap();
        assert_eq!(store.sticker_favorites().unwrap(), ["hash-d"], "replacement is wholesale");
    }

    /// A removals value written before
    /// cutoffs existed is a plain array of filehashes. It
    /// reads back with unresolved (`None`) cutoffs, never as
    /// an error and never silently dropped: the caller
    /// resolves each against the archive scan.
    #[test]
    fn legacy_recent_sticker_removals_read_back_with_unresolved_cutoffs() {
        let store = Store::open_in_memory().unwrap();
        store.set_meta_raw(RECENT_STICKER_REMOVALS_KEY, "[\"hash-a\",\"hash-b\"]").unwrap();
        assert_eq!(
            store.recent_sticker_removal_cutoffs().unwrap(),
            [("hash-a".to_owned(), None), ("hash-b".to_owned(), None)]
        );
    }

    /// The filehash resolution scan reads the references the
    /// message writes archived: one row per distinct sticker,
    /// newest first, keyed by the base64 of the reference's
    /// decrypted-file digest.
    #[test]
    fn sticker_refs_by_filehash_resolves_the_archived_references() {
        let store = Store::open_in_memory().unwrap();
        let reference = |seed: u8| backend::StickerRef {
            direct_path: format!("/sticker-{seed}"),
            media_key: vec![seed; 32],
            file_sha256: vec![seed; 32],
            file_enc_sha256: vec![seed.wrapping_add(1); 32],
            file_length: 100,
        };
        let mut older = search_text("s1", "111@s.whatsapp.net", "Sticker", 100);
        older.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Sticker,
            caption: String::new(),
            seconds: 0,
            size_bytes: 10,
        };
        older.sticker_ref = Some(reference(7));
        store.upsert_message(&older, 0).unwrap();
        let mut newer = search_text("s2", "111@s.whatsapp.net", "Sticker", 200);
        newer.kind = older.kind.clone();
        newer.sticker_ref = Some(reference(9));
        store.upsert_message(&newer, 0).unwrap();
        // The same sticker again, later: still one row, under
        // the newest occurrence.
        let mut repeat = search_text("s3", "222@s.whatsapp.net", "Sticker", 300);
        repeat.kind = older.kind.clone();
        repeat.sticker_ref = Some(reference(7));
        store.upsert_message(&repeat, 0).unwrap();

        let rows = store.sticker_refs_by_filehash().unwrap();
        assert_eq!(rows.len(), 2, "one row per distinct sticker: {rows:?}");
        assert_eq!(rows[0].0, core::model::sticker_filehash(&[7u8; 32]), "newest first");
        assert_eq!(rows[0].2, 300);
        assert_eq!(rows[1].0, core::model::sticker_filehash(&[9u8; 32]));
        assert_eq!(rows[1].1.direct_path, "/sticker-9");
    }

    #[test]
    fn upsert_messages_writes_the_whole_batch() {
        let store = Store::open_in_memory().unwrap();
        let msgs = scripted_messages();
        let batch: Vec<(LiveMessage, i64)> =
            msgs.iter().cloned().map(|m| (m, FLAG_STARRED)).collect();
        store.upsert_messages(&batch).unwrap();
        let loaded = store.messages(&msgs[0].chat_jid).unwrap();
        assert_eq!(loaded.len(), msgs.len(), "every batched row lands");
        assert!(
            loaded.iter().all(|(_, flags)| *flags == FLAG_STARRED),
            "batched rows carry their flags"
        );
        assert_eq!(
            loaded.iter().map(|(m, _)| m).collect::<Vec<_>>(),
            msgs.iter().collect::<Vec<_>>(),
            "batched rows round-trip like single upserts"
        );
        // An empty batch is a no-op, not an error.
        store.upsert_messages(&[]).unwrap();
    }

    #[test]
    fn upsert_updates_in_place() {
        let store = Store::open_in_memory().unwrap();
        let mut chat = scripted_chats()[0].clone();
        store.upsert_chat(&chat).unwrap();
        chat.preview = "changed".to_owned();
        store.upsert_chat(&chat).unwrap();
        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].preview, "changed");

        let mut msg = scripted_messages()[0].clone();
        store.upsert_message(&msg, 0).unwrap();
        msg.body = "edited".to_owned();
        store.upsert_message(&msg, 0).unwrap();
        let msgs = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].0.body, "edited");
    }

    #[test]
    fn set_message_flags_preserves_the_row() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.quoted_body = Some("original context".to_owned());
        store.upsert_message(&msg, 0).unwrap();
        assert!(store.set_message_flags(&msg.chat_jid, &msg.id, FLAG_STARRED).unwrap());
        let rows = store.messages(&msg.chat_jid).unwrap();
        let (loaded, flags) = &rows[0];
        assert_eq!(*flags, FLAG_STARRED);
        assert_eq!(loaded.timestamp, msg.timestamp, "timestamp must survive");
        assert_eq!(loaded.quoted_body.as_deref(), Some("original context"));
        assert_eq!(loaded.body, msg.body);
        // Missing rows report false instead of fabricating one.
        assert!(!store.set_message_flags(&msg.chat_jid, "nope", 0).unwrap());
    }

    /// A single-bit update lands on the stored word without
    /// disturbing its other bits, in both directions, and a
    /// missing row reports false.
    #[test]
    fn update_message_flag_changes_one_bit_of_the_stored_word() {
        let store = Store::open_in_memory().unwrap();
        let msg = scripted_messages()[0].clone();
        store.upsert_message(&msg, FLAG_STARRED | FLAG_PINNED_MESSAGE).unwrap();
        assert!(store.update_message_flag(&msg.chat_jid, &msg.id, FLAG_KEPT, true).unwrap());
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].1, FLAG_STARRED | FLAG_PINNED_MESSAGE | FLAG_KEPT);
        assert!(store.update_message_flag(&msg.chat_jid, &msg.id, FLAG_STARRED, false).unwrap());
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].1, FLAG_PINNED_MESSAGE | FLAG_KEPT, "only the named bit moved");
        assert!(!store.update_message_flag(&msg.chat_jid, "nope", FLAG_KEPT, true).unwrap());
    }

    /// The archive-side expiry pass: a row whose
    /// timer ran out is deleted by its own stamp, a kept row
    /// past its timer survives (keep-in-chat is the feature's
    /// own exemption), an unexpired row and a row with no timer
    /// survive, and a second pass finds nothing left to do.
    #[test]
    fn delete_expired_messages_removes_only_unkept_expired_rows() {
        let store = Store::open_in_memory().unwrap();
        let chat_jid = "6281234567890@s.whatsapp.net";
        let mut expired = LiveMessage::text("gone", chat_jid, None, "timed secret", 100, false);
        expired.expires_at = 500;
        store.upsert_message(&expired, FLAG_STARRED).unwrap();
        let mut kept = LiveMessage::text("kept", chat_jid, None, "kept secret", 110, false);
        kept.expires_at = 500;
        store.upsert_message(&kept, FLAG_STARRED | FLAG_KEPT).unwrap();
        let mut pending = LiveMessage::text("pending", chat_jid, None, "not yet", 120, false);
        pending.expires_at = 5_000;
        store.upsert_message(&pending, 0).unwrap();
        let plain = LiveMessage::text("plain", chat_jid, None, "no timer", 130, false);
        store.upsert_message(&plain, 0).unwrap();

        assert_eq!(
            store.delete_expired_messages(1_000).unwrap(),
            [(chat_jid.to_owned(), "gone".to_owned())],
            "the pass names the one row it removed, so the caller can remove its files"
        );
        let rows = store.messages(chat_jid).unwrap();
        let ids: Vec<&str> = rows.iter().map(|(m, _)| m.id.as_str()).collect();
        assert_eq!(ids, ["kept", "pending", "plain"], "only the unkept expired row is gone");
        // The archive-fed surfaces read the same rows: the
        // deleted star leaves the starred set, the kept star
        // stays in it, and search no longer finds the body.
        let starred = store.starred_messages().unwrap();
        assert_eq!(starred.len(), 1, "the kept star alone remains starred");
        assert_eq!(starred[0].0.id, "kept");
        let hits = store.search_messages("timed secret", 10).unwrap();
        assert!(hits.is_empty(), "search no longer finds the expired body");
        assert!(store.delete_expired_messages(1_000).unwrap().is_empty(), "the pass is idempotent");
    }

    /// A rewrite's flag word is floored at the stored word:
    /// an upsert carrying no word for a row (the
    /// entry-less resolution) cannot clear the bits the row
    /// carries, including the keep bit no LiveMessage field
    /// models, while a rewrite carrying a new bit still lands
    /// it and the row's other fields still refresh.
    #[test]
    fn upsert_floors_the_flag_word_at_the_stored_word() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        store.upsert_message(&msg, FLAG_STARRED | FLAG_KEPT).unwrap();
        msg.body = "rewritten".to_owned();
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.body, "rewritten", "the rewrite still lands");
        assert_eq!(
            rows[0].1,
            FLAG_STARRED | FLAG_KEPT,
            "the stored bits survive a wordless rewrite"
        );
        store.upsert_message(&msg, FLAG_PINNED_MESSAGE).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(
            rows[0].1,
            FLAG_STARRED | FLAG_KEPT | FLAG_PINNED_MESSAGE,
            "a carried bit joins the stored word"
        );
    }

    /// Avatars round-trip: bytes with their picture id, the
    /// negative row (no bytes) that keeps a photo-less contact
    /// from being re-asked for a day, the full listing the app
    /// seeds its session from, and deletion on invalidation.
    #[test]
    fn avatars_round_trip_with_negatives_and_delete() {
        let store = Store::open_in_memory().unwrap();
        store
            .put_avatar("111@s.whatsapp.net", Some("pic-1"), Some(&[1, 2, 3]), 1_700_000_000)
            .unwrap();
        store.put_avatar("222@s.whatsapp.net", None, None, 1_700_000_100).unwrap();
        let (picture_id, bytes, fetched_at) = store.avatar("111@s.whatsapp.net").unwrap().unwrap();
        assert_eq!(picture_id.as_deref(), Some("pic-1"));
        assert_eq!(bytes, Some(vec![1, 2, 3]));
        assert_eq!(fetched_at, 1_700_000_000);
        let (picture_id, bytes, _) = store.avatar("222@s.whatsapp.net").unwrap().unwrap();
        assert!(picture_id.is_none() && bytes.is_none(), "the negative row carries no picture");
        assert!(store.avatar("333@s.whatsapp.net").unwrap().is_none());
        assert_eq!(store.avatars().unwrap().len(), 2);
        store.delete_avatar("111@s.whatsapp.net").unwrap();
        assert!(store.avatar("111@s.whatsapp.net").unwrap().is_none());
        // A fresh answer replaces the negative.
        store.put_avatar("222@s.whatsapp.net", Some("pic-2"), Some(&[9]), 1_700_000_200).unwrap();
        let (_, bytes, _) = store.avatar("222@s.whatsapp.net").unwrap().unwrap();
        assert_eq!(bytes, Some(vec![9]));
    }

    /// The media-retry recovery persists its refreshed direct
    /// path into the archived reference, so the next session
    /// downloads from the live location directly.
    #[test]
    fn media_direct_path_refresh_rewrites_the_archived_reference() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.photo_ref = Some(photo_reference());
        store.upsert_message(&msg, 0).unwrap();
        store.update_media_direct_path(&msg.chat_jid, &msg.id, "/v/t62.7118-24/fresh.enc").unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(
            rows[0].0.photo_ref.as_ref().map(|r| r.direct_path.as_str()),
            Some("/v/t62.7118-24/fresh.enc")
        );
        assert!(store.has_message(&msg.chat_jid, &msg.id).unwrap());
        assert!(!store.has_message(&msg.chat_jid, "nope").unwrap());
    }

    /// Mentions, the photo thumbnail and the sticker reference
    /// ride the message's data blob and come back on reload:
    /// that round-trip is what lets a restarted app render a
    /// history sticker as a sticker and a mention by name.
    #[test]
    fn mentions_thumbnail_and_sticker_ref_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.mentions = vec!["111@lid".to_owned(), "222@s.whatsapp.net".to_owned()];
        msg.photo_thumbnail = Some(vec![0xFF, 0xD8, 0xFF, 0xD9]);
        msg.sticker_ref = Some(backend::StickerRef {
            direct_path: "/v/t62.15575-24/sticker.enc".to_owned(),
            media_key: vec![1u8; 32],
            file_sha256: vec![2u8; 32],
            file_enc_sha256: vec![3u8; 32],
            file_length: 4321,
        });
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        let loaded = &rows[0].0;
        assert_eq!(loaded.mentions, msg.mentions);
        assert_eq!(loaded.photo_thumbnail, msg.photo_thumbnail);
        assert_eq!(loaded.sticker_ref, msg.sticker_ref);
    }

    fn photo_reference() -> backend::PhotoRef {
        backend::PhotoRef {
            direct_path: "/v/t62.7118-24/photo.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 123_456,
        }
    }

    /// A photo's re-download reference is archived with the
    /// message and comes back on reload: that round-trip is what
    /// keeps a received photo fetchable after a restart.
    #[test]
    fn photo_ref_round_trips_with_the_message() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.photo_ref = Some(photo_reference());
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.photo_ref, Some(photo_reference()));
        // A message archived without a reference stays without one.
        let plain = scripted_messages()[0].clone();
        assert_eq!(plain.photo_ref, None);
    }

    fn voice_reference() -> backend::VoiceRef {
        backend::VoiceRef {
            direct_path: "/v/t62.7118-24/voice.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 45_678,
        }
    }

    /// A voice note's re-download reference round-trips with the
    /// message exactly like a photo's: that is what keeps a note
    /// received in an earlier session playable after a restart.
    #[test]
    fn voice_ref_round_trips_with_the_message() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.voice_ref = Some(voice_reference());
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.voice_ref, Some(voice_reference()));
        // A message archived without a reference stays without one.
        let plain = scripted_messages()[0].clone();
        assert_eq!(plain.voice_ref, None);
    }

    /// A message author's JID round-trips with the message: it
    /// is the participant a group reaction must name, so an
    /// archived group message keeps its author across a restart
    /// instead of only while it is fresh in the session.
    #[test]
    fn sender_jid_round_trips_with_the_message() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.sender_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.sender_jid.as_deref(), Some("6281234567890@s.whatsapp.net"));
        // A message archived without an author stays without one.
        let plain = scripted_messages()[0].clone();
        assert_eq!(plain.sender_jid, None);
    }

    /// Rows archived before the author JID was recorded carry a
    /// data payload without the field at all; they still load,
    /// with no author.
    #[test]
    fn message_data_without_sender_jid_loads_with_none() {
        let mut value = serde_json::to_value(MessageData::default()).unwrap();
        value.as_object_mut().unwrap().remove("sender_jid");
        let data: MessageData = serde_json::from_value(value).unwrap();
        assert_eq!(data.sender_jid, None);
    }

    fn video_reference() -> backend::VideoRef {
        backend::VideoRef {
            direct_path: "/v/t62.7118-24/video.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 1_234_567,
        }
    }

    fn video_thumbnail() -> Vec<u8> {
        vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9]
    }

    /// A video's re-download reference and its embedded thumbnail
    /// round-trip with the message: the reference keeps the video
    /// fetchable after a restart, the thumbnail keeps its bubble
    /// and viewer honest (the video's own frame, not a generated
    /// picture) without fetching its bytes.
    #[test]
    fn video_ref_and_thumbnail_round_trip_with_the_message() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.video_ref = Some(video_reference());
        msg.video_thumbnail = Some(video_thumbnail());
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.video_ref, Some(video_reference()));
        assert_eq!(rows[0].0.video_thumbnail, Some(video_thumbnail()));
        // A message archived without either stays without either.
        let plain = scripted_messages()[0].clone();
        assert_eq!(plain.video_ref, None);
        assert_eq!(plain.video_thumbnail, None);
    }

    /// Clearing a video reference (the view-once spend) removes
    /// the reference and the thumbnail together: the row, its
    /// body and its kind all survive, and clearing a row that has
    /// neither (or does not exist) is a quiet no-op.
    #[test]
    fn clear_video_ref_drops_reference_and_thumbnail() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.video_ref = Some(video_reference());
        msg.video_thumbnail = Some(video_thumbnail());
        store.upsert_message(&msg, 0).unwrap();
        store.clear_video_ref(&msg.chat_jid, &msg.id).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.video_ref, None);
        assert_eq!(rows[0].0.video_thumbnail, None);
        assert_eq!(rows[0].0.body, msg.body);
        assert_eq!(rows[0].0.kind, msg.kind);
        store.clear_video_ref(&msg.chat_jid, &msg.id).unwrap();
        store.clear_video_ref(&msg.chat_jid, "no-such-id").unwrap();
    }

    /// A document's reference, name, page count and thumbnail
    /// round-trip with the message, as do the GIF flag, the
    /// sticker's animation state and frame, and a location's
    /// snapshot; the view-once spends drop exactly their own
    /// kind's reference.
    #[test]
    fn media_extras_round_trip_and_spends_drop_their_refs() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.document_ref = Some(backend::DocumentRef {
            direct_path: "/v/t62.7118-24/doc.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 54_321,
        });
        msg.document_name = Some("report.pdf".to_owned());
        msg.document_page_count = Some(12);
        msg.document_thumbnail = Some(video_thumbnail());
        msg.gif_playback = true;
        msg.sticker_animated = true;
        msg.sticker_thumbnail = Some(video_thumbnail());
        msg.location_thumbnail = Some(video_thumbnail());
        msg.voice_ref = Some(backend::VoiceRef {
            direct_path: "/v/t62.7118-24/voice.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 45_678,
        });
        msg.voice_waveform = Some(vec![1u8; 32]);
        msg.sticker_ref = Some(backend::StickerRef {
            direct_path: "/v/t62.7118-24/sticker.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 12_345,
        });
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        let row = &rows[0].0;
        assert_eq!(row.document_ref, msg.document_ref);
        assert_eq!(row.document_name.as_deref(), Some("report.pdf"));
        assert_eq!(row.document_page_count, Some(12));
        assert_eq!(row.document_thumbnail, Some(video_thumbnail()));
        assert!(row.gif_playback);
        assert!(row.sticker_animated);
        assert_eq!(row.sticker_thumbnail, Some(video_thumbnail()));
        assert_eq!(row.location_thumbnail, Some(video_thumbnail()));
        // The spends drop exactly their own reference.
        store.clear_voice_ref(&msg.chat_jid, &msg.id).unwrap();
        store.clear_sticker_ref(&msg.chat_jid, &msg.id).unwrap();
        store.clear_document_ref(&msg.chat_jid, &msg.id).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.voice_ref, None);
        assert_eq!(rows[0].0.voice_waveform, None);
        assert_eq!(rows[0].0.sticker_ref, None);
        assert_eq!(rows[0].0.document_ref, None);
        // The rest of the row survives the spends.
        assert_eq!(rows[0].0.document_name.as_deref(), Some("report.pdf"));
        assert_eq!(rows[0].0.body, msg.body);
    }

    /// A message row whose rich payload no longer decodes:
    /// the bulk read skips exactly that row and reports it,
    /// and a targeted rewrite fails loudly instead of
    /// silently erasing the row's data.
    #[test]
    fn corrupt_payload_rows_degrade_per_row_and_fail_loudly_on_write() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.photo_ref = Some(backend::PhotoRef {
            direct_path: "/v/t62.7118-24/photo.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 12_345,
        });
        store.upsert_message(&msg, 0).unwrap();
        store
            .conn
            .execute(
                "UPDATE messages SET data = '{broken' WHERE chat_jid = ?1 AND id = ?2",
                params![msg.chat_jid, msg.id],
            )
            .unwrap();
        let (rows, skipped) = store.messages_reporting(&msg.chat_jid).unwrap();
        assert!(rows.is_empty(), "the corrupt row is skipped, the chat still loads");
        assert_eq!(skipped, vec![msg.id.clone()], "and the loss is reported by ID");
        let err = store.clear_photo_ref(&msg.chat_jid, &msg.id).unwrap_err();
        assert!(
            matches!(err, StoreError::CorruptData { .. }),
            "a rewrite over corrupt data fails loudly, got {err:?}"
        );
    }

    /// The view-once caption scrub refuses to stamp itself
    /// done over a row it cannot read: an undecodable payload
    /// might be a view-once row whose caption would survive.
    #[test]
    fn scrub_refuses_to_stamp_done_over_an_unreadable_row() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.view_once = true;
        msg.body = "a caption that must not survive".to_owned();
        store.upsert_message(&msg, 0).unwrap();
        store
            .conn
            .execute(
                "UPDATE messages SET data = '{broken' WHERE chat_jid = ?1 AND id = ?2",
                params![msg.chat_jid, msg.id],
            )
            .unwrap();
        store
            .conn
            .execute(
                "DELETE FROM store_meta WHERE key = ?1",
                params![super::VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
            )
            .unwrap();
        let err = store.scrub_view_once_captions_once().unwrap_err();
        assert!(matches!(err, StoreError::CorruptData { .. }), "got {err:?}");
        let stamped: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM store_meta WHERE key = ?1)",
                params![super::VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!stamped, "the scrub did not stamp itself done");
    }

    fn poster_reference() -> backend::PosterRef {
        backend::PosterRef {
            direct_path: "/v/t62.7118-24/poster.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![11u8; 32],
            file_enc_sha256: vec![12u8; 32],
        }
    }

    /// A video's poster reference and wire dimensions round-trip
    /// with the message, a fetched poster lands in the thumbnail
    /// slot, and the view-once spend drops the poster reference
    /// with the rest of the video's fetchable material.
    #[test]
    fn poster_ref_dimensions_and_fetched_poster_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.video_ref = Some(video_reference());
        msg.poster_ref = Some(poster_reference());
        msg.video_width = Some(1280);
        msg.video_height = Some(720);
        store.upsert_message(&msg, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.poster_ref, Some(poster_reference()));
        assert_eq!(rows[0].0.video_width, Some(1280));
        assert_eq!(rows[0].0.video_height, Some(720));
        assert_eq!(rows[0].0.video_thumbnail, None);
        // A fetched poster becomes the archived thumbnail.
        store.set_video_thumbnail(&msg.chat_jid, &msg.id, &video_thumbnail()).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.video_thumbnail, Some(video_thumbnail()));
        // Storing a thumbnail for a missing row is a quiet no-op.
        store.set_video_thumbnail(&msg.chat_jid, "no-such-id", &video_thumbnail()).unwrap();
        // The spend drops the poster reference too.
        store.clear_video_ref(&msg.chat_jid, &msg.id).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.poster_ref, None);
        assert_eq!(rows[0].0.video_thumbnail, None);
    }

    /// Clearing a photo reference (the view-once spend) removes
    /// exactly the reference: the row, its body and its kind all
    /// survive, and clearing a row that has none (or does not
    /// exist) is a quiet no-op.
    #[test]
    fn clear_photo_ref_drops_only_the_reference() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.photo_ref = Some(photo_reference());
        store.upsert_message(&msg, 0).unwrap();
        store.clear_photo_ref(&msg.chat_jid, &msg.id).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.photo_ref, None);
        assert_eq!(rows[0].0.body, msg.body);
        assert_eq!(rows[0].0.kind, msg.kind);
        store.clear_photo_ref(&msg.chat_jid, &msg.id).unwrap();
        store.clear_photo_ref(&msg.chat_jid, "no-such-id").unwrap();
    }

    /// The view-once opened state persists with the message's
    /// flags: set through the same targeted
    /// flags update the app uses, it comes back on reload, so a
    /// restart never presents an opened view-once message as
    /// unopened again. The bit is independent of the others.
    #[test]
    fn view_once_opened_flag_survives_a_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let msg = scripted_messages()[0].clone();
        store.upsert_message(&msg, 0).unwrap();
        assert!(store
            .set_message_flags(&msg.chat_jid, &msg.id, FLAG_STARRED | FLAG_VIEW_ONCE_OPENED)
            .unwrap());
        let rows = store.messages(&msg.chat_jid).unwrap();
        let flags = rows[0].1;
        assert_ne!(flags & FLAG_VIEW_ONCE_OPENED, 0, "the opened bit is stored");
        assert_ne!(flags & FLAG_STARRED, 0, "the other bits are untouched");
        // Clearing just the opened bit leaves the rest alone.
        assert!(store.set_message_flags(&msg.chat_jid, &msg.id, FLAG_STARRED).unwrap());
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].1 & FLAG_VIEW_ONCE_OPENED, 0);
        assert_eq!(rows[0].1, FLAG_STARRED);
    }

    #[test]
    fn delete_chat_removes_the_chat_and_its_messages_only() {
        let store = Store::open_in_memory().unwrap();
        for chat in scripted_chats() {
            store.upsert_chat(&chat).unwrap();
        }
        for msg in scripted_messages() {
            store.upsert_message(&msg, 0).unwrap();
        }
        // A message in a second chat, to prove the deletion is
        // scoped to the one chat (the scripted messages all live
        // in the DM chat).
        let gone = scripted_chats()
            .iter()
            .find(|c| c.jid == scripted_messages()[0].chat_jid)
            .expect("the scripted DM chat exists")
            .clone();
        let kept =
            scripted_chats().iter().find(|c| c.jid != gone.jid).expect("a second chat").clone();
        let mut kept_msg = scripted_messages()[0].clone();
        kept_msg.chat_jid = kept.jid.clone();
        store.upsert_message(&kept_msg, 0).unwrap();
        assert!(store.delete_chat(&gone.jid).unwrap(), "an existing chat reports true");
        assert!(store.chats().unwrap().iter().all(|c| c.jid != gone.jid), "the chat row is gone");
        assert!(store.messages(&gone.jid).unwrap().is_empty(), "its messages go with it");
        // The other chats and their messages are untouched
        // (eight scripted chats since the two easter-egg
        // profiles joined the roster, minus the deleted one).
        assert_eq!(store.chats().unwrap().len(), 7);
        assert_eq!(store.messages(&kept.jid).unwrap().len(), 1);
        // Deleting a chat that is not there reports false.
        assert!(!store.delete_chat(&gone.jid).unwrap());
        assert!(!store.delete_chat("nobody@s.whatsapp.net").unwrap());
    }

    #[test]
    fn delete_chat_messages_keeps_the_chat_starred_and_newer_rows() {
        let store = Store::open_in_memory().unwrap();
        let chat = scripted_chats()[0].clone();
        store.upsert_chat(&chat).unwrap();
        // Three rows: an old plain one, an old starred one, and
        // one newer than the clear bound. Flags ride the upsert.
        let msg = |id: &str, ts: i64| {
            LiveMessage::text(id, &chat.jid, Some("Sender".to_owned()), id, ts, false)
        };
        store.upsert_message(&msg("old-plain", 100), 0).unwrap();
        store.upsert_message(&msg("old-starred", 200), FLAG_STARRED).unwrap();
        store.upsert_message(&msg("new-plain", 300), 0).unwrap();

        // Keep-starred clear bounded at 250: only the old plain
        // row is the clear's to remove, and the clear names it,
        // so the caller can remove its files.
        let deleted = store.delete_chat_messages(&chat.jid, true, Some(250)).unwrap();
        assert_eq!(deleted, ["old-plain"]);
        let remaining: Vec<String> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m.id).collect();
        assert_eq!(remaining, ["old-starred", "new-plain"]);
        assert_eq!(store.chats().unwrap().len(), 1, "the chat row itself stays");

        // The same clear without the keep-starred choice takes
        // the starred row too; the newer row is still out of
        // the bound's reach.
        let deleted = store.delete_chat_messages(&chat.jid, false, Some(250)).unwrap();
        assert_eq!(deleted, ["old-starred"]);
        let remaining: Vec<String> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m.id).collect();
        assert_eq!(remaining, ["new-plain"]);

        // Unbounded, the rest goes; a repeat clear is a no-op.
        assert_eq!(store.delete_chat_messages(&chat.jid, false, None).unwrap(), ["new-plain"]);
        assert!(store.messages(&chat.jid).unwrap().is_empty());
        assert!(store.delete_chat_messages(&chat.jid, false, None).unwrap().is_empty());
        assert_eq!(store.chats().unwrap().len(), 1, "the chat row still stays");
    }

    /// Whether `needle` appears in the bytes of the database
    /// file at `path` or of its WAL sidecar. Used on plaintext
    /// test databases, where a surviving body is directly
    /// visible in the file.
    fn db_files_contain(path: &Path, needle: &str) -> bool {
        let needle = needle.as_bytes();
        let hit = |p: &Path| {
            std::fs::read(p).unwrap_or_default().windows(needle.len()).any(|w| w == needle)
        };
        hit(path) || hit(Path::new(&format!("{}-wal", path.display())))
    }

    #[test]
    fn secure_delete_is_enabled_on_store_connections() {
        // The pragma is per-connection; init must switch it on
        // for the store's one connection, or every delete below
        // silently degrades to logical-only.
        let store = Store::open_in_memory().unwrap();
        let on: i64 = store.conn.query_row("PRAGMA secure_delete", [], |row| row.get(0)).unwrap();
        assert_eq!(on, 1, "store connections must run with secure_delete on");
    }

    #[test]
    fn deleted_message_bodies_do_not_survive_in_the_file() {
        // A plaintext file database (opened through the real
        // init path, just without a key) so a surviving body
        // would be directly visible in the raw bytes: this
        // proves the physical-deletion property, not merely
        // that a pragma was issued.
        let path = temp_db_path("physical-delete");
        let marker = "DELETION-MARKER-body-6f1a9c4e-never-meant-to-survive";
        let marker2 = "DELETION-MARKER-chat-8b2d05f1-never-meant-to-survive";
        let control = "CONTROL-body-41c77d2e-meant-to-survive";
        let chat_a = scripted_chats()[0].clone();
        let chat_b = scripted_chats()[1].clone();
        let store = Store::init(Connection::open(&path).unwrap()).unwrap();
        store.upsert_chat(&chat_a).unwrap();
        store.upsert_chat(&chat_b).unwrap();
        store
            .upsert_message(&LiveMessage::text("m-del", &chat_a.jid, None, marker, 100, false), 0)
            .unwrap();
        store
            .upsert_message(
                &LiveMessage::text("m-del-chat", &chat_b.jid, None, marker2, 100, false),
                0,
            )
            .unwrap();
        store
            .upsert_message(&LiveMessage::text("m-keep", &chat_a.jid, None, control, 101, false), 0)
            .unwrap();
        // Sanity: the scan can see the bodies while they live.
        assert!(db_files_contain(&path, marker), "setup: marker body must be in the file");
        assert!(db_files_contain(&path, control), "setup: control body must be in the file");

        // Single delete (the delete-for-me path): secure_delete
        // zeroes the page and the WAL truncation drops the
        // pre-delete frames, so the body is gone from the raw
        // bytes without any VACUUM.
        assert!(store.delete_message(&chat_a.jid, "m-del").unwrap());
        assert!(!db_files_contain(&path, marker), "deleted body must not survive in the file");
        assert!(db_files_contain(&path, control), "the kept message's body must still be there");

        // Whole-chat delete: the reclaim's VACUUM drops the
        // freed pages entirely.
        assert!(store.delete_chat(&chat_b.jid).unwrap());
        assert!(!db_files_contain(&path, marker2), "deleted chat's body must not survive");
        assert!(db_files_contain(&path, control), "the other chat must be untouched");
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn one_time_purge_clears_prefixed_remnants_and_runs_once() {
        let path = temp_db_path("purge-once");
        let old_marker = "OLD-REMNANT-body-02fe91aa-from-before-the-fix";
        let new_marker = "NEW-REMNANT-body-7d04b3c9-after-the-fix";
        let chat = scripted_chats()[0].clone();
        // Build a pre-fix archive: schema migrated, but the
        // connection deletes the way old builds did (default
        // secure_delete off, no reclaim, no purge flag).
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA secure_delete = OFF;").unwrap();
            let store = Store {
                conn,
                write_commits: std::sync::atomic::AtomicU64::new(0),
                revision: std::sync::atomic::AtomicU64::new(0),
            };
            store.migrate().unwrap();
            store.upsert_chat(&chat).unwrap();
            store
                .upsert_message(
                    &LiveMessage::text("old-1", &chat.jid, None, old_marker, 100, false),
                    0,
                )
                .unwrap();
            drop(store);
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA secure_delete = OFF;").unwrap();
            conn.execute("DELETE FROM messages WHERE id = 'old-1'", []).unwrap();
            drop(conn);
        }
        assert!(
            db_files_contain(&path, old_marker),
            "setup: the logically deleted body must linger in free pages"
        );

        // First open under the fixed build: the purge runs and
        // the remnant is physically gone.
        {
            let store = Store::init(Connection::open(&path).unwrap()).unwrap();
            assert!(store.messages(&chat.jid).unwrap().is_empty());
        }
        assert!(!db_files_contain(&path, old_marker), "the purge must clear pre-fix remnants");
        let conn = Connection::open(&path).unwrap();
        let flag: Option<String> = conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = ?1",
                params![FREELIST_PURGED_KEY],
                |row| row.get(0),
            )
            .ok();
        assert_eq!(flag.as_deref(), Some("1"), "the purge records itself in store_meta");
        // Leave a fresh remnant the pre-fix way.
        conn.execute_batch("PRAGMA secure_delete = OFF;").unwrap();
        conn.execute(
            "INSERT INTO messages (chat_jid, id, sender, body, timestamp, from_me)
             VALUES (?1, 'new-1', NULL, ?2, 200, 0)",
            params![chat.jid, new_marker],
        )
        .unwrap();
        conn.execute("DELETE FROM messages WHERE id = 'new-1'", []).unwrap();
        drop(conn);
        assert!(db_files_contain(&path, new_marker), "setup: the new remnant must linger");

        // Second open: the purge must NOT run again (it is a
        // one-time migration, not a per-startup VACUUM), so the
        // remnant left behind above survives this open.
        {
            let _store = Store::init(Connection::open(&path).unwrap()).unwrap();
        }
        assert!(
            db_files_contain(&path, new_marker),
            "the one-time purge must not repeat on the second open"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn view_once_captions_are_not_archived() {
        // A view-once message's caption is
        // part of its sealed payload. The archive keeps the row
        // (kind + view-once flag, so the placeholder renders
        // after a restart) but never the caption, in neither the
        // body column nor the kind payload.
        let store = Store::open_in_memory().unwrap();
        let chat = scripted_chats()[0].clone();
        store.upsert_chat(&chat).unwrap();
        let mut vo = LiveMessage::text("vo-1", &chat.jid, None, "secret caption", 100, false);
        vo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: "secret caption".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        vo.view_once = true;
        store.upsert_message(&vo, 0).unwrap();
        let mut photo = LiveMessage::text("ph-1", &chat.jid, None, "kept caption", 101, false);
        photo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: "kept caption".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        store.upsert_message(&photo, 0).unwrap();

        let msgs = store.messages(&chat.jid).unwrap();
        let vo_back = &msgs.iter().find(|(m, _)| m.id == "vo-1").unwrap().0;
        assert_eq!(vo_back.body, "", "the archived body must not be the caption");
        assert!(vo_back.view_once, "the view-once flag survives the round trip");
        match &vo_back.kind {
            backend::LiveMessageKind::Media { caption, .. } => {
                assert_eq!(caption, "", "the archived kind must not carry the caption");
            }
            other => panic!("expected the media kind to survive, got {other:?}"),
        }
        let photo_back = &msgs.iter().find(|(m, _)| m.id == "ph-1").unwrap().0;
        assert_eq!(photo_back.body, "kept caption", "a normal photo's caption round-trips");
        match &photo_back.kind {
            backend::LiveMessageKind::Media { caption, .. } => {
                assert_eq!(caption, "kept caption");
            }
            other => panic!("expected the media kind to survive, got {other:?}"),
        }
    }

    #[test]
    fn one_time_scrub_removes_archived_view_once_captions() {
        // Archives written before this rule hold view-once
        // captions in the body column, the kind payload, and
        // the chat preview. The rows are identifiable (the
        // view-once flag is in the stored data), so the first
        // open under the fixed build scrubs exactly those rows
        // and recomputes the affected previews, exactly once.
        let path = temp_db_path("vo-scrub");
        let chat = scripted_chats()[0].clone();
        let caption = "VO-LEGACY-caption-9f31c";
        let late_caption = "VO-LATE-caption-51b8e";
        let media_data = |caption: &str, view_once: bool| {
            serde_json::to_string(&MessageData {
                kind: Some(backend::LiveMessageKind::Media {
                    media: backend::MediaKind::Photo,
                    caption: caption.to_owned(),
                    seconds: 0,
                    size_bytes: 10,
                }),
                view_once,
                ..Default::default()
            })
            .unwrap()
        };
        let insert_legacy = |conn: &Connection, id: &str, body: &str, data: &str, ts: i64| {
            conn.execute(
                "INSERT INTO messages (chat_jid, id, sender, body, timestamp, from_me, data, flags, expires_at)
                 VALUES (?1, ?2, NULL, ?3, ?4, 0, ?5, 0, 0)",
                params![chat.jid, id, body, ts, data],
            )
            .unwrap();
        };
        // Build the pre-fix archive by hand: schema migrated,
        // rows written the way the old builds wrote them.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
            let store = Store {
                conn,
                write_commits: std::sync::atomic::AtomicU64::new(0),
                revision: std::sync::atomic::AtomicU64::new(0),
            };
            store.migrate().unwrap();
            let mut legacy_chat = chat.clone();
            legacy_chat.preview = caption.to_owned();
            store.upsert_chat(&legacy_chat).unwrap();
            insert_legacy(
                &store.conn,
                "photo-old",
                "a normal caption",
                &media_data("a normal caption", false),
                200,
            );
            insert_legacy(&store.conn, "vo-old", caption, &media_data(caption, true), 300);
            drop(store);
        }

        // First open under the fixed build: the scrub runs.
        {
            let store = Store::init(Connection::open(&path).unwrap()).unwrap();
            let msgs = store.messages(&chat.jid).unwrap();
            let vo_back = &msgs.iter().find(|(m, _)| m.id == "vo-old").unwrap().0;
            assert_eq!(vo_back.body, "", "the legacy caption leaves the body column");
            assert!(vo_back.view_once);
            match &vo_back.kind {
                backend::LiveMessageKind::Media { caption: stored, .. } => {
                    assert_eq!(stored, "", "the legacy caption leaves the kind payload");
                }
                other => panic!("expected the media kind to survive, got {other:?}"),
            }
            let photo_back = &msgs.iter().find(|(m, _)| m.id == "photo-old").unwrap().0;
            assert_eq!(photo_back.body, "a normal caption", "normal rows are untouched");
            let chats = store.chats().unwrap();
            let row = chats.iter().find(|c| c.jid == chat.jid).unwrap();
            assert_eq!(
                row.preview,
                core::model::VIEW_ONCE_PREVIEW,
                "the preview that was the caption becomes the placeholder"
            );
        }
        let conn = Connection::open(&path).unwrap();
        let flag: Option<String> = conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = ?1",
                params![VIEW_ONCE_CAPTIONS_SCRUBBED_KEY],
                |row| row.get(0),
            )
            .ok();
        assert_eq!(flag.as_deref(), Some("1"), "the scrub records itself in store_meta");
        // A legacy-style row written after the scrub (by hand,
        // standing in for any later writer) must survive the
        // next open: the scrub is one-time, not per-startup.
        insert_legacy(&conn, "vo-late", late_caption, &media_data(late_caption, true), 400);
        drop(conn);
        {
            let store = Store::init(Connection::open(&path).unwrap()).unwrap();
            let msgs = store.messages(&chat.jid).unwrap();
            let late = &msgs.iter().find(|(m, _)| m.id == "vo-late").unwrap().0;
            assert_eq!(late.body, late_caption, "the one-time scrub must not repeat");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn delete_messages_removes_the_batch_and_reports_the_count() {
        let store = Store::open_in_memory().unwrap();
        let chat_a = scripted_chats()[0].clone();
        let chat_b = scripted_chats()[1].clone();
        for (chat, id) in [(&chat_a, "a1"), (&chat_a, "a2"), (&chat_b, "b1")] {
            store
                .upsert_message(&LiveMessage::text(id, &chat.jid, None, id, 100, false), 0)
                .unwrap();
        }
        // The expiry pass's shape: one batch spanning chats,
        // including a key that does not exist.
        let deleted = store
            .delete_messages(&[
                (chat_a.jid.clone(), "a1".to_owned()),
                (chat_b.jid.clone(), "b1".to_owned()),
                (chat_a.jid.clone(), "missing".to_owned()),
            ])
            .unwrap();
        assert_eq!(deleted, 2);
        let remaining: Vec<String> =
            store.messages(&chat_a.jid).unwrap().into_iter().map(|(m, _)| m.id).collect();
        assert_eq!(remaining, ["a2"]);
        assert!(store.messages(&chat_b.jid).unwrap().is_empty());
        // An empty batch is a no-op, not an error.
        assert_eq!(store.delete_messages(&[]).unwrap(), 0);
    }

    #[test]
    fn file_backed_store_survives_reopen() {
        let dir =
            std::env::temp_dir().join(format!("whatsheaven-store-test-{}", std::process::id()));
        let path = dir.join("archive.db");
        {
            let store = Store::open(&path, &[1u8; 32]).unwrap();
            store.upsert_chat(&scripted_chats()[0]).unwrap();
        }
        let store = Store::open(&path, &[1u8; 32]).unwrap();
        assert_eq!(store.chats().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A poll message as the backend delivers a creation: zero
    /// counts, no ballots, and the creation secret plus creator
    /// the translation layer extracted from the payload.
    fn poll_creation(chat_jid: &str, id: &str) -> LiveMessage {
        let mut msg = LiveMessage::text(
            id,
            chat_jid,
            Some("Sarah Miller".to_owned()),
            "Lunch?",
            1_700_000_000,
            false,
        );
        msg.kind = backend::LiveMessageKind::Poll {
            question: "Lunch?".to_owned(),
            options: vec![
                ("Deli".to_owned(), 0),
                ("Sushi".to_owned(), 0),
                ("Delivery".to_owned(), 0),
            ],
            multiple: false,
            my_votes: Vec::new(),
            correct: None,
        };
        msg.poll_secret = Some(vec![7u8; 32]);
        msg.poll_creator = Some("10000000001@s.whatsapp.net".to_owned());
        msg
    }

    /// The creation secret, the creator and the ballots
    /// ride with the archived poll, so a later session can vote on
    /// it and tally its votes.
    #[test]
    fn poll_secret_creator_and_ballots_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let chat = "10000000001@s.whatsapp.net";
        store.upsert_message(&poll_creation(chat, "poll-1"), 0).unwrap();
        store
            .set_poll_tally(
                chat,
                "poll-1",
                &[1, 0, 0],
                &[],
                &[("10000000007@s.whatsapp.net".to_owned(), vec![0])],
            )
            .unwrap();
        let rows = store.messages(chat).unwrap();
        assert_eq!(rows.len(), 1);
        let (msg, _) = &rows[0];
        assert_eq!(msg.poll_secret.as_deref(), Some([7u8; 32].as_slice()));
        assert_eq!(msg.poll_creator.as_deref(), Some("10000000001@s.whatsapp.net"));
        assert_eq!(msg.poll_ballots, vec![("10000000007@s.whatsapp.net".to_owned(), vec![0])]);
        let backend::LiveMessageKind::Poll { options, .. } = &msg.kind else {
            panic!("the row reads back as a poll");
        };
        assert_eq!(
            options.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
            vec![1, 0, 0],
            "the tally write lands on the counts"
        );
    }

    fn event_creation(chat_jid: &str, id: &str) -> LiveMessage {
        let mut msg = LiveMessage::text(
            id,
            chat_jid,
            Some("Sarah Miller".to_owned()),
            "Rooftop dinner",
            1_700_000_000,
            false,
        );
        msg.kind = backend::LiveMessageKind::Event {
            name: "Rooftop dinner".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 1_700_097_200,
            location: "Skyline Rooftop".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: true,
            canceled: false,
            my_rsvp: None,
            going: 0,
            maybe: 0,
            not_going: 0,
        };
        msg.event_secret = Some(vec![9u8; 32]);
        msg.event_creator = Some("10000000001@s.whatsapp.net".to_owned());
        msg
    }

    /// The creation secret, the creator and the ballots
    /// ride with the archived event, so a later session can
    /// answer it and tally its responses; field edits and
    /// cancellations land without touching the tallies.
    #[test]
    fn event_secret_creator_ballots_and_fields_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let chat = "10000000001@s.whatsapp.net";
        store.upsert_message(&event_creation(chat, "event-1"), 0).unwrap();
        store
            .set_event_tally(
                chat,
                "event-1",
                2,
                1,
                0,
                Some(backend::EventRsvp::Going),
                &[
                    ("10000000001@s.whatsapp.net".to_owned(), backend::EventRsvp::Going),
                    ("10000000007@s.whatsapp.net".to_owned(), backend::EventRsvp::Maybe),
                ],
            )
            .unwrap();
        store
            .set_event_fields(
                chat,
                "event-1",
                "Rooftop dinner (moved)",
                "Bring a jacket",
                1_700_100_000,
                0,
                "Harbor Terrace",
                "",
                false,
                true,
                true,
                "Event canceled",
            )
            .unwrap();
        let rows = store.messages(chat).unwrap();
        assert_eq!(rows.len(), 1);
        let (msg, _) = &rows[0];
        assert_eq!(msg.event_secret.as_deref(), Some([9u8; 32].as_slice()));
        assert_eq!(msg.event_creator.as_deref(), Some("10000000001@s.whatsapp.net"));
        assert_eq!(msg.event_ballots.len(), 2);
        let backend::LiveMessageKind::Event {
            name,
            start_time,
            location,
            canceled,
            my_rsvp,
            going,
            maybe,
            ..
        } = &msg.kind
        else {
            panic!("the row reads back as an event");
        };
        assert_eq!(name, "Rooftop dinner (moved)");
        assert_eq!(*start_time, 1_700_100_000);
        assert_eq!(location, "Harbor Terrace");
        assert!(canceled, "the cancellation lands");
        assert_eq!(*my_rsvp, Some(backend::EventRsvp::Going), "edits keep my answer");
        assert_eq!((*going, *maybe), (2, 1), "edits keep the tallies");
    }

    /// Tallies written by vote aggregation are durable
    /// across a restart (a file-backed reopen), together with the
    /// secret that makes the poll votable in the new session.
    #[test]
    fn poll_tally_survives_a_reopen() {
        let path = temp_db_path("polls");
        let _ = std::fs::remove_file(&path);
        let key = [3u8; 32];
        let chat = "10000000001@s.whatsapp.net";
        {
            let store = Store::open(&path, &key).unwrap();
            store.upsert_message(&poll_creation(chat, "poll-1"), 0).unwrap();
            store
                .set_poll_tally(
                    chat,
                    "poll-1",
                    &[2, 1, 0],
                    &[1],
                    &[
                        ("10000000007@s.whatsapp.net".to_owned(), vec![0]),
                        ("10000000008@s.whatsapp.net".to_owned(), vec![0]),
                    ],
                )
                .unwrap();
        }
        let store = Store::open(&path, &key).unwrap();
        let rows = store.messages(chat).unwrap();
        let (msg, _) = &rows[0];
        let backend::LiveMessageKind::Poll { options, my_votes, .. } = &msg.kind else {
            panic!("the row reads back as a poll");
        };
        assert_eq!(options.iter().map(|(_, v)| *v).collect::<Vec<_>>(), vec![2, 1, 0]);
        assert_eq!(my_votes, &vec![1]);
        assert_eq!(msg.poll_ballots.len(), 2);
        assert_eq!(msg.poll_secret.as_deref(), Some([7u8; 32].as_slice()));
        let _ = std::fs::remove_file(&path);
    }

    /// A creation re-delivered after votes were tallied
    /// (history sync, a receipt-driven re-upsert) carries zero
    /// counts and no ballots; the write merge must keep the
    /// tallied state instead of resetting the poll.
    #[test]
    fn poll_creation_reupsert_keeps_the_tallied_state() {
        let store = Store::open_in_memory().unwrap();
        let chat = "10000000001@s.whatsapp.net";
        store.upsert_message(&poll_creation(chat, "poll-1"), 0).unwrap();
        store
            .set_poll_tally(
                chat,
                "poll-1",
                &[1, 0, 0],
                &[0],
                &[("10000000007@s.whatsapp.net".to_owned(), vec![0])],
            )
            .unwrap();
        // The same creation again, exactly as re-delivered.
        store.upsert_message(&poll_creation(chat, "poll-1"), 0).unwrap();
        let rows = store.messages(chat).unwrap();
        let (msg, _) = &rows[0];
        let backend::LiveMessageKind::Poll { options, my_votes, .. } = &msg.kind else {
            panic!("the row reads back as a poll");
        };
        assert_eq!(
            options.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
            vec![1, 0, 0],
            "the re-delivered creation does not reset the counts"
        );
        assert_eq!(my_votes, &vec![0], "nor my votes");
        assert_eq!(msg.poll_ballots.len(), 1, "nor the ballots");
        assert_eq!(msg.poll_secret.as_deref(), Some([7u8; 32].as_slice()));
    }

    /// A tally write for a missing or non-poll row is a quiet
    /// no-op, and a count list that does not match the poll's
    /// options is refused rather than half-applied.
    #[test]
    fn set_poll_tally_ignores_missing_rows_and_bad_shapes() {
        let store = Store::open_in_memory().unwrap();
        let chat = "10000000001@s.whatsapp.net";
        store.set_poll_tally(chat, "missing", &[1], &[], &[]).unwrap();
        let text = LiveMessage::text("t-1", chat, None, "hello", 1_700_000_000, false);
        store.upsert_message(&text, 0).unwrap();
        store.set_poll_tally(chat, "t-1", &[1], &[], &[]).unwrap();
        store.upsert_message(&poll_creation(chat, "poll-1"), 0).unwrap();
        store.set_poll_tally(chat, "poll-1", &[1, 2], &[], &[]).unwrap();
        let rows = store.messages(chat).unwrap();
        let (msg, _) = rows.iter().find(|(m, _)| m.id == "poll-1").unwrap();
        let backend::LiveMessageKind::Poll { options, .. } = &msg.kind else {
            panic!("the row reads back as a poll");
        };
        assert!(options.iter().all(|(_, v)| *v == 0), "a mismatched count list changes nothing");
    }

    fn titled_chat(jid: &str, title: &str) -> LiveChat {
        LiveChat {
            jid: jid.to_owned(),
            title: title.to_owned(),
            kind: backend::LiveChatKind::Group,
            preview: String::new(),
            preview_sender: None,
            timestamp: 1_700_000_000,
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

    /// Identity monotonicity at the archive layer: a raw
    /// identifier title may never overwrite a resolved name, a
    /// resolved name always overwrites a raw identifier, and the
    /// same rule holds for stored message sender labels.
    #[test]
    fn raw_identifiers_never_overwrite_resolved_names() {
        let store = Store::open_in_memory().unwrap();
        let group = "120363430176830545@g.us";
        store.upsert_chat(&titled_chat(group, "Weekend Hikers")).unwrap();
        store.upsert_chat(&titled_chat(group, "120363430176830545")).unwrap();
        let chats = store.chats().unwrap();
        assert_eq!(
            chats[0].title, "Weekend Hikers",
            "a live raw title cannot downgrade the subject"
        );

        let dm = "128815045062660@lid";
        store.upsert_chat(&titled_chat(dm, "128815045062660")).unwrap();
        store.upsert_chat(&titled_chat(dm, "Bima Prasetyo")).unwrap();
        let chats = store.chats().unwrap();
        let dm_row = chats.iter().find(|c| c.jid == dm).unwrap();
        assert_eq!(dm_row.title, "Bima Prasetyo", "a resolved name replaces the raw title");

        let mut msg = LiveMessage::text(
            "m1",
            group,
            Some("Bima Prasetyo".to_owned()),
            "halo",
            1_700_000_100,
            false,
        );
        msg.sender_jid = Some("57243458396358@lid".to_owned());
        store.upsert_message(&msg, 0).unwrap();
        let mut raw = msg.clone();
        raw.sender = Some("57243458396358".to_owned());
        store.upsert_message(&raw, 0).unwrap();
        let rows = store.messages(group).unwrap();
        assert_eq!(
            rows[0].0.sender.as_deref(),
            Some("Bima Prasetyo"),
            "a raw sender label cannot downgrade a resolved one"
        );
    }

    /// The rename paths heal exactly the raw rows: chat titles,
    /// message sender labels (matched through the archived sender
    /// JID), and previews, while resolved values and raw rename
    /// inputs are refused.
    #[test]
    fn renames_heal_only_raw_labels() {
        let store = Store::open_in_memory().unwrap();
        let group = "120363430176830545@g.us";
        store.upsert_chat(&titled_chat(group, "120363430176830545")).unwrap();
        assert!(store.rename_chat(group, "Weekend Hikers").unwrap());
        assert!(!store.rename_chat(group, "Other Name").unwrap(), "a resolved title is final");
        assert!(
            !store.rename_chat(group, "120363430176830545").unwrap(),
            "a raw rename is refused"
        );

        // A chat healed to its formatted phone number is not
        // resolved yet: the contact's name still upgrades it
        // through the heal path.
        let dm = "6281234567890@s.whatsapp.net";
        store.upsert_chat(&titled_chat(dm, "+6281234567890")).unwrap();
        assert!(store.rename_chat(dm, "Saved Sarah").unwrap());
        // An authoritative rename replaces even a resolved
        // title (a contact renamed on the phone, a group subject
        // change); empty and raw inputs stay refused.
        assert!(store.rename_chat_authoritative(dm, "Sarah Wijaya").unwrap());
        assert!(!store.rename_chat_authoritative(dm, "").unwrap());
        assert!(!store.rename_chat_authoritative(dm, "6281234567890").unwrap());
        let chats = store.chats().unwrap();
        let dm_row = chats.iter().find(|c| c.jid == dm).unwrap();
        assert_eq!(dm_row.title, "Sarah Wijaya");

        let mut msg = LiveMessage::text(
            "m1",
            group,
            Some("57243458396358".to_owned()),
            "halo",
            1_700_000_100,
            false,
        );
        msg.sender_jid = Some("57243458396358@lid".to_owned());
        store.upsert_message(&msg, 0).unwrap();
        let mut named = msg.clone();
        named.id = "m2".to_owned();
        named.sender = Some("99999999999999".to_owned());
        named.sender_jid = Some("99999999999999@lid".to_owned());
        store.upsert_message(&named, 0).unwrap();

        let changed = store.rename_sender("57243458396358@lid", "Bima Prasetyo").unwrap();
        assert_eq!(changed, 1);
        let rows = store.messages(group).unwrap();
        let healed = rows.iter().find(|(m, _)| m.id == "m1").unwrap();
        assert_eq!(healed.0.sender.as_deref(), Some("Bima Prasetyo"));
        let other = rows.iter().find(|(m, _)| m.id != "m1").unwrap();
        assert_eq!(
            other.0.sender.as_deref(),
            Some("99999999999999"),
            "another sender's raw label is untouched by this rename"
        );
        assert_eq!(store.rename_sender("57243458396358@lid", "57243458396358").unwrap(), 0);
    }

    /// The masked identifier form is the same unresolved
    /// placeholder as the raw form: a chat titled with
    /// a mask heals to a name, a mask is refused as a rename
    /// input, a masked upsert never stamps over a resolved name
    /// (and a name always lands over a mask), and stored sender
    /// labels and previews in masked form rewrite on a naming.
    #[test]
    fn renames_heal_masked_labels_too() {
        let store = Store::open_in_memory().unwrap();
        let dm = "6281234567890@s.whatsapp.net";
        store.upsert_chat(&titled_chat(dm, "+628 ••• 7890")).unwrap();
        assert!(store.rename_chat(dm, "Saved Sarah").unwrap(), "a masked title heals");
        assert!(
            !store.rename_chat(dm, "+628 ••• 7890").unwrap(),
            "a mask is refused as a rename input"
        );

        let lid_dm = "123456789012345@lid";
        store.upsert_chat(&titled_chat(lid_dm, "Saved Sarah")).unwrap();
        store.upsert_chat(&titled_chat(lid_dm, "123 ••• 2345")).unwrap();
        let chats = store.chats().unwrap();
        let row = chats.iter().find(|c| c.jid == lid_dm).unwrap();
        assert_eq!(row.title, "Saved Sarah", "a masked upsert never stamps over a name");
        let other = "987654321098765@lid";
        store.upsert_chat(&titled_chat(other, "987 ••• 8765")).unwrap();
        store.upsert_chat(&titled_chat(other, "Real Name")).unwrap();
        let chats = store.chats().unwrap();
        let row = chats.iter().find(|c| c.jid == other).unwrap();
        assert_eq!(row.title, "Real Name", "a name always lands over a mask");

        let group = "120363430176830545@g.us";
        let mut msg = LiveMessage::text(
            "m1",
            group,
            Some("572 ••• 6358".to_owned()),
            "halo",
            1_700_000_100,
            false,
        );
        msg.sender_jid = Some("57243458396358@lid".to_owned());
        store.upsert_message(&msg, 0).unwrap();
        let changed = store.rename_sender("57243458396358@lid", "Bima Prasetyo").unwrap();
        assert_eq!(changed, 1, "a masked sender label rewrites like a raw one");
        let rows = store.messages(group).unwrap();
        assert_eq!(rows[0].0.sender.as_deref(), Some("Bima Prasetyo"));
    }

    /// The server-masked phone form (country code and last two
    /// digits visible, every middle digit one mask glyph) is
    /// the same unresolved placeholder as the local mask: a
    /// chat titled with it heals to a name, it is refused as a
    /// rename input, a server-masked upsert never stamps over
    /// a resolved name, and a stored sender label in that form
    /// rewrites on a naming.
    #[test]
    fn renames_heal_server_masked_labels_too() {
        let store = Store::open_in_memory().unwrap();
        let dm = "6281234567849@s.whatsapp.net";
        let server_masked =
            "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}49";
        store.upsert_chat(&titled_chat(dm, server_masked)).unwrap();
        assert!(store.rename_chat(dm, "Maulana").unwrap(), "a server-masked title heals");
        assert!(
            !store.rename_chat(dm, server_masked).unwrap(),
            "a server mask is refused as a rename input"
        );
        store.upsert_chat(&titled_chat(dm, server_masked)).unwrap();
        let chats = store.chats().unwrap();
        let row = chats.iter().find(|c| c.jid == dm).unwrap();
        assert_eq!(row.title, "Maulana", "a server-masked upsert never stamps over a name");

        let group = "120363430176830546@g.us";
        let mut msg = LiveMessage::text(
            "m1",
            group,
            Some(server_masked.to_owned()),
            "halo",
            1_700_000_100,
            false,
        );
        msg.sender_jid = Some(dm.to_owned());
        store.upsert_message(&msg, 0).unwrap();
        // A label already healed to the formatted number (the
        // mapping-learned broadcast writes exactly that) is the
        // same placeholder one step further along: a real name
        // must still replace it.
        let mut msg2 = LiveMessage::text(
            "m2",
            group,
            Some("+6281234567849".to_owned()),
            "halo lagi",
            1_700_000_200,
            false,
        );
        msg2.sender_jid = Some(dm.to_owned());
        store.upsert_message(&msg2, 0).unwrap();
        let changed = store.rename_sender(dm, "Maulana").unwrap();
        assert_eq!(changed, 2, "masked and formatted sender labels both rewrite");
        let rows = store.messages(group).unwrap();
        assert!(
            rows.iter().all(|(m, _)| m.sender.as_deref() == Some("Maulana")),
            "every label for the sender healed: {rows:?}"
        );
    }

    /// The rename fixture, built identically for the batch and
    /// sequential runs: two raw-labelled rows for the target
    /// sender (one per chat), one already-resolved row for the
    /// same sender, one raw row for another sender, and a chat
    /// preview labelled with the target's raw user part.
    fn rename_fixture() -> Store {
        let store = Store::open_in_memory().unwrap();
        let group = "120363430176830545@g.us";
        let other_group = "120363000000000001@g.us";
        let mut chat = titled_chat(group, "Weekend Hikers");
        chat.preview_sender = Some("57243458396358".to_owned());
        store.upsert_chat(&chat).unwrap();
        store.upsert_chat(&titled_chat(other_group, "Night Owls")).unwrap();
        let send = |store: &Store, id: &str, chat_jid: &str, sender: &str, sender_jid: &str| {
            let mut msg = LiveMessage::text(
                id,
                chat_jid,
                Some(sender.to_owned()),
                "halo",
                1_700_000_100,
                false,
            );
            msg.sender_jid = Some(sender_jid.to_owned());
            store.upsert_message(&msg, 0).unwrap();
        };
        send(&store, "m1", group, "57243458396358", "57243458396358@lid");
        send(&store, "m2", other_group, "57243458396358", "57243458396358@lid");
        send(&store, "m3", group, "Already Resolved", "57243458396358@lid");
        send(&store, "m4", group, "99999999999999", "99999999999999@lid");
        store
    }

    /// Every (chat, message, sender label) triple in the
    /// fixture's chats, in a stable order, for cross-store
    /// comparison.
    fn fixture_labels(store: &Store) -> Vec<(String, String, Option<String>)> {
        let mut labels = Vec::new();
        for chat in ["120363430176830545@g.us", "120363000000000001@g.us"] {
            for (msg, _) in store.messages(chat).unwrap() {
                labels.push((msg.chat_jid.clone(), msg.id.clone(), msg.sender.clone()));
            }
        }
        labels.sort();
        labels
    }

    /// A rename heals only the target sender's raw rows, across
    /// all chats: the same sender's resolved rows and every
    /// other sender's rows are untouched.
    #[test]
    fn rename_sender_touches_only_the_target_senders_rows() {
        let store = rename_fixture();
        let changed = store.rename_sender("57243458396358@lid", "Bima Prasetyo").unwrap();
        assert_eq!(changed, 2, "one raw row per chat heals");
        let labels = fixture_labels(&store);
        let label = |id: &str| labels.iter().find(|(_, m, _)| m == id).unwrap().2.as_deref();
        assert_eq!(label("m1"), Some("Bima Prasetyo"));
        assert_eq!(label("m2"), Some("Bima Prasetyo"));
        assert_eq!(label("m3"), Some("Already Resolved"), "a resolved label is never overwritten");
        assert_eq!(label("m4"), Some("99999999999999"), "another sender's row is untouched");
        let chats = store.chats().unwrap();
        let group = chats.iter().find(|c| c.jid == "120363430176830545@g.us").unwrap();
        assert_eq!(group.preview_sender.as_deref(), Some("Bima Prasetyo"));
    }

    /// The batch rename lands exactly what the same renames
    /// applied one by one land, refused pairs included, and
    /// reports the same total.
    #[test]
    fn batch_rename_equals_sequential_single_renames() {
        let renames: Vec<(String, String)> = vec![
            ("57243458396358@lid".to_owned(), "Bima Prasetyo".to_owned()),
            ("99999999999999@lid".to_owned(), "Citra Lestari".to_owned()),
            // Refused pairs: a raw identifier as the new name,
            // and an empty name.
            ("11111111111111@lid".to_owned(), "11111111111111".to_owned()),
            ("22222222222222@lid".to_owned(), String::new()),
        ];
        let batch = rename_fixture();
        let batch_total = batch.rename_senders(&renames).unwrap();
        let sequential = rename_fixture();
        let mut sequential_total = 0usize;
        for (sender_jid, name) in &renames {
            sequential_total += sequential.rename_sender(sender_jid, name).unwrap();
        }
        assert_eq!(batch_total, 3);
        assert_eq!(batch_total, sequential_total);
        assert_eq!(fixture_labels(&batch), fixture_labels(&sequential));
        let preview = |store: &Store| {
            store
                .chats()
                .unwrap()
                .iter()
                .find(|c| c.jid == "120363430176830545@g.us")
                .unwrap()
                .preview_sender
                .clone()
        };
        assert_eq!(preview(&batch), preview(&sequential));
        assert_eq!(preview(&batch).as_deref(), Some("Bima Prasetyo"));
        // An empty batch is a no-op, not an error.
        assert_eq!(batch.rename_senders(&[]).unwrap(), 0);
    }

    /// An archive written at schema v14 (the messages table as
    /// v14 left it: no sender_jid column) migrates to the
    /// current version, and its existing rows rename through
    /// the new column with no backfill step: the generated
    /// value derives from the payload already on disk.
    #[test]
    fn migration_from_v14_indexes_existing_sender_rows() {
        let conn = Connection::open_in_memory().unwrap();
        let payload = serde_json::to_string(&MessageData {
            sender_jid: Some("57243458396358@lid".to_owned()),
            ..Default::default()
        })
        .unwrap();
        conn.execute_batch(
            "CREATE TABLE chats (
                jid TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                preview_sender TEXT,
                timestamp INTEGER NOT NULL DEFAULT 0,
                unread INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                data TEXT,
                flags INTEGER NOT NULL DEFAULT 0,
                expires_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            INSERT INTO chats (jid, title, kind, preview_sender)
                VALUES ('120363430176830545@g.us', 'Weekend Hikers', 'group', '57243458396358');
            PRAGMA user_version = 14;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (chat_jid, id, sender, body, timestamp, data)
             VALUES ('120363430176830545@g.us', 'm1', '57243458396358', 'halo', 1700000100, ?1)",
            params![payload],
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let changed = store.rename_sender("57243458396358@lid", "Bima Prasetyo").unwrap();
        assert_eq!(changed, 1, "the pre-migration row renames through the generated column");
        let rows = store.messages("120363430176830545@g.us").unwrap();
        assert_eq!(rows[0].0.sender.as_deref(), Some("Bima Prasetyo"));
        // The step converges when run against a file whose
        // version says 14 but whose column already exists (a
        // hand-repaired archive): it must not die on
        // "duplicate column name".
        store.conn.execute_batch("PRAGMA user_version = 14;").unwrap();
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn migration_to_v17_indexes_timed_rows_when_the_column_exists() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                data TEXT,
                flags INTEGER NOT NULL DEFAULT 0,
                expires_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            PRAGMA user_version = 16;",
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let indexed: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_messages_expires_at')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(indexed, "the expiry index is created on a normal archive");
    }

    #[test]
    fn migration_to_v17_skips_the_index_when_the_column_is_missing() {
        // A partial or hand-repaired archive can claim v16
        // while its messages table predates the expires_at
        // column. The step must still converge: it skips the
        // index instead of failing the open.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE messages (
                chat_jid TEXT NOT NULL,
                id TEXT NOT NULL,
                sender TEXT,
                body TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                from_me INTEGER NOT NULL DEFAULT 0,
                data TEXT,
                flags INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_jid, id)
            );
            PRAGMA user_version = 16;",
        )
        .unwrap();
        let store = Store {
            conn,
            write_commits: std::sync::atomic::AtomicU64::new(0),
            revision: std::sync::atomic::AtomicU64::new(0),
        };
        store.migrate().unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let indexed: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_messages_expires_at')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!indexed, "no index is created without the column");
    }

    /// The batched writers land the same rows as their
    /// single-row counterparts, guards included, and the
    /// delivery batch reports how many rows actually advanced.
    #[test]
    fn batched_writers_match_single_writer_semantics() {
        let store = Store::open_in_memory().unwrap();
        let a = titled_chat("6281111111111@s.whatsapp.net", "Alice");
        let b = titled_chat("6282222222222@s.whatsapp.net", "628 ••• 2222");
        store.upsert_chats(&[a.clone(), b]).unwrap();
        // A masked re-upsert inside a batch keeps the name.
        let mut a_masked = a.clone();
        a_masked.title = "+628 ••• 1111".to_owned();
        store.upsert_chats(&[a_masked]).unwrap();
        let chats = store.chats().unwrap();
        assert_eq!(chats.len(), 2);
        let row = chats.iter().find(|c| c.jid == a.jid).unwrap();
        assert_eq!(row.title, "Alice");

        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        for (id, ts) in [("d1", 100), ("d2", 200), ("d3", 300)] {
            let msg = LiveMessage::text(id, chat.jid.clone(), None, "x", ts, true);
            store.upsert_message(&msg, 0).unwrap();
        }
        let advanced = store
            .set_message_deliveries(&[
                (chat.jid.clone(), "d1".to_owned(), backend::DeliveryState::Read),
                (chat.jid.clone(), "d2".to_owned(), backend::DeliveryState::Delivered),
                (chat.jid.clone(), "missing".to_owned(), backend::DeliveryState::Read),
            ])
            .unwrap();
        assert_eq!(advanced, 2, "only existing rows advance");
        // A lesser state in a later batch never downgrades.
        let advanced = store
            .set_message_deliveries(&[(
                chat.jid.clone(),
                "d1".to_owned(),
                backend::DeliveryState::Sent,
            )])
            .unwrap();
        assert_eq!(advanced, 0);
        let loaded = store.messages(&chat.jid).unwrap();
        let d1 = loaded.iter().find(|(m, _)| m.id == "d1").unwrap();
        assert_eq!(d1.0.delivery, Some(backend::DeliveryState::Read));
        let d2 = loaded.iter().find(|(m, _)| m.id == "d2").unwrap();
        assert_eq!(d2.0.delivery, Some(backend::DeliveryState::Delivered));
    }

    fn search_text(id: &str, chat: &str, body: &str, ts: i64) -> LiveMessage {
        LiveMessage::text(id, chat, Some("Ana".to_owned()), body, ts, false)
    }

    /// An undecryptable placeholder round-trips as its own
    /// kind with an empty body, and search never matches it:
    /// it is a placeholder, not content, so even the words of
    /// the sentence it renders find nothing.
    #[test]
    fn an_undecryptable_placeholder_round_trips_and_stays_out_of_search() {
        let store = Store::open_in_memory().unwrap();
        let chat = "111@s.whatsapp.net";
        let mut lost = search_text("lost-1", chat, "", 100);
        lost.kind = backend::LiveMessageKind::Unavailable;
        store.upsert_message(&lost, 0).unwrap();
        store.upsert_message(&search_text("ctrl", chat, "decrypted control", 200), 0).unwrap();
        let loaded = store.messages(chat).unwrap();
        let row = loaded.iter().find(|(m, _)| m.id == "lost-1").unwrap();
        assert_eq!(row.0.kind, backend::LiveMessageKind::Unavailable);
        assert!(row.0.body.is_empty(), "the placeholder stores no body");
        assert!(
            store
                .search_messages("decrypted", 10)
                .unwrap()
                .iter()
                .all(|h| h.message_id != "lost-1"),
            "search must not match the placeholder"
        );
        assert_eq!(
            store.search_messages("decrypted", 10).unwrap().len(),
            1,
            "the control still matches"
        );
    }

    /// Global search finds text across chats, newest first,
    /// case-insensitively, and reports the chat each hit lives
    /// in (design standard section 25).
    #[test]
    fn search_messages_matches_text_across_chats_newest_first() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_message(&search_text("a1", "111@s.whatsapp.net", "the Report is ready", 100), 0)
            .unwrap();
        store
            .upsert_message(&search_text("b1", "222@s.whatsapp.net", "no match here", 300), 0)
            .unwrap();
        store
            .upsert_message(
                &search_text("b2", "222@s.whatsapp.net", "another report draft", 200),
                0,
            )
            .unwrap();
        let hits = store.search_messages("report", 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].message_id, "b2", "newest first");
        assert_eq!(hits[0].chat_jid, "222@s.whatsapp.net");
        assert_eq!(hits[1].message_id, "a1");
        assert_eq!(hits[1].sender, "Ana");
        // The limit is a hard cap.
        assert_eq!(store.search_messages("report", 1).unwrap().len(), 1);
        // An empty query searches nothing.
        assert!(store.search_messages("  ", 10).unwrap().is_empty());
    }

    /// A row
    /// whose payload no longer decodes is skipped by search,
    /// like every other reader skips it, instead of being
    /// matched as plain text by its body column.
    #[test]
    fn search_messages_skips_a_corrupt_payload_row() {
        let store = Store::open_in_memory().unwrap();
        let chat = "111@s.whatsapp.net";
        let mut poll = search_text("poll1", chat, "zebra question", 100);
        poll.kind = backend::LiveMessageKind::Poll {
            question: "zebra question".to_owned(),
            options: vec![("Yes".to_owned(), 0), ("No".to_owned(), 0)],
            multiple: false,
            my_votes: Vec::new(),
            correct: None,
        };
        store.upsert_message(&poll, 0).unwrap();
        store.upsert_message(&search_text("ctrl1", chat, "zebra control", 200), 0).unwrap();
        store
            .conn
            .execute("UPDATE messages SET data = '{broken' WHERE id = ?1", params!["poll1"])
            .unwrap();
        let hits = store.search_messages("zebra", 10).unwrap();
        assert_eq!(hits.len(), 1, "only the text control is found: {hits:?}");
        assert_eq!(hits[0].message_id, "ctrl1");
    }

    /// Only visible text matches: a media caption counts (a
    /// document is found by its file name, never its
    /// caption), a captionless media row's kind label does
    /// not, and deleted or view-once rows never surface.
    #[test]
    fn search_messages_matches_only_visible_text() {
        let store = Store::open_in_memory().unwrap();
        let mut photo = search_text("p1", "111@s.whatsapp.net", "Photo", 100);
        photo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: String::new(),
            seconds: 0,
            size_bytes: 10,
        };
        store.upsert_message(&photo, 0).unwrap();
        let mut doc = search_text("d1", "111@s.whatsapp.net", "photo-notes.pdf", 200);
        doc.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Document,
            caption: "photo-notes.pdf".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        doc.document_name = Some("photo-notes.pdf".to_owned());
        store.upsert_message(&doc, 0).unwrap();
        let gone = search_text("g1", "111@s.whatsapp.net", "photo of the keys", 300);
        store.upsert_message(&gone, FLAG_DELETED).unwrap();
        let mut sealed = search_text("v1", "111@s.whatsapp.net", "photo secret", 400);
        sealed.view_once = true;
        store.upsert_message(&sealed, 0).unwrap();
        let hits = store.search_messages("photo", 10).unwrap();
        assert_eq!(hits.len(), 1, "only the named document matches: {hits:?}");
        assert_eq!(hits[0].message_id, "d1");
    }

    /// Documents follow the one matcher: an
    /// uncaptioned document is findable by its file name
    /// (its archived body is the name), and a captioned
    /// document is findable by its name, never by its
    /// caption.
    #[test]
    fn search_documents_follow_the_one_matcher() {
        let store = Store::open_in_memory().unwrap();
        let mut doc = search_text("d1", "111@s.whatsapp.net", "report.pdf", 100);
        doc.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Document,
            caption: String::new(),
            seconds: 0,
            size_bytes: 10,
        };
        doc.document_name = Some("report.pdf".to_owned());
        store.upsert_message(&doc, 0).unwrap();
        let hits = store.search_messages("report", 10).unwrap();
        assert_eq!(hits.len(), 1, "an uncaptioned document is found by its file name: {hits:?}");
        assert_eq!(hits[0].message_id, "d1");
        let mut cap = search_text("d2", "111@s.whatsapp.net", "quarterly numbers", 200);
        cap.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Document,
            caption: "quarterly numbers".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        cap.document_name = Some("report.pdf".to_owned());
        store.upsert_message(&cap, 0).unwrap();
        let by_name = store.search_messages("report", 10).unwrap();
        assert!(
            by_name.iter().any(|h| h.message_id == "d2"),
            "a captioned document is found by its file name: {by_name:?}"
        );
        let by_caption = store.search_messages("quarterly", 10).unwrap();
        assert!(
            by_caption.iter().all(|h| h.message_id != "d2"),
            "a document is never found by its caption: {by_caption:?}"
        );
    }

    /// Audio files follow the one matcher too.
    /// Core's matcher gives an audio file no
    /// searchable text, so its synthetic format label
    /// caption ("MP3 audio file", the exact caption the
    /// backend archives for an MP3 file) must never match,
    /// while a photo caption remains searchable as control.
    #[test]
    fn search_audio_files_follow_the_one_matcher() {
        let store = Store::open_in_memory().unwrap();
        let mut audio = search_text("a1", "111@s.whatsapp.net", "MP3 audio file", 100);
        audio.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Audio,
            caption: "MP3 audio file".to_owned(),
            seconds: 83,
            size_bytes: 10,
        };
        store.upsert_message(&audio, 0).unwrap();
        let mut photo = search_text("p1", "111@s.whatsapp.net", "mp3 player photo", 200);
        photo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: "mp3 player photo".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        store.upsert_message(&photo, 0).unwrap();
        let by_mp3 = store.search_messages("mp3", 10).unwrap();
        assert!(
            by_mp3.iter().all(|h| h.message_id != "a1"),
            "an audio file is not found by its format label: {by_mp3:?}"
        );
        assert!(
            by_mp3.iter().any(|h| h.message_id == "p1"),
            "control: a photo is still found by its caption: {by_mp3:?}"
        );
        let by_audio = store.search_messages("audio", 10).unwrap();
        assert!(
            by_audio.iter().all(|h| h.message_id != "a1"),
            "an audio file is not found by its format label: {by_audio:?}"
        );
    }

    /// A
    /// captioned document with no file name is not found by
    /// its caption. Documents match by name, never by
    /// caption, and a nameless document has no name to match.
    #[test]
    fn search_a_nameless_captioned_document_is_not_found_by_its_caption() {
        let store = Store::open_in_memory().unwrap();
        let mut doc = search_text("d1", "111@s.whatsapp.net", "quarterly numbers", 100);
        doc.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Document,
            caption: "quarterly numbers".to_owned(),
            seconds: 0,
            size_bytes: 10,
        };
        doc.document_name = None;
        store.upsert_message(&doc, 0).unwrap();
        assert!(
            store.search_messages("quarterly", 10).unwrap().is_empty(),
            "a document is found by its name, never its caption"
        );
    }

    /// Rows the match rules out can never push a
    /// real hit out of the scan: the search pages until the
    /// limit is met or the archive runs out.
    #[test]
    fn search_finds_a_hit_beyond_the_filtered_rows() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..81i64 {
            let mut photo = search_text(&format!("p{i}"), "111@s.whatsapp.net", "Photo", 1000 + i);
            photo.kind = backend::LiveMessageKind::Media {
                media: backend::MediaKind::Photo,
                caption: String::new(),
                seconds: 0,
                size_bytes: 10,
            };
            store.upsert_message(&photo, 0).unwrap();
        }
        let text = search_text("t1", "111@s.whatsapp.net", "a photo of the keys", 10);
        store.upsert_message(&text, 0).unwrap();
        let hits = store.search_messages("photo", 10).unwrap();
        assert_eq!(hits.len(), 1, "the one real hit survives the filtered rows: {hits:?}");
        assert_eq!(hits[0].message_id, "t1");
    }

    /// An unsupported message is findable by its label: the
    /// label is the only text the message has, and it is what
    /// its bubble shows under the not-supported line.
    #[test]
    fn search_messages_finds_unsupported_rows_by_their_label() {
        let store = Store::open_in_memory().unwrap();
        let mut unsupported = search_text("u1", "111@s.whatsapp.net", "Template message", 100);
        unsupported.kind = backend::LiveMessageKind::Unsupported("Template message".to_owned());
        store.upsert_message(&unsupported, 0).unwrap();
        let hits = store.search_messages("template", 10).unwrap();
        assert_eq!(hits.len(), 1, "the unsupported row matches its label: {hits:?}");
        assert_eq!(hits[0].message_id, "u1");
        // The kind round-trips through the archive unchanged.
        let loaded = store.messages("111@s.whatsapp.net").unwrap();
        assert!(matches!(
            &loaded[0].0.kind,
            backend::LiveMessageKind::Unsupported(label) if label == "Template message"
        ));
    }

    /// LIKE metacharacters in the query are literal text, not
    /// pattern syntax.
    #[test]
    fn search_messages_escapes_like_metacharacters() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_message(&search_text("a1", "111@s.whatsapp.net", "100% done_ deal", 100), 0)
            .unwrap();
        store
            .upsert_message(&search_text("a2", "111@s.whatsapp.net", "1000 doneX deal", 200), 0)
            .unwrap();
        let hits = store.search_messages("100% done_", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, "a1");
    }

    /// The paged read returns the newest rows strictly before
    /// the boundary, in ascending order, bounded by the limit:
    /// the boundary row itself never repeats, and a row that
    /// shares the boundary's timestamp but sorts before it by
    /// id is not skipped.
    #[test]
    fn messages_before_pages_older_rows_without_repeating_the_boundary() {
        let store = Store::open_in_memory().unwrap();
        let chat = "111@s.whatsapp.net";
        // Two rows share ts 200: the (timestamp, id) order is
        // a1(100), b1(200), b2(200), c1(300).
        for (id, ts) in [("a1", 100), ("b1", 200), ("b2", 200), ("c1", 300)] {
            store.upsert_message(&search_text(id, chat, "x", ts), 0).unwrap();
        }
        // The full page before c1, ascending, boundary excluded.
        let page = store.messages_before(chat, 300, "c1", 10).unwrap();
        let ids: Vec<&str> = page.iter().map(|(m, _)| m.id.as_str()).collect();
        assert_eq!(ids, ["a1", "b1", "b2"]);
        // A limit takes the newest slice of what is older.
        let page = store.messages_before(chat, 300, "c1", 2).unwrap();
        let ids: Vec<&str> = page.iter().map(|(m, _)| m.id.as_str()).collect();
        assert_eq!(ids, ["b1", "b2"]);
        // Same timestamp as the boundary: only the id decides.
        let page = store.messages_before(chat, 200, "b2", 10).unwrap();
        let ids: Vec<&str> = page.iter().map(|(m, _)| m.id.as_str()).collect();
        assert_eq!(ids, ["a1", "b1"]);
        // Nothing is older than the oldest row, and another
        // chat's rows never leak into the page.
        assert!(store.messages_before(chat, 100, "a1", 10).unwrap().is_empty());
        assert!(store.messages_before("222@s.whatsapp.net", 300, "c1", 10).unwrap().is_empty());
        assert!(store.messages_before(chat, 300, "c1", 0).unwrap().is_empty());
    }

    /// `messages_before`
    /// applies its page LIMIT in SQL and only then skips
    /// corrupt rows, so a page whose window contains one
    /// corrupt row returns limit-1 valid rows even when more
    /// valid rows exist below. Its sole caller latches
    /// `paged_to_start` on a short page, so one corrupt row
    /// in a full page makes the app treat the archive as
    /// exhausted and older valid history is never paged in.
    #[test]
    fn messages_before_walks_past_a_corrupt_row_to_fill_the_page() {
        let store = Store::open_in_memory().unwrap();
        let chat = "111@s.whatsapp.net";
        // 201 valid text rows in one chat, timestamps 1..=201, ids m1..m201.
        for i in 1..=201 {
            store.upsert_message(&search_text(&format!("m{i}"), chat, "x", i), 0).unwrap();
        }
        // Corrupt the payload of the 5th-newest row in place.
        store.conn.execute("UPDATE messages SET data = '{broken' WHERE id = 'm197'", []).unwrap();
        // The empty-mirror boundary the caller uses: (i64::MAX, "").
        let page = store.messages_before(chat, i64::MAX, "", 200).unwrap();
        assert_eq!(page.len(), 200, "the page fills past the corrupt row");
        assert_eq!(page[0].0.id, "m1", "the oldest valid row is reached");
    }
}
