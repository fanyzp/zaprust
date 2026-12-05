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
        Err(format!(
            "WhatsApp refused to resync some account data ({}), so it may still be out of date. \
             Asking again will not change that answer.",
            names(&report.fatal)
        ))
    } else {
        let mut left: Vec<&str> = report.retryable.iter().map(|n| n.as_str()).collect();
        left.extend(report.skipped.iter().map(|n| n.as_str()));
        Err(format!(
            "Some account data could not be resynced ({}). Check the connection and try again.",
            left.join(", ")
        ))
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
/// stopped comes back as an error). `running` is the caller's
/// overlap guard, already claimed; it is released when the run
/// ends, whatever the outcome.
async fn run_app_state_resync(
    client: std::sync::Arc<whatsapp_rust::Client>,
    events: crate::EventSink,
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let result = client
        .resync_app_state(APP_STATE_COLLECTIONS, whatsapp_rust::AppStateResyncMode::Snapshot)
        .await;
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    match result {
        Ok(report) => match app_state_resync_outcome(&report) {
            Ok(()) => events.emit(BackendEvent::AppStateResynced),
            Err(message) => events.emit(BackendEvent::AppStateResyncFailed { message }),
        },
        Err(e) => events.emit(BackendEvent::AppStateResyncFailed {
            message: format!("Resyncing account data failed: {}", app_state_error_words(&e)),
        }),
    }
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
        tokio::spawn(async move {
            run_app_state_resync(client, events, running).await;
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
    ) -> whatsapp_rust::AppStateResyncReport {
        let mut report = whatsapp_rust::AppStateResyncReport::default();
        report.synced = synced.to_vec();
        report.fatal = fatal.to_vec();
        report.retryable = retryable.to_vec();
        report
    }

    /// A resync outcome is a success only when every
    /// collection synced: the report's own `all_synced` is the
    /// verdict, not the absence of an error.
    #[test]
    fn resync_outcome_is_ok_only_when_every_collection_synced() {
        assert!(app_state_resync_outcome(&resync_report(&APP_STATE_COLLECTIONS, &[], &[])).is_ok());
        assert!(app_state_resync_outcome(&resync_report(
            &[whatsapp_rust::WAPatchName::Regular],
            &[],
            &[whatsapp_rust::WAPatchName::RegularLow],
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
        let report = resync_report(&[], &[], &[whatsapp_rust::WAPatchName::RegularHigh]);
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
}
