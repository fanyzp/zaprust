//! The Appearance settings page: theme, interface, motion, language.

use super::*;

impl App {
    pub(crate) fn page_appearance(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.appearance"));
        group_label(ui, t, &crate::i18n::t("appearance.theme"));
        let scoped = ui.scope(|ui| {
            settings_card(ui, t, |ui| {
                // One list, one active token source: the scheme
                // rows activate the built-in scheme (a fixed
                // palette from the canonical seed constant), the
                // preset rows activate that preset's token
                // table. Preset proper names stay untranslated.
                let row_count = ThemeId::ALL.len() + core::theme::THEME_PRESETS.len();
                for (i, id) in ThemeId::ALL.iter().enumerate() {
                    let tokens = core::theme::Tokens::dynamic(
                        core::theme::DEFAULT_SEED,
                        *id != ThemeId::Light,
                    );
                    let selected = self.theme_preset.is_none() && self.theme_choice == *id;
                    if radio_row(
                        ui,
                        t,
                        selected,
                        Some((rgb(tokens.bg_app), rgb(tokens.bg_panel))),
                        id.label(),
                        "",
                    ) {
                        self.theme_preset = None;
                        self.theme_choice = *id;
                        self.apply_theme_choice(ui.ctx());
                        self.persist_settings();
                    }
                    if i + 1 < row_count {
                        divider_inset(ui, t, 66.0);
                    }
                }
                for (j, preset) in core::theme::THEME_PRESETS.iter().enumerate() {
                    let tokens = preset.resolve();
                    let selected = self.theme_preset.as_deref() == Some(preset.id());
                    if radio_row(
                        ui,
                        t,
                        selected,
                        Some((rgb(tokens.bg_app), rgb(tokens.bg_panel))),
                        preset.name(),
                        "",
                    ) {
                        self.theme_preset = Some(preset.id().to_owned());
                        // Every shipped preset is a dark scheme;
                        // the scheme field follows it so a later
                        // return to the built-in schemes starts dark.
                        self.theme_choice = ThemeId::Dark;
                        self.apply_theme_choice(ui.ctx());
                        self.persist_settings();
                    }
                    if ThemeId::ALL.len() + j + 1 < row_count {
                        divider_inset(ui, t, 66.0);
                    }
                }
            })
        });
        paint_highlight(
            ui,
            &mut self.settings_highlight,
            self.motion,
            "appearance.theme",
            scoped.response.rect,
            t,
        );
        ui.add_space(SP_4);
        // Font size, motion and language are one Interface
        // group: three choice rows in a single card, each row
        // the label column on the left and its segmented toggle
        // on the shared right edge, hairlines between. They used
        // to be three groups whose control sat alone at the top
        // of an otherwise empty card, which read as loose words
        // rather than settings.
        group_label(ui, t, &crate::i18n::t("appearance.interface"));
        settings_card(ui, t, |ui| {
            let percents = [85_u32, 100, 115];
            let labels: Vec<String> =
                ["appearance.font_small", "appearance.font_default", "appearance.font_large"]
                    .iter()
                    .map(|key| crate::i18n::t(key))
                    .collect();
            let options: Vec<&str> = labels.iter().map(String::as_str).collect();
            let selected = percents.iter().position(|p| *p == self.zoom_percent).unwrap_or(1);
            let (clicked, rect) = choice_row(
                ui,
                t,
                &crate::i18n::t("appearance.font_size"),
                "",
                "appearance.font_size",
                &options,
                selected,
            );
            paint_highlight(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "appearance.font_size",
                rect,
                t,
            );
            if let Some(i) = clicked {
                // Applies from the next frame (the shell
                // composes the preference with the layout
                // mode's density factor) and persists like
                // every other Appearance choice.
                self.zoom_percent = percents[i];
                self.persist_settings();
            }
            divider(ui, t);
            let settings = [
                crate::motion::MotionSetting::Full,
                crate::motion::MotionSetting::Reduced,
                crate::motion::MotionSetting::Off,
            ];
            let labels: Vec<String> =
                ["appearance.motion_full", "appearance.motion_reduced", "appearance.motion_off"]
                    .iter()
                    .map(|key| crate::i18n::t(key))
                    .collect();
            let options: Vec<&str> = labels.iter().map(String::as_str).collect();
            let selected = settings.iter().position(|s| *s == self.motion).unwrap_or(0);
            let (clicked, rect) = choice_row(
                ui,
                t,
                &crate::i18n::t("appearance.motion"),
                &crate::i18n::t("appearance.motion_caption"),
                "appearance.motion",
                &options,
                selected,
            );
            paint_highlight(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "appearance.motion",
                rect,
                t,
            );
            if let Some(i) = clicked {
                self.motion = settings[i];
                self.persist_settings();
            }
            divider(ui, t);
            let locales: Vec<(&str, &str)> = crate::i18n::LOCALES.to_vec();
            let options: Vec<&str> = locales.iter().map(|(_, name)| *name).collect();
            let selected = locales.iter().position(|(id, _)| self.language == *id).unwrap_or(0);
            let (clicked, rect) = choice_row(
                ui,
                t,
                &crate::i18n::t("appearance.language"),
                &crate::i18n::t("appearance.language_caption"),
                "appearance.language",
                &options,
                selected,
            );
            paint_highlight(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "appearance.language",
                rect,
                t,
            );
            if let Some(i) = clicked {
                let (id, _) = locales[i];
                self.language = id.to_owned();
                crate::i18n::set_locale(id);
                self.persist_settings();
            }
            divider(ui, t);
            let mut doodle = self.chat_doodle;
            switch_row_hl(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "appearance.doodle",
                t,
                &crate::i18n::t("appearance.doodle"),
                &crate::i18n::t("appearance.doodle_caption"),
                &mut doodle,
            );
            if doodle != self.chat_doodle {
                self.chat_doodle = doodle;
                self.persist_settings();
            }
        });
    }
}
