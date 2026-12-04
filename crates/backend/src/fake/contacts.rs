//! Fake contacts: the scripted directory and saved contacts.

use crate::{BackendCommand, BackendEvent, LiveChat, LiveChatKind, SavedContact};

use super::*;

/// The fake account's saved contacts: its scripted DM
/// partners under their fake names, the set the real backend
/// reports from its identity book at link time. The fake
/// roster is phone-form only, so no entry carries an
/// alternate JID form.
pub fn scripted_saved_contacts() -> Vec<SavedContact> {
    scripted_chats()
        .into_iter()
        .filter(|chat| chat.kind == LiveChatKind::Dm)
        // The fixture business is a shop the account holder
        // has not saved: its chat carries a name because the
        // business is verified, not because it sits in the
        // address book, and its script holds no reply from
        // the holder. That is the state the unknown-business
        // safety card exists for, so the fixture's saved set
        // leaves it out.
        .filter(|chat| !(business_fixture_enabled() && chat.jid == FAKE_BIZ_JID))
        .map(|chat| SavedContact { jid: chat.jid, name: chat.title, alt_jids: Vec::new() })
        .collect()
}

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_contacts(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
    let cmd = match super::directory::try_answer_identity_command(ctx, cmd) {
        Ok(()) => return Ok(ArmFlow::Done),
        Err(cmd) => cmd,
    };
    match cmd {
        BackendCommand::LookupContact { phone } => match crate::phone_digits(&phone) {
            None => ctx.events.emit(BackendEvent::ContactLookupFailed {
                phone,
                message: "That does not look like a phone number: \
                              use the full international format, digits only."
                    .to_owned(),
            }),
            Some(digits) => match ctx
                .saved_directory
                .get(&digits)
                .map(|(jid, name)| (jid.clone(), name.clone(), true))
                .or_else(|| {
                    super::directory::directory_person(&digits)
                        .map(|(jid, name)| (jid.to_owned(), name.to_owned(), false))
                }) {
                Some((jid, name, from_save)) => {
                    let mut chat = ctx.chat_state.get(&jid).cloned().unwrap_or_else(|| LiveChat {
                        jid: jid.clone(),
                        title: name.clone(),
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
                    // A contact saved this session resolves under its saved name even
                    // when the chat already exists in the scripted roster (a rename), the
                    // convergence the real backend's identity book produces.
                    if from_save {
                        chat.title = name;
                    }
                    ctx.events.emit(BackendEvent::ContactResolved { chat, alt_jid: None });
                }
                None => ctx.events.emit(BackendEvent::ContactNotFound { phone }),
            },
        },
        BackendCommand::SaveContact { phone, full_name, request_id, .. } => {
            match crate::phone_digits(&phone) {
                None => ctx.events.emit(BackendEvent::ContactSaveFailed {
                    phone,
                    message: "That does not look like a phone number: \
                              use the full international format, digits only."
                        .to_owned(),
                    request_id,
                }),
                Some(digits) => {
                    let jid = format!("{digits}@s.whatsapp.net");
                    ctx.removed_contacts.remove(&digits);
                    ctx.saved_directory.insert(digits, (jid, full_name));
                    ctx.events.emit(BackendEvent::ContactSaved { phone, request_id });
                    // The saved-contacts report the
                    // app-state echo produces on the
                    // real backend (see
                    // `saved_contacts_report`).
                    let contacts =
                        saved_contacts_report(&ctx.saved_directory, &ctx.removed_contacts);
                    ctx.events.emit(BackendEvent::SavedContacts { contacts });
                }
            }
        }
        BackendCommand::RemoveContact { phone, request_id } => {
            handle_remove_contact(ctx, phone, request_id);
        }
        BackendCommand::ResolveTitles { jids } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("resolve_titles:{}", jids.len()));
            }
            // The fake heals from its own scripted
            // roster: a reported chat whose scripted
            // title is a real name gets its rename.
            for jid in jids {
                if let Some(chat) = ctx.chat_state.get(&jid) {
                    let raw = chat.jid.split('@').next().unwrap_or("");
                    if !chat.title.is_empty() && chat.title != raw {
                        ctx.events.emit(BackendEvent::ChatRenamed {
                            chat_jid: jid,
                            title: chat.title.clone(),
                            authoritative: false,
                        });
                    }
                }
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}

/// The saved-contacts report the app-state echo produces
/// on the real backend: the scripted set minus session
/// removals, with the session's saves merged over it (a
/// save under a scripted number renames that person).
pub(super) fn saved_contacts_report(
    saved_directory: &std::collections::HashMap<String, (String, String)>,
    removed_contacts: &std::collections::HashSet<String>,
) -> Vec<SavedContact> {
    let mut contacts: Vec<SavedContact> = scripted_saved_contacts()
        .into_iter()
        .filter(|c| !removed_contacts.contains(c.jid.split('@').next().unwrap_or("")))
        .collect();
    for (saved_jid, saved_name) in saved_directory.values() {
        if let Some(row) = contacts.iter_mut().find(|c| &c.jid == saved_jid) {
            row.name = saved_name.clone();
        } else {
            contacts.push(SavedContact {
                jid: saved_jid.clone(),
                name: saved_name.clone(),
                alt_jids: Vec::new(),
            });
        }
    }
    contacts
}

/// Handles one RemoveContact command for the fake: a
/// number that is not a saved contact fails, a saved one
/// is dropped (a scripted one is remembered as removed so
/// later reports keep it out), and the outcome plus the
/// fresh saved-contacts report are emitted.
pub(super) fn handle_remove_contact(ctx: &mut FakeCtx<'_>, phone: String, request_id: u64) {
    match crate::phone_digits(&phone) {
        None => ctx.events.emit(BackendEvent::ContactRemoveFailed {
            phone,
            message: "That does not look like a phone number: \
                      use the full international format, digits only."
                .to_owned(),
            request_id,
        }),
        Some(digits) => {
            let jid = format!("{digits}@s.whatsapp.net");
            let was_saved_this_session = ctx.saved_directory.remove(&digits).is_some();
            let was_scripted = scripted_saved_contacts().iter().any(|c| c.jid == jid)
                && !ctx.removed_contacts.contains(&digits);
            if !was_saved_this_session && !was_scripted {
                ctx.events.emit(BackendEvent::ContactRemoveFailed {
                    phone,
                    message: "That contact is not saved.".to_owned(),
                    request_id,
                });
            } else {
                if was_scripted {
                    ctx.removed_contacts.insert(digits);
                }
                ctx.events.emit(BackendEvent::ContactRemoved { phone, request_id });
                // The saved-contacts report the app-state
                // echo produces on the real backend.
                let contacts = saved_contacts_report(&ctx.saved_directory, &ctx.removed_contacts);
                ctx.events.emit(BackendEvent::SavedContacts { contacts });
            }
        }
    }
}
