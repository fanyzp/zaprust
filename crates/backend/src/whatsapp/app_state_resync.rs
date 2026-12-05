//! The user-triggered app-state resync: the collections
//! it rebuilds, what a finished run means, and the run
//! itself (see [`crate::BackendCommand::ResyncAppState`]).

use super::util::app_state_error_words;
use crate::BackendEvent;

/// Every app-state collection the server holds for an
/// account, in the library's spellings: the critical block
/// pair (the blocklist), and the regular trio that carries
/// chat actions, favorites, labels, privacy and settings.
/// `WAPatchName::Unknown` is a parse fallback, not a
/// collection, and is never named.
pub(super) const APP_STATE_COLLECTIONS: [whatsapp_rust::WAPatchName; 5] = [
    whatsapp_rust::WAPatchName::CriticalBlock,
    whatsapp_rust::WAPatchName::CriticalUnblockLow,
    whatsapp_rust::WAPatchName::Regular,
    whatsapp_rust::WAPatchName::RegularHigh,
    whatsapp_rust::WAPatchName::RegularLow,
];

/// What a finished resync run means for the app, from the
/// library's per-collection report: the one success only when
/// every collection synced, otherwise the failure message that
/// names which collections were left unsynced and whether
/// asking again can help (a fatal refusal cannot be cleared by
/// a retry; a retryable one can).
pub(super) fn app_state_resync_outcome(
    report: &whatsapp_rust::AppStateResyncReport,
) -> Result<(), String> {
    if report.all_synced() {
        return Ok(());
    }
    let names = |v: &[whatsapp_rust::WAPatchName]| {
        v.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
    };
    if !report.fatal.is_empty() {
        let mut message = format!(
            "WhatsApp refused to resync some account data ({}), so it may still be out of date. \
             Asking again will not change that answer.",
            names(&report.fatal)
        );
        let mut left: Vec<&str> = report.retryable.iter().map(|n| n.as_str()).collect();
        left.extend(report.skipped.iter().map(|n| n.as_str()));
        if !left.is_empty() {
            message.push_str(&format!(
                " Some more account data could not be resynced ({}): check the connection and try again for those.",
                left.join(", ")
            ));
        }
        Err(message)
    } else {
        let mut left: Vec<&str> = report.retryable.iter().map(|n| n.as_str()).collect();
        left.extend(report.skipped.iter().map(|n| n.as_str()));
        Err(format!(
            "Some account data could not be resynced ({}). Check the connection and try again.",
            left.join(", ")
        ))
    }
}

/// One event callback in flight: created when the session's
/// event callback starts on an event, dropped when it returns,
/// so the delivery barrier can tell a callback still running
/// from a drained mailbox. The count is the barrier's
/// unfinished-dispatched signal: a still callback-return
/// count means nothing while one is above zero, because a
/// slow callback, and a callback blocked on the bounded app
/// event channel (`EventSink::emit` blocks while the channel
/// is full), has not returned and need not have registered
/// a library drop. The guard drops on every exit of the
/// callback, including a panic, so a dead callback cannot
/// hold the barrier past its timeout.
pub(super) struct EventsInFlight(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl EventsInFlight {
    pub(super) fn track(counter: &std::sync::Arc<std::sync::atomic::AtomicU64>) -> Self {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(counter.clone())
    }
}

impl Drop for EventsInFlight {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// How the replay-delivery barrier polls the session's
/// event-callback count: a quiet window of five polls at
/// 100 ms means the library's mailbox has drained, but a
/// still count alone proves nothing while a callback is
/// still running, so the barrier also requires the
/// in-flight count to read zero. Ten seconds bounds a run
/// whose callback never returns. `on_observe` reports
/// each polled count to the caller; production passes
/// `None`, tests drive a producer from it so the
/// increment sequence is coordinated with the barrier's
/// own observations instead of with wall-clock sleeps.
const REPLAY_DELIVERY_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const REPLAY_DELIVERY_QUIET_POLLS: u32 = 5;
const REPLAY_DELIVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Waits until every event the library dispatched has been
/// through the session's event callback: `translated` is
/// the count the callback bumps when it returns, and the
/// wait ends once that count has not moved for
/// `quiet_polls` polls with no callback in flight.
/// `in_flight` is the count the callback bumps when it
/// starts and drops when it returns, so a slow callback
/// and a callback blocked on the app event channel both
/// hold the wait instead of reading as a drained queue.
/// A drop the client's counter records past
/// `dropped_before` fails at once, and a count that never
/// stills, or a callback that never returns, fails on the
/// timeout: all three are a repair that must not read as
/// a success.
/// The eight inputs are the barrier's whole contract
/// (counter pair, drop check, wait triple, observation
/// hook); bundling them would hide what each call site
/// passes, so the lint is allowed here, as elsewhere
/// in the tree for functions with many real parameters.
#[allow(clippy::too_many_arguments)]
async fn await_replay_delivery(
    translated: &std::sync::atomic::AtomicU64,
    in_flight: &std::sync::atomic::AtomicU64,
    dropped_before: u64,
    dropped_now: &(dyn Fn() -> u64 + Send + Sync),
    quiet_polls: u32,
    poll: std::time::Duration,
    timeout: std::time::Duration,
    on_observe: Option<&(dyn Fn(u64) + Send + Sync)>,
) -> Result<(), &'static str> {
    use std::sync::atomic::Ordering::SeqCst;
    let start = std::time::Instant::now();
    let mut last = translated.load(SeqCst);
    let mut quiet = 0u32;
    loop {
        if dropped_now() > dropped_before {
            return Err("lost");
        }
        let now = translated.load(SeqCst);
        if let Some(observe) = on_observe {
            observe(now);
        }
        if in_flight.load(SeqCst) > 0 {
            // A callback is still running: the count cannot
            // be trusted as still, however long it has not
            // moved, so the quiet run restarts from here.
            last = now;
            quiet = 0;
        } else if now == last {
            quiet += 1;
        } else {
            last = now;
            quiet = 0;
        }
        if quiet >= quiet_polls {
            return Ok(());
        }
        if start.elapsed() >= timeout {
            return Err("unconfirmed");
        }
        tokio::time::sleep(poll).await;
    }
}

/// Runs one user-triggered app-state resync (the
/// `ResyncAppState` command) and reports it through the paired
/// resync events. Snapshot mode is the repair: it discards the
/// library's stored collections and rebuilds them from the
/// server's snapshot, replaying every record as a fresh
/// mutation, which is the only mode that can repair drift in
/// this app's own mirror (the incremental mode asks from the
/// library client's persisted version, so a mutation the client
/// applied but the app missed would never be replayed). The
/// call is never timed out: the library waits for a usable
/// connection rather than failing, and its docs warn against
/// dropping the future once a response is being applied, so
/// the run is left to reach its own verdict (a connection lost
/// mid-run comes back as retryable collections, a client that
/// stopped comes back as an error). The verdict is reported
/// only after the replay-delivery barrier below: the library
/// returns once replay mutations are dispatched to its event
/// bus, not once the handlers ran, and a full bus mailbox
/// drops events, so the run waits for the session's event
/// callback to go quiet with none in flight and checks the
/// client's dropped-event count, reporting failure instead
/// of success when replay delivery was lost or cannot be
/// confirmed. The wait runs on every outcome, not only on
/// success: a failed run still dispatched the replay for
/// the collections it did sync before it failed, and
/// releasing the guard before that replay drains would let
/// a replayed deletion translated after the release read
/// as live and be applied (see [`finish_resync_run`]).
/// `running` is the caller's
/// overlap guard, already claimed; it is released only after
/// that wait, whatever the outcome.
async fn run_app_state_resync(
    client: std::sync::Arc<whatsapp_rust::Client>,
    events: crate::EventSink,
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    translated: std::sync::Arc<std::sync::atomic::AtomicU64>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let dropped_before = client.stats().events_dropped;
    let result = client
        .resync_app_state(APP_STATE_COLLECTIONS, whatsapp_rust::AppStateResyncMode::Snapshot)
        .await;
    let event = match result {
        Ok(report) => match app_state_resync_outcome(&report) {
            Ok(()) => BackendEvent::AppStateResynced,
            Err(message) => BackendEvent::AppStateResyncFailed { message },
        },
        Err(e) => BackendEvent::AppStateResyncFailed {
            message: format!("Resyncing account data failed: {}", app_state_error_words(&e)),
        },
    };
    let event = finish_resync_run(
        event,
        &running,
        &translated,
        &in_flight,
        dropped_before,
        &|| client.stats().events_dropped,
        REPLAY_DELIVERY_QUIET_POLLS,
        REPLAY_DELIVERY_POLL,
        REPLAY_DELIVERY_TIMEOUT,
        None,
    )
    .await;
    events.emit(event);
}

/// Finishes one resync run: the replay the library already
/// dispatched must reach the session callback before the
/// overlap guard is released, on every outcome, not only on
/// success. A failed run still dispatched the replay for the
/// collections it did sync before it failed (the library
/// dispatches each applied collection before it reports the
/// failure), and those events sit in the library event bus
/// until the session callback reads them: releasing the guard
/// first would let a replayed deletion translated after the
/// release read as live and be applied, wiping the archive
/// the repair promises to keep. So the delivery barrier runs
/// here for a failure too, and only then is the guard
/// released; a failure verdict is unchanged by the wait, and
/// a success is reported only when the barrier confirms
/// delivery (a lost or unconfirmed delivery turns it into
/// the matching failure, as before). `on_observe` is the
/// barrier observation hook; production passes `None`,
/// tests drive a producer from it so the wait is ordered
/// against the guard release instead of against wall-clock
/// sleeps. The ten inputs are the finish contract
/// (verdict, guard, counter pair, drop check, wait triple,
/// observation hook); bundling them would hide what each
/// call site passes, so the lint is allowed here, as for
/// the barrier itself.
#[allow(clippy::too_many_arguments)]
async fn finish_resync_run(
    event: BackendEvent,
    running: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    translated: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    in_flight: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    dropped_before: u64,
    dropped_now: &(dyn Fn() -> u64 + Send + Sync),
    quiet_polls: u32,
    poll: std::time::Duration,
    timeout: std::time::Duration,
    on_observe: Option<&(dyn Fn(u64) + Send + Sync)>,
) -> BackendEvent {
    let event = match await_replay_delivery(
        translated,
        in_flight,
        dropped_before,
        dropped_now,
        quiet_polls,
        poll,
        timeout,
        on_observe,
    )
    .await
    {
        Ok(()) => event,
        Err("lost") if matches!(event, BackendEvent::AppStateResynced) => {
            BackendEvent::AppStateResyncFailed {
                message: "Some replayed updates were lost while they were being delivered, so the repair is incomplete. Check the connection and try again.".to_owned(),
            }
        }
        Err(_) if matches!(event, BackendEvent::AppStateResynced) => {
            BackendEvent::AppStateResyncFailed {
                message: "The replayed updates could not be confirmed as delivered, so the repair may be incomplete. Check the connection and try again.".to_owned(),
            }
        }
        Err(_) => event,
    };
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    event
}

/// Claims the overlap guard for one resync command and
/// spawns the run, or answers at once with the paired
/// failure event when a run is already in flight: the
/// claim happens here, in the serial dispatch loop, so
/// two commands can never both pass; the spawned task
/// releases the guard when the run ends.
pub(super) fn dispatch_resync(
    client: &std::sync::Arc<whatsapp_rust::Client>,
    events: &crate::EventSink,
    running: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    translated: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    in_flight: &std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    if running
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        events.emit(crate::BackendEvent::AppStateResyncFailed {
            message: "A resync of your account data is already running.".to_owned(),
        });
    } else {
        let client = client.clone();
        let events = events.clone();
        let running = running.clone();
        let translated = translated.clone();
        let in_flight = in_flight.clone();
        tokio::spawn(async move {
            run_app_state_resync(client, events, running, translated, in_flight).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resync_report(
        synced: &[whatsapp_rust::WAPatchName],
        fatal: &[whatsapp_rust::WAPatchName],
        retryable: &[whatsapp_rust::WAPatchName],
        skipped: &[whatsapp_rust::WAPatchName],
    ) -> whatsapp_rust::AppStateResyncReport {
        let mut report = whatsapp_rust::AppStateResyncReport::default();
        report.synced = synced.to_vec();
        report.fatal = fatal.to_vec();
        report.retryable = retryable.to_vec();
        report.skipped = skipped.to_vec();
        report
    }

    /// A resync outcome is a success only when every
    /// collection synced: the report's own `all_synced` is the
    /// verdict, not the absence of an error.
    #[test]
    fn resync_outcome_is_ok_only_when_every_collection_synced() {
        assert!(
            app_state_resync_outcome(&resync_report(&APP_STATE_COLLECTIONS, &[], &[], &[])).is_ok()
        );
        assert!(app_state_resync_outcome(&resync_report(
            &[whatsapp_rust::WAPatchName::Regular],
            &[],
            &[whatsapp_rust::WAPatchName::RegularLow],
            &[],
        ))
        .is_err());
    }

    /// A fatal refusal is reported as final: the message names
    /// the refused collection and says a retry will not change
    /// the answer, so the user is not sent into a retry loop.
    #[test]
    fn resync_outcome_names_a_fatal_refusal_as_final() {
        let report = resync_report(
            &[whatsapp_rust::WAPatchName::Regular],
            &[whatsapp_rust::WAPatchName::CriticalBlock],
            &[],
            &[],
        );
        let message = app_state_resync_outcome(&report).expect_err("a refusal is a failure");
        assert!(message.contains("critical_block"), "names the collection: {message}");
        assert!(message.contains("Asking again will not change"), "reads as final: {message}");
    }

    /// A retryable miss is reported as worth retrying: the
    /// message names the collection left unsynced and points at
    /// the connection and another attempt.
    #[test]
    fn resync_outcome_names_a_retryable_miss_as_retryable() {
        let report = resync_report(&[], &[], &[whatsapp_rust::WAPatchName::RegularHigh], &[]);
        let message = app_state_resync_outcome(&report).expect_err("a miss is a failure");
        assert!(message.contains("regular_high"), "names the collection: {message}");
        assert!(message.contains("try again"), "invites a retry: {message}");
    }

    /// The resync names every real collection exactly once and
    /// never the parse fallback: asking for `Unknown` would put
    /// a collection the server does not have on the wire.
    #[test]
    fn resync_collections_are_the_five_real_collections() {
        assert_eq!(APP_STATE_COLLECTIONS.len(), 5);
        assert!(!APP_STATE_COLLECTIONS.contains(&whatsapp_rust::WAPatchName::Unknown));
        let mut names: Vec<&str> = APP_STATE_COLLECTIONS.iter().map(|n| n.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 5, "no collection is asked for twice");
    }

    /// A mixed failure names both groups with distinct
    /// guidance: the fatal refusal stays final, and the
    /// retryable and skipped misses still invite a retry.
    #[test]
    fn resync_outcome_names_both_groups_of_a_mixed_failure() {
        let report = resync_report(
            &[whatsapp_rust::WAPatchName::Regular],
            &[whatsapp_rust::WAPatchName::CriticalBlock],
            &[whatsapp_rust::WAPatchName::RegularHigh],
            &[whatsapp_rust::WAPatchName::RegularLow],
        );
        let message = app_state_resync_outcome(&report).expect_err("a mixed failure is a failure");
        assert!(message.contains("critical_block"), "names the refusal: {message}");
        assert!(
            message.contains("Asking again will not change"),
            "the refusal reads as final: {message}"
        );
        assert!(message.contains("regular_high"), "names the retryable miss: {message}");
        assert!(message.contains("regular_low"), "names the skipped miss: {message}");
        assert!(message.contains("try again"), "the miss invites a retry: {message}");
    }

    fn run_test(future: impl std::future::Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime builds")
            .block_on(future);
    }

    /// The delivery barrier passes on a quiet callback
    /// count: nothing in flight, nothing dropped.
    #[test]
    fn replay_delivery_barrier_passes_when_the_callback_is_quiet() {
        run_test(async {
            let translated = std::sync::atomic::AtomicU64::new(7);
            let in_flight = std::sync::atomic::AtomicU64::new(0);
            assert!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                    None,
                )
                .await
                .is_ok(),
                "a still count is a drained mailbox"
            );
        });
    }

    /// The barrier waits out a moving count and passes
    /// once it stills: replay events landing late still
    /// count as delivered before the success goes out. The
    /// producer's increments are driven by the barrier's own
    /// observations: the hook bumps the count while it is
    /// below 3, synchronously inside the barrier's poll, so
    /// no wall-clock sleep orders the two tasks and the
    /// increment sequence is fixed: 0, 1, 2, then still at 3.
    #[test]
    fn replay_delivery_barrier_waits_for_a_moving_count_to_still() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::atomic::AtomicU64::new(0);
            let in_flight = std::sync::atomic::AtomicU64::new(0);
            let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = observed.clone();
            let observe = |now: u64| {
                seen.lock().expect("not poisoned").push(now);
                if now < 3 {
                    translated.fetch_add(1, SeqCst);
                }
            };
            assert!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                    Some(&observe),
                )
                .await
                .is_ok(),
                "the barrier waits for late deliveries"
            );
            assert_eq!(translated.load(SeqCst), 3);
            assert_eq!(
                *observed.lock().expect("not poisoned"),
                vec![0, 1, 2, 3, 3, 3, 3],
                "the barrier saw every move before it went quiet"
            );
        });
    }

    /// A drop counted during the run fails the barrier:
    /// a lost replay event must never read as a repair.
    #[test]
    fn replay_delivery_barrier_fails_when_events_were_dropped() {
        run_test(async {
            let translated = std::sync::atomic::AtomicU64::new(0);
            let in_flight = std::sync::atomic::AtomicU64::new(0);
            assert_eq!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 1,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                    None,
                )
                .await,
                Err("lost"),
                "a drop is a failed repair, not a success"
            );
        });
    }

    /// A count that never stills times the barrier out
    /// instead of reporting success on an unconfirmed
    /// delivery. The hook bumps the count on every
    /// observation, so it never stills by construction:
    /// no spawned producer whose scheduling the test
    /// would have to trust. Three quiet polls at 1 ms
    /// would pass in ~3 ms if the count ever stilled, so
    /// the timeout verdict proves it kept moving.
    #[test]
    fn replay_delivery_barrier_times_out_on_a_count_that_never_stills() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::atomic::AtomicU64::new(0);
            let in_flight = std::sync::atomic::AtomicU64::new(0);
            let observe = |_now: u64| {
                translated.fetch_add(1, SeqCst);
            };
            assert_eq!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_millis(50),
                    Some(&observe),
                )
                .await,
                Err("unconfirmed"),
                "an unconfirmed delivery is a failure"
            );
        });
    }

    /// The barrier waits for a callback still in flight
    /// even though the return count has not moved: a slow
    /// callback, and a callback blocked on the app event
    /// channel, must hold the wait instead of reading as
    /// a drained queue. The hook releases the callback on
    /// the fifth observation, synchronously inside the
    /// barrier's poll, so the release is ordered against
    /// the quiet count: a barrier that ignored the
    /// in-flight count would return after three
    /// observations, this one needs seven.
    #[test]
    fn replay_delivery_barrier_waits_for_a_callback_still_in_flight() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::atomic::AtomicU64::new(0);
            let in_flight = std::sync::atomic::AtomicU64::new(1);
            let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = observed.clone();
            let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = polls.clone();
            let observe = |now: u64| {
                seen.lock().expect("not poisoned").push(now);
                if count.fetch_add(1, SeqCst) + 1 == 5 {
                    in_flight.store(0, SeqCst);
                }
            };
            assert!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                    Some(&observe),
                )
                .await
                .is_ok(),
                "the barrier waits for the in-flight callback to return"
            );
            assert_eq!(
                *observed.lock().expect("not poisoned"),
                vec![0, 0, 0, 0, 0, 0, 0],
                "the barrier polled past the release before it went quiet"
            );
            assert_eq!(in_flight.load(SeqCst), 0);
        });
    }

    /// A callback that never returns times the barrier out
    /// instead of reporting success: a stalled replay is
    /// an unconfirmed delivery, not a completed refresh.
    #[test]
    fn replay_delivery_barrier_times_out_when_a_callback_stays_in_flight() {
        run_test(async {
            let translated = std::sync::atomic::AtomicU64::new(0);
            let in_flight = std::sync::atomic::AtomicU64::new(1);
            assert_eq!(
                await_replay_delivery(
                    &translated,
                    &in_flight,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_millis(50),
                    None,
                )
                .await,
                Err("unconfirmed"),
                "a callback that never returns is an unconfirmed delivery"
            );
        });
    }

    /// The failure path drains before the guard is released:
    /// a run that synced some collections and then failed
    /// still dispatched their replay, and a replayed deletion
    /// translated after the release would read as live. The
    /// producer increments are driven by the observations of
    /// the barrier itself (as in the moving-count barrier
    /// test), and the hook also records whether the guard was
    /// still set at each observation: every observation must
    /// see it set, and only the return releases it.
    #[test]
    fn resync_failure_keeps_the_guard_until_the_replay_drains() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let guard_seen = seen.clone();
            let moved = translated.clone();
            let guard = running.clone();
            let observe = |now: u64| {
                guard_seen.lock().expect("not poisoned").push((now, guard.load(SeqCst)));
                if now < 3 {
                    moved.fetch_add(1, SeqCst);
                }
            };
            let failure = BackendEvent::AppStateResyncFailed {
                message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
            };
            let event = finish_resync_run(
                failure,
                &running,
                &translated,
                &in_flight,
                0,
                &|| 0,
                3,
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(5),
                Some(&observe),
            )
            .await;
            assert_eq!(
                event,
                BackendEvent::AppStateResyncFailed {
                    message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
                },
                "a failed run keeps its own failure verdict"
            );
            let seen = seen.lock().expect("not poisoned");
            assert_eq!(
                seen.iter().map(|(now, _)| *now).collect::<Vec<_>>(),
                vec![0, 1, 2, 3, 3, 3, 3],
                "the finish waited for the moving replay to still"
            );
            assert!(
                seen.iter().all(|(_, set)| *set),
                "the guard stayed set at every observation: {seen:?}"
            );
            assert!(!running.load(SeqCst), "the finish releases the guard on return");
        });
    }

    /// A failed run keeps its own verdict when the replay is
    /// lost on the way out: the loss reported by the barrier
    /// does not overwrite a failure with a different failure,
    /// and the guard is still released.
    #[test]
    fn resync_failure_keeps_its_message_when_the_replay_is_lost() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let failure = BackendEvent::AppStateResyncFailed {
                message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
            };
            let event = finish_resync_run(
                failure,
                &running,
                &translated,
                &in_flight,
                0,
                &|| 1,
                3,
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(5),
                None,
            )
            .await;
            assert_eq!(
                event,
                BackendEvent::AppStateResyncFailed {
                    message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
                },
                "a lost delivery does not rewrite a failure verdict"
            );
            assert!(!running.load(SeqCst), "the finish releases the guard on return");
        });
    }

    /// A successful run is still reported as a success once
    /// the replay drains: moving the barrier into the shared
    /// finish must not change the success path.
    #[test]
    fn resync_success_is_reported_once_the_replay_drains() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(4));
            let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let event = finish_resync_run(
                BackendEvent::AppStateResynced,
                &running,
                &translated,
                &in_flight,
                0,
                &|| 0,
                3,
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(5),
                None,
            )
            .await;
            assert_eq!(event, BackendEvent::AppStateResynced, "a drained replay is a success");
            assert!(!running.load(SeqCst), "the finish releases the guard on return");
        });
    }

    /// A successful run still becomes a failure when the
    /// replay is lost: the lost-delivery mapping moved with
    /// the barrier into the shared finish.
    #[test]
    fn resync_success_becomes_a_failure_when_the_replay_is_lost() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let event = finish_resync_run(
                BackendEvent::AppStateResynced,
                &running,
                &translated,
                &in_flight,
                0,
                &|| 1,
                3,
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(5),
                None,
            )
            .await;
            assert_eq!(
                event,
                BackendEvent::AppStateResyncFailed {
                    message: "Some replayed updates were lost while they were being delivered, so the repair is incomplete. Check the connection and try again.".to_owned(),
                },
                "a lost delivery is a failed repair, not a success"
            );
            assert!(!running.load(SeqCst), "the finish releases the guard on return");
        });
    }

    /// A failed run waits for a callback still in flight,
    /// as a successful one does: a replay event whose
    /// callback is blocked on the app event channel holds
    /// the guard, so it cannot be translated after the
    /// release. The hook releases the callback on the fifth
    /// observation, as in the in-flight barrier test, so the
    /// finish needs seven observations, not three.
    #[test]
    fn resync_failure_waits_for_a_callback_still_in_flight() {
        run_test(async {
            use std::sync::atomic::Ordering::SeqCst;
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let guard_seen = seen.clone();
            let guard = running.clone();
            let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = polls.clone();
            let flight = in_flight.clone();
            let observe = |now: u64| {
                guard_seen.lock().expect("not poisoned").push((now, guard.load(SeqCst)));
                if count.fetch_add(1, SeqCst) + 1 == 5 {
                    flight.store(0, SeqCst);
                }
            };
            let failure = BackendEvent::AppStateResyncFailed {
                message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
            };
            let event = finish_resync_run(
                failure,
                &running,
                &translated,
                &in_flight,
                0,
                &|| 0,
                3,
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(5),
                Some(&observe),
            )
            .await;
            assert_eq!(
                event,
                BackendEvent::AppStateResyncFailed {
                    message: "Some account data could not be resynced (regular). Check the connection and try again.".to_owned(),
                },
                "a failed run keeps its own failure verdict"
            );
            let seen = seen.lock().expect("not poisoned");
            assert_eq!(
                seen.iter().map(|(now, _)| *now).collect::<Vec<_>>(),
                vec![0, 0, 0, 0, 0, 0, 0],
                "the finish polled past the release before it went quiet"
            );
            assert!(
                seen.iter().all(|(_, set)| *set),
                "the guard stayed set at every observation: {seen:?}"
            );
            assert!(!running.load(SeqCst), "the finish releases the guard on return");
        });
    }
}
