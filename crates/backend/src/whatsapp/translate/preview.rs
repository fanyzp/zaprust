//! The chat-list preview form of a group sender label: the
//! native list prefixes the push name of a sender who is not
//! a saved contact with "~" (the native reference shows
//! "~Dani Joest" and "~En" in group previews), while a saved
//! contact's preview prefix is the saved name itself, with
//! no marker. The distinction lives only in this book: the
//! label resolution collapses saved name, push name, and
//! number fallback into one string, so the preview form is
//! composed here, where the provenance still exists, and
//! only for the preview slot. The message sender label every
//! other surface reads (bubbles, quoted authors, receipts)
//! keeps the plain form.

use super::IdentityBook;

impl IdentityBook {
    /// The saved contact name for a JID, tried under the JID
    /// itself and under its counterpart form: the saved leg
    /// of [`IdentityBook::name_for`]. A candidate in the
    /// server-masked phone shape is not a name and is skipped.
    pub(super) fn saved_name_for(&self, jid: &str) -> Option<String> {
        let jid = &super::bare_jid(jid);
        if let Some(name) = self.saved.get(jid).filter(|n| !super::is_masked_phone_title(n)) {
            return Some(name.clone());
        }
        if let Some(other) = self.counterpart(jid) {
            if let Some(name) = self.saved.get(other).filter(|n| !super::is_masked_phone_title(n)) {
                return Some(name.clone());
            }
        }
        None
    }

    /// The push name for a JID, tried under the JID itself
    /// and under its counterpart form: the push leg of
    /// [`IdentityBook::name_for`], under the same masked
    /// shape rule as the saved leg.
    pub(super) fn push_name_for(&self, jid: &str) -> Option<String> {
        let jid = &super::bare_jid(jid);
        if let Some(name) = self.push.get(jid).filter(|n| !super::is_masked_phone_title(n)) {
            return Some(name.clone());
        }
        if let Some(other) = self.counterpart(jid) {
            if let Some(name) = self.push.get(other).filter(|n| !super::is_masked_phone_title(n)) {
                return Some(name.clone());
            }
        }
        None
    }

    /// The chat-list preview sender for one group message:
    /// the sender's resolved label, with the "~" prefix when
    /// the label is a push name of a sender the book holds no
    /// saved name for. A saved sender keeps the plain label
    /// (the saved name itself). A label that is the formatted
    /// phone number or the masked identifier is a fallback,
    /// not a push name, and keeps the plain form: the marker
    /// belongs to push names only. A sender with no JID at
    /// all has no provenance to judge, so its label stands
    /// as resolved.
    pub(super) fn preview_sender_label(&self, sender_jid: Option<&str>, label: &str) -> String {
        let Some(jid) = sender_jid else {
            return label.to_owned();
        };
        if self.saved_name_for(jid).is_some() {
            return label.to_owned();
        }
        if self.push_name_for(jid).is_some() {
            return format!("~{label}");
        }
        if self.phone_for(jid).as_deref() == Some(label) || super::masked_user_part(jid) == label {
            return label.to_owned();
        }
        format!("~{label}")
    }

    /// The preview sender slot of a chat upsert: the label
    /// composed by [`IdentityBook::preview_sender_label`] and
    /// flattened to the preview's one-line form, or `None`
    /// when the message carries no sender label (an own
    /// message, whose row paints delivery ticks instead).
    pub(super) fn preview_sender(
        &self,
        sender_jid: Option<&str>,
        label: Option<&str>,
    ) -> Option<String> {
        label.map(|s| core::model::flatten_preview(&self.preview_sender_label(sender_jid, s)))
    }
}

#[cfg(test)]
#[path = "tests/preview_sender_tests.rs"]
mod preview_sender_tests;

impl IdentityBook {
    /// Moves the saved names a pairing change displaces, so
    /// no name is dropped and no number keeps naming the
    /// wrong person: a name standing under a number whose
    /// LID changed hands follows its person under their old
    /// LID, and a name under the LID's retired number follows
    /// the person to the new number, unless that number
    /// already holds a name of its own, in which case the
    /// moved name stays reachable under the person's LID
    /// instead of being dropped entirely. Reports whether
    /// any saved entry moved.
    pub(super) fn move_displaced_saved(
        &mut self,
        lid: &str,
        pn: &str,
        prev_pn: &Option<String>,
        prev_lid: &Option<String>,
    ) -> bool {
        let mut saved_moved = false;
        if let Some(old_lid) = prev_lid {
            if old_lid != lid {
                if let Some(name) = self.saved.remove(pn) {
                    self.saved.entry(old_lid.to_owned()).or_insert(name);
                    saved_moved = true;
                }
            }
        }
        if let Some(old_pn) = prev_pn {
            if old_pn != pn {
                if let Some(name) = self.saved.remove(old_pn) {
                    if self.saved.contains_key(pn) {
                        self.saved.entry(lid.to_owned()).or_insert(name);
                    } else {
                        self.saved.insert(pn.to_owned(), name);
                    }
                    saved_moved = true;
                }
            }
        }
        saved_moved
    }
}
