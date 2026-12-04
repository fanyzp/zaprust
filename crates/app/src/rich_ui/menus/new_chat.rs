//! The new-chat panel's split-out pieces: the picker
//! step's username lookup block, the panel's outcome
//! handling, and the picker's section and seed helpers.

use super::*;

/// The picker's username lookup block: a search typed as
/// a username offers the lookup in place, and the
/// checking, not-found, failed, and key-required states
/// paint under the search pill.
pub(super) fn username_lookup_block(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    new_chat: &mut crate::state::NewChatState,
    lookup_username: &mut bool,
    retry_username_key: &mut bool,
) {
    // A search typed as a username offers the username
    // lookup in place: the row names the handle as typed
    // and starts the resolution that opens the chat.
    let typed_username = new_chat.search.trim().to_owned();
    if typed_username.starts_with('@')
        && typed_username.len() > 1
        && new_chat.username_checking.is_none()
        && new_chat.username_key_required.is_none()
        && new_chat_action_row(
            ui,
            t,
            crate::icons::Icon::Plus,
            crate::icons::SIZE_MENU,
            &crate::i18n::tf("chats.message_username", "username", &typed_username),
        )
    {
        *lookup_username = true;
    }
    if new_chat.username_checking.is_some() {
        ui.add_space(SP_1);
        crate::widgets::loading_row(
            ui,
            &crate::i18n::t("chats.checking_username"),
            14.0,
            t.text_secondary,
        );
    }
    if let Some(username) = &new_chat.username_not_found {
        ui.add_space(SP_1);
        ui.label(
            RichText::new(crate::i18n::tf("chats.username_not_found", "username", username))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
    }
    if let Some(error) = &new_chat.username_error {
        ui.add_space(SP_1);
        ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
    }
    if let Some(username) = &new_chat.username_key_required {
        let username = username.clone();
        ui.add_space(SP_1);
        ui.label(
            RichText::new(crate::i18n::tf("chats.username_key_required", "username", &username))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        ui.add_space(SP_1);
        ui.horizontal(|ui| {
            crate::widgets::text_field(
                ui,
                t,
                &mut new_chat.username_key,
                &crate::i18n::t("chats.username_key_hint"),
                ui.available_width() - 90.0,
            );
            if crate::widgets::button(
                ui,
                t,
                &crate::i18n::t("chats.username_key_try"),
                crate::widgets::Btn::Secondary,
            )
            .clicked()
            {
                *retry_username_key = true;
            }
        });
    }
}

/// Applies the new-chat panel's gathered outcomes in the
/// panel's own order: the username lookups, the contact
/// form's message and save, the dialpad's confirm, then
/// back and close.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_new_chat_outcomes(
    app: &mut App,
    lookup_username: bool,
    retry_username_key: bool,
    message: bool,
    save: bool,
    dial_start: bool,
    back: bool,
    close: bool,
) {
    if lookup_username {
        let username = app.panels.new_chat.search.clone();
        app.start_username_lookup(username, false);
    }
    if retry_username_key {
        if let Some(username) = app.panels.new_chat.username_key_required.clone() {
            app.start_username_lookup(username, true);
        }
    }
    if message {
        app.do_new_contact_message();
    }
    if save {
        app.do_new_contact_save();
    }
    if dial_start {
        // The dialpad's confirm: the same start-by-number
        // lookup the contact form's Message action runs.
        app.do_new_contact_message();
    }
    if back {
        // Back abandons what the sub-step started: an
        // in-flight check or save loses its claim, so a
        // late outcome cannot open a chat or move the
        // picker after the user left the step.
        app.panels.new_chat.step = crate::state::NewChatStep::Picker;
        app.panels.new_chat.checking = None;
        app.panels.new_chat.saving = None;
        app.panels.new_chat.not_found = None;
        app.panels.new_chat.error = None;
        app.panels.new_chat.save_error = None;
    }
    if close {
        app.close_new_chat();
    }
}

/// The alphabetical section key for one picker contact:
/// '#' for a name starting with a digit or symbol (a
/// raw-number contact included), else the uppercased first
/// letter.
pub(crate) fn new_chat_section_key(name: &str) -> char {
    match name.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or('#'),
        _ => '#',
    }
}

/// The avatar color seed for a picker row: a stable hash of
/// the person's name and number, so a contact wears the
/// same disc color in every frame and session.
pub(crate) fn new_chat_seed(name: &str, phone: &str) -> u8 {
    let mut hash: u32 = 0;
    for byte in name.bytes().chain(phone.bytes()) {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(byte));
    }
    (hash % 251) as u8
}
