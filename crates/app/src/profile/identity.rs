//! Contact identity support for the profile dock: the
//! fetch-once dispatch of a contact's About and public
//! identity, the username the identity carries for the
//! dock's user body, the `@username` line, and the
//! phone-number block.

use super::ProfileKind;
use crate::state::App;
use crate::theme::{rgb, SP_1, SP_3};
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// Queues the fetch-once asks for a user chat's About and
/// public identity (each marked before it is queued, so
/// the dock asks once per contact per session), and
/// resolves the contact's username from the identity
/// fetched so far, for the dock's user body.
pub(super) fn contact_username_fetch(
    app: &mut App,
    kind: ProfileKind,
    user_id_line: &Option<String>,
    dock_commands: &mut Vec<backend::BackendCommand>,
) -> Option<String> {
    if kind == ProfileKind::User && app.session.live_mode {
        if let Some(jid) = user_id_line {
            if app.session.contact_about_requested.insert(jid.clone()) {
                dock_commands
                    .push(backend::BackendCommand::FetchContactAbout { chat_jid: jid.clone() });
            }
            if app.session.contact_info_requested.insert(jid.clone()) {
                dock_commands
                    .push(backend::BackendCommand::FetchContactInfo { chat_jid: jid.clone() });
            }
        }
    }
    // The contact's username from the fetched public
    // identity, shown under the identifier line in the
    // display form (the stored value carries no `@`).
    if kind == ProfileKind::User {
        user_id_line
            .as_ref()
            .and_then(|jid| app.session.contact_info.get(jid))
            .and_then(|info| info.username.clone())
    } else {
        None
    }
}

/// Sends one dock-queued contact fetch (About or public
/// identity), releasing its fetch-once mark when the
/// dispatch never left, so a later dock opening asks
/// again. Returns the command back when it is not a
/// contact fetch, for the caller's own dispatch.
pub(super) fn dispatch_contact_fetch(
    app: &mut App,
    cmd: backend::BackendCommand,
) -> Option<backend::BackendCommand> {
    if let backend::BackendCommand::FetchContactAbout { chat_jid } = &cmd {
        let chat_jid = chat_jid.clone();
        if !app.send_backend_outcome(cmd) {
            app.session.contact_about_requested.remove(&chat_jid);
        }
        return None;
    }
    if let backend::BackendCommand::FetchContactInfo { chat_jid } = &cmd {
        let chat_jid = chat_jid.clone();
        if !app.send_backend_outcome(cmd) {
            app.session.contact_info_requested.remove(&chat_jid);
        }
        return None;
    }
    Some(cmd)
}

/// The contact's `@username` line under the identifier
/// block, in the display form (the stored value carries
/// no `@`).
pub(super) fn username_line(ui: &mut egui::Ui, t: Tokens, username: &str) {
    ui.add_space(SP_1);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(format!("@{username}")).size(12.0).color(rgb(t.text_faint)));
    });
}

/// The phone-number block under a contact's name: the small
/// "Phone number" caption and the number itself, at the dock's
/// left edge the way the native contact info panel prints it.
/// The number is the user part of the chat's live JID; demo
/// chats carry no address, so the block is absent there rather
/// than invented.
pub(super) fn phone_block(ui: &mut egui::Ui, t: Tokens, jid: &str) {
    let number = jid.split(['@', ':']).next().unwrap_or(jid);
    let formatted = if number.starts_with('+') || !number.chars().all(|c| c.is_ascii_digit()) {
        number.to_owned()
    } else {
        format!("+{number}")
    };
    ui.add_space(SP_3);
    ui.label(
        RichText::new(crate::i18n::t("profile.phone_number"))
            .size(12.0)
            .color(rgb(t.text_secondary)),
    );
    ui.add_space(SP_1);
    ui.label(RichText::new(formatted).size(14.0).color(rgb(t.text_primary)));
}
