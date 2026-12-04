//! Contact save-failure and removal outcome handlers,
//! split out of `profile.rs`'s `try_apply` so that
//! function stays within its fence. Free functions over
//! the app; the behavior is the ported PR's, unchanged.

use crate::state::{App, Notice};

/// A contact save failed: only the form's own outstanding
/// save moves, and the failure lands in the form's error
/// slot. (Moved out of `try_apply` unchanged.)
pub(super) fn apply_contact_save_failed(
    app: &mut App,
    phone: String,
    message: String,
    request_id: u64,
) {
    if app.panels.new_chat.saving.as_ref().map(|(p, id)| (p.as_str(), *id))
        == Some((phone.as_str(), request_id))
    {
        app.panels.new_chat.saving = None;
        app.panels.new_chat.save_error = Some(message);
    }
}

/// A saved contact was removed: only the dock's own
/// outstanding removal moves: the saved entry leaves the
/// session's copy at once (the backend's next
/// saved-contacts report replaces the copy whole and
/// agrees), and the success is spoken.
pub(super) fn apply_contact_removed(app: &mut App, phone: String, request_id: u64) {
    if app.conversation.pending_contact_remove.as_ref().map(|(_, p, id)| (p.as_str(), *id))
        == Some((phone.as_str(), request_id))
    {
        app.conversation.pending_contact_remove = None;
        if let Some(session) = &mut app.session.live {
            let jid = format!("{phone}@s.whatsapp.net");
            // The saved set is keyed by the person's
            // canonical form, which the form map resolves
            // the phone JID to: a contact the report keyed
            // by its LID stands under that LID, so the
            // canonical key goes too, not just the phone
            // form the removal named.
            let canonical = session.saved_contact_forms.get(&jid).cloned();
            session.saved_contacts.remove(&jid);
            if let Some(canonical) = &canonical {
                session.saved_contacts.remove(canonical);
            }
            let alts: Vec<String> = session
                .saved_contact_forms
                .iter()
                .filter(|(_, canonical)| *canonical == &jid)
                .map(|(form, _)| form.clone())
                .collect();
            for form in alts {
                session.saved_contacts.remove(&form);
            }
        }
        app.shell.notice = Some(Notice::info(crate::i18n::t("notice.contact_removed")));
    }
}

/// Removing a saved contact failed: only the dock's own
/// outstanding removal moves, and the failure is spoken
/// without dropping anything.
pub(super) fn apply_contact_remove_failed(
    app: &mut App,
    phone: String,
    message: String,
    request_id: u64,
) {
    if app.conversation.pending_contact_remove.as_ref().map(|(_, p, id)| (p.as_str(), *id))
        == Some((phone.as_str(), request_id))
    {
        app.conversation.pending_contact_remove = None;
        app.shell.notice = Some(Notice::error(crate::live::human_error(&message)));
    }
}
