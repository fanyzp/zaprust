//! The info dock's drilled sub-pages that are not shared
//! panels: this chat's starred messages and the chat lock
//! page. Native drills both inside the dock (a back arrow
//! returns to the info body); they used to leave the dock
//! entirely (the global starred screen) or flip in place
//! with no page at all (chat lock).

use super::dock::{dock_prose, dock_separator, dock_toggle_row};
use crate::icons::Icon;
use crate::theme::{rgb, SP_2, SP_3, SP_SECTION, TEXT_BODY};
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// What a dock sub-page asks the panel to do after it draws.
#[derive(Default)]
pub(super) struct DockSubpageActions {
    /// A starred entry was clicked: locate this message in
    /// the conversation and close the dock onto it.
    pub open_message: Option<u64>,
}

/// The starred-messages page of the dock: the starred
/// entries of this chat only, newest first, from the same
/// source the profile body counts. A click lands in
/// `actions.open_message`; the panel locates the message
/// and closes the dock, the way the global starred panel's
/// rows behave for the already-open chat.
pub(super) fn starred_dock_body(
    ui: &mut egui::Ui,
    t: Tokens,
    messages: &[core::model::Message],
    actions: &mut DockSubpageActions,
) {
    let entries: Vec<&core::model::Message> = core::filter::starred_in_messages(messages);
    if entries.is_empty() {
        ui.add_space(SP_SECTION);
        dock_prose(ui, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("profile.starred_empty"))
                    .size(12.5)
                    .color(rgb(t.text_secondary)),
            );
        });
        return;
    }
    ui.add_space(SP_2);
    for (i, msg) in entries.iter().enumerate() {
        if i > 0 {
            dock_separator(ui, t);
        }
        if starred_entry_row(ui, t, msg) {
            actions.open_message = Some(msg.id);
        }
    }
}

/// One starred entry: the sender and date line, then the
/// message text. Returns whether the row was clicked.
fn starred_entry_row(ui: &mut egui::Ui, t: Tokens, msg: &core::model::Message) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 58.0), egui::Sense::click());
    let base = super::dock::dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("dock_starred", msg.id), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("dock_starred", msg.id), resp.is_pointer_button_down_on());
    if press > 0.001 {
        let fill = core::theme::mix(base, core::theme::pressed_step(base), press);
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            rgb(fill),
        );
    } else if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            rgb(fill),
        );
    }
    let sender = msg.sender.clone().unwrap_or_else(|| crate::i18n::t("profile.you"));
    let meta = format!("{}  ·  {}", sender, crate::starred::compact_date(msg));
    ui.painter().text(
        egui::pos2(rect.left() + 16.0, rect.top() + 12.0),
        egui::Align2::LEFT_CENTER,
        meta,
        egui::FontId::proportional(11.5),
        rgb(t.text_secondary),
    );
    // The row's text is the global Starred panel's snippet,
    // not the raw body: a deleted or view-once message keeps
    // its surviving body in the field, and painting it here
    // would undo the redaction the panel applies.
    let mut job = egui::text::LayoutJob::single_section(
        crate::starred::snippet(msg),
        egui::TextFormat {
            font_id: crate::theme::medium(TEXT_BODY),
            color: rgb(t.text_primary),
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
        egui::TextWrapMode::Truncate,
        (width - 32.0).max(0.0),
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        egui::pos2(rect.left() + 16.0, rect.top() + 24.0),
        galley,
        rgb(t.text_primary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The chat lock page of the dock: the explanation of what
/// the lock does in this client, then the switch row. The
/// switch flips through `intents.toggle_lock`, the same lock
/// entry point every surface uses (it runs the create-code
/// prompt first when no lock code exists).
pub(super) fn chat_lock_body(
    ui: &mut egui::Ui,
    t: Tokens,
    locked: bool,
    intents: &mut super::ProfileIntents,
) {
    ui.add_space(SP_3);
    dock_prose(ui, |ui| {
        ui.label(
            RichText::new(crate::i18n::t("profile.chat_lock_body"))
                .size(12.5)
                .color(rgb(t.text_secondary)),
        );
    });
    ui.add_space(SP_SECTION);
    if dock_toggle_row(
        ui,
        t,
        Some((Icon::Shield, t.text_secondary)),
        &crate::i18n::t("profile.chat_lock"),
        locked,
    ) {
        intents.toggle_lock = true;
    }
}
