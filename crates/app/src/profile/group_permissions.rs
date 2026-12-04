//! The group profile dock's permission rows: the five
//! group permission switches (who can add members, who can
//! share the invite link, frequently-forwarded restrictions,
//! admin review, and limit sharing), drawn for admins only.

use eframe::egui::{self, RichText};

use crate::theme::rgb;

/// Draws the group permission switches for one group into
/// the profile dock. Each switch sends its setter command;
/// the backend's `GroupPermissionsState` answer is what
/// moves the switch on screen.
pub(crate) fn draw_group_permission_rows(
    app: &mut crate::state::App,
    chat_id: u64,
    t: core::theme::Tokens,
    ui: &mut egui::Ui,
) {
    // Group permissions (admin-only:
    // the rows follow the same gate
    // as the reported-messages section
    // below, so a non-admin is never
    // offered a switch the server
    // would reject).
    if app.panels.groups.own_admin.get(&chat_id).copied().unwrap_or(false) {
        let perms = app.panels.groups.permissions.get(&chat_id).copied().unwrap_or_default();
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut on = perms.member_add_admins_only;
                crate::widgets::switch(ui, &mut on, t);
                if on != perms.member_add_admins_only {
                    if let Some(jid) = app.live_jid(chat_id) {
                        app.send_backend(backend::BackendCommand::SetGroupMemberAddMode {
                            chat_jid: jid,
                            admins_only: on,
                        });
                    }
                }
                ui.label(
                    RichText::new(crate::i18n::t("profile.add_members_admins"))
                        .size(12.0)
                        .color(rgb(t.text_primary)),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut on = perms.member_link_admins_only;
                crate::widgets::switch(ui, &mut on, t);
                if on != perms.member_link_admins_only {
                    if let Some(jid) = app.live_jid(chat_id) {
                        app.send_backend(backend::BackendCommand::SetGroupMemberLinkMode {
                            chat_jid: jid,
                            admins_only: on,
                        });
                    }
                }
                ui.label(
                    RichText::new(crate::i18n::t("profile.share_link_admins"))
                        .size(12.0)
                        .color(rgb(t.text_primary)),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut on = perms.no_frequently_forwarded;
                crate::widgets::switch(ui, &mut on, t);
                if on != perms.no_frequently_forwarded {
                    if let Some(jid) = app.live_jid(chat_id) {
                        app.send_backend(backend::BackendCommand::SetGroupNoFrequentlyForwarded {
                            chat_jid: jid,
                            restrict: on,
                        });
                    }
                }
                ui.label(
                    RichText::new(crate::i18n::t("profile.no_frequently_forwarded"))
                        .size(12.0)
                        .color(rgb(t.text_primary)),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut on = perms.allow_admin_reports;
                crate::widgets::switch(ui, &mut on, t);
                if on != perms.allow_admin_reports {
                    if let Some(jid) = app.live_jid(chat_id) {
                        app.send_backend(backend::BackendCommand::SetGroupAllowAdminReports {
                            chat_jid: jid,
                            allow: on,
                        });
                    }
                }
                ui.label(
                    RichText::new(crate::i18n::t("profile.admin_reports"))
                        .size(12.0)
                        .color(rgb(t.text_primary)),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut on = perms.limit_sharing;
                crate::widgets::switch(ui, &mut on, t);
                if on != perms.limit_sharing {
                    if let Some(jid) = app.live_jid(chat_id) {
                        app.send_backend(backend::BackendCommand::SetGroupLimitSharing {
                            chat_jid: jid,
                            enabled: on,
                        });
                    }
                }
                ui.label(
                    RichText::new(crate::i18n::t("profile.limit_sharing"))
                        .size(12.0)
                        .color(rgb(t.text_primary)),
                );
            },
        );
    }
    ui.add_space(crate::theme::SP_3);
}

/// Draws the group's announcement and locked mode switches
/// into the profile dock: who can send messages and who
/// can edit the group info, as last reported by the
/// backend. Each switch sends its setter command; the
/// backend's `GroupModesState` answer is what moves the
/// switch on screen.
pub(crate) fn draw_group_mode_rows(
    app: &mut crate::state::App,
    chat_id: u64,
    t: core::theme::Tokens,
    ui: &mut egui::Ui,
) {
    // Announcement and locked modes.
    let (announce_on, locked_on) =
        app.panels.groups.modes.get(&chat_id).copied().unwrap_or((false, false));
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let mut on = announce_on;
            crate::widgets::switch(ui, &mut on, t);
            if on != announce_on {
                if let Some(jid) = app.live_jid(chat_id) {
                    app.send_backend(backend::BackendCommand::SetGroupAnnounce {
                        chat_jid: jid,
                        announce: on,
                    });
                }
            }
            ui.label(
                RichText::new(crate::i18n::t("profile.announce_mode"))
                    .size(12.0)
                    .color(rgb(t.text_primary)),
            );
        },
    );
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let mut on = locked_on;
            crate::widgets::switch(ui, &mut on, t);
            if on != locked_on {
                if let Some(jid) = app.live_jid(chat_id) {
                    app.send_backend(backend::BackendCommand::SetGroupLocked {
                        chat_jid: jid,
                        locked: on,
                    });
                }
            }
            ui.label(
                RichText::new(crate::i18n::t("profile.locked_mode"))
                    .size(12.0)
                    .color(rgb(t.text_primary)),
            );
        },
    );
}
