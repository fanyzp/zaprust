//! Removing a saved contact from the contact info dock:
//! the danger row (painted only for a session-saved
//! contact) and the confirmed dispatch. Free functions
//! over the app in their own module so `panel.rs` and
//! `dock.rs` stay within their fences; the behavior is
//! the ported PR's, unchanged.

use super::ProfileIntents;
use crate::state::{App, Notice};
use core::theme::Tokens;
use eframe::egui;

/// The Remove contact danger row of the contact info dock,
/// painted only for a saved contact: removing the saved
/// entry, the other half of saving a contact from the
/// new-chat form.
pub(super) fn remove_contact_row(
    ui: &mut egui::Ui,
    t: Tokens,
    saved: bool,
    intents: &mut ProfileIntents,
) {
    if saved
        && super::dock::dock_info_row(
            ui,
            t,
            None,
            &crate::i18n::t("profile.remove_contact"),
            None,
            None,
            t.danger,
        )
        .clicked()
    {
        intents.remove_contact = true;
    }
}

/// Whether the chat's person stands in the session's
/// saved-contact set, under the chat's own JID form or
/// the canonical form the saved reports key them by.
pub(crate) fn is_saved_contact(app: &App, chat_id: u64) -> bool {
    let Some(session) = &app.session.live else {
        return false;
    };
    let Some(jid) = session.jids.get(&chat_id) else {
        return false;
    };
    if session.saved_contacts.contains_key(jid) {
        return true;
    }
    session
        .saved_contact_forms
        .get(jid)
        .is_some_and(|canonical| session.saved_contacts.contains_key(canonical))
}

/// The phone number a contact removal names for a chat:
/// the user part of its phone-number JID, or of the
/// canonical saved form when the chat is addressed by a
/// non-number JID (the removal mutation is keyed by the
/// bare phone-number JID, like the save was).
pub(crate) fn contact_phone(app: &App, chat_id: u64) -> Option<String> {
    let session = app.session.live.as_ref()?;
    let jid = session.jids.get(&chat_id)?;
    if jid.ends_with("@s.whatsapp.net") {
        return Some(jid.split('@').next().unwrap_or("").to_owned());
    }
    session
        .saved_contact_forms
        .get(jid)
        .filter(|c| c.ends_with("@s.whatsapp.net"))
        .map(|c| c.split('@').next().unwrap_or("").to_owned())
}

/// Removes a saved contact after its confirmation: the
/// RemoveContact command goes out with a fresh removal
/// counter, and the pending record is what the outcome
/// events match against. A chat with no phone-number
/// form cannot name the mutation's key, so it answers
/// with an honest error instead of sending a removal
/// that could only fail.
pub(crate) fn remove_contact_confirmed(app: &mut App, chat_id: u64) {
    let Some(phone) = contact_phone(app, chat_id) else {
        app.shell.notice =
            Some(Notice::error("That contact has no phone number to remove.".to_owned()));
        return;
    };
    app.conversation.contact_remove_seq += 1;
    let request_id = app.conversation.contact_remove_seq;
    if app.send_backend_outcome(backend::BackendCommand::RemoveContact {
        phone: phone.clone(),
        request_id,
    }) {
        app.conversation.pending_contact_remove = Some((chat_id, phone, request_id));
    }
}
