//! The backend session loop: connects the library `Bot`, bridges UI commands from
//! the std channel into library calls, and routes library events through `super::translate` into `BackendEvent`s.

mod dispatch;
mod dispatch_calls;
mod dispatch_media;
mod dispatch_messages;
mod dispatch_passkey;
mod dispatch_status;

use std::collections::VecDeque;

use std::sync::mpsc::Receiver;

use std::sync::Arc;

use whatsapp_rust::prelude::*;

use whatsapp_rust::store::{SqliteDatabase, SqliteDatabaseConfig};

use whatsapp_rust::wacore::types::events::Event;

use super::heal_titles::{emit_mapping_learned, heal_unresolved_titles, on_mapping_learned};
use super::history_page::history_page_outcome;
use super::send_queue::{
    chat_send_target, execute_chat_send_guarded, fail_queued_sends, fail_stranded_sends,
    is_broadcast_list, queued_send_identity, ChatSendQueues,
};
use crate::{BackendCommand, BackendConfig, BackendEvent, EventSink};

#[cfg(feature = "calls")]
use super::calls::{handle_call_event, CallActive, CallIncoming, CallJoining};

use super::translate::{
    is_manual_resync_replay, privacy_map, translate_event, translate_message, translate_special,
    translate_status,
};

use super::util::{
    abort_latest, cap_event_secrets, cap_poll_secrets, error_words, event_response_payload,
    lock_cache, poll_vote_payload, received_event_secret, received_poll_secret, selected_indices,
    spawn_latest, EventSecrets, LatestTask, PollSecrets, ProtoCache,
};

/// How many session events may wait for the event callbacks.
/// Delivery is ordered (see the builder call in `run_async`), and a reconnect after
/// time offline can release thousands of queued events at once; the capacity is sized
/// so that burst fits in practice. Ordered delivery stays lossy at overflow by the
/// library's documented contract (a full mailbox drops the newest event), so this is headroom, not a guarantee.
const EVENT_QUEUE_CAPACITY: usize = 4096;

/// The failure every fetch of view-once content answers with. A linked device is not meant to
/// receive view-once content (the reference libraries surface only an unavailable placeholder for
/// it), so the backend serves none of it: no display fetch, no playback fetch, no poster, no
/// download. The translation already withholds the content's references and thumbnails; these
/// refusals are the session-side half, covering the payloads the session itself still holds in its
/// protocol cache.
pub(super) const VIEW_ONCE_UNAVAILABLE: &str =
    "View-once media is not available on this device. View it on your phone.";

/// Total budget for one media send (upload plus send) at the dispatch loop's call site. The
/// library's media HTTP client bounds only the connect (10 seconds), not the transfer, so a
/// connected but silent CDN could otherwise hold the serial dispatch loop for as long as the OS
/// keeps the connection. The upload precedes the send, so expiring here fails the send truthfully
/// in the common case: nothing was transmitted. Ten minutes sits far beyond a healthy upload of
/// anything the app sends, and a send that hits it reports failure instead of wedging every later
/// command.
pub(super) const SEND_MEDIA_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Budget for the graceful shutdown flush. The flush writes the device snapshot,
/// buffered receipts and message secrets over the network; on a dead connection it
/// must not hold app exit hostage, so past the budget the session ends anyway and
/// the runtime drop aborts the bot.
const SHUTDOWN_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long an on-demand history request may wait for the
/// phone's answer before the backend closes it as failed. The
/// library's fetch is fire-and-forget with no timeout of its
/// own: a phone that is off would otherwise leave the app's
/// loading state latched forever.
pub(super) const HISTORY_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

/// Messages requested per older-history page: the service's
/// own default page size (its AB-prop default), so a page is
/// what the phone would send a first-party client.
pub(super) const HISTORY_PAGE_SIZE: i32 = 50;

/// On-demand history requests in flight: request ID to chat JID. The command handler records an
/// entry BEFORE the request goes out (the library's own docs warn the answer can arrive before the
/// send completes); the event handler removes the entry when the answering history sync lands and
/// reports the page; the watchdog removes it when the phone never answers.
type PendingHistory = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>;

/// How awaiting one command handler ended.
enum HandlerEnd<O> {
    /// The handler ran to completion.
    Finished,
    /// Shutdown arrived (the Shutdown command, or every command
    /// sender went away): the handler was dropped mid-flight.
    Shutdown,
    /// The bot run loop ended on its own: the handler was
    /// dropped mid-flight, and this is the run's outcome.
    RunEnded(O),
}

/// Awaits one command handler without letting it hold the session hostage. While the handler runs,
/// the command channel and the bot handle stay watched: commands that arrive are queued into
/// `pending`, in arrival order, for the dispatch loop to handle next, but Shutdown (or the channel
/// closing, which means the same thing) and the bot run loop ending preempt the handler, dropping
/// its future wherever it is suspended. A dropped library call fails harmlessly: its response
/// waiter is dropped with it, and the events it would have emitted simply never arrive.
async fn await_handler<O, R>(
    handler: impl std::future::Future<Output = ()>,
    cmd_rx: &mut tokio::sync::mpsc::Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
    run: &mut R,
) -> HandlerEnd<O>
where
    R: std::future::Future<Output = O> + Unpin,
{
    tokio::pin!(handler);
    loop {
        tokio::select! {
            biased;
            () = &mut handler => return HandlerEnd::Finished,
            next = cmd_rx.recv() => match next {
                Some(BackendCommand::Shutdown) | None => return HandlerEnd::Shutdown,
                Some(next) => pending.push_back(next),
            },
            outcome = &mut *run => return HandlerEnd::RunEnded(outcome),
        }
    }
}

/// Removes a logged-out account's session directory.
///
/// A logout unlinks the device, but unlinking is protocol-level: without this, the encrypted
/// session store (the device identity keys and protocol state) would sit in `accounts/<id>/`
/// forever, an identity a later local attacker or a copied directory could still pick up. The chat
/// archive is a separate, deliberate local store at the data-dir root and is NOT removed: logging
/// out ends the link, it does not erase the user's saved chats, which stay readable (and deletable)
/// as a local archive.
///
/// The caller runs this only after the session has fully ended (the runtime is down, the store's
/// connections are closed), so nothing can recreate the directory behind the removal. Best-effort:
/// a missing directory is success, and any other failure is logged and left for a future logout to
/// retry.
pub(super) fn remove_account_dir_after_logout(account_dir: &std::path::Path) {
    match std::fs::remove_dir_all(account_dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            tracing::warn!(
                "removing the logged-out account folder {} failed: {e}",
                account_dir.display()
            );
        }
    }
}

/// The session state one command handler may touch, grouped so
/// the per-domain handlers can live in their own modules: the
/// dispatch loop builds it per command from the session's
/// locals and hands `&mut` to each handler in turn.
pub(super) struct SessionCtx<'a> {
    /// The library client.
    pub(super) client: std::sync::Arc<whatsapp_rust::Client>,
    /// Where outcome events go.
    pub(super) events: EventSink,
    /// The backend configuration (download directories).
    pub(super) config: &'a BackendConfig,
    /// Whether outgoing texts get a generated link preview.
    pub(super) link_previews_enabled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A user-triggered app-state resync is running: claimed
    /// by the dispatch arm, released when the run ends. One
    /// half of the manual-resync test: the session reads it
    /// at the moment an event reaches its callback and ANDs
    /// it with the event's own `from_full_sync` (see
    /// `translate::is_manual_resync_replay`), so an automatic
    /// full sync replaying while no repair runs is never
    /// suppressed. It is still the overlap guard too.
    pub(super) app_state_resyncing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// How many library events the session's event callback
    /// has finished translating: the resync run's delivery
    /// barrier reads it to tell a drained mailbox from one
    /// still holding replay events.
    pub(super) events_translated: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// How many library events the session's event callback
    /// is translating right now: the resync run's delivery
    /// barrier reads it to tell a callback still running
    /// from a drained mailbox (see
    /// `app_state_resync::EventsInFlight`).
    pub(super) events_in_flight: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Privacy exception lists this session has set, per category.
    pub(super) privacy_exception_state:
        &'a mut std::collections::HashMap<String, (String, Vec<String>)>,
    /// Channels whose live updates this session has armed.
    pub(super) watched_channels: &'a mut std::collections::HashSet<String>,
    /// On-demand history requests in flight.
    pub(super) pending_history: PendingHistory,
    /// The session identity book.
    pub(super) identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>>,
    /// Media-retry addressing for this session's messages.
    pub(super) retry_targets: super::util::RetryTargets,
    /// The session's record of the account's favorite chats.
    pub(super) favorites: super::favorites::FavoritesTracker,
    /// The session's media-reupload batcher (coalesces failed fetches' media-retry asks).
    pub(super) reuploads: std::sync::Arc<super::reupload::ReuploadBatcher>,
    /// Original protocol payloads for this session's messages.
    pub(super) proto_cache: super::util::ProtoCache,
    /// Poll secrets by message ID.
    pub(super) poll_secrets: super::util::PollSecrets,
    /// Event secrets by message ID.
    pub(super) event_secrets: super::util::EventSecrets,
    /// Prepared group history shares kept for a retry.
    pub(super) history_retries: super::groups::HistoryRetries,
    /// The ordered contact queue's sender (saves and removals).
    pub(super) save_tx: tokio::sync::mpsc::UnboundedSender<super::contact_ops::ContactOp>,
    /// The own-profile fetch slot (see the session setup).
    pub(super) own_profile_fetch: super::util::LatestTask,
    /// Set when the session ends in a logout.
    pub(super) logged_out: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The ringing incoming call, if any.
    #[cfg(feature = "calls")]
    pub(super) call_incoming: super::calls::CallIncoming,
    /// The live call, if any.
    #[cfg(feature = "calls")]
    pub(super) call_active: super::calls::CallActive,
    /// A call-link join in flight, if any.
    #[cfg(feature = "calls")]
    pub(super) call_joining: super::calls::CallJoining,
}

pub(super) async fn run_async(
    config: &BackendConfig,
    commands: Receiver<BackendCommand>,
    events: EventSink,
    logged_out: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    // Startup failures return Err instead of emitting an Error event and returning quietly: a quiet
    // return looks like a clean exit to the supervisor, which then never restarts and never closes
    // the command channel, leaving live mode silently dead. An Err is treated like a crash (see
    // `Backend::run`), so the failure gets the restart, and its text reaches the user as the Crashed summary.
    if let Err(e) = std::fs::create_dir_all(config.account_dir()) {
        return Err(format!("Could not create the account data folder: {e}"));
    }
    let db_path = config.session_db_path().to_string_lossy().into_owned();
    // This client pairs once and stays connected for weeks, which is
    // the long-lived profile the library documents for its SQLite
    // store: a warm page cache for a database that grows far beyond
    // what the defaults assume, two reader connections so lookups
    // never queue behind a write, and memory-mapped reads. The store
    // defaults are tuned for many small per-session stores instead.
    // Device 1 is the account this database has always held.
    // The session store is encrypted at rest: the library's connection init hook exists for exactly this, it
    // runs `PRAGMA key` before any other statement on every pooled
    // connection, and the schema read proves the key before the
    // store's own setup proceeds. The tree links a SQLCipher build
    // of SQLite, so the pragma actually encrypts; the plaintext
    // database of an older build is converted by the app before this runs (see `store::encrypt_file_in_place`).
    // The same hook switches on secure_delete, so protocol state the library deletes (consumed
    // prekeys, replaced sessions) is zeroed as its pages are
    // freed instead of lingering in the file. That is as far as
    // this repo's control reaches: the library owns the pooled
    // connections' lifecycle, so no VACUUM or checkpoint can be
    // driven from here. The proportionate measure is the pragma:
    // this store holds device keys and protocol state only, never message bodies (those live in the archive, whose
    // store does reclaim; see the store crate).
    let key_hex = {
        use std::fmt::Write;
        let mut hex = String::with_capacity(64);
        for b in config.db_key {
            let _ = write!(hex, "{b:02x}");
        }
        hex
    };
    let store_config =
        SqliteDatabaseConfig { cache_size_kib: 16 * 1024, read_pool_size: 2, ..Default::default() }
            .with_mmap_size(256 * 1024 * 1024)
            .with_connection_init(move |conn| {
                use diesel::RunQueryDsl;
                diesel::sql_query(format!("PRAGMA key = \"x'{key_hex}'\"")).execute(conn)?;
                diesel::sql_query("PRAGMA secure_delete = ON").execute(conn)?;
                diesel::sql_query("SELECT count(*) FROM sqlite_master").execute(conn)?;
                Ok(())
            });
    let store = match SqliteDatabase::open(&db_path, store_config).await {
        Ok(db) => db.store(1),
        Err(e) => {
            return Err(format!("Could not open the session store: {e}"));
        }
    };

    // Original protocol payloads for messages seen this session. Forwarding
    // and media download need the source proto (CDN references, encryption
    // keys), which the archive deliberately does not store; both operations
    // are therefore session-scoped and say so when a message is not in the cache.
    let proto_cache: ProtoCache = std::sync::Arc::new(std::sync::Mutex::new((
        std::collections::HashMap::new(),
        std::collections::VecDeque::new(),
    )));
    let cache_for_messages = proto_cache.clone();
    // Prepared group history shares kept for a retry:
    // the library's retry token is opaque and session-bound, so it lives here and never crosses the contract.
    let history_retries = super::groups::new_history_retries();
    // Media-retry addressing for every message this session translates (live
    // and history): when a media download fails, the retry flow asks the
    // author's device to re-upload, and it needs the author's identity, which the archive does not store.
    let retry_targets: super::util::RetryTargets = std::sync::Arc::new(std::sync::Mutex::new((
        std::collections::HashMap::new(),
        std::collections::VecDeque::new(),
    )));
    let retry_for_messages = retry_targets.clone();
    let retry_for_events = retry_targets.clone();
    let retry_for_commands = retry_targets.clone();
    let poll_secrets: PollSecrets =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let secrets_for_messages = poll_secrets.clone();
    let event_secrets: EventSecrets =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let event_secrets_for_messages = event_secrets.clone();
    // Call state: the ringing incoming call (kept as its event so
    // accept can borrow the offer) and the live call, if any.
    #[cfg(feature = "calls")]
    let call_incoming: CallIncoming = std::sync::Arc::new(std::sync::Mutex::new(None));
    #[cfg(feature = "calls")]
    let call_incoming_events = call_incoming.clone();
    #[cfg(feature = "calls")]
    let call_active: CallActive = std::sync::Arc::new(std::sync::Mutex::new(None));
    // A call-link join in flight (its start can sit in a waiting room for as long as the host takes): the flag
    // EndCall cancels through.
    #[cfg(feature = "calls")]
    let call_joining: CallJoining = std::sync::Arc::new(std::sync::Mutex::new(None));
    // The privacy-settings fetch spawned by `on_connected`. The slot
    // keeps only the newest fetch: a reconnect aborts the fetch it
    // replaces, so a slow fetch from an earlier connect can never
    // land after a newer one and overwrite it with stale state.
    let privacy_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let privacy_fetch_conn = privacy_fetch.clone();
    // The blocklist fetch spawned by `on_connected`, same slot
    // discipline as the privacy fetch: only the newest fetch may land, so a reconnect never adopts a stale blocklist.
    let blocklist_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let blocklist_fetch_conn = blocklist_fetch.clone();
    // The own-profile fetch, spawned by `on_connected` and by the
    // FetchOwnProfile command, same slot discipline as the privacy
    // fetch: only the newest read-back may land, so the editor
    // never adopts a profile older than the one it just saved.
    let own_profile_fetch: LatestTask = std::sync::Arc::new(std::sync::Mutex::new(None));
    let own_profile_fetch_conn = own_profile_fetch.clone();
    // The bot offers this account's server directory names
    // (see super::bots): filled by the connect-time directory
    // fetch in `on_connected`, read by the chat send drains to
    // stamp the persona onto sends to the offered bot.
    let bot_personas = super::bots::new_bot_personas();
    let bot_personas_conn = bot_personas.clone();
    // The streamed bot replies this session filed (see
    // super::translate::BotReplyTracker): the message pump
    // consults it before filing a chunk, so a stale chunk
    // never overwrites a newer answer.
    let bot_replies = super::translate::new_bot_replies();
    let bot_replies_msg = bot_replies.clone();
    // The account restriction checks (see super::restriction):
    // one per connect, plus a rate-limited recheck when a send is nacked with the restriction code.
    let restriction_checks = super::restriction::RestrictionChecks::new();
    let restriction_checks_conn = restriction_checks.clone();
    let restriction_checks_events = restriction_checks.clone();

    let sink = events.clone();
    let sink_pair = events.clone();
    let sink_conn = events.clone();
    let sink_out = events.clone();
    let sink_msg = events.clone();
    let sink_all = events.clone();
    // Chat titles already sent to the identity healer this run,
    // so repeated history chunks do not refetch the same group metadata or LID mapping.
    let heal_attempts: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let heal_attempts_events = heal_attempts.clone();
    let heal_attempts_msg = heal_attempts.clone();
    // The session identity book: every identity source the session learns (history payloads, contact updates, live
    // messages' push names and alternate addresses) accumulates here, and both translation paths resolve through it.
    let identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>> =
        std::sync::Arc::new(std::sync::Mutex::new(super::translate::IdentityBook::default()));
    let identities_events = identities.clone();
    // The account's synced favorites record the setter rewrites from (see super::favorites).
    let favorites_state = super::favorites::FavoritesTracker::new();
    let favorites_events = favorites_state.clone();
    let favorites_commands = favorites_state.clone();
    let identities_msg = identities.clone();
    let identities_commands = identities.clone();
    // (sender JID, name) pairs already broadcast as SenderNamed
    // from the live path, so a name learned mid-session is
    // announced once, not on every message its sender sends.
    let named_broadcasts: std::sync::Arc<
        std::sync::Mutex<std::collections::HashSet<(String, String)>>,
    > = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let named_broadcasts_msg = named_broadcasts.clone();
    // On-demand history requests in flight (see PendingHistory).
    let pending_history: PendingHistory =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let pending_history_events = pending_history.clone();
    let pending_history_commands = pending_history.clone();
    // The logout flag the caller wipes the account directory on:
    // set by the library's logged-out callback (this device was
    // unlinked, here or from the phone) and by the Disconnect
    // handler below, whose own logout is what ends the run.
    let logged_out_flag = logged_out.clone();
    let logged_out_for_ctx = logged_out_flag.clone();
    // Whether outgoing text messages get a generated link preview (Settings
    // > Privacy & Security > Link previews). Defaults to on, matching the
    // persisted setting's own default; the app re-sends the stored value when
    // the session starts and whenever the toggle changes. Behind an atomic
    // because the per-chat send drains (below) read it from their own tasks
    // while the dispatch loop writes it.
    let link_previews_enabled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    // The resync overlap guard (see SessionCtx): the dispatch
    // arm claims it, the spawned run releases it.
    let app_state_resyncing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // The callback-return count the resync run's delivery
    // barrier reads (see SessionCtx).
    let events_translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let events_translated_events = events_translated.clone();
    // The in-flight callback count the resync run's delivery
    // barrier reads (see SessionCtx).
    let events_in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let events_in_flight_events = events_in_flight.clone();
    // The resync overlap guard, read at callback entry (see
    // SessionCtx): the events closure gets its own clone.
    let app_state_resyncing_events = app_state_resyncing.clone();
    let link_previews_events = link_previews_enabled.clone();

    let bot = match Bot::builder()
        .with_backend(store)
        // The linked-device identity the phone shows in its
        // Linked devices list. Without this override the library
        // presents its own defaults (os "rust", platform Unknown) and the
        // account owner sees an unknown device; the documented mechanism is
        // DevicePropsOverride (library bot.rs, `with_device_props`). Applied
        // at pairing time only, which is the library's contract.
        .with_device_props(
            whatsapp_rust::wacore::store::DevicePropsOverride::new()
                .with_os("WhatsHeaven".to_owned()),
        )
        // Arrival order matters here: the callbacks below upsert messages
        // and apply their receipts, and a receipt that overtakes its upsert
        // lands on a message that does not exist yet. The library default
        // runs callbacks concurrently and drops events when its smaller
        // queue fills, so ordered delivery is requested explicitly.
        .with_event_delivery(EventDelivery::Ordered { capacity: EVENT_QUEUE_CAPACITY })
        .on_qr_code(move |code, timeout| {
            let sink = sink.clone();
            async move {
                sink.emit(BackendEvent::QrCode { payload: code, valid_for: timeout });
            }
        })
        .on_pair_code(move |code, _timeout| {
            let sink = sink_pair.clone();
            async move {
                sink.emit(BackendEvent::PairCode { code });
            }
        })
        .on_connected(move |client| {
            let sink = sink_conn.clone();
            let fetch_slot = privacy_fetch_conn.clone();
            let blocklist_slot = blocklist_fetch_conn.clone();
            let profile_slot = own_profile_fetch_conn.clone();
            let restriction_checks = restriction_checks_conn.clone();
            let bot_personas = bot_personas_conn.clone();
            async move {
                sink.emit(BackendEvent::Connected { account: "WhatsApp account".to_owned() });
                restriction_checks.connect_check(client.clone(), sink.clone());
                // The privacy fetch is a network round trip and this
                // callback runs on the library's single ordered
                // delivery worker: awaiting it here would stall every
                // queued message and receipt behind it on each
                // connect, worst case for the library's IQ timeout.
                // It runs as its own task instead and emits
                // PrivacyState when it lands; a failed fetch stays
                // silent, exactly as before.
                let sink_privacy = sink.clone();
                let client_privacy = client.clone();
                spawn_latest(&fetch_slot, async move {
                    if let Ok(resp) = client_privacy.fetch_privacy_settings().await {
                        sink_privacy.emit(BackendEvent::PrivacyState(privacy_map(&resp)));
                    }
                });
                // The own-profile fetch rides the same pattern: the
                // profile editor and the account surfaces show the
                // account's real name, About and picture, read back
                // from the server (see whatsapp::profile). Parts
                // that cannot be read come back empty rather than
                // failing the fetch.
                let sink_profile = sink.clone();
                let client_profile = client.clone();
                spawn_latest(&profile_slot, async move {
                    let profile = super::profile::fetch_own_profile(&client_profile).await;
                    sink_profile.emit(BackendEvent::OwnProfile(profile));
                });
                // The channel sweep below clones before the
                // blocklist spawn, which moves the originals.
                let sink_channels = sink.clone();
                let client_channels = client.clone();
                let sink_bots = sink.clone();
                let client_bots = client.clone();
                // The blocklist fetch rides the same pattern: the app seeds
                // its blocked set from the server's list, so blocks made on
                // the phone (or before a restart) show correctly. A failed
                // fetch stays silent and the app keeps its persisted copy.
                spawn_latest(&blocklist_slot, async move {
                    if let Ok(entries) = client.blocking().get_blocklist().await {
                        let jids = entries.iter().map(|e| e.jid.to_string()).collect::<Vec<_>>();
                        sink.emit(BackendEvent::Blocklist(jids));
                    }
                });
                // The bot directory fetch rides the same pattern:
                // one directory read per connect, recording the
                // Meta AI offer (chat JID and persona) for the
                // send path and reporting it to the app. A failed
                // read stays silent, like the other fetches; a
                // read that succeeds reports what the server
                // offers, including nothing. The fetch carries
                // this connect's generation: a slow fetch from
                // a superseded connection records nothing and
                // reports nothing, so its late answer cannot
                // clear the newer connection's offer.
                let offer_generation = super::bots::begin_offer_fetch(&bot_personas);
                tokio::spawn(async move {
                    if let Ok(list) = client_bots.bots().list().await {
                        let offer = super::bots::meta_ai_offer(&list);
                        let Some(chat_jid) =
                            super::bots::record_offer(&bot_personas, offer_generation, offer)
                        else {
                            return;
                        };
                        sink_bots.emit(BackendEvent::MetaAiOffered { chat_jid });
                    }
                });
                // The channel sweep rides the same pattern: one
                // list of every followed channel per connect,
                // renaming each from its newsletter metadata.
                // Channels have no other name source (no payload
                // book carries them), so without this sweep a
                // channel no history payload named keeps its raw
                // JID as its title. Renames are monotonic on the
                // receiving side, and a failed list stays silent.
                tokio::spawn(async move {
                    if let Ok(subscribed) = client_channels.newsletter().list_subscribed().await {
                        for meta in subscribed {
                            if !meta.name.trim().is_empty() {
                                sink_channels.emit(BackendEvent::ChatRenamed {
                                    chat_jid: meta.jid.to_string(),
                                    title: meta.name.clone(),
                                    authoritative: false,
                                });
                            }
                        }
                    }
                });
            }
        })
        .on_logged_out(move |_info| {
            let sink = sink_out.clone();
            let logged_out = logged_out_flag.clone();
            async move {
                logged_out.store(true, std::sync::atomic::Ordering::SeqCst);
                sink.emit(BackendEvent::LoggedOut);
            }
        })
        .on_message(move |ctx| {
            let sink = sink_msg.clone();
            let cache = cache_for_messages.clone();
            let secrets = secrets_for_messages.clone();
            let event_secrets = event_secrets_for_messages.clone();
            let retry = retry_for_messages.clone();
            let heal_attempts = heal_attempts_msg.clone();
            let identities = identities_msg.clone();
            let bot_replies = bot_replies_msg.clone();
            let named_broadcasts = named_broadcasts_msg.clone();
            async move {
                super::util::record_retry_target(
                    &retry,
                    &ctx.info.source.chat.to_string(),
                    ctx.info.id.as_ref(),
                    super::util::RetryMark {
                        from_me: ctx.info.source.is_from_me,
                        sender_jid: Some(ctx.info.source.sender.to_string()),
                    },
                );
                // A received poll creation carries its secret in
                // the message context info; caching it here is what
                // makes voting on other people's polls possible
                // later in the session.
                if let Some((secret, names)) = received_poll_secret(&ctx.message) {
                    lock_cache(&secrets).insert(
                        (ctx.info.source.chat.to_string(), ctx.info.id.to_string()),
                        (ctx.info.source.sender.to_string(), secret, names),
                    );
                    cap_poll_secrets(&secrets);
                }
                // A received event creation carries its secret
                // the same way; caching it is what makes answering
                // other people's events, and reading their
                // answers, possible later in the session.
                if let Some(secret) = received_event_secret(&ctx.message) {
                    lock_cache(&event_secrets).insert(
                        (ctx.info.source.chat.to_string(), ctx.info.id.to_string()),
                        (ctx.info.source.sender.to_string(), secret),
                    );
                    cap_event_secrets(&event_secrets);
                }
                // A poll vote is a standalone encrypted message,
                // never a chat message: decrypt it against the
                // poll's creation secret and report the voter's
                // current selection. The decryption runs inline:
                // it is local work (the client's alias cache plus
                // the vote crypto, no network), and inline keeps
                // votes in arrival order behind the poll creation
                // they belong to, which last-vote-wins relies on.
                // A vote whose secret this session does not know
                // (and the app has not registered from its
                // archive) cannot be read and is dropped, never
                // guessed at.
                if let Some((poll_id, payload, iv)) = poll_vote_payload(&ctx.message) {
                    let chat_jid = ctx.info.source.chat.to_string();
                    let cached =
                        lock_cache(&secrets).get(&(chat_jid.clone(), poll_id.clone())).cloned();
                    if let Some((creator, secret, names)) = cached {
                        let voter = ctx.info.source.sender.clone();
                        if let Ok(creator_jid) = creator.parse::<Jid>() {
                            let ciphertext = whatsapp_rust::PollVoteCiphertext {
                                enc_payload: &payload,
                                enc_iv: &iv,
                            };
                            if let Ok(hashes) = ctx
                                .client
                                .polls()
                                .decrypt_vote_raw(
                                    ciphertext,
                                    &secret,
                                    &poll_id,
                                    &creator_jid,
                                    &voter,
                                )
                                .await
                            {
                                sink.emit(BackendEvent::PollVote {
                                    chat_jid,
                                    message_id: poll_id,
                                    voter_jid: voter.to_non_ad().to_string(),
                                    from_me: ctx.info.source.is_from_me,
                                    selected: selected_indices(&names, &hashes),
                                });
                            }
                        }
                    }
                    return;
                }
                // An event response is a standalone encrypted
                // message, never a chat message: decrypt it
                // against the event's creation secret and report
                // the responder's current answer. Like the poll
                // vote above, the decryption runs inline (local
                // work, no network) so answers stay in arrival
                // order behind the event they belong to, which
                // last-response-wins relies on. A response whose
                // secret this session does not know (and the app
                // has not registered from its archive) cannot be
                // read and is dropped, never guessed at.
                if let Some((event_id, payload, iv)) = event_response_payload(&ctx.message) {
                    let chat_jid = ctx.info.source.chat.to_string();
                    let cached = lock_cache(&event_secrets)
                        .get(&(chat_jid.clone(), event_id.clone()))
                        .cloned();
                    if let Some((creator, secret)) = cached {
                        let responder = ctx.info.source.sender.clone();
                        let creator_str =
                            creator.parse::<Jid>().map(|j| j.to_non_ad_string()).unwrap_or(creator);
                        let decoded =
                            whatsapp_rust::wacore::event::decrypt_event_response_with_secret(
                                &payload,
                                &iv,
                                &secret,
                                &event_id,
                                &creator_str,
                                &responder.to_non_ad_string(),
                            );
                        if let Ok(decoded) = decoded {
                            let response = match decoded.response {
                                Some(whatsapp_rust::EventResponseType::Going) => {
                                    Some(crate::EventRsvp::Going)
                                }
                                Some(whatsapp_rust::EventResponseType::Maybe) => {
                                    Some(crate::EventRsvp::Maybe)
                                }
                                Some(whatsapp_rust::EventResponseType::NotGoing) => {
                                    Some(crate::EventRsvp::NotGoing)
                                }
                                _ => None,
                            };
                            if let Some(response) = response {
                                sink.emit(BackendEvent::EventResponse {
                                    chat_jid,
                                    message_id: event_id,
                                    responder_jid: responder.to_non_ad().to_string(),
                                    from_me: ctx.info.source.is_from_me,
                                    response,
                                    extra_guest_count: decoded.extra_guest_count,
                                });
                            }
                        }
                    }
                    return;
                }
                // An edit of a secret-carrying message arrives as
                // an encrypted envelope the library does not
                // auto-decrypt (its message_edit module documents
                // this consumer flow). When the envelope targets
                // an event whose secret this session knows,
                // decrypt it here and report the event's new
                // field set; envelopes targeting anything else
                // keep the existing fall-through behavior.
                if let Some(envelope) =
                    whatsapp_rust::features::message_edit::extract_envelope(&ctx.message)
                {
                    if let Some(target_id) = envelope.target_id() {
                        let chat_jid = ctx.info.source.chat.to_string();
                        let cached = lock_cache(&event_secrets)
                            .get(&(chat_jid.clone(), target_id.to_string()))
                            .cloned();
                        if let Some((_, secret)) = cached {
                            let editor = ctx.info.source.sender.clone();
                            let original_sender = envelope.original_sender_for_dispatch(
                                ctx.info.source.is_from_me,
                                &editor,
                                &editor,
                            );
                            let decrypted = whatsapp_rust::features::message_edit::decrypt(
                                envelope.enc_payload,
                                envelope.enc_iv,
                                &secret,
                                target_id,
                                &original_sender,
                                &editor,
                            );
                            if let Ok(inner) = decrypted {
                                if let Some(edited) = inner
                                    .protocol_message
                                    .as_option()
                                    .and_then(|p| p.edited_message.as_option())
                                {
                                    if let Some(event) = edited.event_message.as_option() {
                                        sink.emit(
                                            super::translate::event_fields(event)
                                                .into_edited(chat_jid, target_id.to_string()),
                                        );
                                        return;
                                    }
                                }
                            }
                            // A known event's envelope that does
                            // not decrypt, or decrypts to something
                            // else, is still an edit envelope, not
                            // a chat message: never let it render.
                            return;
                        }
                    }
                }
                {
                    let key = (ctx.info.source.chat.to_string(), ctx.info.id.to_string());
                    let mut guard = lock_cache(&cache);
                    // True FIFO eviction: the order queue tracks
                    // insertion, so the cap drops the OLDEST entries,
                    // never the recent ones.
                    if guard.0.len() > 1000 {
                        for _ in 0..100 {
                            if let Some(old) = guard.1.pop_front() {
                                guard.0.remove(&old);
                            }
                        }
                    }
                    if !guard.0.contains_key(&key) {
                        guard.1.push_back(key.clone());
                    }
                    guard.0.insert(key, ctx.message.clone());
                }
                // This message's identity evidence joins the
                // session book before translation: the sender's
                // push name as the wire states it now, and the
                // alternate address as the counterpart mapping.
                let mut learned: Option<(String, String)> = None;
                let book = {
                    let mut guard =
                        identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    if !ctx.info.source.is_from_me {
                        guard.note_push(
                            &ctx.info.source.sender.to_string(),
                            ctx.info.push_name.trim(),
                        );
                    }
                    if let Some(alt) = &ctx.info.source.sender_alt {
                        learned = guard
                            .note_mapping(&ctx.info.source.sender.to_string(), &alt.to_string());
                    }
                    if learned.is_some() {
                        // This path runs outside the event
                        // funnel whose end hook re-reports the
                        // saved contacts, so a mapping learned
                        // here for a saved contact is reported
                        // from here instead; the hook itself
                        // stays silent when nothing the report
                        // carries changed.
                        guard.report_saved_contacts(&sink);
                    }
                    guard
                };
                // A mapping this message just taught the book is
                // acted on at once (the library cache feed and
                // the re-heal), not left for a reconnect.
                if let Some((lid, pn)) = learned {
                    emit_mapping_learned(&sink, &lid, &pn);
                    on_mapping_learned(
                        ctx.client.clone(),
                        sink.clone(),
                        identities.clone(),
                        lid,
                        pn,
                    );
                }
                if translate_special(&ctx, &sink, &book, &bot_replies) {
                    return;
                }
                // A status post is not a message in a
                // conversation: it feeds the Updates screen's
                // status list and never becomes a chat (the
                // broadcast address must not enter the chat
                // machinery). Special payloads addressed to the
                // broadcast (reactions to a status, a status
                // revoke) were already handled above and carry
                // the broadcast address for the app to route.
                if ctx.info.source.chat.to_string() == super::translate::STATUS_BROADCAST_JID {
                    if let Some(status) = translate_status(&ctx, &book) {
                        sink.emit(BackendEvent::StatusReceived { status: Box::new(status) });
                    }
                    return;
                }
                if let Some((chat, msg)) = translate_message(&ctx, &book) {
                    sink.emit(BackendEvent::ChatUpsert(chat.clone()));
                    sink.emit(BackendEvent::MessageUpsert(msg.clone()));
                    // A sender this message names with a real
                    // name (the book resolved what an earlier
                    // message could not) is announced once, so
                    // the host rewrites any stored labels that
                    // still show the raw identifier, the same
                    // healing the history path broadcasts.
                    if let (Some(sender_jid), Some(name)) = (&msg.sender_jid, &msg.sender) {
                        if !super::translate::is_raw_identifier(name) {
                            let pair = (sender_jid.clone(), name.clone());
                            let fresh = named_broadcasts
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .insert(pair);
                            if fresh {
                                sink.emit(BackendEvent::SenderNamed {
                                    sender_jid: sender_jid.clone(),
                                    name: name.clone(),
                                });
                            }
                        }
                    }
                    // A chat whose live upsert still carries its
                    // raw identifier as the title is reported to
                    // the healer: live traffic creates chats
                    // outside the history path, and the attempts set
                    // keeps the report to once per run per chat.
                    if super::translate::title_is_unresolved(&chat.title, &chat.jid) {
                        heal_unresolved_titles(
                            ctx.client.clone(),
                            sink.clone(),
                            vec![(chat.jid.clone(), chat.kind)],
                            heal_attempts.clone(),
                            identities.clone(),
                        );
                    }
                }
            }
        })
        .on_event(move |event: Arc<Event>, client| {
            let sink = sink_all.clone();
            let heal_attempts = heal_attempts_events.clone();
            let pending_history = pending_history_events.clone();
            let retry = retry_for_events.clone();
            let identities = identities_events.clone();
            let favorites = favorites_events.clone();
            let restriction_checks = restriction_checks_events.clone();
            let link_previews_enabled = link_previews_events.clone();
            let events_translated = events_translated_events.clone();
            let events_in_flight = events_in_flight_events.clone();
            let app_state_resyncing = app_state_resyncing_events.clone();
            #[cfg(feature = "calls")]
            let incoming_slot = call_incoming_events.clone();
            async move {
                // The delivery barrier's unfinished-dispatched
                // signal: this callback counts as in flight
                // until it returns, however long it blocks
                // inside (see `app_state_resync::EventsInFlight`).
                let _in_flight = super::app_state_resync::EventsInFlight::track(&events_in_flight);
                // The resync run in flight at the moment this
                // event reached the callback: read here, before
                // translation, so the AND with the event's own
                // provenance attributes it to the run it
                // arrived in (see `translate::is_manual_resync_replay`).
                let resync_running = app_state_resyncing.load(std::sync::atomic::Ordering::SeqCst);
                favorites.record_event(&event);
                #[cfg(feature = "calls")]
                handle_call_event(&event, &incoming_slot, &sink);
                // The account's own JIDs (non-AD spellings, the
                // form notifications carry): translate_event uses
                // them to tell the account-wide disappearing
                // default apart from a per-chat timer change.
                let own_jids: Vec<String> = [client.pn(), client.lid()]
                    .into_iter()
                    .flatten()
                    .map(|jid| jid.to_non_ad().to_string())
                    .collect();
                // An on-demand history answer is claimed before translation:
                // the pending entry comes out now, but the completion is
                // reported only after translate_event has filed the page's
                // messages, so the app clears its loading state against
                // content that is already on screen.
                let history_claim = match &*event {
                    Event::HistorySync(lazy) => {
                        lazy.peer_data_request_session_id().and_then(|sid| {
                            pending_history
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .remove(sid)
                        })
                    }
                    _ => None,
                };
                // A link-previews change from another device
                // reaches the send gate here: translate_event
                // only reports it to the app (which adopts it
                // into its persisted toggle), and nothing else
                // writes this gate except the SetLinkPreviews
                // command, so without this store a remote
                // change would never gate a send.
                if let Event::DisableLinkPreviewsUpdate(update) = &*event {
                    super::link_previews::note_remote_link_previews(
                        &link_previews_enabled,
                        update.previews_disabled,
                    );
                }
                let (unresolved, marks, learned_mappings) = {
                    let mut book =
                        identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    translate_event(
                        &event,
                        &sink,
                        &own_jids,
                        &mut book,
                        is_manual_resync_replay(&event, resync_running),
                    )
                };
                // A restriction-shaped nack is the one send
                // failure the library never reports as an error:
                // the send resolved Ok and only this ack names
                // it, so the restriction state is read back here.
                restriction_checks.recheck_on_nack(&event, client.clone(), sink.clone());
                // Mappings this event taught the book (a contact
                // update's JID pair) are acted on at once: the
                // library cache feed and the re-heal.
                for (lid, pn) in learned_mappings {
                    emit_mapping_learned(&sink, &lid, &pn);
                    on_mapping_learned(client.clone(), sink.clone(), identities.clone(), lid, pn);
                }
                if let Some(chat_jid) = history_claim {
                    if let Event::HistorySync(lazy) = &*event {
                        match lazy.get() {
                            Some(sync) => {
                                let (added, end_of_history) =
                                    history_page_outcome(sync, &chat_jid, &identities);
                                sink.emit(BackendEvent::HistoryPageFetched {
                                    chat_jid,
                                    added,
                                    end_of_history,
                                });
                            }
                            None => sink.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: "The phone's answer could not be read.".to_owned(),
                            }),
                        }
                    }
                }
                for (chat_jid, message_id, mark) in marks {
                    super::util::record_retry_target(&retry, &chat_jid, &message_id, mark);
                }
                if !unresolved.is_empty() {
                    heal_unresolved_titles(
                        client.clone(),
                        sink.clone(),
                        unresolved,
                        heal_attempts.clone(),
                        identities.clone(),
                    );
                }
                // The replay-delivery barrier's clock: the
                // resync run counts callback returns, so a
                // still count means the mailbox has drained.
                events_translated.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
        .build()
        .await
    {
        Ok(bot) => bot,
        Err(e) => {
            return Err(format!("Could not start the client: {}", error_words(&e)));
        }
    };

    let mut run_handle = bot.spawn();
    let client = run_handle.client();
    // One reupload batcher per session: failed fetches' media-retry asks ride one batch.
    let reuploads: std::sync::Arc<super::reupload::ReuploadBatcher> =
        super::reupload::ReuploadBatcher::new(std::sync::Arc::new(
            super::reupload::ClientReuploadExecutor::new(client.clone()),
        ));

    // Bridge std commands into the async loop.
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<BackendCommand>(64);
    std::thread::Builder::new()
        .name("whatsheaven-command-bridge".to_owned())
        .spawn(move || {
            while let Ok(cmd) = commands.recv() {
                if cmd_tx.blocking_send(cmd).is_err() {
                    break;
                }
            }
        })
        .ok();

    // Set when the bot run loop ends on its own (logout, a stopped connection);
    // stays None when the UI asks to shut down first.
    let mut run_outcome = None;

    // Commands that arrive while a handler is running wait here, in arrival
    // order, and are handled before anything newer is received.
    let mut pending: VecDeque<BackendCommand> = VecDeque::new();

    // Channels whose live updates this session has armed (WatchChannel): one
    // renewal loop per channel, so a repeated watch is a no-op.
    let mut watched_channels: std::collections::HashSet<String> = std::collections::HashSet::new();

    // Privacy exception lists this session has set, per
    // category: the server's dhash after the last successful
    // set (the conflict token the next set must present) and
    // the JIDs that set named, so the next edit can diff
    // against them and send only adds and removes. The
    // protocol fetch does not return a list the phone
    // configured, so the first set of a session starts from an
    // empty known list and an empty dhash; a server conflict
    // (409) surfaces as the command's error instead of being
    // retried blind.
    let mut privacy_exception_state: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();

    // The per-chat send queues: chat sends (text, media, location, contact,
    // interactive, interactive response) leave the serial dispatch path and
    // run on their own chat's queue, drained in order by one task per chat,
    // so a slow send to one chat (a big upload, a cold device-list query)
    // no longer stalls sends to every other chat.
    let send_queues = std::sync::Arc::new(std::sync::Mutex::new(ChatSendQueues::new()));

    // Contact saves and removals run on one ordered queue,
    // drained by a single task (see
    // `contact_ops::spawn_contact_queue`): contact mutations
    // then commit in dispatch order, so an earlier save for a
    // number cannot land after a later removal of it (or the
    // reverse) and silently undo the later action.
    let save_tx =
        super::contact_ops::spawn_contact_queue(client.clone(), events.clone(), identities.clone());

    // Dispatch contract: non-send commands run one at a time, in
    // arrival order, and chat sends run one at a time PER CHAT,
    // in the order the dispatch loop received them. Per-chat
    // order is the load-bearing part: a chat's sends complete in
    // issue order, so the app binds each MessageSent (and each
    // send failure, which now also names its protocol ID) to
    // that chat's echoes in the order they were filed. No
    // non-send command orders against an in-flight send in a way
    // the split can break: the commands that act on a message
    // (edit, revoke, react) name a protocol ID the app only
    // learns from the send's own confirmation, so they cannot
    // be issued for a send that has not completed yet. What
    // keeps the serial loop from becoming a stall is that every
    // handler runs interruptibly (see `await_handler`): Shutdown,
    // a closed command channel, or the bot run loop ending drops
    // the in-flight handler and proceeds to teardown at once.
    // The waits that remain are bounded: one library IQ round
    // trip by the library's 75-second default IQ timeout, call
    // audio readiness by the audio module's 10-second timeout,
    // and a media send by SEND_MEDIA_TIMEOUT at its call site
    // (the upload's HTTP layer bounds only the connect, not the
    // transfer; the same budget applies on the send queues).
    'dispatch: loop {
        let received = if let Some(cmd) = pending.pop_front() {
            Some(cmd)
        } else {
            tokio::select! {
                cmd = cmd_rx.recv() => cmd,
                outcome = &mut run_handle => {
                    run_outcome = Some(outcome);
                    break 'dispatch;
                }
            }
        };
        let cmd = match received {
            Some(BackendCommand::Shutdown) | None => break 'dispatch,
            Some(cmd) => cmd,
        };
        // Chat sends leave the serial path here: the command is
        // appended to its chat's queue (arrival order is queue
        // order, because this loop is the only producer), and a
        // drain task is spawned when the chat has none. The
        // drain owns the send from here: its preparation (cache
        // warm, link preview, upload) happens inside the chat's
        // own order, and its outcome flows back through the same
        // event channel as every serial handler's.
        if let Some(chat) = chat_send_target(&cmd).map(str::to_owned) {
            if is_broadcast_list(&chat) {
                // A send addressed to a broadcast list never
                // reaches the send queues: broadcast lists are
                // not supported on linked devices, so the send
                // is refused here, in the one place every chat
                // send passes. The refusal names the send's own
                // ID, like every other send failure; an id-less
                // send is dropped instead of failed by a name it
                // never carried (the fail_queued_sends rule).
                if let Some((chat_jid, Some(message_id))) = queued_send_identity(&cmd) {
                    events.emit(BackendEvent::MessageSendFailed {
                        chat_jid,
                        message_id,
                        failure: crate::SendFailure {
                            kind: crate::SendFailureKind::Rejected,
                            stage: crate::SendFailureStage::Other,
                        },
                    });
                }
                continue;
            }
            let spawn_drain = send_queues
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .enqueue(chat.clone(), cmd);
            if spawn_drain {
                let client = client.clone();
                let events = events.clone();
                let queues = send_queues.clone();
                let previews = link_previews_enabled.clone();
                let personas = bot_personas.clone();
                tokio::spawn(async move {
                    loop {
                        // Session liveness is checked before
                        // every execution, not just at spawn:
                        // this task is detached and can outlive
                        // the dispatch loop, and a dead
                        // session's queued sends must be failed,
                        // never executed into whatever session
                        // the client belongs to next. Whoever
                        // takes the queued sends owns failing
                        // them (see `take_chat`), so the
                        // session-end path and this drain cannot
                        // fail the same send twice.
                        if queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .is_closed()
                        {
                            let stranded = queues
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .take_chat(&chat);
                            fail_queued_sends(&events, stranded);
                            break;
                        }
                        let next = queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .pop_next(&chat);
                        let Some(next) = next else { break };
                        // The close could have landed between
                        // the check above and this pop; the
                        // popped send was already removed from
                        // the queue, so the session-end path
                        // will not see it, and failing it here (with whatever
                        // is still queued) is this drain's job.
                        if queues
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .is_closed()
                        {
                            let mut stranded = vec![next];
                            stranded.extend(
                                queues
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .take_chat(&chat),
                            );
                            fail_queued_sends(&events, stranded);
                            break;
                        }
                        execute_chat_send_guarded(
                            &client,
                            &events,
                            previews.load(std::sync::atomic::Ordering::Relaxed),
                            personas.clone(),
                            next,
                        )
                        .await;
                    }
                });
            }
            continue;
        }
        let mut ctx = SessionCtx {
            client: client.clone(),
            events: events.clone(),
            config,
            link_previews_enabled: link_previews_enabled.clone(),
            app_state_resyncing: app_state_resyncing.clone(),
            events_translated: events_translated.clone(),
            events_in_flight: events_in_flight.clone(),
            privacy_exception_state: &mut privacy_exception_state,
            watched_channels: &mut watched_channels,
            pending_history: pending_history_commands.clone(),
            identities: identities_commands.clone(),
            retry_targets: retry_for_commands.clone(),
            favorites: favorites_commands.clone(),
            reuploads: reuploads.clone(),
            proto_cache: proto_cache.clone(),
            poll_secrets: poll_secrets.clone(),
            event_secrets: event_secrets.clone(),
            history_retries: history_retries.clone(),
            save_tx: save_tx.clone(),
            own_profile_fetch: own_profile_fetch.clone(),
            logged_out: logged_out_for_ctx.clone(),
            #[cfg(feature = "calls")]
            call_incoming: call_incoming.clone(),
            #[cfg(feature = "calls")]
            call_active: call_active.clone(),
            #[cfg(feature = "calls")]
            call_joining: call_joining.clone(),
        };
        let handler = dispatch::dispatch_command(&mut ctx, cmd);
        match await_handler(handler, &mut cmd_rx, &mut pending, &mut run_handle).await {
            HandlerEnd::Finished => {}
            HandlerEnd::Shutdown => break 'dispatch,
            HandlerEnd::RunEnded(outcome) => {
                run_outcome = Some(outcome);
                break 'dispatch;
            }
        }
    }

    // The session is over: close the per-chat send queues and
    // fail every send that never executed, so no echo is left
    // restoring as Sending with nothing to reconcile it. Sends
    // a live drain already popped are that drain's to settle:
    // it either finishes the one in flight or, seeing the
    // closed flag before its next execution, fails what it
    // still holds (see the drain loop and `take_chat`).
    fail_stranded_sends(&events, &send_queues, &mut pending);

    // A privacy fetch still in flight belongs to this session: stop
    // it so it cannot emit PrivacyState after the session has ended.
    // (The runtime drop at the end of `Backend::run` would abort it
    // anyway; doing it here keeps the guarantee local.)
    abort_latest(&privacy_fetch);
    // Same for a blocklist fetch: it must not land after the
    // session it was fetched for has ended.
    abort_latest(&blocklist_fetch);
    // Same for an own-profile fetch.
    abort_latest(&own_profile_fetch);

    match run_outcome {
        Some(outcome) => {
            tracing::info!("session run ended: {outcome:?}");
        }
        None => {
            // The UI asked to stop while the bot was still running. Shut
            // it down gracefully so the library flushes the device
            // snapshot, buffered receipts and message secrets instead of
            // dropping them the way an abort would. The flush talks to
            // the network, so it gets a budget (SHUTDOWN_FLUSH_TIMEOUT):
            // on a dead connection the session ends anyway once the
            // budget expires, and whatever the flush could not deliver
            // is the same state an abrupt exit would have lost.
            match tokio::time::timeout(SHUTDOWN_FLUSH_TIMEOUT, run_handle.shutdown()).await {
                Ok(report) => {
                    if let Err(e) = &report.shutdown.device {
                        tracing::warn!("flushing the session snapshot on shutdown failed: {e}");
                    }
                    if report.shutdown.message_secrets.failed_batches > 0 {
                        tracing::warn!(
                            "flushing message secrets on shutdown failed for {} batches",
                            report.shutdown.message_secrets.failed_batches
                        );
                    }
                    tracing::info!("session shut down: {:?}", report.run);
                }
                Err(_) => {
                    tracing::warn!(
                        "the shutdown flush did not finish within {} seconds; \
                         ending the session anyway",
                        SHUTDOWN_FLUSH_TIMEOUT.as_secs()
                    );
                }
            }
        }
    }
    // Reaching here means the run ended on purpose: the UI sent
    // Shutdown, the command channel closed, or the bot run loop
    // ended on its own (logout, a stopped connection). All are
    // clean exits the supervisor must not restart.
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
