//! The Notifications settings page: in-app alert switches.

use super::*;

impl App {
    pub(crate) fn page_notifications(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.notifications"));
        group_label(ui, t, &crate::i18n::t("notifications.alerts"));
        settings_card(ui, t, |ui| {
            let mut v = self.settings.notify_messages;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.messages",
                t,
                "Message notifications",
                "",
                &mut v,
            );
            self.settings.notify_messages = v;
            divider(ui, t);
            let mut v = self.settings.notify_groups;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.groups",
                t,
                "Group notifications",
                "Including @mentions and replies",
                &mut v,
            );
            self.settings.notify_groups = v;
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("notifications.sound_preview"));
        settings_card(ui, t, |ui| {
            let mut v = self.settings.notify_sound;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.sound",
                t,
                "Sound",
                "",
                &mut v,
            );
            self.settings.notify_sound = v;
            divider(ui, t);
            let mut v = self.settings.notify_preview;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.preview",
                t,
                "Show preview",
                "Message text inside the notification (less private)",
                &mut v,
            );
            self.settings.notify_preview = v;
        });
        // The row is rendered only where a tray backend exists
        // (Linux ksni, Windows and macOS tray-icon), so the
        // toggle can never look functional while doing nothing.
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        ui.add_space(SP_4);
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        settings_card(ui, t, |ui| {
            let mut v = self.services.tray_residence;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.tray",
                t,
                &crate::i18n::t("notifications.tray"),
                &crate::i18n::t("notifications.tray_caption"),
                &mut v,
            );
            if v != self.services.tray_residence {
                self.services.tray_residence = v;
                self.persist_settings();
            }
        });
        autostart_card(self, ui, t);
        // (Persistence: toggles write through in the card above
        // via persist-on-change, see the snapshot below.)
        if self.settings.notify_snapshot
            != Some((
                self.settings.notify_messages,
                self.settings.notify_groups,
                self.settings.notify_sound,
                self.settings.notify_preview,
            ))
        {
            self.settings.notify_snapshot = Some((
                self.settings.notify_messages,
                self.settings.notify_groups,
                self.settings.notify_sound,
                self.settings.notify_preview,
            ));
            self.persist_settings();
        }
    }
}

/// The start-at-login card, beside the tray card above. A flip
/// writes the OS entry first and persists the setting only on
/// success: the stored value must never claim autostart is on
/// when the OS entry was not written. On failure the switch
/// keeps showing the OS's actual state and the error surfaces
/// as a notice. A free function, not a method, so the page
/// function above stays inside its legacy size ceiling.
fn autostart_card(app: &mut App, ui: &mut egui::Ui, t: core::theme::Tokens) {
    ui.add_space(SP_4);
    settings_card(ui, t, |ui| {
        let mut v = app.services.autostart;
        switch_row_hl(
            ui,
            &mut app.settings.settings_highlight,
            app.settings.motion,
            "notifications.autostart",
            t,
            &crate::i18n::t("notifications.autostart"),
            &crate::i18n::t("notifications.autostart_caption"),
            &mut v,
        );
        if v != app.services.autostart {
            match crate::autostart::sync_autostart(v) {
                Ok(()) => {
                    app.services.autostart = v;
                    app.persist_settings();
                }
                Err(error) => {
                    app.shell.notice = Some(Notice::error(format!(
                        "Could not change the start at login setting: {error}"
                    )));
                }
            }
        }
    });
}
