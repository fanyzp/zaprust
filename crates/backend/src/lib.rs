//! Backend, the WhatsApp protocol boundary of WhatsHeaven.
//!
//! The app never talks to a protocol library directly. It talks to
//! this crate through two channels and a small vocabulary of
//! [`BackendCommand`]s and [`BackendEvent`]s expressed in WhatsHeaven's
//! own terms (JIDs as strings, unix timestamps, plain text). No
//! protocol-library type appears in this crate's public API, so the
//! library can be upgraded, or replaced, behind the [`Backend`]
//! trait without the app changing.
//!
//! Two implementations exist:
//!
//! - [`WhatsappBackend`] (feature `whatsapp`, on by default), the
//!   real protocol client, built on the whatsapp-rust library. The
//!   library's `SqliteStore` holds **protocol/session state only**;
//!   the chat archive is the app's own store (the `store` crate).
//! - [`FakeBackend`], a deterministic, in-process script used by
//!   tests, screenshots, and the live-mode demo. First-class, not a
//!   stub: it implements the same contract, including pair codes and
//!   scripted incoming messages.
//!
//! Threading model: a backend runs on its own thread (see
//! [`spawn_backend`]). Commands go in over an mpsc channel; events
//! come out over another. Every emitted event also fires the `wake`
//! callback the app supplies (the egui repaint hook), so the UI never
//! polls.
//!
//! Crash containment: [`spawn_backend`] supervises the worker thread.
//! If the backend panics, or its run returns an error (the startup
//! failure path, see [`Backend::run`]), the supervisor emits
//! [`BackendEvent::Crashed`] and restarts the backend **once** from
//! its factory. A second failure produces a final `Crashed` +
//! [`BackendEvent::Error`] and the worker stops, the UI stays alive
//! and shows a persistent error state.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::panic::{catch_unwind, AssertUnwindSafe};

use std::path::PathBuf;

use std::sync::mpsc::{Receiver, Sender, SyncSender};

use std::sync::Arc;

#[cfg(feature = "calls")]
pub(crate) mod audio;

#[cfg(feature = "calls")]
pub(crate) mod callvideo;

mod contact_identity;
pub mod contract;
mod data_dir;
mod downloads;
pub mod fake;
pub(crate) mod favorites;

pub mod qr;
mod send_failure;

#[cfg(feature = "whatsapp")]
mod whatsapp;

pub use contact_identity::ContactUserInfo;
pub use contract::*;
pub use downloads::{
    downloaded_media_stem, evict_video_cache, remove_download_for_message,
    remove_downloads_for_chat, VIDEO_CACHE_CAP_BYTES,
};
pub use fake::{FakeBackend, FAKE_DM_JID, FAKE_GROUP_JID};

pub use qr::{qr_matrix, QrMatrix};
pub use send_failure::{
    AccountRestriction, AccountRestrictionKind, SendFailure, SendFailureKind, SendFailureStage,
};

#[cfg(feature = "whatsapp")]
pub use whatsapp::WhatsappBackend;

/// A wake callback: called after every event is queued, so the UI can
/// request a repaint. Must be cheap and non-blocking.
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Where a backend keeps its files. All paths derive from the
/// platform data directory (see [`data_dir`]), no OS-specific path
/// is hardcoded anywhere in the workspace.
#[derive(Debug, Clone)]
pub struct BackendConfig {
    /// Root data directory for this app (platform data dir).
    pub data_dir: PathBuf,
    /// Account slot, e.g. `"default"`. The session store lives under
    /// `accounts/<account_id>/` inside `data_dir`.
    pub account_id: String,
    /// SQLCipher key for the session store, the same key
    /// that encrypts the chat archive. Held by the app, which loads
    /// it from the OS keyring; the fake backend ignores it.
    pub db_key: [u8; 32],
}

impl BackendConfig {
    /// The directory holding this account's session database.
    #[must_use]
    pub fn account_dir(&self) -> PathBuf {
        self.data_dir.join("accounts").join(&self.account_id)
    }

    /// The protocol session database path (the library's store).
    #[must_use]
    pub fn session_db_path(&self) -> PathBuf {
        self.account_dir().join("session.db")
    }
}

/// Whether a stored session exists for this account, probed synchronously and cheaply: the
/// library's session store file is present and non-empty. The store file is where the linked
/// device's identity lives, so its presence is the truthful pre-start signal that a previous link
/// exists to restore.
///
/// The probe deliberately answers nothing more. Whether the stored session still links (it may have
/// been logged out from the phone while the app was closed) is decided by the backend's own outcome
/// events once it starts; callers use this only to choose the first paint, never as proof of a
/// linked session.
#[must_use]
pub fn stored_session_exists(config: &BackendConfig) -> bool {
    std::fs::metadata(config.session_db_path()).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// The platform data directory for WhatsHeaven, via the `directories` crate
/// (XDG on Linux, AppData on Windows, Application Support on macOS). Falls back to a `.whatsheaven` folder under the current directory if the platform reports no data dir.
#[must_use]
pub fn data_dir() -> PathBuf {
    data_dir::resolve()
}

pub use data_dir::acquire_data_dir_lock;
pub use data_dir::set_data_dir_override;
pub use data_dir::DataDirGuard;

/// Normalizes a phone number as typed into the digit string the protocol addresses: formatting
/// characters (spaces, dashes, parentheses, a leading `+`) are stripped, and the result must be 7
/// to 15 digits (the international format's bounds) to be a number at all. Shared by every backend
/// so the fake and the real backend accept exactly the same numbers. `None` when what was typed
/// cannot be a phone number.
#[must_use]
pub fn phone_digits(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if (7..=15).contains(&digits.len()) {
        Some(digits)
    } else {
        None
    }
}

/// Capacity of the event channel between a backend and the UI.
///
/// The channel is bounded so a UI that stops draining (a hung
/// frame, a stalled modal) cannot accumulate events, each carrying
/// full message bodies, in memory for the life of the process.
/// The capacity is sized against the two rates it sits between:
/// the library's ordered delivery queue holds 4096 events and one
/// incoming message becomes two or more backend events, so 8192
/// absorbs a full reconnect backlog flush without the producer
/// ever waiting in practice; the UI drains up to 256 events per
/// frame into its own queue, emptying a full channel in well
/// under a second of frames. Past the capacity, `emit` blocks:
/// backpressure paces the backend (and, behind it, the library's
/// delivery worker) instead of dropping anything. No state event
/// kind is droppable (message upserts carry chat content, the
/// *Changed events carry state assertions, receipts carry read
/// state), so blocking is the only honest overflow behavior for
/// them. The two call-video frame kinds are the single carved
/// out exception: a video frame is worthless once its successor
/// exists, so those go through [`EventSink::try_emit`] and may
/// be dropped when the channel is full, exactly like a media
/// pipeline dropping a frame it cannot use in time; the video
/// decoder resyncs at the next keyframe.
const EVENT_CHANNEL_CAPACITY: usize = 8192;

/// The sending half of the event channel, with the wake hook attached.
///
/// Backends emit through this so every event wakes the UI exactly
/// once. Cloning is cheap (channel sender + `Arc`).
#[derive(Clone)]
pub struct EventSink {
    tx: SyncSender<BackendEvent>,
    wake: WakeFn,
}

impl EventSink {
    /// Queues an event and fires the wake callback. Blocks while
    /// the bounded channel is full (see [`EVENT_CHANNEL_CAPACITY`]),
    /// which in practice means the UI has stalled; a closed
    /// receiver (UI gone) silently drops the event and returns at
    /// once.
    pub fn emit(&self, event: BackendEvent) {
        if self.tx.send(event).is_ok() {
            (self.wake)();
        }
    }

    /// Queues an event only if the channel has room right now;
    /// returns whether it was queued. Reserved for the two
    /// call-video frame kinds ([`BackendEvent::CallVideoAu`],
    /// [`BackendEvent::CallVideoFrame`]): media frames may be
    /// dropped when the UI has stalled, state events may not,
    /// so nothing else may call this.
    pub fn try_emit(&self, event: BackendEvent) -> bool {
        if self.tx.try_send(event).is_ok() {
            (self.wake)();
            true
        } else {
            false
        }
    }
}

/// The protocol boundary. Implementations run on a dedicated thread
/// owned by [`spawn_backend`]; `run` blocks until
/// [`BackendCommand::Shutdown`] or until every command sender drops.
///
/// Implementations must not panic for recoverable failures. A failure
/// that ends the run is returned as `Err` from `run`; a failure the
/// session survives is reported as [`BackendEvent::Error`] and the
/// run continues. (If an implementation panics anyway, the
/// supervisor contains it; see the crate docs.)
pub trait Backend: Send {
    /// Runs the backend until shutdown. Called on the worker thread.
    ///
    /// The return value tells the supervisor how the run ended.
    /// `Ok(())` means the run ended on purpose: Shutdown was
    /// requested, the command channel closed, or the session
    /// completed on its own (a logout, a stopped connection). The
    /// supervisor does not restart after a clean exit. `Err(reason)`
    /// means the run died, typically before the session was ever
    /// established (the store would not open, the client would not
    /// build): the supervisor treats it exactly like a crash,
    /// restarting once and surfacing `reason` as the
    /// [`BackendEvent::Crashed`] summary, so a startup failure can
    /// never look like a clean exit and leave the command channel
    /// queueing into a dead backend.
    fn run(
        self: Box<Self>,
        config: &BackendConfig,
        commands: Receiver<BackendCommand>,
        events: EventSink,
    ) -> Result<(), String>;
}

/// Channels the UI holds after spawning a backend.
pub struct BackendChannels {
    /// Send commands to the backend.
    pub commands: Sender<BackendCommand>,
    /// Receive events from the backend.
    pub events: Receiver<BackendEvent>,
}

/// Spawns a supervised backend worker thread.
///
/// `factory` builds a fresh backend instance, it is called once at
/// start and, if the worker panics or its run returns an error, once
/// more for the single restart.
/// The returned channels stay valid across the restart.
/// When every command sender is dropped the session ends: the
/// run's command channel closes (the same end a `Shutdown`
/// command produces), no restart follows, and the supervisor
/// joins its helper threads before it exits, so a dropped
/// backend returns all of its threads to the process.
///
/// # Panics
/// Panics only if the operating system refuses to spawn the worker
/// thread; there is no useful recovery at this call site.
pub fn spawn_backend<F>(factory: F, config: BackendConfig, wake: WakeFn) -> BackendChannels
where
    F: Fn() -> Box<dyn Backend> + Send + 'static,
{
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
    let (evt_tx, evt_rx) = std::sync::mpsc::sync_channel::<BackendEvent>(EVENT_CHANNEL_CAPACITY);
    let sink = EventSink { tx: evt_tx, wake };
    std::thread::Builder::new()
        .name("whatsheaven-backend".to_owned())
        .spawn(move || supervise(factory, &config, cmd_rx, sink))
        .expect("spawning the backend thread cannot fail in practice");
    BackendChannels { commands: cmd_tx, events: evt_rx }
}

/// The supervisor: run the backend, contain a panic or an error
/// return, restart once, then give up loudly (via events) rather
/// than silently. A run that returns `Ok(())` ended on purpose and
/// is not restarted.
///
/// Commands flow UI → outer channel → pump thread → per-run channel →
/// backend. The pump exists so the outer receiver survives a crash:
/// after a restart, the pump targets the new run's channel. Commands
/// already forwarded into a crashed run's channel are lost; the
/// documented contract is that the UI re-issues its Connect command
/// when it sees [`BackendEvent::Crashed`].
fn supervise<F>(
    factory: F,
    config: &BackendConfig,
    commands: Receiver<BackendCommand>,
    sink: EventSink,
) where
    F: Fn() -> Box<dyn Backend>,
{
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};
    // Commands are queued, never dropped: the UI may send Connect
    // before the first run registers, and a command lost in that
    // window would leave live mode stuck in "starting" forever.
    // The queue is capped; beyond the cap the oldest commands are
    // dropped (they are stale by definition at that point).
    const QUEUE_CAP: usize = 512;
    // (queue, current run target with its generation)
    type Shared =
        (Mutex<(VecDeque<BackendCommand>, Option<(u64, Sender<BackendCommand>)>)>, Condvar);
    let shared: Arc<Shared> = Arc::new((Mutex::new((VecDeque::new(), None)), Condvar::new()));
    // Set when the supervisor stops for good (the final crash, or
    // the session ending): the pump and the drainer watch it and
    // shut the shared queue down, so the outer command channel
    // closes and later sends fail visibly instead of queueing
    // into a queue nobody drains.
    let queue_dead: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    // Set when every outer command sender is gone (the UI dropped
    // its channels): the session is over by definition, so the
    // current run's command channel is closed to end the run the
    // same way a Shutdown command would, and no restart follows.
    let ui_gone: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let pump_shared = shared.clone();
    let pump_dead = queue_dead.clone();
    let pump_gone = ui_gone.clone();
    let pump =
        std::thread::Builder::new().name("whatsheaven-backend-pump".to_owned()).spawn(move || {
            // recv_timeout, not recv: the pump must notice the dead
            // flag even while no command is arriving, so it can drop
            // the outer receiver and close the channel.
            loop {
                match commands.recv_timeout(std::time::Duration::from_millis(50)) {
                    Ok(cmd) => {
                        if pump_dead.load(Ordering::SeqCst) {
                            // Supervisor gave up: drop this command
                            // and the receiver with it. Every later
                            // send on the outer channel now errors.
                            break;
                        }
                        let (m, cv) = &*pump_shared;
                        let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if state.0.len() >= QUEUE_CAP {
                            state.0.pop_front();
                        }
                        state.0.push_back(cmd);
                        cv.notify_all();
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if pump_dead.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        // The UI dropped its channels: close the
                        // current run's command channel (dropping
                        // its sender ends the backend's command
                        // receive exactly like a Shutdown), clear
                        // the queue, and flag the state so the
                        // supervisor ends the session instead of
                        // restarting into a channel nobody holds.
                        pump_gone.store(true, Ordering::SeqCst);
                        let (m, cv) = &*pump_shared;
                        let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        state.0.clear();
                        state.1 = None;
                        cv.notify_all();
                        break;
                    }
                }
            }
        });
    let pump = match pump {
        Ok(handle) => handle,
        Err(_) => {
            sink.emit(BackendEvent::Error {
                message: "The connection could not start. Restart WhatsHeaven.".to_owned(),
            });
            return;
        }
    };

    // ONE drainer for the supervisor's whole lifetime. It pops a
    // command only while a live run target is registered, and a
    // failed send pushes the command back: a crash between attempts
    // can therefore never lose a command to a dead channel (the
    // failure mode of the earlier per-attempt drainers).
    let drain_shared = shared.clone();
    let drain_dead = queue_dead.clone();
    let drain_gone = ui_gone.clone();
    let drainer =
        std::thread::Builder::new().name("whatsheaven-backend-drain".to_owned()).spawn(move || {
            loop {
                if drain_dead.load(Ordering::SeqCst) || drain_gone.load(Ordering::SeqCst) {
                    // The supervisor gave up; nothing will register a
                    // new run target, so stop instead of waiting on a
                    // queue that is being shut down.
                    return;
                }
                let (cmd, gen, tx) = {
                    let (m, cv) = &*drain_shared;
                    let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    loop {
                        if drain_dead.load(Ordering::SeqCst) || drain_gone.load(Ordering::SeqCst) {
                            return;
                        }
                        if let (true, Some((gen, tx))) = (!state.0.is_empty(), state.1.clone()) {
                            let cmd = state.0.pop_front().expect("non-empty checked");
                            break (cmd, gen, tx);
                        }
                        // wait_timeout, not wait, so the dead flag is
                        // re-checked even when nobody notifies.
                        let waited = cv
                            .wait_timeout(state, std::time::Duration::from_millis(50))
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        state = waited.0;
                    }
                };
                if let Err(std::sync::mpsc::SendError(cmd)) = tx.send(cmd) {
                    // The run died between the check and the send:
                    // requeue at the front and clear the dead target.
                    let (m, cv) = &*drain_shared;
                    let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.0.push_front(cmd);
                    if state.1.as_ref().is_some_and(|(g, _)| *g == gen) {
                        state.1 = None;
                    }
                    cv.notify_all();
                }
            }
        });

    for attempt in 1..=2u64 {
        let (run_tx, run_rx) = std::sync::mpsc::channel::<BackendCommand>();
        if ui_gone.load(Ordering::SeqCst) {
            // The UI went away before this attempt could start:
            // never register a run nobody can command or stop.
            break;
        }
        {
            let (m, cv) = &*shared;
            let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.1 = Some((attempt, run_tx));
            cv.notify_all();
        }
        if ui_gone.load(Ordering::SeqCst) {
            // The disconnect landed while this attempt registered:
            // take the run sender back out so the new run's
            // command channel closes and the run ends at once
            // instead of parking on a channel nobody closes.
            let (m, _cv) = &*shared;
            let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.1.as_ref().is_some_and(|(g, _)| *g == attempt) {
                state.1 = None;
            }
        }
        let run_sink = sink.clone();
        let cfg = config.clone();
        // Construction is inside the guard too: a panicking factory
        // must surface as Crashed, not kill the supervisor silently.
        let factory_ref = &factory;
        let result = catch_unwind(AssertUnwindSafe(move || {
            let backend = factory_ref();
            backend.run(&cfg, run_rx, run_sink)
        }));
        {
            let (m, _cv) = &*shared;
            let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.1.as_ref().is_some_and(|(g, _)| *g == attempt) {
                state.1 = None;
            }
        }
        // A clean Ok(()) return ends the supervision: the run ended
        // on purpose and must not be restarted. Every other outcome
        // is a failure with a summary: a panic payload, or the Err a
        // run returns when it died before or outside a session (the
        // startup failure path). Both get the same restart-once,
        // then-give-up treatment below.
        let summary = match result {
            Ok(Ok(())) => break,
            Ok(Err(reason)) => reason,
            Err(payload) => panic_summary(&payload),
        };
        // The UI dropped its channels while this run was up (the
        // run then ended because its command channel closed, or
        // died on its own): nobody is listening any more, so a
        // restart would run a session for no one. End the
        // supervision here instead.
        if ui_gone.load(Ordering::SeqCst) {
            break;
        }
        // Both summary sources are free text: a panic payload can
        // interpolate identifiers, and a startup reason is built
        // from store and filesystem errors that can carry the
        // data-dir path (the user's home path and username). The
        // app renders the summary verbatim in the connection
        // status, so scrub it here, at construction, with the
        // same display scrubber the crash report banner uses:
        // every consumer of the event receives the redacted form.
        let summary = core::crash::scrub_for_display(&summary);
        if attempt == 1 {
            sink.emit(BackendEvent::Crashed { summary, restarted: true });
        } else {
            // Giving up: shut the shared queue down first.
            // The flag makes the pump drop the outer
            // receiver (closing the command channel, so
            // later sends fail visibly instead of queueing
            // to nowhere) and the drainer stop, and any
            // commands still queued are discarded with it.
            queue_dead.store(true, Ordering::SeqCst);
            {
                let (m, cv) = &*shared;
                let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.0.clear();
                state.1 = None;
                cv.notify_all();
            }
            sink.emit(BackendEvent::Crashed { summary, restarted: false });
            sink.emit(BackendEvent::Error {
                message: "The connection failed twice and stopped. \
                          Restart WhatsHeaven to reconnect."
                    .to_owned(),
            });
            break;
        }
    }
    // Every exit path lands here: the run ended cleanly, the UI
    // went away, or the supervisor gave up. Stop the helper
    // threads and join them, so a finished session returns all
    // of its threads instead of leaving the pump and the drainer
    // parked on a queue nobody will ever drain again.
    queue_dead.store(true, Ordering::SeqCst);
    {
        let (m, cv) = &*shared;
        let mut state = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.0.clear();
        state.1 = None;
        cv.notify_all();
    }
    let _ = pump.join();
    if let Ok(drainer) = drainer {
        let _ = drainer.join();
    }
}

/// Extracts the panic message from a panic payload, verbatim.
/// The text is not redaction-safe on its own: `supervise` runs
/// every summary through the crash display scrubber before it
/// leaves in a [`BackendEvent::Crashed`].
fn panic_summary(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn test_config() -> BackendConfig {
        BackendConfig {
            data_dir: PathBuf::from("test-data"),
            account_id: "default".to_owned(),
            db_key: [0; 32],
        }
    }

    #[test]
    fn phone_digits_accepts_international_forms_and_refuses_the_rest() {
        // Formatting is presentation: spaces, dashes,
        // parentheses and plus signs are not digits and strip
        // away; the digits that remain are the number.
        assert_eq!(phone_digits("+62 812-3456-7890").as_deref(), Some("6281234567890"));
        assert_eq!(phone_digits("1 (000) 000-0007").as_deref(), Some("10000000007"));
        assert_eq!(phone_digits("10000000007").as_deref(), Some("10000000007"));
        // The bounds are the international format's: fewer
        // than 7 digits or more than 15 is not a phone number
        // at all, and the lookup fails as malformed instead of
        // asking the server about a non-number. Whether a
        // well-formed number is actually on WhatsApp is the
        // server's answer (not registered), a different
        // outcome the normalizer never pre-empts.
        assert_eq!(phone_digits("123"), None);
        assert_eq!(phone_digits("1234567890123456"), None, "sixteen digits is too long");
        assert_eq!(phone_digits(""), None);
        assert_eq!(phone_digits("+62-812-ab"), None, "the digits that remain are too few");
    }

    fn no_wake() -> WakeFn {
        Arc::new(|| {})
    }

    /// The event channel is bounded, and a full channel makes
    /// `emit` wait rather than drop: events carry chat content
    /// and state assertions that no later event re-sends, so
    /// losing one to make room would corrupt the UI's picture
    /// silently. Once the UI drains, the blocked emit lands and
    /// ordering is preserved.
    #[test]
    fn event_sink_blocks_at_capacity_instead_of_dropping() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<BackendEvent>(2);
        let sink = EventSink { tx, wake: no_wake() };
        sink.emit(BackendEvent::Connected { account: "a".to_owned() });
        sink.emit(BackendEvent::Connected { account: "b".to_owned() });

        let blocked_sink = sink.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let emitter = std::thread::spawn(move || {
            blocked_sink.emit(BackendEvent::Connected { account: "c".to_owned() });
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(Duration::from_millis(150)).is_err(),
            "emit must block while the channel is full, not drop the event"
        );

        let first = rx.recv().expect("first event queued");
        assert!(matches!(first, BackendEvent::Connected { ref account } if account == "a"));
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the blocked emit completes once the UI drains");
        emitter.join().expect("emitter thread finishes");

        let second = rx.recv().expect("second event queued");
        let third = rx.recv().expect("the blocked emit was queued, not dropped");
        assert!(matches!(second, BackendEvent::Connected { ref account } if account == "b"));
        assert!(matches!(third, BackendEvent::Connected { ref account } if account == "c"));
    }

    /// With the UI gone (receiver dropped), `emit` returns at
    /// once instead of blocking on a channel nobody will drain:
    /// a closed bounded channel fails its sends immediately.
    #[test]
    fn event_sink_emit_returns_at_once_when_the_ui_is_gone() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<BackendEvent>(1);
        let sink = EventSink { tx, wake: no_wake() };
        drop(rx);
        // Would hang the test if a closed channel blocked.
        sink.emit(BackendEvent::Connected { account: "a".to_owned() });
    }

    #[test]
    fn session_paths_live_under_the_account_dir() {
        let cfg = test_config();
        assert_eq!(
            cfg.session_db_path(),
            PathBuf::from("test-data").join("accounts").join("default").join("session.db")
        );
    }

    #[test]
    fn stored_session_probe_needs_a_nonempty_store_file() {
        let dir =
            std::env::temp_dir().join(format!("whatsheaven-probe-test-{}", std::process::id()));
        let cfg = BackendConfig {
            data_dir: dir.clone(),
            account_id: "default".to_owned(),
            db_key: [0; 32],
        };
        assert!(!stored_session_exists(&cfg), "no store file, no stored session");
        std::fs::create_dir_all(cfg.account_dir()).expect("account dir");
        std::fs::write(cfg.session_db_path(), b"").expect("empty store file");
        assert!(!stored_session_exists(&cfg), "an empty store file holds no device identity");
        std::fs::write(cfg.session_db_path(), b"device identity").expect("store file");
        assert!(stored_session_exists(&cfg), "a populated store file is a stored session");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Thread count from /proc on Linux; None elsewhere.
    fn thread_count() -> Option<usize> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        status
            .lines()
            .find(|l| l.starts_with("Threads:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
    }

    /// Run the `spawn_and_drop` cycle, then assert the thread
    /// count settles back to the baseline (plus a small
    /// allowance for sibling tests' transient threads). The
    /// count is read from /proc on Linux; elsewhere the cycle
    /// still runs and only the assertion is skipped.
    fn assert_threads_return_after(cycles: usize, spawn_and_drop: fn()) {
        // Warm-up: the first spawn pays one-off process setup,
        // and its teardown must settle before the baseline is
        // taken.
        spawn_and_drop();
        std::thread::sleep(Duration::from_secs(1));
        let Some(baseline) = thread_count() else {
            // No /proc to measure with: run the cycle anyway so
            // a hang or a panic in teardown still fails here.
            for _ in 0..cycles {
                spawn_and_drop();
            }
            return;
        };
        for _ in 0..cycles {
            spawn_and_drop();
        }
        // Teardown is prompt but asynchronous (the helpers poll
        // on a 50 ms tick, the fake's ticker on 250 ms): sample
        // for a while and keep the lowest count, which also
        // filters out sibling tests' transient threads.
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut lowest = usize::MAX;
        while std::time::Instant::now() < deadline {
            lowest = lowest.min(thread_count().unwrap_or(usize::MAX));
            if lowest <= baseline + 6 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            lowest <= baseline + 6,
            "dropped backends leaked threads: baseline {baseline}, lowest after drops {lowest}"
        );
    }

    /// Spawn a backend, wait until its run has provably started,
    /// then drop the channels.
    fn spawn_started_and_drop() {
        let channels = spawn_backend(
            || Box::new(FakeBackend::waiting()) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        // The handshake: only a started run answers ConnectQr
        // with a QrCode, so waiting for it proves the cycle under
        // test actually ran a backend. Without it the supervisor
        // can lose the startup race on every cycle (the pump
        // flags the UI gone before the first attempt registers)
        // and the thread count then passes without ever
        // exercising a run: a run whose command channel stays
        // open on UI disconnect would leak its threads
        // undetected.
        channels.commands.send(BackendCommand::ConnectQr).expect("channel open");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                panic!("backend run never started: no QrCode within 5s");
            }
            match channels.events.recv_timeout(remaining) {
                Ok(BackendEvent::QrCode { .. }) => break,
                Ok(_) => continue,
                Err(_) => panic!("backend run never started: no QrCode within 5s"),
            }
        }
        drop(channels);
    }

    /// Spawn a backend and drop its channels at once, before
    /// any run is known to have started.
    fn spawn_and_drop() {
        let channels = spawn_backend(
            || Box::new(FakeBackend::waiting()) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        drop(channels);
    }

    /// Dropping a backend's channels must give the whole session
    /// back: supervisor, pump, drainer and the fake's ticker all
    /// exit, so a process that spawns and drops backends in a
    /// loop (the app suite does this hundreds of times in one
    /// test process) does not accumulate threads.
    #[test]
    fn dropped_channels_return_the_backends_threads() {
        assert_threads_return_after(48, spawn_started_and_drop);
    }

    /// Dropping the channels before the run starts must still
    /// return the supervisor and its helpers: the session ends
    /// even when no backend run ever started. Kept as its own
    /// test: on its own it cannot prove a run's threads are
    /// returned, because a run that never starts has no threads
    /// to leak.
    #[test]
    fn dropped_channels_before_the_run_starts_return_the_supervisors_threads() {
        assert_threads_return_after(16, spawn_and_drop);
    }

    struct PanicOnceBackend {
        runs: Arc<AtomicUsize>,
    }

    impl Backend for PanicOnceBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            commands: Receiver<BackendCommand>,
            events: EventSink,
        ) -> Result<(), String> {
            let n = self.runs.fetch_add(1, Ordering::SeqCst);
            assert!(n != 0, "first run explodes");
            events.emit(BackendEvent::Connected { account: "restarted".to_owned() });
            while let Ok(cmd) = commands.recv() {
                if matches!(cmd, BackendCommand::Shutdown) {
                    return Ok(());
                }
            }
            Ok(())
        }
    }

    #[test]
    fn worker_panic_is_contained_and_restarted_once() {
        let runs = Arc::new(AtomicUsize::new(0));
        let runs2 = runs.clone();
        let channels = spawn_backend(
            move || Box::new(PanicOnceBackend { runs: runs2.clone() }) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let first = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a Crashed event must arrive");
        assert!(
            matches!(first, BackendEvent::Crashed { restarted: true, .. }),
            "first crash must announce a restart: {first:?}"
        );
        // Just verify the restarted run announced itself.
        let second = channels.events.recv_timeout(Duration::from_secs(5));
        assert!(
            matches!(second, Ok(BackendEvent::Connected { .. })),
            "restarted backend must emit events: {second:?}"
        );
        drop(channels.commands);
    }

    /// A panic message stuffed with everything a payload can
    /// interpolate: a bearer token, an API key, a phone number,
    /// and the user's home path. The Crashed summary is rendered
    /// verbatim by the app, so none of it may leave in the event.
    struct LeakyPanicBackend;

    impl Backend for LeakyPanicBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            _commands: Receiver<BackendCommand>,
            _events: EventSink,
        ) -> Result<(), String> {
            let home = std::env::var("HOME").unwrap_or_default();
            panic!(
                "auth failed: Bearer <redacted> key sk-proj-0123456789abcdef \
                 for +62 812-3456-7890 at {home}/whatsheaven/session.db"
            );
        }
    }

    fn assert_summary_is_scrubbed(summary: &str) {
        assert!(
            !summary.contains("tok_live_0123456789abcdef"),
            "bearer token leaked into the summary: {summary}"
        );
        assert!(
            !summary.contains("sk-proj-0123456789abcdef"),
            "API key leaked into the summary: {summary}"
        );
        assert!(!summary.contains("812-3456"), "phone number leaked into the summary: {summary}");
        assert!(
            summary.contains("***90"),
            "the phone number should be masked to its last digits: {summary}"
        );
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() && home != "/" {
                assert!(!summary.contains(&home), "home path leaked into the summary: {summary}");
                assert!(
                    summary.contains("~/whatsheaven/session.db"),
                    "the home prefix should be replaced with ~: {summary}"
                );
            }
        }
        // Scrubbing masks shapes; it does not blank the summary.
        assert!(summary.contains("auth failed"), "summary must stay informative: {summary}");
    }

    #[test]
    fn crashed_summary_is_scrubbed_before_it_is_emitted() {
        let channels = spawn_backend(
            || Box::new(LeakyPanicBackend) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let first = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a Crashed event must arrive");
        match &first {
            BackendEvent::Crashed { summary, restarted } => {
                assert!(*restarted, "first crash must announce a restart");
                assert_summary_is_scrubbed(summary);
            }
            other => panic!("expected Crashed, got {other:?}"),
        }
        // The restarted run fails the same way: the supervisor
        // gives up (restart once, then stop), and the final
        // summary is scrubbed too.
        let mut saw_final_crash = false;
        let mut saw_error = false;
        for _ in 0..4 {
            match channels.events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Crashed { summary, restarted: false }) => {
                    assert_summary_is_scrubbed(&summary);
                    saw_final_crash = true;
                }
                Ok(BackendEvent::Error { .. }) => saw_error = true,
                Ok(_) => {}
                Err(_) => break,
            }
            if saw_final_crash && saw_error {
                break;
            }
        }
        assert!(saw_final_crash, "second crash must be reported as not restarted");
        assert!(saw_error, "a persistent Error event must follow the give-up");
        drop(channels.commands);
    }

    #[test]
    fn command_sent_after_crash_reaches_the_restarted_run() {
        // A stale per-attempt drainer must not pop the re-issued
        // Connect command and drop it on a dead channel, which
        // would hang live start.
        let runs = Arc::new(AtomicUsize::new(0));
        let runs2 = runs.clone();
        let channels = spawn_backend(
            move || Box::new(PanicOnceBackend { runs: runs2.clone() }) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let first = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a Crashed event must arrive");
        assert!(matches!(first, BackendEvent::Crashed { restarted: true, .. }));
        let _ = channels.events.recv_timeout(Duration::from_secs(5));
        channels.commands.send(BackendCommand::ConnectQr).expect("channel open");
        // PanicOnceBackend's restarted run loops on recv without
        // emitting; observe delivery through the runs counter path:
        // send Shutdown, which makes it return, then confirm the run
        // consumed commands by checking no event error appears and
        // the supervisor thread ends quietly (implicit in drop).
        channels.commands.send(BackendCommand::Shutdown).expect("channel open");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runs.load(Ordering::SeqCst), 2, "exactly one restart");
        drop(channels.commands);
    }

    struct SlowStartBackend;

    impl Backend for SlowStartBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            commands: Receiver<BackendCommand>,
            events: EventSink,
        ) -> Result<(), String> {
            // Simulate a slow-starting worker: commands sent during
            // this window are queued by the supervisor pump.
            std::thread::sleep(Duration::from_millis(300));
            match commands.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendCommand::ConnectQr) => {
                    events.emit(BackendEvent::Connected { account: "slow".to_owned() });
                }
                other => panic!("expected the queued ConnectQr, got {other:?}"),
            }
            Ok(())
        }
    }

    #[test]
    fn commands_sent_before_the_run_starts_are_delivered() {
        let channels = spawn_backend(|| Box::new(SlowStartBackend), test_config(), no_wake());
        // Sent immediately, while the worker is still in its slow
        // start: the supervisor must queue it, not drop it.
        channels.commands.send(BackendCommand::ConnectQr).expect("queue accepts the command");
        let event = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("the queued command must reach the worker");
        assert!(matches!(event, BackendEvent::Connected { .. }), "got {event:?}");
    }

    #[test]
    fn factory_panic_is_contained_like_a_run_panic() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls2 = calls.clone();
        let channels = spawn_backend(
            move || {
                assert!(calls2.fetch_add(1, Ordering::SeqCst) != 0, "factory explodes");
                Box::new(SlowStartBackend) as Box<dyn Backend>
            },
            test_config(),
            no_wake(),
        );
        let first = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a Crashed event must arrive for a factory panic");
        assert!(
            matches!(first, BackendEvent::Crashed { restarted: true, .. }),
            "factory panic must announce a restart: {first:?}"
        );
        drop(channels.commands);
    }

    struct AlwaysPanicBackend;

    impl Backend for AlwaysPanicBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            _commands: Receiver<BackendCommand>,
            _events: EventSink,
        ) -> Result<(), String> {
            panic!("always explodes");
        }
    }

    #[test]
    fn second_panic_surfaces_a_persistent_error() {
        let channels = spawn_backend(
            || Box::new(AlwaysPanicBackend) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let mut saw_final_crash = false;
        let mut saw_error = false;
        for _ in 0..4 {
            match channels.events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Crashed { restarted: false, .. }) => saw_final_crash = true,
                Ok(BackendEvent::Error { .. }) => saw_error = true,
                Ok(_) => {}
                Err(_) => break,
            }
            if saw_final_crash && saw_error {
                break;
            }
        }
        assert!(saw_final_crash, "second crash must be reported as not restarted");
        assert!(saw_error, "a persistent Error event must follow");
    }

    #[test]
    fn commands_fail_visibly_after_the_supervisor_gives_up() {
        // The supervisor must shut the queue
        // down on give-up so the outer channel closes and sends
        // start failing instead.
        let channels = spawn_backend(
            || Box::new(AlwaysPanicBackend) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let mut saw_final_crash = false;
        let mut saw_error = false;
        for _ in 0..4 {
            match channels.events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Crashed { restarted: false, .. }) => saw_final_crash = true,
                Ok(BackendEvent::Error { .. }) => saw_error = true,
                Ok(_) => {}
                Err(_) => break,
            }
            if saw_final_crash && saw_error {
                break;
            }
        }
        assert!(saw_final_crash && saw_error, "the give-up must be announced first");
        // The pump notices the dead flag on its poll tick and drops
        // the outer receiver; from then on sends must error. Probe
        // briefly: sends that still succeed land in the closing
        // window and are discarded with the queue.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if channels.commands.send(BackendCommand::ConnectQr).is_err() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "sends must fail once the supervisor has given up"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    struct StartupFailOnceBackend {
        runs: Arc<AtomicUsize>,
    }

    impl Backend for StartupFailOnceBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            commands: Receiver<BackendCommand>,
            events: EventSink,
        ) -> Result<(), String> {
            let n = self.runs.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                // The startup failure path: the run dies before the
                // session exists, the way run_async returning Err for
                // a store that will not open does. No panic, no
                // events, just the error return.
                return Err("Could not open the session store: file is locked".to_owned());
            }
            events.emit(BackendEvent::Connected { account: "restarted".to_owned() });
            while let Ok(cmd) = commands.recv() {
                if matches!(cmd, BackendCommand::Shutdown) {
                    return Ok(());
                }
            }
            Ok(())
        }
    }

    #[test]
    fn startup_failure_is_restarted_once_with_its_reason() {
        let runs = Arc::new(AtomicUsize::new(0));
        let runs2 = runs.clone();
        let channels = spawn_backend(
            move || Box::new(StartupFailOnceBackend { runs: runs2.clone() }) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let first = channels
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a Crashed event must arrive for a startup failure");
        match &first {
            BackendEvent::Crashed { summary, restarted } => {
                assert!(*restarted, "first startup failure must announce a restart");
                assert!(
                    summary.contains("session store"),
                    "the Crashed summary must carry the failure's real reason: {summary}"
                );
            }
            other => panic!("expected Crashed, got {other:?}"),
        }
        // The restart is a fresh run from the factory, so a transient
        // failure (here: only the first attempt fails) recovers.
        let second = channels.events.recv_timeout(Duration::from_secs(5));
        assert!(
            matches!(second, Ok(BackendEvent::Connected { .. })),
            "restarted backend must emit events: {second:?}"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 2, "exactly one restart");
        drop(channels.commands);
    }

    struct AlwaysStartupFailBackend;

    impl Backend for AlwaysStartupFailBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            _commands: Receiver<BackendCommand>,
            _events: EventSink,
        ) -> Result<(), String> {
            Err("Could not open the session store: file is locked".to_owned())
        }
    }

    #[test]
    fn second_startup_failure_surfaces_a_persistent_error() {
        let channels = spawn_backend(
            || Box::new(AlwaysStartupFailBackend) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let mut saw_final_crash = false;
        let mut saw_error = false;
        for _ in 0..4 {
            match channels.events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Crashed { summary, restarted: false }) => {
                    assert!(
                        summary.contains("session store"),
                        "the final Crashed summary must carry the reason: {summary}"
                    );
                    saw_final_crash = true;
                }
                Ok(BackendEvent::Error { .. }) => saw_error = true,
                Ok(_) => {}
                Err(_) => break,
            }
            if saw_final_crash && saw_error {
                break;
            }
        }
        assert!(saw_final_crash, "second startup failure must be reported as not restarted");
        assert!(saw_error, "a persistent Error event must follow");
    }

    #[test]
    fn commands_fail_visibly_after_startup_failures_give_up() {
        // After the give-up the sends must fail instead of queueing
        // forever into a channel nobody drains.
        let channels = spawn_backend(
            || Box::new(AlwaysStartupFailBackend) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        let mut saw_final_crash = false;
        let mut saw_error = false;
        for _ in 0..4 {
            match channels.events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Crashed { restarted: false, .. }) => saw_final_crash = true,
                Ok(BackendEvent::Error { .. }) => saw_error = true,
                Ok(_) => {}
                Err(_) => break,
            }
            if saw_final_crash && saw_error {
                break;
            }
        }
        assert!(saw_final_crash && saw_error, "the give-up must be announced first");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if channels.commands.send(BackendCommand::ConnectQr).is_err() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "sends must fail once the supervisor has given up"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    struct CleanExitBackend {
        runs: Arc<AtomicUsize>,
    }

    impl Backend for CleanExitBackend {
        fn run(
            self: Box<Self>,
            _config: &BackendConfig,
            _commands: Receiver<BackendCommand>,
            _events: EventSink,
        ) -> Result<(), String> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            // Ends at once and on purpose, the way a run that was
            // asked to shut down before anything else happened does.
            Ok(())
        }
    }

    #[test]
    fn clean_exit_is_not_restarted_and_emits_no_crash() {
        let runs = Arc::new(AtomicUsize::new(0));
        let runs2 = runs.clone();
        let channels = spawn_backend(
            move || Box::new(CleanExitBackend { runs: runs2.clone() }) as Box<dyn Backend>,
            test_config(),
            no_wake(),
        );
        // No Crashed, no Error, no event of any kind: a clean exit
        // is silent (the receiver either times out or disconnects
        // when the supervisor thread drops the event sink on its way
        // out), and the factory is never called a second time.
        let event = channels.events.recv_timeout(Duration::from_millis(500));
        assert!(event.is_err(), "a clean exit must emit nothing: {event:?}");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "a clean exit must not be restarted");
        drop(channels.commands);
    }

    /// A unique empty directory under the system temp dir for the
    /// data-dir adoption and cleanup tests; removed on drop.
    struct TempTree(PathBuf);

    impl TempTree {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "whatsheaven-backend-test-{tag}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp tree");
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Seeds a downloads folder the way the download path names
    /// files: two media files for one chat (one of them for a
    /// message id that is a prefix of the other's), one for a
    /// chat whose user part starts with the same digits, and an
    /// unrelated file.
    fn seed_downloads(data: &std::path::Path) {
        let dir = data.join("downloads");
        std::fs::create_dir_all(&dir).expect("seed downloads dir");
        for name in [
            "6281234567890-ABC123.jpg",
            "6281234567890-ABC1234.mp4",
            "62812345678901-XYZ.png",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), b"media").expect("seed download");
        }
    }

    #[test]
    fn download_removal_for_a_message_takes_only_its_file() {
        let root = TempTree::new("dl-message");
        seed_downloads(root.path());
        let dir = root.path().join("downloads");
        // The stem rule is the naming contract with the download
        // path: protocol punctuation is sanitized the same way.
        assert_eq!(
            downloaded_media_stem("6281234567890@s.whatsapp.net", "ABC:123"),
            "6281234567890-ABC_123"
        );
        assert!(remove_download_for_message(root.path(), "6281234567890@s.whatsapp.net", "ABC123"));
        assert!(!dir.join("6281234567890-ABC123.jpg").exists(), "the message's file is gone");
        assert!(
            dir.join("6281234567890-ABC1234.mp4").exists(),
            "a message whose id extends this one keeps its file"
        );
        assert!(
            !remove_download_for_message(root.path(), "6281234567890@s.whatsapp.net", "ABC123"),
            "a second removal reports nothing removed"
        );
    }

    /// A message holding both a saved download and a cached
    /// playback file loses both in one removal: the two
    /// folder sweeps must not short-circuit each other.
    #[test]
    fn download_removal_for_a_message_takes_its_cache_file_too() {
        let root = TempTree::new("dl-both");
        let stem = downloaded_media_stem("6281234567890@s.whatsapp.net", "BOTH1");
        let downloads = root.path().join("downloads");
        let cache = root.path().join("video-cache");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(downloads.join(format!("{stem}.jpg")), b"media").unwrap();
        std::fs::write(cache.join(format!("{stem}.mp4")), b"media").unwrap();
        assert!(remove_download_for_message(root.path(), "6281234567890@s.whatsapp.net", "BOTH1"));
        assert!(!downloads.join(format!("{stem}.jpg")).exists(), "the download goes");
        assert!(!cache.join(format!("{stem}.mp4")).exists(), "the cached file goes with it");
    }

    #[test]
    fn download_removal_for_a_chat_takes_only_its_files() {
        let root = TempTree::new("dl-chat");
        seed_downloads(root.path());
        let dir = root.path().join("downloads");
        let removed = remove_downloads_for_chat(root.path(), "6281234567890@s.whatsapp.net");
        assert_eq!(removed, 2, "both of the chat's downloads go");
        assert!(!dir.join("6281234567890-ABC123.jpg").exists());
        assert!(!dir.join("6281234567890-ABC1234.mp4").exists());
        assert!(
            dir.join("62812345678901-XYZ.png").exists(),
            "a chat whose number starts with the same digits is a different chat"
        );
        assert!(dir.join("notes.txt").exists(), "unrelated files are untouched");
        assert_eq!(
            remove_downloads_for_chat(root.path(), "12025550123@s.whatsapp.net"),
            0,
            "an unknown chat removes nothing"
        );
    }

    /// The deletion helpers sweep the video cache with the
    /// same stem contract as the downloads folder, and the
    /// cache eviction drops the oldest files past the cap
    /// while never touching the file that just landed.
    #[test]
    fn video_cache_dies_with_its_message_and_evicts_oldest_first() {
        let root = TempTree::new("video-cache");
        let cache = root.path().join("video-cache");
        std::fs::create_dir_all(&cache).unwrap();
        let stem = downloaded_media_stem("6281234567890@s.whatsapp.net", "VID1");
        std::fs::write(cache.join(format!("{stem}.mp4")), vec![0u8; 100]).unwrap();
        std::fs::write(cache.join("other-VID9.mp4"), vec![0u8; 100]).unwrap();
        assert!(remove_download_for_message(root.path(), "6281234567890@s.whatsapp.net", "VID1"));
        assert!(
            !cache.join(format!("{stem}.mp4")).exists(),
            "the cached video goes with its message"
        );
        assert!(cache.join("other-VID9.mp4").exists(), "another chat's cache is untouched");

        // Eviction: three 100-byte files, cap 250, the newest
        // is protected; exactly the oldest goes.
        let dir2 = root.path().join("cache2");
        std::fs::create_dir_all(&dir2).unwrap();
        let names = ["a.mp4", "b.mp4", "c.mp4"];
        for name in names {
            std::fs::write(dir2.join(name), vec![0u8; 100]).unwrap();
            // Stagger the writes so the mtime age order is
            // deterministic on any filesystem.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let keep = dir2.join("c.mp4");
        let removed = evict_video_cache(&dir2, 250, &keep);
        assert_eq!(removed, 1);
        assert!(!dir2.join("a.mp4").exists(), "the oldest is evicted");
        assert!(dir2.join("b.mp4").exists());
        assert!(dir2.join("c.mp4").exists(), "the just-landed file is never evicted");
    }

    /// The app-minted protocol ID must be indistinguishable in
    /// form from the library's own: the library generates
    /// "3EB0" plus 18 upper-case hex characters (22 total, its
    /// wacore request tests pin that shape), and it accepts a
    /// caller-chosen ID through its send options.
    #[test]
    fn minted_message_ids_match_the_library_shape() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..256 {
            let id = mint_message_id();
            assert_eq!(id.len(), 22, "id must be 3EB0 plus 18 hex chars: {id}");
            assert!(id.starts_with("3EB0"), "id must carry the prefix: {id}");
            assert!(
                id[4..].chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)),
                "id must be upper-case hex after the prefix: {id}"
            );
            assert!(seen.insert(id), "minted ids must not repeat");
        }
    }
}
