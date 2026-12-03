//! The Account settings page: the account's own identity
//! read back from the linked session, and the security
//! surfaces the app actually backs. The account carries no
//! username in the app model, and no security-notifications
//! toggle exists in the settings store, so those two native
//! promises are stated honestly instead of faked: the info
//! group shows the name, phone number and About line the
//! read-back really holds, and the security group carries
//! the same phone-managed notes the Privacy page uses for
//! two-step verification.

use super::*;

impl App {
    pub(crate) fn page_account(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.panel_account"));
        group_label(ui, t, &crate::i18n::t("account_page.info"));
        settings_card(ui, t, |ui| {
            let name = self.settings_account_name();
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "account.name",
                t,
                &crate::i18n::t("account_page.name"),
                "",
                |ui| {
                    ui.label(RichText::new(name).color(rgb(t.text_secondary)));
                },
            );
            divider(ui, t);
            let phone = self.own_phone_number();
            row_hl_wrapped_text(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "account.phone",
                t,
                &crate::i18n::t("account_page.phone"),
                "",
                phone.as_deref().unwrap_or(&crate::i18n::t("account_page.phone_unknown")),
                15.0,
                t.text_secondary,
            );
            let about = self.panels.my_profile.about.trim().to_owned();
            if !about.is_empty() {
                divider(ui, t);
                row_hl_wrapped_text(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "account.about",
                    t,
                    &crate::i18n::t("account_page.about"),
                    "",
                    &about,
                    15.0,
                    t.text_secondary,
                );
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, "Security");
        // The security rows are notes, not controls: neither
        // security notifications nor two-step verification
        // has a backing toggle in this app, so each states
        // where the real control lives (the phone), the
        // pattern the Privacy page's Security group set.
        // Each note's scope carries its search highlight,
        // like the Privacy page's lock section.
        let scoped = ui.scope(|ui| {
            settings_card(ui, t, |ui| {
                ui.label(
                    RichText::new(crate::i18n::t("account_page.security_notifications")).size(16.0),
                );
                ui.add_space(SP_1);
                ui.label(
                    RichText::new(crate::i18n::t("account_page.security_note"))
                        .size(14.0)
                        .color(rgb(t.text_secondary)),
                );
            });
        });
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            "account.security_notifications",
            scoped.response.rect,
            t,
        );
        let scoped = ui.scope(|ui| {
            settings_card(ui, t, |ui| {
                ui.label(RichText::new(crate::i18n::t("account_page.two_step")).size(16.0));
                ui.add_space(SP_1);
                ui.label(
                    RichText::new(crate::i18n::t("privacy.two_step_note"))
                        .size(14.0)
                        .color(rgb(t.text_secondary)),
                );
            });
        });
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            "account.two_step",
            scoped.response.rect,
            t,
        );
    }

    /// The account's own phone number in display form
    /// ("+<digits>"), from the own-profile read-back's
    /// phone-number JID: the user part before the server,
    /// with any device suffix dropped. None before a
    /// read-back lands (demo mode, or a live session that
    /// has not adopted one yet).
    pub(crate) fn own_phone_number(&self) -> Option<String> {
        self.own_jids().into_iter().find_map(|jid| {
            if !jid.ends_with("@s.whatsapp.net") {
                return None;
            }
            let user = jid.split('@').next().unwrap_or("");
            let digits = user.split(':').next().unwrap_or("");
            if digits.is_empty() {
                None
            } else {
                Some(format!("+{digits}"))
            }
        })
    }
}
