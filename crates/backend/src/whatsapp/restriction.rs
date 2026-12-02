//! Account reachout restrictions, read through the library's
//! Mex facade (`Client::mex`).
//!
//! WhatsApp limits restricted accounts with two instruments:
//! the reachout timelock (an account-wide outreach lock with an
//! enforcement end) and the new-chat message cap (a per-cycle
//! quota on starting new one-on-one chats). A send the server
//! refuses for one of these does not surface as a send error in
//! the library: the stanza is nacked with code 463
//! (MissingTcToken, which the library's own ack logging notes
//! "may indicate a reachout timelock on the account") and the
//! send call still resolves Ok. The only honest signal is the
//! `Event::ServerAck` carrying that code, so the session watches
//! for it and reads the restriction state back here; nothing is
//! ever inferred from a generic send failure's error text.

use whatsapp_rust::wacore::types::events::Event;
use whatsapp_rust::{CappingStatus, NewChatMessageCapping, ReachoutTimelock};

use crate::{AccountRestriction, AccountRestrictionKind};

/// The server nack code for a stanza refused over a missing
/// trusted-contact token: the restriction-shaped send failure.
/// Other nack codes (479 and friends) are stanza problems, not
/// account restrictions, and never trigger a restriction check.
pub(super) const RESTRICTION_NACK_CODE: &str = "463";

/// Whether a library event is a restriction-shaped send
/// failure: a server nack of an outgoing message stanza with
/// [`RESTRICTION_NACK_CODE`]. A nack without a stanza class is
/// accepted (the class is server-optional on the wire); a nack
/// for any other stanza class (receipt, notification, call) is
/// not a message send being refused.
pub(super) fn is_restriction_nack(event: &Event) -> bool {
    let Event::ServerAck(ack) = event else {
        return false;
    };
    ack.error.as_deref() == Some(RESTRICTION_NACK_CODE)
        && matches!(ack.class.as_deref(), Some("message") | None)
}

/// The restriction a reachout timelock state confirms, if any:
/// only an explicitly active timelock is a restriction. The
/// enforcement end arrives as unix seconds in a string; an
/// unparseable value reports no expiry rather than a wrong one.
pub(super) fn restriction_from_timelock(timelock: &ReachoutTimelock) -> Option<AccountRestriction> {
    if timelock.is_active != Some(true) {
        return None;
    }
    Some(AccountRestriction {
        kind: AccountRestrictionKind::ReachoutTimelock,
        ends_at: timelock
            .time_enforcement_ends
            .as_deref()
            .and_then(|raw| raw.trim().parse::<i64>().ok()),
    })
}

/// The restriction a new-chat capping state confirms, if any:
/// only the `CAPPED` status is a restriction (warnings are the
/// account approaching the cap, not hitting it). The cycle end
/// is when the cap lifts.
pub(super) fn restriction_from_capping(
    capping: &NewChatMessageCapping,
) -> Option<AccountRestriction> {
    if capping.capping_status != Some(CappingStatus::Capped) {
        return None;
    }
    Some(AccountRestriction {
        kind: AccountRestrictionKind::NewChatCap,
        ends_at: capping.cycle_end_timestamp,
    })
}

/// Reads the account's current restriction state: the timelock
/// first (it is the account-wide instrument and the one the 463
/// nack points at), then the new-chat cap. A failed read reports
/// nothing: the caller stays silent rather than presenting a
/// restriction the server did not confirm.
pub(super) async fn fetch_account_restriction(
    client: &whatsapp_rust::Client,
) -> Option<AccountRestriction> {
    match client.mex().fetch_reachout_timelock().await {
        Ok(timelock) => {
            if let Some(restriction) = restriction_from_timelock(&timelock) {
                return Some(restriction);
            }
        }
        Err(e) => {
            tracing::warn!("reachout timelock check failed: {e}");
            return None;
        }
    }
    match client.mex().fetch_new_chat_message_capping_info().await {
        Ok(capping) => restriction_from_capping(&capping),
        Err(e) => {
            tracing::warn!("new chat capping check failed: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::wacore::types::events::ServerAck;

    fn timelock(is_active: Option<bool>, ends: Option<&str>) -> ReachoutTimelock {
        let mut timelock = ReachoutTimelock::default();
        timelock.is_active = is_active;
        timelock.time_enforcement_ends = ends.map(ToOwned::to_owned);
        timelock.enforcement_type = Some("DEFAULT".to_owned());
        timelock
    }

    #[test]
    fn active_timelock_reports_the_restriction_with_its_expiry() {
        let restriction = restriction_from_timelock(&timelock(Some(true), Some("1770000000")))
            .expect("an active timelock is a restriction");
        assert_eq!(restriction.kind, AccountRestrictionKind::ReachoutTimelock);
        assert_eq!(restriction.ends_at, Some(1_770_000_000));
    }

    #[test]
    fn inactive_or_unknown_timelock_reports_no_restriction() {
        assert_eq!(restriction_from_timelock(&timelock(Some(false), Some("1770000000"))), None);
        assert_eq!(restriction_from_timelock(&timelock(None, None)), None);
    }

    #[test]
    fn active_timelock_with_an_unparseable_end_reports_no_expiry() {
        let restriction = restriction_from_timelock(&timelock(Some(true), Some("soon")))
            .expect("an active timelock is a restriction");
        assert_eq!(restriction.ends_at, None);
    }

    fn capping(status: Option<CappingStatus>, cycle_end: Option<i64>) -> NewChatMessageCapping {
        let mut capping = NewChatMessageCapping::default();
        capping.capping_status = status;
        capping.cycle_end_timestamp = cycle_end;
        capping
    }

    #[test]
    fn capped_new_chat_quota_reports_the_restriction_with_the_cycle_end() {
        let restriction =
            restriction_from_capping(&capping(Some(CappingStatus::Capped), Some(1_772_592_000)))
                .expect("a capped account is restricted");
        assert_eq!(restriction.kind, AccountRestrictionKind::NewChatCap);
        assert_eq!(restriction.ends_at, Some(1_772_592_000));
    }

    #[test]
    fn uncapped_or_warning_capping_reports_no_restriction() {
        assert_eq!(restriction_from_capping(&capping(Some(CappingStatus::None), None)), None);
        assert_eq!(
            restriction_from_capping(&capping(Some(CappingStatus::FirstWarning), None)),
            None
        );
        assert_eq!(
            restriction_from_capping(&capping(Some(CappingStatus::SecondWarning), None)),
            None
        );
        assert_eq!(restriction_from_capping(&capping(None, None)), None);
    }

    fn ack(error: Option<&str>, class: Option<&str>) -> Event {
        Event::ServerAck(
            ServerAck::builder()
                .id("3EB0TEST".to_owned())
                .maybe_class(class.map(ToOwned::to_owned))
                .maybe_error(error.map(ToOwned::to_owned))
                .build(),
        )
    }

    #[test]
    fn a_463_message_nack_is_restriction_shaped() {
        assert!(is_restriction_nack(&ack(Some("463"), Some("message"))));
        assert!(is_restriction_nack(&ack(Some("463"), None)));
    }

    #[test]
    fn other_nacks_and_plain_acks_are_not_restriction_shaped() {
        assert!(!is_restriction_nack(&ack(Some("479"), Some("message"))));
        assert!(!is_restriction_nack(&ack(Some("463"), Some("call"))));
        assert!(!is_restriction_nack(&ack(None, Some("message"))));
    }
}

/// Runs one account restriction check (see the module docs)
/// as the slot's newest job and reports a confirmed restriction
/// to the app. An unrestricted account and a failed check both
/// stay silent: only the server's own confirmed state is ever
/// presented as a restriction.
pub(super) fn spawn_restriction_check(
    slot: &super::util::LatestTask,
    client: std::sync::Arc<whatsapp_rust::Client>,
    sink: crate::EventSink,
) {
    super::util::spawn_latest(slot, async move {
        if let Some(restriction) = fetch_account_restriction(&client).await {
            sink.emit(crate::BackendEvent::AccountRestricted { restriction });
        }
    });
}

/// How soon after a restriction check another nack-triggered
/// check may run. The connect check is not rate-limited (it is
/// once per session by construction); this only keeps a burst
/// of refused sends from re-reading the same state per stanza.
pub(super) const RESTRICTION_RECHECK_WINDOW: std::time::Duration =
    std::time::Duration::from_secs(60);

/// Rate-limited recheck after a restriction-shaped nack: a
/// burst of refused sends is one restriction, not one check
/// per stanza. The stamp records the last nack-triggered
/// check; the connect check does not touch it.
pub(super) fn recheck_on_restriction_nack(
    event: &Event,
    stamp: &std::sync::Mutex<Option<std::time::Instant>>,
    slot: &super::util::LatestTask,
    client: std::sync::Arc<whatsapp_rust::Client>,
    sink: crate::EventSink,
) {
    if !is_restriction_nack(event) {
        return;
    }
    let fresh = {
        let mut guard = stamp.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = std::time::Instant::now();
        match *guard {
            Some(last) if now.duration_since(last) < RESTRICTION_RECHECK_WINDOW => false,
            _ => {
                *guard = Some(now);
                true
            }
        }
    };
    if fresh {
        spawn_restriction_check(slot, client, sink);
    }
}

/// The session's restriction check state: the newest-job
/// slot plus the nack recheck stamp, cloned into the
/// connect and event callbacks. Only the newest check may
/// land, and the stamp rate-limits the nack path: a burst
/// of refused sends is one restriction, not one check per
/// stanza.
#[derive(Clone)]
pub(super) struct RestrictionChecks {
    slot: super::util::LatestTask,
    stamp: std::sync::Arc<std::sync::Mutex<Option<std::time::Instant>>>,
}

impl RestrictionChecks {
    pub(super) fn new() -> Self {
        Self {
            slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            stamp: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    /// One restriction check per connect: WhatsApp Web reads
    /// the new-chat capping state at app launch, and a
    /// restricted account should show its restriction on
    /// opening the app rather than only after a send silently
    /// fails. No polling: the only other trigger is a
    /// restriction-shaped nack.
    pub(super) fn connect_check(
        &self,
        client: std::sync::Arc<whatsapp_rust::Client>,
        sink: crate::EventSink,
    ) {
        spawn_restriction_check(&self.slot, client, sink);
    }

    /// Reads the account's restriction state back after a
    /// restriction-shaped nack, rate-limited through the
    /// stamp (see `recheck_on_restriction_nack`).
    pub(super) fn recheck_on_nack(
        &self,
        event: &Event,
        client: std::sync::Arc<whatsapp_rust::Client>,
        sink: crate::EventSink,
    ) {
        recheck_on_restriction_nack(event, &self.stamp, &self.slot, client, sink);
    }
}
