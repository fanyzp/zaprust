//! Fake contacts: the scripted directory and saved contacts.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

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
        .map(|chat| SavedContact { jid: chat.jid, name: chat.title, alt_jids: Vec::new() })
        .collect()
}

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

pub(super) fn try_handle_contacts(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::LookupContact { phone } => match crate::phone_digits(&phone) {
            None => ctx.events.emit(BackendEvent::ContactLookupFailed {
                phone,
                message: "That does not look like a phone number: \
                              use the full international format, digits only."
                    .to_owned(),
            }),
            Some(digits) => match ctx.saved_directory
                .get(&digits)
                .map(|(jid, name)| (jid.clone(), name.clone(), true))
                .or_else(|| {
                    directory_person(&digits)
                        .map(|(jid, name)| (jid.to_owned(), name.to_owned(), false))
                }) {
                Some((jid, name, from_save)) => {
                    let mut chat =
                        ctx.chat_state.get(&jid).cloned().unwrap_or_else(|| LiveChat {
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
                    // A contact saved this session
                    // resolves under its saved name even
                    // when the chat already exists in the
                    // scripted roster (a rename), the
                    // convergence the real backend's
                    // identity book produces.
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
                    ctx.saved_directory.insert(digits, (jid, full_name));
                    ctx.events.emit(BackendEvent::ContactSaved { phone, request_id });
                    // The saved-contacts report the
                    // app-state echo produces on the real
                    // backend: the scripted set with the
                    // session's saves merged over it (a
                    // save under a scripted number renames
                    // that person).
                    let mut contacts = scripted_saved_contacts();
                    for (saved_jid, saved_name) in ctx.saved_directory.values() {
                        if let Some(row) = contacts.iter_mut().find(|c| &c.jid == saved_jid)
                        {
                            row.name = saved_name.clone();
                        } else {
                            contacts.push(SavedContact {
                                jid: saved_jid.clone(),
                                name: saved_name.clone(),
                                alt_jids: Vec::new(),
                            });
                        }
                    }
                    ctx.events.emit(BackendEvent::SavedContacts { contacts });
                }
            }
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
