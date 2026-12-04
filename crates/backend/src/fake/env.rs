//! Fake fixture environment toggles.

/// Whether the marathon fixture joins the scripted roster.
pub(super) fn marathon_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_MARATHON").is_some()
}

/// Whether the Meta AI fixture is scripted: the bot directory
/// offer for the scripted Meta AI chat, the chat itself, its
/// scripted conversation (a physics summary whose formulas
/// exercise the math rendering), and a streamed reply to sends
/// in it. Gated like the marathon chat so the standard
/// fixtures (and every screenshot pair built on them) are
/// unchanged unless a capture asks for them.
pub(super) fn meta_ai_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_META_AI").is_some()
}

/// Whether the lock-fixture chats are scripted: a locked DM
/// and a blocked promo DM, for the chat-lock and
/// blocked-contacts surfaces. Gated like the marathon chat
/// so the standard fixtures (and every screenshot pair built
/// on them) are unchanged unless a capture asks for them.
pub(super) fn lock_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_LOCKED").is_some()
}

/// Whether the status-views fixture is scripted: view
/// receipts for the scripted statuses (two viewers for my
/// own status, and my own phone-side view of Mike's), as the
/// real backend delivers them from the broadcast's receipt
/// addressing, plus a phone-side mute of Emma's statuses as
/// app-state sync delivers it. Gated like the lock fixture
/// so the standard
/// fixtures (and every screenshot pair built on them) are
/// unchanged unless a capture asks for them.
pub(super) fn status_views_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_STATUS_VIEWS").is_some()
}

/// Whether the bidi-fixture chats are scripted: an Arabic
/// and a Hebrew DM, for the RTL display surfaces. Gated like
/// the lock fixture so the standard fixtures are unchanged
/// unless a capture asks for them.
pub(super) fn bidi_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_BIDI").is_some()
}

/// Whether the business fixture is scripted: a verified
/// business DM with a profile, a two-page catalog, one
/// collection and an order message, plus two synced labels
/// and two synced quick replies delivered at connect. Gated
/// like the other fixture families so the standard fixtures
/// (and every screenshot pair built on them) are unchanged
/// unless a capture asks for them.
pub(super) fn business_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_BUSINESS").is_some()
}

/// Which scripted incoming call the linked script rings with,
/// from `WHATSHEAVEN_FAKE_CALL`: "video" rings a 1:1 video call
/// from the DM contact, "group" a group voice call, and
/// "group-video" a group video call. Unset (the default) rings
/// the plain 1:1 voice call every existing capture is built
/// on. Gated like the other fixture families so the standard
/// fixtures are unchanged unless a capture asks for them.
pub(super) fn call_fixture() -> Option<&'static str> {
    match std::env::var("WHATSHEAVEN_FAKE_CALL").ok().as_deref() {
        Some("video") => Some("video"),
        Some("group") => Some("group"),
        Some("group-video") => Some("group-video"),
        _ => None,
    }
}

/// Whether the waiting-room fixture is scripted: during any
/// active call, a guest arrives in the waiting room (the fake
/// hosts every call it is asked about) and Admit/Deny answer.
/// From `WHATSHEAVEN_FAKE_WAITING`, gated like the other fixture
/// families.
pub(super) fn waiting_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_WAITING").is_some()
}

/// Whether the stress fixture is scripted: one DM whose
/// messages are adversarial layout content (unbroken tokens,
/// multi-paragraph text, long quotes, RTL runs, long media
/// captions, long interactive labels) plus a few long-sender
/// group messages, for visual QA of the conversation stream.
/// From `WHATSHEAVEN_FAKE_STRESS`, gated like the other fixture
/// families so the standard fixtures (and every screenshot
/// pair built on them) are unchanged unless a capture asks
/// for them.
pub(super) fn stress_fixture_enabled() -> bool {
    std::env::var_os("WHATSHEAVEN_FAKE_STRESS").is_some()
}

/// The failure-injection list the app demo starts with, from
/// `WHATSHEAVEN_FAKE_FAIL` (comma-separated command kind names).
/// Names are leaked to `&'static str`: the list is built once at
/// startup and lives as long as the process.
pub(super) fn env_failures() -> Vec<&'static str> {
    std::env::var("WHATSHEAVEN_FAKE_FAIL")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| &*Box::leak(name.to_owned().into_boxed_str()))
        .collect()
}

/// The demo's scripted account restriction, from
/// `WHATSHAVEN_FAKE_RESTRICTION`: "timelock" reports an active
/// reachout timelock and "cap" a used-up new-chat cap, both
/// ending three days out. Anything else (including unset) is
/// an unrestricted account, so standard captures are unchanged.
pub(super) fn env_restriction() -> Option<crate::AccountRestriction> {
    let ends_at = Some(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
            + 3 * 24 * 60 * 60,
    );
    match std::env::var("WHATSHAVEN_FAKE_RESTRICTION").as_deref() {
        Ok("timelock") => Some(crate::AccountRestriction {
            kind: crate::AccountRestrictionKind::ReachoutTimelock,
            ends_at,
        }),
        Ok("cap") => Some(crate::AccountRestriction {
            kind: crate::AccountRestrictionKind::NewChatCap,
            ends_at,
        }),
        _ => None,
    }
}
