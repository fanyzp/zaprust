//! Account restriction notices: the wording for a confirmed
//! WhatsApp reachout restriction and its presentation as an
//! error notice on the shell.

use super::*;

/// Presents a confirmed account restriction as an error
/// notice in the account's own words: without it, a restricted
/// account's sends fail silently (the server nack that names
/// the restriction never reaches the send path as an error).
/// The wording is the app's own, built from the structured
/// restriction (see `restriction_message`); the backend sent
/// no text with this event.
pub(crate) fn apply_account_restricted(
    app: &mut crate::state::App,
    restriction: backend::AccountRestriction,
) {
    app.shell.notice = Some(Notice::error(restriction_message(restriction)));
}

/// The localized notice text for a confirmed account
/// restriction (see [`backend::AccountRestriction`]). The
/// backend carries no words across the boundary for these
/// either, so this is the one place their wording comes from.
/// The expiry renders as a day ("14 November 2026") in the
/// reader's zone when the server reported one; without one the
/// sentence makes no claim about when the restriction ends.
pub(crate) fn restriction_message(restriction: backend::AccountRestriction) -> String {
    use backend::AccountRestrictionKind as Kind;
    let (until_key, plain_key) = match restriction.kind {
        Kind::ReachoutTimelock => ("notice.account_restricted_until", "notice.account_restricted"),
        Kind::NewChatCap => ("notice.new_chat_cap_until", "notice.new_chat_cap"),
    };
    match restriction.ends_at {
        Some(ends_at) => crate::i18n::tf(until_key, "date", &fmt_day(ends_at)),
        None => crate::i18n::t(plain_key),
    }
}

/// The locale key for a chat send failure's notice text,
/// chosen from the failure kind alone. The stage deliberately
/// does not refine the wording: the data cannot support a more
/// specific claim (a timeout while preparing the recipient's
/// addressing reads exactly like a timeout while writing, and
/// naming a step the user cannot act on would be a guessed
/// diagnostic), so every stage of one kind shares its sentence.
pub(crate) fn send_failure_key(kind: backend::SendFailureKind) -> &'static str {
    match kind {
        backend::SendFailureKind::Timeout => "notice.send_failed_timeout",
        backend::SendFailureKind::Offline => "notice.send_failed_offline",
        backend::SendFailureKind::Rejected => "notice.send_failed_rejected",
        backend::SendFailureKind::Other => "notice.send_failed_generic",
    }
}

/// The localized notice text for one structured chat send
/// failure (see [`send_failure_key`]). The backend carries no
/// words across the boundary for these failures, so this is
/// the one place their wording comes from.
pub(crate) fn send_failure_message(failure: backend::SendFailure) -> String {
    crate::i18n::t(send_failure_key(failure.kind))
}
