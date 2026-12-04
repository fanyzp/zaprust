//! Confirmation-modal texts for removing a contact,
//! split out of `draw_ui_confirm` in `mod.rs` so that
//! function stays within its fence. The helper returns
//! the modal's (title, body, confirm label).

/// The Remove contact modal's texts.
pub(super) fn remove_contact_texts(name: &str) -> (String, String, String) {
    (
        crate::i18n::t("profile.remove_contact_title"),
        crate::i18n::tf("profile.remove_contact_body", "name", name),
        crate::i18n::t("common.remove"),
    )
}
