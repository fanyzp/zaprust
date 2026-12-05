//! [`FakeBackend`], a deterministic, in-process implementation of
//! the backend contract.
//!
//! It exists for three honest purposes: unit/integration tests,
//! reproducible screenshots of live mode, and letting contributors
//! explore the live UI without a WhatsApp account. It is labeled as
//! a fake everywhere it surfaces in the UI.
//!
//! Script: on `ConnectQr` it emits a QR payload (a syntactically
//! plausible but meaningless string, it encodes no real linking
//! data). With `auto_connect` set, it then emits `Connected`, three
//! chats, and a few messages. `ConnectPairCode` emits a deterministic
//! 8-character code derived from the phone digits, then (with
//! `auto_connect`) the same linked script. With
//! [`FakeBackend::passkey_required`] armed, both connect commands
//! instead emit `PasskeyRequired` after their code event, and the
//! link completes only through `SubmitPasskeyAssertion` (which
//! reports the fixture verification code) and `ConfirmPasskeyLink`.
//! `SendText` echoes the
//! message back as an upsert and, in the scripted DM, produces one
//! scripted reply.
//!
//! The [`FakeBackend::demo`] variant goes one step further: after
//! the linked script it plays [`demo_script`], a short scheduled
//! sequence of incoming events (typing, messages, reactions, poll
//! votes, receipts), so the app demo feels alive and every surface
//! moves on its own. The script is finite: it plays once, over a
//! couple of minutes, and then stops.

mod business;
mod calls;
mod channel_admin;
mod channels;
mod chats;
mod comment;
mod community;
mod contacts;
mod directory;
mod download;
mod env;
mod group_permissions;
mod groups;
mod messages;
mod png;
mod resync;
mod poll_quiz;
mod profile;
mod status;

pub(super) use business::*;
use calls::*;
pub(super) use channels::*;
use download::*;
use env::*;
use groups::*;
pub(super) use messages::*;
use png::*;
use profile::*;

pub use business::scripted_business_messages;
pub use channels::{scripted_channel_history, scripted_discoverable_channel, FAKE_OWN_CHANNEL_JID};
pub use chats::scripted_chats;
pub use contacts::scripted_saved_contacts;
pub use directory::{FAKE_LOCKED_HANDLE, FAKE_USERNAME_KEY};
pub use messages::{
    demo_script, scripted_bidi_fixture_messages, scripted_easter_egg_messages,
    scripted_lock_fixture_messages, scripted_marathon_messages, scripted_messages,
    scripted_meta_ai_messages, scripted_stress_group_messages, scripted_stress_messages,
    DemoStep,
};
pub use status::scripted_statuses;

use std::sync::mpsc::Receiver;

use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveMessage, OwnProfile,
};

/// The payload the fake backend asks the UI to render as a QR code.
/// Obviously not a real linking payload.
pub const FAKE_QR_PAYLOAD: &str = "2@FAKE0PAYLOAD,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=,\
     BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=,\
     CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC=,1";
/// The WebAuthn request options the fake backend presents when
/// its passkey fixture is armed (see
/// [`FakeBackend::passkey_required`]): a syntactically valid
/// `PublicKeyCredentialRequestOptions` JSON, encoding no real
/// server challenge.
pub const FAKE_PASSKEY_OPTIONS_JSON: &str = "{\"challenge\":\"AAECAwQFBgcICQoLDA0ODw\",\
     \"rpId\":\"whatsapp.com\",\"userVerification\":\"preferred\",\"timeout\":60000,\
     \"allowCredentials\":[]}";

/// The verification code the fake backend's passkey fixture
/// reports once an assertion is submitted.
pub const FAKE_PASSKEY_CODE: &str = "1234-5678";

/// JID of the fake account itself (the "me" of the script).
pub const FAKE_OWN_JID: &str = "10000000000@s.whatsapp.net";

/// LID of the fake account itself: the account's other address
/// form, so a self chat addressed under it is exercised the
/// same way a real account's can be.
pub const FAKE_OWN_LID: &str = "10000000000@lid";

/// JID of the scripted DM chat.
pub const FAKE_DM_JID: &str = "10000000001@s.whatsapp.net";

/// JID of the scripted Meta AI bot chat (Meta AI fixture gate
/// only): the assistant's real service address on the bot
/// server, so the app's JID-based Meta AI treatment runs
/// against the same address shape the real backend reports.
pub const FAKE_META_AI_JID: &str = "867051314767696@bot";

/// JID of the scripted marathon chat: 600 generated messages
/// for exercising the conversation stream's windowing. Only
/// present when the WHATSHEAVEN_FAKE_MARATHON environment variable
/// is set, so the standard scripted roster (and every
/// screenshot pair built on it) is unchanged by default.
pub const FAKE_MARATHON_JID: &str = "10000000005@s.whatsapp.net";

/// JID of the scripted locked DM (lock-fixture gate only).
pub const FAKE_LOCKED_DM_JID: &str = "10000000031@s.whatsapp.net";

/// JID of the scripted blocked promo DM (lock-fixture gate
/// only): the account blocked it before this session, so the
/// connect-time blocklist carries it.
pub const FAKE_PROMO_JID: &str = "10000000032@s.whatsapp.net";

/// JID of the scripted Arabic DM (bidi-fixture gate only).
pub const FAKE_BIDI_AR_JID: &str = "10000000033@s.whatsapp.net";

/// JID of the scripted Hebrew DM (bidi-fixture gate only).
pub const FAKE_BIDI_HE_JID: &str = "10000000034@s.whatsapp.net";

/// JID of the scripted business DM (business-fixture gate
/// only).
pub const FAKE_BIZ_JID: &str = "10000000035@s.whatsapp.net";

/// Label ids of the scripted synced labels (business-fixture
/// gate only).
pub const FAKE_LABEL_URGENT_ID: &str = "fake-label-urgent";

/// Second scripted label id.
pub const FAKE_LABEL_VIP_ID: &str = "fake-label-vip";

/// Order id of the scripted order message (business-fixture
/// gate only).
pub const FAKE_ORDER_ID: &str = "fake-order-1";

/// Order token of the scripted order message.
pub const FAKE_ORDER_TOKEN: &str = "fake-order-token";

/// JID of the scripted stress DM (stress-fixture gate only).
pub const FAKE_STRESS_JID: &str = "10000000036@s.whatsapp.net";

/// Display name of the stress DM contact: deliberately far
/// longer than any real contact name, so chat rows, the
/// conversation header and quote blocks must truncate or
/// wrap it gracefully.
pub const FAKE_STRESS_NAME: &str =
    "Alexandria Konstantinopoulou Papadimitriou van der Berg Smith-Johnson";

/// JIDs of the scripted group call's other members and of the
/// waiting-room guest.
pub const FAKE_MEMBER2_JID: &str = "10000000004@s.whatsapp.net";

/// Third scripted group member.
pub const FAKE_MEMBER3_JID: &str = "10000000007@s.whatsapp.net";

/// The waiting-room guest's JID.
pub const FAKE_GUEST_JID: &str = "10000000013@s.whatsapp.net";

/// JID of the Dexter Morgan demo DM: an easter egg in the
/// standard roster, a full scripted conversation like the
/// other base chats.
pub const FAKE_DEXTER_JID: &str = "10000000041@s.whatsapp.net";

/// JID of the Lorne Malvo demo DM: the second easter egg in
/// the standard roster.
pub const FAKE_MALVO_JID: &str = "10000000042@s.whatsapp.net";

/// JID of the scripted group chat.
pub const FAKE_GROUP_JID: &str = "10000000002@g.us";

/// JID of the scripted channel.
pub const FAKE_CHANNEL_JID: &str = "10000000003@newsletter";

/// JID of the scripted community parent group.
pub const FAKE_COMMUNITY_JID: &str = "10000000004@g.us";

/// JID of the scripted group that belongs to no community: the
/// link picker's candidate in demo and tests.
pub const FAKE_UNLINKED_GROUP_JID: &str = "10000000009@g.us";

/// JID of the scripted community subgroup the account has not
/// joined: it lives outside the scripted roster (the community
/// query side reports it) until a join lands it there.
pub const FAKE_COMMUNITY_OTHER_GROUP_JID: &str = "10000000010@g.us";
/// Title of the scripted not-yet-joined community subgroup.
pub const FAKE_COMMUNITY_OTHER_GROUP_TITLE: &str = "Book Club (live demo)";
/// JID of the scripted community subgroup whose join always
/// requires membership approval, so the approval-pending path
/// is exercisable in tests.
pub const FAKE_COMMUNITY_APPROVAL_GROUP_JID: &str = "10000000011@g.us";

/// The deterministic fake backend. See the module docs.
#[derive(Debug, Clone)]
pub struct FakeBackend {
    /// Whether pairing flows complete on their own (scripted scan)
    /// instead of waiting forever at the QR/code step.
    pub auto_connect: bool,
    /// Optional command log (privacy/state-machine tests): the fake
    /// appends one line per command it records, among them
    /// MarkAsRead / SetTyping / SetRecording / SetOwnPresence /
    /// SetPrivacy / SetPresenceSubscription and PostTextStatus.
    pub command_log: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    /// Whether the scheduled incoming-event script ([`demo_script`])
    /// plays after the linked script. Only the app demo enables
    /// this; tests keep the deterministic linked script alone.
    pub demo_script: bool,
    /// One-shot failure injection: command kind names (the
    /// `BackendCommand` variant names, e.g. `"VotePoll"`). The
    /// next command of a named kind fails with the same typed
    /// failure event the real backend emits for it, and the name
    /// is consumed. This is what makes the app's rollback paths
    /// rehearsable at all: without it the fake could only ever
    /// succeed. The app demo seeds the list from the
    /// `WHATSHEAVEN_FAKE_FAIL` environment variable (comma-separated
    /// kind names) so failure states are reachable in QA captures.
    pub fail_next: Vec<&'static str>,
    /// Whether the fake account is a WhatsApp Business account:
    /// status posts and status deletes are refused for it, the
    /// way the real backend refuses them (the Business linked
    /// devices FAQ lists adding and deleting status as
    /// unsupported on linked devices).
    pub business_account: bool,
    /// A confirmed account restriction the linked script
    /// reports right after connecting, the way the real backend
    /// reports the server's restriction state at connect. `None`
    /// (the default) is an unrestricted account. The app demo
    /// seeds it from `WHATSHAVEN_FAKE_RESTRICTION` (`timelock`
    /// or `cap`) so the restriction surfaces are reachable in QA
    /// captures.
    pub restriction: Option<crate::AccountRestriction>,
    /// Whether pairing is gated behind a passkey check
    /// (SHORTCAKE_PASSKEY): the connect commands emit
    /// `PasskeyRequired` after their code event instead of
    /// linking, `SubmitPasskeyAssertion` advances the flow to
    /// the verification code, and `ConfirmPasskeyLink` runs the
    /// linked script. Off by default, so the standard fixtures
    /// (and every screenshot pair built on them) are unchanged
    /// unless a test arms the gate.
    pub passkey_required: bool,
    /// Simulated round-trip delay before a fetched history
    /// page lands, so the app's loading state is a real state
    /// and not a one-frame flash. Tests that assert page
    /// ordering rather than the loading state set it to zero
    /// instead of paying the delay once per page.
    pub history_page_delay: Duration,
    /// Divides the demo script's step offsets before they are
    /// waited out. The app demo keeps 1 (the schedule plays in
    /// real time); tests raise it so waiting for a scripted
    /// event does not cost the schedule's real seconds while
    /// the same events land in the same order.
    pub script_rate: u32,
}

impl FakeBackend {
    /// A fake that completes pairing on its own, for tests and the
    /// "linked" screenshots.
    #[must_use]
    pub fn auto() -> Self {
        Self {
            auto_connect: true,
            command_log: None,
            demo_script: false,
            fail_next: Vec::new(),
            business_account: false,
            restriction: None,
            passkey_required: false,
            history_page_delay: Duration::from_millis(900),
            script_rate: 1,
        }
    }

    /// A fake that waits at the pairing step, for the QR/code
    /// screenshots and for tests of the waiting states.
    #[must_use]
    pub fn waiting() -> Self {
        Self {
            auto_connect: false,
            command_log: None,
            demo_script: false,
            fail_next: Vec::new(),
            business_account: false,
            restriction: None,
            passkey_required: false,
            history_page_delay: Duration::from_millis(900),
            script_rate: 1,
        }
    }

    /// A fake that records privacy-relevant commands into `log`.
    #[must_use]
    pub fn auto_with_log(log: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> Self {
        Self {
            auto_connect: true,
            command_log: Some(log),
            demo_script: false,
            fail_next: Vec::new(),
            business_account: false,
            restriction: None,
            passkey_required: false,
            history_page_delay: Duration::from_millis(900),
            script_rate: 1,
        }
    }

    /// The app demo: links on its own, then plays the scheduled
    /// incoming-event script so the demo stays alive after the
    /// linked script lands.
    #[must_use]
    pub fn demo() -> Self {
        Self {
            auto_connect: true,
            command_log: None,
            demo_script: true,
            fail_next: env_failures(),
            business_account: false,
            restriction: env_restriction(),
            passkey_required: false,
            history_page_delay: Duration::from_millis(900),
            script_rate: 1,
        }
    }
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self::auto()
    }
}

/// Deterministic 8-character pairing code from phone digits
/// (Crockford Base32, the same alphabet the real flow uses).
#[must_use]
pub(crate) fn fake_pair_code(phone: &str) -> String {
    const CHARS: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut h: u32 = 0x811C_9DC5;
    for b in phone.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    (0..8)
        .map(|_| {
            h = h.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            CHARS[((h >> 16) & 31) as usize % CHARS.len()] as char
        })
        .collect()
}

impl FakeCall {
    /// A plain 1:1 call with no scripted roster.
    fn plain(call_id: String, chat_jid: String, outgoing: bool, video: bool) -> Self {
        Self {
            call_id,
            chat_jid,
            outgoing,
            video,
            phase: crate::CallPhase::Ringing,
            seconds: 0,
            ticks: 0,
            group: false,
            link: false,
            participants: Vec::new(),
            active_ticks: 0,
            beats: 0,
            waiting: None,
            approval: true,
            pending_invite: None,
            video_stream_started: false,
        }
    }
}

/// How one fake command arm ended, for the dispatch loop.
pub(super) enum ArmFlow {
    /// The command was handled; move on to the next.
    Done,
    /// The arm asked for the receive loop's `continue`.
    Continue,
}

/// The fake session's mutable state, grouped so the per-domain
/// command handlers can live in their own modules: the run loop
/// builds it once and hands `&mut` to each handler in turn.
pub(super) struct FakeCtx<'a> {
    pub(super) config: &'a BackendConfig,
    pub(super) events: EventSink,
    pub(super) command_log: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    pub(super) demo_script: bool,
    pub(super) auto_connect: bool,
    pub(super) restriction: Option<crate::AccountRestriction>,
    pub(super) passkey_required: bool,
    pub(super) passkey_gate_open: bool,
    pub(super) passkey_confirm_open: bool,
    pub(super) history_page_delay: Duration,
    pub(super) script_rate: u32,
    pub(super) fail_next: Vec<&'static str>,
    pub(super) sent_counter: u64,
    pub(super) status_counter: u64,
    pub(super) group_counter: u32,
    pub(super) community_counter: u32,
    pub(super) subgroup_counter: u32,
    pub(super) group_state: std::collections::HashMap<String, Vec<crate::GroupMemberRow>>,
    pub(super) invite_resets: std::collections::HashMap<String, u32>,
    pub(super) approval_state: std::collections::HashMap<String, bool>,
    pub(super) mode_state: std::collections::HashMap<String, (bool, bool)>,
    pub(super) permission_state: std::collections::HashMap<String, (bool, bool, bool, bool, bool)>,
    pub(super) reported_state: std::collections::HashMap<String, Vec<crate::ReportedMessageEntry>>,
    pub(super) own_label_state: std::collections::HashMap<String, String>,
    pub(super) history_retry_state: std::collections::HashMap<String, usize>,
    pub(super) join_request_state: std::collections::HashMap<String, Vec<(String, String)>>,
    pub(super) chat_state: std::collections::HashMap<String, LiveChat>,
    pub(super) saved_directory: std::collections::HashMap<String, (String, String)>,
    pub(super) removed_contacts: std::collections::HashSet<String>,
    pub(super) group_picture_state: std::collections::HashMap<String, Option<Vec<u8>>>,
    pub(super) blocked_state: std::collections::HashSet<String>,
    pub(super) favorites_state: Vec<String>,
    pub(super) privacy_state: std::collections::BTreeMap<String, String>,
    pub(super) own_profile_state: OwnProfile,
    pub(super) own_business_state: Option<crate::LiveBusinessProfile>,
    pub(super) message_state: std::collections::HashMap<(String, String), LiveMessage>,
    pub(super) channel_state: Vec<LiveChannel>,
    pub(super) created_channel_counter: u64,
    pub(super) polls: std::collections::HashMap<String, LiveMessage>,
    pub(super) events_map: std::collections::HashMap<String, LiveMessage>,
    pub(super) call_state: std::sync::Arc<std::sync::Mutex<calls::FakeCallState>>,
    pub(super) call_alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) script_started: bool,
}

/// One-shot failure injection, by command kind name: true when
/// this command's kind was seeded to fail once. A free function
/// over the list alone, so handlers can call it while other
/// context fields are borrowed.
pub(super) fn take_failure(fail_next: &mut Vec<&'static str>, kind: &'static str) -> bool {
    match fail_next.iter().position(|name| *name == kind) {
        Some(pos) => {
            fail_next.remove(pos);
            true
        }
        None => false,
    }
}

/// Routes one command to the per-domain handlers, in turn.
fn dispatch(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Option<ArmFlow> {
    let cmd = match messages::try_handle_messages(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match poll_quiz::try_handle_poll_quiz(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match calls::try_handle_calls(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match channels::try_handle_channels(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match status::try_handle_status(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match profile::try_handle_profile(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match contacts::try_handle_contacts(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match groups::try_handle_groups(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match group_permissions::try_handle_group_permissions(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match group_permissions::try_handle_group_permission_setters(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match community::try_handle_community_query(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match community::try_handle_community(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let cmd = match business::try_handle_business(ctx, cmd) {
        Ok(f) => return Some(f),
        Err(c) => c,
    };
    let _ = cmd;
    None
}

impl Backend for FakeBackend {
    fn run(
        self: Box<Self>,
        config: &BackendConfig,
        commands: Receiver<BackendCommand>,
        events: EventSink,
    ) -> Result<(), String> {
        let sent_counter: u64 = 0;
        let status_counter: u64 = 0;
        let command_log = self.command_log.clone();
        // Session state: commands mutate these maps, so sequences
        // like archive-then-pin compose instead of restarting from
        // the script on every command.
        let group_counter: u32 = 0;
        let community_counter: u32 = 0;
        let subgroup_counter: u32 = 0;
        let group_state: std::collections::HashMap<String, Vec<crate::GroupMemberRow>> =
            std::collections::HashMap::new();
        // Group invite, approval and join-request state. The
        // scripted group starts with approval on and two pending
        // requests so the review flow is exercisable end to end.
        let invite_resets: std::collections::HashMap<String, u32> =
            std::collections::HashMap::new();
        let approval_state: std::collections::HashMap<String, bool> =
            std::collections::HashMap::from([(FAKE_GROUP_JID.to_owned(), true)]);
        // (announce, locked) modes per group; both start off.
        let mode_state: std::collections::HashMap<String, (bool, bool)> =
            std::collections::HashMap::new();
        // Permission settings per group, in the event's own
        // field order; all start off.
        let permission_state: std::collections::HashMap<String, (bool, bool, bool, bool, bool)> =
            std::collections::HashMap::new();
        // Reports to admins per group, seeded with one
        // report of a scripted group message so the admin view
        // has content before anything is reported in the demo.
        let reported_state: std::collections::HashMap<String, Vec<crate::ReportedMessageEntry>> =
            std::collections::HashMap::from([(
                FAKE_GROUP_JID.to_owned(),
                vec![crate::ReportedMessageEntry {
                    message_id: "fake-carousel-1".to_owned(),
                    reporters: vec!["Emma Wilson".to_owned()],
                }],
            )]);
        // The scripted account's own member label per group,
        // set through SetOwnMemberLabel.
        let own_label_state: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        // A history share whose send failed retryably:
        // the eligible message count kept per group until
        // the retry is spent, mirroring the live token.
        let history_retry_state: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let join_request_state: std::collections::HashMap<String, Vec<(String, String)>> =
            std::collections::HashMap::from([(
                FAKE_GROUP_JID.to_owned(),
                vec![
                    ("10000000021@s.whatsapp.net".to_owned(), "Ava Thompson".to_owned()),
                    ("10000000022@s.whatsapp.net".to_owned(), "David Kim".to_owned()),
                ],
            )]);
        let chat_state: std::collections::HashMap<String, LiveChat> =
            scripted_chats().into_iter().map(|c| (c.jid.clone(), c)).collect();
        // Contacts saved through SaveContact this session, by
        // number digits: (JID, saved name). Number lookups
        // consult this before the scripted directory, so a
        // save (or a rename of a scripted person) is what a
        // later lookup resolves, and the saved-contacts
        // reports carry the saved people alongside the
        // scripted ones, the convergence the real backend's
        // app-state echo produces.
        let saved_directory: std::collections::HashMap<String, (String, String)> =
            std::collections::HashMap::new();
        // Scripted saved contacts removed through
        // RemoveContact this session, by number digits: the
        // scripted set is rebuilt from the roster on every
        // report, so a removal has to be remembered here or
        // the removed person would reappear in the next
        // report. A later save of the same number clears the
        // mark, as the real book would stand saved again.
        let removed_contacts: std::collections::HashSet<String> = std::collections::HashSet::new();
        // Group pictures changed through SetGroupPicture, keyed
        // by group JID: Some(bytes) after a set, None after a
        // remove. FetchAvatar consults this before its default
        // answer, so a change is visible through the same funnel
        // the real backend's refetch uses.
        let group_picture_state: std::collections::HashMap<String, Option<Vec<u8>>> =
            std::collections::HashMap::new();
        // Blocked contact JIDs, mirroring the server-side list the
        // real backend fetches at connect: BlockContact mutates it
        // and the full list is re-emitted as a Blocklist event.
        // The lock fixture starts with the promo sender blocked,
        // as the account left it before this session.
        let mut blocked_state: std::collections::HashSet<String> = std::collections::HashSet::new();
        if lock_fixture_enabled() {
            blocked_state.insert(FAKE_PROMO_JID.to_owned());
        }
        // The account's privacy settings, mirroring the real
        // backend's fetch: SetPrivacy mutates one entry and the
        // full map is re-emitted, as the real refetch reports it.
        let privacy_state = baseline_privacy_state();
        // The account's own profile, mirroring the real backend's
        // read-back: UpdateOwnProfile mutates the given fields and
        // the full profile is re-emitted, as the real re-read
        // reports it.
        let own_profile_state = baseline_own_profile();
        // The account's own business profile (business
        // fixture only): UpdateOwnBusinessProfile merges the
        // delta into it, and the fetch reads it back, like
        // the server-side state the real backend queries.
        let own_business_state: Option<crate::LiveBusinessProfile> =
            if business_fixture_enabled() || self.business_account {
                Some(fixture_own_business_profile())
            } else {
                None
            };
        let message_state: std::collections::HashMap<(String, String), LiveMessage> =
            scripted_messages()
                .into_iter()
                .chain(scripted_easter_egg_messages())
                .chain(scripted_group_messages())
                .chain(scripted_channel_history())
                .chain(if marathon_enabled() { scripted_marathon_messages() } else { Vec::new() })
                .chain(if meta_ai_fixture_enabled() {
                    scripted_meta_ai_messages()
                } else {
                    Vec::new()
                })
                .map(|m| ((m.chat_jid.clone(), m.id.clone()), m))
                .collect();
        // The channel directory state: FetchChannels reports
        // it, follow/unfollow/create mutate it, and the info
        // fetch reads roles from it, mirroring the server-side
        // state the real backend queries per command.
        let channel_state: Vec<LiveChannel> = scripted_channels();
        // Channels created during the run get sequential JIDs
        // above the scripted range.
        let created_channel_counter: u64 = 0;
        let polls: std::collections::HashMap<String, LiveMessage> = scripted_messages()
            .into_iter()
            .filter(|m| matches!(m.kind, crate::LiveMessageKind::Poll { .. }))
            .map(|m| (m.id.clone(), m))
            .collect();
        // Events by message ID, from both scripted chats: the
        // state RespondEvent and EditEvent mutate and answer
        // from, like the polls map above.
        let events_map: std::collections::HashMap<String, LiveMessage> = scripted_messages()
            .into_iter()
            .chain(scripted_group_messages())
            .chain(if marathon_enabled() { scripted_marathon_messages() } else { Vec::new() })
            .filter(|m| matches!(m.kind, crate::LiveMessageKind::Event { .. }))
            .map(|m| (m.id.clone(), m))
            .collect();
        // Call simulation: shared with a ticker thread that walks
        // the phase machine (ringing, connecting, active, ticking
        // duration) so command handlers stay synchronous.
        let call_state: std::sync::Arc<std::sync::Mutex<FakeCallState>> =
            std::sync::Arc::new(std::sync::Mutex::new(FakeCallState::default()));
        let call_alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        {
            let state = call_state.clone();
            let alive = call_alive.clone();
            let tick_events = events.clone();
            std::thread::Builder::new()
                .name("whatsheaven-fake-call-ticker".to_owned())
                .spawn(move || fake_call_ticker(state, alive, tick_events))
                .ok();
        }
        // The demo event script starts at most once per session,
        // on the first link, and shares the call ticker's lifetime
        // flag so Shutdown stops it too.
        let script_started = false;
        let mut ctx = FakeCtx {
            events,
            command_log,
            sent_counter,
            status_counter,
            group_counter,
            community_counter,
            subgroup_counter,
            group_state,
            invite_resets,
            approval_state,
            mode_state,
            permission_state,
            reported_state,
            own_label_state,
            history_retry_state,
            join_request_state,
            chat_state,
            saved_directory,
            removed_contacts,
            group_picture_state,
            blocked_state,
            favorites_state: Vec::new(),
            privacy_state,
            own_profile_state,
            own_business_state,
            message_state,
            channel_state,
            created_channel_counter,
            polls,
            events_map,
            call_state,
            call_alive,
            script_started,
            demo_script: self.demo_script,
            auto_connect: self.auto_connect,
            restriction: self.restriction,
            passkey_required: self.passkey_required,
            passkey_gate_open: false,
            passkey_confirm_open: false,
            history_page_delay: self.history_page_delay,
            script_rate: self.script_rate,
            fail_next: self.fail_next.clone(),
            config,
        };
        while let Ok(cmd) = commands.recv() {
            // The recording chat state and own presence are
            // logged before the dispatch (see
            // `log_presence_command`); their match arm is a no-op.
            log_presence_command(&cmd, &ctx.command_log);
            match cmd {
                BackendCommand::ConnectQr => {
                    // A new flow retires any passkey stage a
                    // previous flow left pending.
                    ctx.passkey_gate_open = false;
                    ctx.passkey_confirm_open = false;
                    ctx.events.emit(BackendEvent::QrCode {
                        payload: FAKE_QR_PAYLOAD.to_owned(),
                        // A test double: its one scripted code does
                        // not rotate, so the window is nominal.
                        valid_for: std::time::Duration::from_secs(3600),
                    });
                    if ctx.passkey_required {
                        // The armed gate intercepts the link the
                        // way the server does: the code event
                        // lands, then the passkey demand, and
                        // nothing links until the flow is driven
                        // to its confirmation.
                        ctx.passkey_gate_open = true;
                        ctx.events.emit(BackendEvent::PasskeyRequired {
                            request_options_json: FAKE_PASSKEY_OPTIONS_JSON.to_owned(),
                        });
                    } else if ctx.auto_connect {
                        emit_linked_script(
                            &ctx.events,
                            &ctx.call_state,
                            &ctx.privacy_state,
                            &ctx.own_profile_state,
                            ctx.restriction,
                        );
                        if ctx.demo_script && !ctx.script_started {
                            ctx.script_started = true;
                            let tick_events = ctx.events.clone();
                            let alive = ctx.call_alive.clone();
                            let rate = ctx.script_rate;
                            std::thread::Builder::new()
                                .name("whatsheaven-fake-demo-script".to_owned())
                                .spawn(move || demo_script_ticker(tick_events, alive, rate))
                                .ok();
                        }
                    }
                }
                BackendCommand::ConnectPairCode { phone } => {
                    ctx.passkey_gate_open = false;
                    ctx.passkey_confirm_open = false;
                    ctx.events.emit(BackendEvent::PairCode { code: fake_pair_code(&phone) });
                    if ctx.passkey_required {
                        ctx.passkey_gate_open = true;
                        ctx.events.emit(BackendEvent::PasskeyRequired {
                            request_options_json: FAKE_PASSKEY_OPTIONS_JSON.to_owned(),
                        });
                    } else if ctx.auto_connect {
                        emit_linked_script(
                            &ctx.events,
                            &ctx.call_state,
                            &ctx.privacy_state,
                            &ctx.own_profile_state,
                            ctx.restriction,
                        );
                        if ctx.demo_script && !ctx.script_started {
                            ctx.script_started = true;
                            let tick_events = ctx.events.clone();
                            let alive = ctx.call_alive.clone();
                            let rate = ctx.script_rate;
                            std::thread::Builder::new()
                                .name("whatsheaven-fake-demo-script".to_owned())
                                .spawn(move || demo_script_ticker(tick_events, alive, rate))
                                .ok();
                        }
                    }
                }
                BackendCommand::SubmitPasskeyAssertion { .. } => {
                    // The fixture accepts any assertion bytes: it
                    // models the server accepting the prologue,
                    // not the WebAuthn verification itself (which
                    // no test double can rehearse).
                    if take_failure(&mut ctx.fail_next, "SubmitPasskeyAssertion") {
                        ctx.events.emit(BackendEvent::PasskeyFailed {
                            message: "connection lost".to_owned(),
                            continuation: false,
                        });
                    } else if ctx.passkey_gate_open {
                        ctx.passkey_gate_open = false;
                        ctx.passkey_confirm_open = true;
                        ctx.events.emit(BackendEvent::PasskeyConfirmation {
                            code: FAKE_PASSKEY_CODE.to_owned(),
                            skip_handoff_ux: false,
                        });
                    } else {
                        ctx.events.emit(BackendEvent::PasskeyFailed {
                            message: "This test backend did not ask for a passkey.".to_owned(),
                            continuation: false,
                        });
                    }
                }
                BackendCommand::ConfirmPasskeyLink => {
                    if take_failure(&mut ctx.fail_next, "ConfirmPasskeyLink") {
                        ctx.events.emit(BackendEvent::PasskeyFailed {
                            message: "connection lost".to_owned(),
                            continuation: true,
                        });
                    } else if ctx.passkey_confirm_open {
                        ctx.passkey_confirm_open = false;
                        emit_linked_script(
                            &ctx.events,
                            &ctx.call_state,
                            &ctx.privacy_state,
                            &ctx.own_profile_state,
                            ctx.restriction,
                        );
                        if ctx.demo_script && !ctx.script_started {
                            ctx.script_started = true;
                            let tick_events = ctx.events.clone();
                            let alive = ctx.call_alive.clone();
                            let rate = ctx.script_rate;
                            std::thread::Builder::new()
                                .name("whatsheaven-fake-demo-script".to_owned())
                                .spawn(move || demo_script_ticker(tick_events, alive, rate))
                                .ok();
                        }
                    } else {
                        ctx.events.emit(BackendEvent::PasskeyFailed {
                            message: "There is no passkey link waiting for confirmation."
                                .to_owned(),
                            continuation: true,
                        });
                    }
                }
                BackendCommand::Disconnect => {
                    ctx.passkey_gate_open = false;
                    ctx.passkey_confirm_open = false;
                    ctx.events.emit(BackendEvent::LoggedOut);
                }
                BackendCommand::Shutdown => {
                    ctx.call_alive.store(false, std::sync::atomic::Ordering::Relaxed);
                    return Ok(());
                }
                cmd => match dispatch(&mut ctx, cmd) {
                    Some(ArmFlow::Done) | None => {}
                    Some(ArmFlow::Continue) => continue,
                },
            }
        }
        ctx.call_alive.store(false, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// Records the recording chat-state and own-presence commands
/// in the fake's command log. The fake has no presence or
/// chat-state surface of its own, so the log is the whole
/// behavior: it is how app tests observe that the composer and
/// foreground lifecycles dispatched these commands.
fn log_presence_command(
    cmd: &BackendCommand,
    command_log: &Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
) {
    let line = match cmd {
        BackendCommand::SetRecording { chat_jid, recording } => {
            format!("recording:{chat_jid}:{recording}")
        }
        BackendCommand::SetOwnPresence { available } => format!("own_presence:{available}"),
        _ => return,
    };
    if let Some(log) = command_log {
        log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(line);
    }
}
