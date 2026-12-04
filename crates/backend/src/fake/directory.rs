//! The fake's contact directories (number and username)
//! and the answers to the contact identity commands: the
//! public-identity fetch and the username lookup.

use super::{FAKE_BIZ_JID, FAKE_DEXTER_JID, FAKE_DM_JID, FAKE_MALVO_JID};
use crate::{BackendEvent, EventSink, LiveChat, LiveChatKind};

/// The fake's contact directory for number lookups: the numbers
/// test mode knows, mapped to the person behind them. Sarah is
/// already a roster chat; Emma and Mike resolve to chats the
/// roster does not have yet.
pub(super) fn directory_person(digits: &str) -> Option<(&'static str, &'static str)> {
    match digits {
        "10000000001" => Some(("10000000001@s.whatsapp.net", "Sarah Miller")),
        "10000000004" => Some(("10000000004@s.whatsapp.net", "Mike Johnson")),
        "10000000007" => Some(("10000000007@s.whatsapp.net", "Emma Wilson")),
        _ => None,
    }
}

/// The fake's username directory for username lookups: the
/// handles test mode knows, mapped to the person behind
/// them. Sarah and Dexter are roster chats; Emma resolves
/// to a chat the roster does not have yet.
fn username_person(handle: &str) -> Option<(&'static str, &'static str)> {
    match handle {
        "sarah.miller" => Some((FAKE_DM_JID, "Sarah Miller")),
        "emma.wilson" => Some(("10000000007@s.whatsapp.net", "Emma Wilson")),
        "dexter.morgan" => Some((FAKE_DEXTER_JID, "Dexter Morgan")),
        _ => None,
    }
}

/// The handle whose account protects its username with a
/// key in test mode: without the key the lookup answers
/// key-required; with [`FAKE_USERNAME_KEY`] it resolves.
pub const FAKE_LOCKED_HANDLE: &str = "locked.handle";
/// The username key of [`FAKE_LOCKED_HANDLE`].
pub const FAKE_USERNAME_KEY: &str = "1234";

/// The username the fake reports for one JID, when the
/// person behind it has one in test mode.
fn username_for_jid(jid: &str) -> Option<&'static str> {
    match jid {
        FAKE_DM_JID => Some("sarah.miller"),
        FAKE_DEXTER_JID => Some("dexter.morgan"),
        FAKE_MALVO_JID => Some("lorne.malvo"),
        _ => None,
    }
}

/// Answers the fake's public-identity fetch for one
/// contact from the directory fixtures: a roster DM (or
/// the business fixture) answers with its identity, any
/// other address with no entry. `failed` is the caller's
/// injected-failure roll for this command.
pub(super) fn answer_fetch_contact_info(
    events: &EventSink,
    chat_state: &std::collections::HashMap<String, LiveChat>,
    demo_script: bool,
    failed: bool,
    chat_jid: String,
) {
    if failed {
        events.emit(BackendEvent::ContactInfoFailed {
            chat_jid,
            message: "Could not load the contact info: connection lost".to_owned(),
        });
    } else {
        let known_dm = chat_state.get(&chat_jid).is_some_and(|c| c.kind == LiveChatKind::Dm);
        let is_business = super::business_fixture_enabled() && chat_jid == FAKE_BIZ_JID;
        let info = if known_dm || is_business {
            let about = if chat_jid == FAKE_DEXTER_JID {
                Some(
                    "Blood spatter analyst, Miami Metro PD. \
                     Out on the water most weekends."
                        .to_owned(),
                )
            } else if chat_jid == FAKE_MALVO_JID {
                Some("I help people with problems. Risk, insurance, that sort of thing.".to_owned())
            } else if is_business {
                None
            } else {
                Some("Available (test contact)".to_owned())
            };
            Some(crate::ContactUserInfo {
                pn_jid: Some(chat_jid.clone()),
                lid: None,
                about,
                picture_id: if demo_script { Some("fake-picture".to_owned()) } else { None },
                is_business,
                verified_name: if is_business {
                    Some("Bumi Roast Coffee".to_owned())
                } else {
                    None
                },
                username: username_for_jid(&chat_jid).map(str::to_owned),
                jid: chat_jid.clone(),
            })
        } else {
            None
        };
        events.emit(BackendEvent::ContactInfo { chat_jid, info });
    }
}

/// Answers the fake's public-identity fetch from a
/// handler context: rolls the caller's injected failure
/// for the command and answers from the fixtures.
pub(super) fn answer_fetch_contact_info_ctx(ctx: &mut super::FakeCtx<'_>, chat_jid: String) {
    let failed = super::take_failure(&mut ctx.fail_next, "FetchContactInfo");
    answer_fetch_contact_info(&ctx.events, &ctx.chat_state, ctx.demo_script, failed, chat_jid);
}

/// Answers one of the fake's contact identity commands
/// (the public-identity fetch or the username lookup)
/// from a handler context, returning any other command
/// to the caller untouched.
#[allow(clippy::result_large_err)]
pub(super) fn try_answer_identity_command(
    ctx: &mut super::FakeCtx<'_>,
    cmd: crate::BackendCommand,
) -> Result<(), crate::BackendCommand> {
    match cmd {
        crate::BackendCommand::FetchContactInfo { chat_jid } => {
            answer_fetch_contact_info_ctx(ctx, chat_jid);
        }
        crate::BackendCommand::LookupUsername { username, username_key } => {
            answer_lookup_username(&ctx.events, &ctx.chat_state, username, username_key);
        }
        other => return Err(other),
    }
    Ok(())
}

/// Answers the fake's username lookup from the username
/// directory: a known handle resolves, the key-protected
/// handle withholds its identity until the key matches,
/// a malformed handle fails, and any other handle is a
/// plain not-found.
pub(super) fn answer_lookup_username(
    events: &EventSink,
    chat_state: &std::collections::HashMap<String, LiveChat>,
    username: String,
    username_key: Option<String>,
) {
    let handle = username.trim().trim_start_matches('@').to_lowercase();
    let bare_len = handle.chars().count();
    if !(3..=35).contains(&bare_len) {
        events.emit(BackendEvent::UsernameLookupFailed {
            username,
            message: "That does not look like a username: \
                      usernames are 3 to 35 characters."
                .to_owned(),
        });
    } else if handle == FAKE_LOCKED_HANDLE && username_key.as_deref() != Some(FAKE_USERNAME_KEY) {
        events.emit(BackendEvent::UsernameKeyRequired {
            username,
            server_username: Some(handle.clone()),
        });
    } else {
        let person = if handle == FAKE_LOCKED_HANDLE {
            Some(("10000000004@s.whatsapp.net", "Mike Johnson"))
        } else {
            username_person(&handle)
        };
        match person {
            Some((jid, name)) => {
                let chat = chat_state.get(jid).cloned().unwrap_or_else(|| LiveChat {
                    jid: jid.to_owned(),
                    title: name.to_owned(),
                    kind: LiveChatKind::Dm,
                    preview: String::new(),
                    preview_sender: None,
                    timestamp: 0,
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
                });
                events.emit(BackendEvent::ContactResolved { chat, alt_jid: None });
            }
            None => events.emit(BackendEvent::UsernameNotFound { username }),
        }
    }
}
