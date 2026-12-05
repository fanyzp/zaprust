//! Fake profile and privacy fixtures and command handlers.

use crate::{BackendCommand, BackendEvent, LiveChatKind, OwnProfile};

use super::*;

/// The fake account's privacy settings at link time, spelled
/// the way the real backend's `privacy_map` reports them. The
/// run loop keeps the live copy: SetPrivacy mutates it and the
/// full map is re-emitted, mirroring the real backend's
/// refetch-after-change.
pub(super) fn baseline_privacy_state() -> std::collections::BTreeMap<String, String> {
    let mut privacy = std::collections::BTreeMap::new();
    privacy.insert("last".to_owned(), "contacts".to_owned());
    privacy.insert("online".to_owned(), "match_last_seen".to_owned());
    privacy.insert("profile".to_owned(), "contacts".to_owned());
    privacy.insert("status".to_owned(), "contacts".to_owned());
    privacy.insert("groupadd".to_owned(), "contacts".to_owned());
    privacy.insert("readreceipts".to_owned(), "all".to_owned());
    // The categories the Privacy page has no row for are part
    // of the account state too: the real backend's `privacy_map` carries them, so the fake's baseline does as well.
    privacy.insert("calladd".to_owned(), "known".to_owned());
    privacy.insert("messages".to_owned(), "contacts".to_owned());
    privacy.insert("defense".to_owned(), "off".to_owned());
    privacy
}

/// The fake account's own profile at link time. The run loop
/// keeps the live copy: UpdateOwnProfile mutates the given
/// fields and the full profile is re-emitted, mirroring the
/// real backend's re-read after a change.
pub(super) fn baseline_own_profile() -> OwnProfile {
    OwnProfile {
        name: "Fake User".to_owned(),
        // The fake publishes its own addresses like the real backend does, so the app's exact-address self chat
        // matching runs in test mode too.
        jid: FAKE_OWN_JID.to_owned(),
        lid: FAKE_OWN_LID.to_owned(),
        about: "Available (test account)".to_owned(),
        photo: None,
    }
}

/// The fake's scripted About for one contact: the scripted
/// direct-chat partners carry an About; anyone else answers
/// empty, the same shape as a real contact with none set.
/// The two easter-egg partners carry their own.
fn scripted_about(ctx: &FakeCtx<'_>, chat_jid: &str) -> String {
    let known_dm = ctx.chat_state.get(chat_jid).is_some_and(|c| c.kind == LiveChatKind::Dm);
    if chat_jid == FAKE_DEXTER_JID {
        "Blood spatter analyst, Miami Metro PD. \
         Out on the water most weekends."
            .to_owned()
    } else if chat_jid == FAKE_MALVO_JID {
        "I help people with problems. Risk, insurance, that sort of thing.".to_owned()
    } else if known_dm {
        "Available (test contact)".to_owned()
    } else {
        String::new()
    }
}

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_profile(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::SetPrivacy { category, value } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("privacy:{category}={value}"));
            }
            ctx.privacy_state.insert(category, value);
            ctx.events.emit(BackendEvent::PrivacyState(ctx.privacy_state.clone()));
        }
        BackendCommand::SetPrivacyExceptions { category, jids } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("privacy_exceptions:{category}:{}", jids.len()));
            }
            // Mirrors the real backend: contact_blacklist, the confirmed list under `{category}_exceptions`, re-emitted.
            ctx.privacy_state.insert(format!("{category}_exceptions"), jids.join(","));
            ctx.privacy_state.insert(category, "contact_blacklist".to_owned());
            ctx.events.emit(BackendEvent::PrivacyState(ctx.privacy_state.clone()));
        }
        BackendCommand::ResyncAppState => {
            resync::handle(ctx);
        }
        BackendCommand::FetchOwnProfile => {
            ctx.events.emit(BackendEvent::OwnProfile(ctx.own_profile_state.clone()));
        }
        BackendCommand::UpdateOwnProfile { name, about, photo } => {
            if let Some(log) = &ctx.command_log {
                let mut log = log.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(name) = &name {
                    log.push(format!("profile:name={name}"));
                }
                if let Some(about) = &about {
                    log.push(format!("profile:about={about}"));
                }
                if let Some(photo) = &photo {
                    match photo {
                        Some(bytes) => log.push(format!("profile:photo=set:{}", bytes.len())),
                        None => log.push("profile:photo=remove".to_owned()),
                    }
                }
            }
            // Mirrors the real backend (and the library behind it): an empty name is refused before
            // anything is applied, the failure is reported, and the unchanged profile is re-emitted so the UI reconciles with what was kept.
            if name.as_deref().is_some_and(|n| n.trim().is_empty()) {
                ctx.events.emit(BackendEvent::OwnProfileSaveFailed {
                    message: "Profile change failed: the name cannot be empty.".to_owned(),
                });
                ctx.events.emit(BackendEvent::OwnProfile(ctx.own_profile_state.clone()));
            } else {
                if let Some(name) = name {
                    ctx.own_profile_state.name = name.trim().to_owned();
                }
                if let Some(about) = about {
                    ctx.own_profile_state.about = about.trim().to_owned();
                }
                if let Some(photo) = photo {
                    ctx.own_profile_state.photo = photo;
                }
                ctx.events.emit(BackendEvent::OwnProfile(ctx.own_profile_state.clone()));
            }
        }
        BackendCommand::SetLinkPreviews { enabled } => {
            // The fake never fetches a page (demo mode is offline by construction), so the flag is only
            // recorded like the other preference commands: the app's plumbing is exercised, nothing is generated.
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("link_previews:{enabled}"));
            }
            // The real backend hears its own change back through app-state sync; the fake answers with
            // the same event so the app's adoption path runs
            // in demo mode too.
            ctx.events.emit(BackendEvent::LinkPreviewsChanged { enabled });
        }
        BackendCommand::FetchVerifiedName { jid } => {
            // The scripted business holds a certified
            // name under its gate; nothing else in the
            // fake roster holds one.
            let name = if business_fixture_enabled() && jid == FAKE_BIZ_JID {
                Some("Bumi Roast Coffee".to_owned())
            } else {
                None
            };
            ctx.events.emit(BackendEvent::VerifiedNameResult { jid, name });
        }
        BackendCommand::FetchContactAbout { chat_jid } => {
            let about = scripted_about(ctx, &chat_jid);
            ctx.events.emit(BackendEvent::ContactAbout { chat_jid, about });
        }
        BackendCommand::FetchContactsAbout { jids } => {
            // The bulk answer carries only the contacts
            // holding an About, the real backend's shape.
            let abouts: Vec<(String, String)> = jids
                .iter()
                .map(|jid| (jid.clone(), scripted_about(ctx, jid)))
                .filter(|(_, about)| !about.is_empty())
                .collect();
            ctx.events.emit(BackendEvent::ContactsAbout { abouts });
        }
        BackendCommand::FetchAvatar { jid, .. } => {
            // A group picture changed this session wins
            // over the defaults below: it is the state
            // the change command left behind.
            if let Some(changed) = ctx.group_picture_state.get(&jid) {
                match changed {
                    Some(bytes) => ctx.events.emit(BackendEvent::AvatarBytes {
                        jid,
                        picture_id: Some("fake-picture-set".to_owned()),
                        bytes: bytes.clone(),
                    }),
                    None => ctx.events.emit(BackendEvent::AvatarMissing { jid }),
                }
                return Ok(ArmFlow::Continue);
            }
            // The demo world has pictures for everyone;
            // the deterministic test world has none, so
            // tests see the honest negative path.
            if ctx.demo_script {
                let bytes = fixture_png(&jid);
                ctx.events.emit(BackendEvent::AvatarBytes {
                    jid,
                    picture_id: Some("fake-picture".to_owned()),
                    bytes,
                });
            } else {
                ctx.events.emit(BackendEvent::AvatarMissing { jid });
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
