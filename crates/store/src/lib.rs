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

mod chats;
mod media;
mod messages;
mod schema;
mod search;
mod settings_kv;

#[cfg(test)]
#[path = "step3_tests.rs"]
mod step3_tests;

pub use search::SearchHit;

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
    /// For a channel comment: the protocol ID of the post it
    /// comments on, archived so the thread linkage survives a
    /// restart like the message itself does. Rows written
    /// before this field existed read back as None.
    #[serde(default)]
    comment_parent_id: Option<String>,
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

    /// The store's page cache is the deliberate 64 MiB bound
    /// init sets, not the library default.
    #[test]
    fn page_cache_is_the_deliberate_bound() {
        let store = Store::open_in_memory().unwrap();
        let cache_size: i64 =
            store.conn.query_row("PRAGMA cache_size", [], |row| row.get(0)).unwrap();
        assert_eq!(cache_size, -65536, "the cache bound is the chosen 64 MiB");
    }

    /// WAL connections run with synchronous = NORMAL (1), the
    /// setting init chooses, not the WAL default FULL (2).
    #[test]
    fn synchronous_is_normal_under_wal() {
        let store = Store::open_in_memory().unwrap();
        let synchronous: i64 =
            store.conn.query_row("PRAGMA synchronous", [], |row| row.get(0)).unwrap();
        assert_eq!(synchronous, 1, "synchronous is the chosen NORMAL");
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
    fn comment_parent_linkage_round_trips() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut comment =
            LiveMessage::text("c1", chat.jid.clone(), None, "under the post", 100, false);
        comment.comment_parent_id = Some("post-1".to_owned());
        store.upsert_message(&comment, 0).unwrap();
        let plain = LiveMessage::text("p1", chat.jid.clone(), None, "the post", 90, false);
        store.upsert_message(&plain, 0).unwrap();
        // A rewrite that states no linkage (a receipt-driven
        // re-upsert of the same comment) must not erase the
        // archived parent.
        let rewrite = LiveMessage::text("c1", chat.jid.clone(), None, "under the post", 100, false);
        store.upsert_message(&rewrite, 0).unwrap();
        let msgs: Vec<LiveMessage> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m).collect();
        let loaded = msgs.iter().find(|m| m.id == "c1").expect("comment stored");
        assert_eq!(loaded.comment_parent_id.as_deref(), Some("post-1"));
        let plain = msgs.iter().find(|m| m.id == "p1").expect("post stored");
        assert_eq!(plain.comment_parent_id, None);
    }

    #[test]
    fn rekey_message_migrates_the_pending_row_to_the_assigned_id() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut pending =
            LiveMessage::text("minted-1", chat.jid.clone(), None, "a comment", 100, true);
        pending.delivery = Some(backend::DeliveryState::Sending);
        pending.comment_parent_id = Some("post-1".to_owned());
        store.upsert_message(&pending, 0).unwrap();
        assert!(store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
        // The migrated row answers to the assigned ID: the
        // confirmation's delivery write now lands on it.
        assert!(store
            .set_message_delivery(&chat.jid, "assigned-1", backend::DeliveryState::Sent)
            .unwrap());
        let msgs: Vec<LiveMessage> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m).collect();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, "assigned-1");
        assert_eq!(msgs[0].delivery, Some(backend::DeliveryState::Sent));
        assert_eq!(msgs[0].comment_parent_id.as_deref(), Some("post-1"));
        // No row under the old name, and a repeat rekey is a no-op.
        assert!(!store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
    }

    #[test]
    fn rekey_message_advances_the_content_revision_only_when_it_changes_a_row() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let pending = LiveMessage::text("minted-1", chat.jid.clone(), None, "a comment", 100, true);
        store.upsert_message(&pending, 0).unwrap();
        let before = store.revision();
        assert!(store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
        assert_eq!(store.revision(), before + 1, "a successful rekey is a content change");
        // No-ops (missing source, identical IDs) advance nothing.
        assert!(!store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
        assert!(!store.rekey_message(&chat.jid, "assigned-1", "assigned-1").unwrap());
        assert_eq!(store.revision(), before + 1);
    }

    #[test]
    fn rekey_message_drops_the_minted_row_when_the_assigned_row_exists() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut pending =
            LiveMessage::text("minted-1", chat.jid.clone(), None, "a comment", 100, true);
        pending.delivery = Some(backend::DeliveryState::Sending);
        store.upsert_message(&pending, 0).unwrap();
        let confirmed =
            LiveMessage::text("assigned-1", chat.jid.clone(), None, "a comment", 100, true);
        store.upsert_message(&confirmed, 0).unwrap();
        assert!(store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
        let msgs: Vec<LiveMessage> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m).collect();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, "assigned-1");
    }

    /// When the confirmed row already exists, the minted
    /// row is dropped, but a star or pin the user set on
    /// the pending send was written under the minted ID:
    /// the flags must land on the confirmed row, or the
    /// user's mark silently vanishes at confirmation
    /// (CodeRabbit #127).
    #[test]
    fn rekey_message_carries_the_pending_rows_flags_to_the_confirmed_row() {
        let store = Store::open_in_memory().unwrap();
        let chat = &scripted_chats()[0];
        store.upsert_chat(chat).unwrap();
        let mut pending =
            LiveMessage::text("minted-1", chat.jid.clone(), None, "a comment", 100, true);
        pending.delivery = Some(backend::DeliveryState::Sending);
        store.upsert_message(&pending, FLAG_STARRED | FLAG_PINNED_MESSAGE).unwrap();
        let confirmed =
            LiveMessage::text("assigned-1", chat.jid.clone(), None, "a comment", 100, true);
        store.upsert_message(&confirmed, 0).unwrap();
        assert!(store.rekey_message(&chat.jid, "minted-1", "assigned-1").unwrap());
        assert_eq!(
            store.message_flags(&chat.jid, "assigned-1").unwrap(),
            FLAG_STARRED | FLAG_PINNED_MESSAGE,
            "the pending row's star and pin survive the drop"
        );
        let msgs: Vec<LiveMessage> =
            store.messages(&chat.jid).unwrap().into_iter().map(|(m, _)| m).collect();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, "assigned-1");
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

    /// A rewrite of a message whose translation carries no
    /// re-download reference (a history re-sync whose media
    /// payload is incomplete, a receipt-driven re-upsert) must
    /// not erase the reference the original payload archived:
    /// the stored reference is the only copy, and losing it
    /// strands the media in every later session with "no stored
    /// download reference". A rewrite that does carry a
    /// reference (a re-delivered payload) replaces the stored
    /// one, and the view-once spend still drops it.
    #[test]
    fn media_refs_survive_a_rewrite_that_carries_none() {
        let store = Store::open_in_memory().unwrap();
        let mut msg = scripted_messages()[0].clone();
        msg.video_ref = Some(video_reference());
        msg.poster_ref = Some(poster_reference());
        msg.photo_ref = Some(backend::PhotoRef {
            direct_path: "/v/t62.7118-24/photo.enc".to_owned(),
            media_key: vec![7u8; 32],
            file_sha256: vec![8u8; 32],
            file_enc_sha256: vec![9u8; 32],
            file_length: 123_456,
        });
        store.upsert_message(&msg, 0).unwrap();

        // The rewrite: the same message, no references at all.
        let mut rewrite = msg.clone();
        rewrite.video_ref = None;
        rewrite.poster_ref = None;
        rewrite.photo_ref = None;
        store.upsert_message(&rewrite, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.video_ref, Some(video_reference()));
        assert_eq!(rows[0].0.poster_ref, Some(poster_reference()));
        assert!(rows[0].0.photo_ref.is_some());

        // A rewrite carrying a reference replaces the stored one.
        let mut refreshed = video_reference();
        refreshed.direct_path = "/v/t62.7118-24/video-2.enc".to_owned();
        let mut rewrite = msg.clone();
        rewrite.video_ref = Some(refreshed.clone());
        store.upsert_message(&rewrite, 0).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.video_ref, Some(refreshed));

        // The view-once spend still drops what preservation kept.
        store.clear_video_ref(&msg.chat_jid, &msg.id).unwrap();
        let rows = store.messages(&msg.chat_jid).unwrap();
        assert_eq!(rows[0].0.video_ref, None);
        assert_eq!(rows[0].0.poster_ref, None);
    }

    /// The restart boundary, end to end at the store: a video
    /// archived with its re-download reference and rewritten
    /// once by an upsert that carries none still resolves its
    /// reference after the store is dropped and reopened from
    /// disk, which is exactly what the next session's archive
    /// seed reads.
    #[test]
    fn media_ref_resolves_after_a_reopen() {
        let path = temp_db_path("media-ref-reopen");
        let chat_jid = scripted_messages()[0].chat_jid.clone();
        {
            let store = Store::open(&path, &[1u8; 32]).unwrap();
            let mut msg = scripted_messages()[0].clone();
            msg.video_ref = Some(video_reference());
            store.upsert_message(&msg, 0).unwrap();
            let mut rewrite = msg.clone();
            rewrite.video_ref = None;
            store.upsert_message(&rewrite, 0).unwrap();
        }
        let store = Store::open(&path, &[1u8; 32]).unwrap();
        let rows = store.messages(&chat_jid).unwrap();
        assert_eq!(rows[0].0.video_ref, Some(video_reference()));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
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

    /// A rewrite over a row whose stored payload no longer
    /// decodes is refused, whatever kind the rewrite carries:
    /// the row is not replayed as plain text, not overwritten,
    /// The view-once caption scrub skips a row it cannot read
    /// instead of aborting: one corrupt payload must not block
    /// the archive open that runs the scrub, and the bulk read
    /// already skips such a row, so nothing readable can leak
    /// from it. The readable view-once rows around it are still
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

    /// Two people whose numbers share one masked form: a
    /// rename for one of them must not rewrite the other's
    /// chat preview just because the preview text matches.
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
