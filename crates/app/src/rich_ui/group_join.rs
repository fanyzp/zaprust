//! The join-by-link dialog's behavior: the two-step join
//! action (fetch the invite preview first, join second)
//! and the preview the dialog paints for the typed link.

use eframe::egui::{self, RichText};

use crate::theme::{rgb, SP_1};

/// The join dialog's action. The first press fetches the
/// invite preview (what the link points at, like the
/// official client shows before a join) and keeps the
/// dialog open; pressing again with the preview for this
/// exact link showing sends the join. Returns true when
/// the dialog can close (the joined group arrives as a
/// chat upsert; failures surface as backend error
/// notices).
pub(crate) fn do_join_group(app: &mut crate::state::App) -> bool {
    let link = app.panels.groups.join_link_input.trim().to_owned();
    if link.is_empty() {
        app.panels.groups.join_link_error = Some(crate::i18n::t("groups.join_empty"));
        return false;
    }
    let previewed =
        app.panels.groups.join_preview.as_ref().is_some_and(|(for_link, _, _)| *for_link == link);
    if !previewed {
        if !app.send_backend_outcome(backend::BackendCommand::FetchGroupInviteInfo { link }) {
            return false;
        }
        app.panels.groups.join_link_error = None;
        return false;
    }
    if !app.send_backend_outcome(backend::BackendCommand::JoinGroupByLink { link }) {
        return false;
    }
    app.panels.groups.join_link_error = None;
    app.panels.groups.join_link_input.clear();
    app.panels.groups.join_preview = None;
    true
}

/// Paints the invite preview for the link currently typed
/// into the join dialog, when the backend has reported one
/// for exactly that link: the group's name and its member
/// count.
pub(crate) fn draw_join_preview(
    app: &crate::state::App,
    t: core::theme::Tokens,
    ui: &mut egui::Ui,
) {
    if let Some((for_link, title, member_count)) = &app.panels.groups.join_preview {
        if *for_link == app.panels.groups.join_link_input.trim() {
            ui.add_space(SP_1);
            ui.label(RichText::new(title.clone()).size(13.0).strong().color(rgb(t.text_primary)));
            ui.label(
                RichText::new(crate::i18n::tf(
                    "groups.join_preview_members",
                    "count",
                    &member_count.to_string(),
                ))
                .size(11.0)
                .color(rgb(t.text_secondary)),
            );
        }
    }
}
