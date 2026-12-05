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

/// How the replay-delivery barrier polls the session's
/// event-callback count: a quiet window of five polls at
/// 100 ms means the library's mailbox has drained (its
/// worker picks up a queued event at once, so a still
/// count cannot hide one), and ten seconds bounds a run
/// whose callback is stuck behind a stalled app.
const REPLAY_DELIVERY_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const REPLAY_DELIVERY_QUIET_POLLS: u32 = 5;
const REPLAY_DELIVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Waits until every event the library dispatched has been
/// through the session's event callback: `translated` is
/// the count the callback bumps when it returns, and the
/// wait ends once that count has not moved for
/// `quiet_polls` polls. A drop the client's counter
/// records past `dropped_before` fails at once, and a
/// count that never stills fails on the timeout: both are
/// a repair that must not read as a success.
async fn await_replay_delivery(
    translated: &std::sync::atomic::AtomicU64,
    dropped_before: u64,
    dropped_now: &(dyn Fn() -> u64 + Send + Sync),
    quiet_polls: u32,
    poll: std::time::Duration,
    timeout: std::time::Duration,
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
        if now == last {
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
/// stopped comes back as an error). A success is reported
/// only after the replay-delivery barrier below: the library
/// returns once replay mutations are dispatched to its event
/// bus, not once the handlers ran, and a full bus mailbox
/// drops events, so the run waits for the session's event
/// callback to go quiet and checks the client's
/// dropped-event count, reporting failure instead of success
/// when replay delivery was lost or cannot be confirmed.
/// `running` is the caller's
/// overlap guard, already claimed; it is released when the run
/// ends, whatever the outcome.
async fn run_app_state_resync(
    client: std::sync::Arc<whatsapp_rust::Client>,
    events: crate::EventSink,
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    translated: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let dropped_before = client.stats().events_dropped;
    let result = client
        .resync_app_state(APP_STATE_COLLECTIONS, whatsapp_rust::AppStateResyncMode::Snapshot)
        .await;
    let event = match result {
        Ok(report) => match app_state_resync_outcome(&report) {
            Ok(()) => match await_replay_delivery(
                &translated,
                dropped_before,
                &|| client.stats().events_dropped,
                REPLAY_DELIVERY_QUIET_POLLS,
                REPLAY_DELIVERY_POLL,
                REPLAY_DELIVERY_TIMEOUT,
            )
            .await
            {
                Ok(()) => BackendEvent::AppStateResynced,
                Err("lost") => BackendEvent::AppStateResyncFailed {
                    message: "Some replayed updates were lost while they were being delivered, so the repair is incomplete. Check the connection and try again.".to_owned(),
                },
                Err(_) => BackendEvent::AppStateResyncFailed {
                    message: "The replayed updates could not be confirmed as delivered, so the repair may be incomplete. Check the connection and try again.".to_owned(),
                },
            },
            Err(message) => BackendEvent::AppStateResyncFailed { message },
        },
        Err(e) => BackendEvent::AppStateResyncFailed {
            message: format!("Resyncing account data failed: {}", app_state_error_words(&e)),
        },
    };
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    events.emit(event);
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
        tokio::spawn(async move {
            run_app_state_resync(client, events, running, translated).await;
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
            assert!(
                await_replay_delivery(
                    &translated,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                )
                .await
                .is_ok(),
                "a still count is a drained mailbox"
            );
        });
    }

    /// The barrier waits out a moving count and passes
    /// once it stills: replay events landing late still
    /// count as delivered before the success goes out.
    #[test]
    fn replay_delivery_barrier_waits_for_a_moving_count_to_still() {
        run_test(async {
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let moving = translated.clone();
            tokio::spawn(async move {
                for _ in 0..3 {
                    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                    moving.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            });
            assert!(
                await_replay_delivery(
                    &translated,
                    0,
                    &|| 0,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                )
                .await
                .is_ok(),
                "the barrier waits for late deliveries"
            );
            assert_eq!(translated.load(std::sync::atomic::Ordering::SeqCst), 3);
        });
    }

    /// A drop counted during the run fails the barrier:
    /// a lost replay event must never read as a repair.
    #[test]
    fn replay_delivery_barrier_fails_when_events_were_dropped() {
        run_test(async {
            let translated = std::sync::atomic::AtomicU64::new(0);
            assert_eq!(
                await_replay_delivery(
                    &translated,
                    0,
                    &|| 1,
                    3,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_secs(5),
                )
                .await,
                Err("lost"),
                "a drop is a failed repair, not a success"
            );
        });
    }

    /// A count that never stills times the barrier out
    /// instead of reporting success on an unconfirmed
    /// delivery.
    #[test]
    fn replay_delivery_barrier_times_out_on_a_count_that_never_stills() {
        run_test(async {
            let translated = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let moving = translated.clone();
            tokio::spawn(async move {
                loop {
                    moving.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
            });
            assert_eq!(
                await_replay_delivery(
                    &translated,
                    0,
                    &|| 0,
                    100,
                    std::time::Duration::from_millis(1),
                    std::time::Duration::from_millis(50),
                )
                .await,
                Err("unconfirmed"),
                "an unconfirmed delivery is a failure"
            );
        });
    }
}
