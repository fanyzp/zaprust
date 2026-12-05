//! The Appearance settings page: theme, interface, motion.

use super::*;

impl App {
    pub(crate) fn page_appearance(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.appearance"));
        group_label(ui, t, &crate::i18n::t("appearance.theme"));
        // The native client has no theme page: this choice
        // is its chooser dialog everywhere it appears, so
        // the row here is the same chevron row the Chats
        // panel carries (title, current value, chevron),
        // opening the same dialog.
        let theme_value = match self.shell.theme_choice {
            ThemeId::Auto => crate::i18n::t("chats_page.theme_system_default"),
            choice => choice.label().to_owned(),
        };
        let mut open_theme = false;
        settings_card(ui, t, |ui| {
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "appearance.theme",
                t,
                &crate::i18n::t("appearance.theme"),
                &theme_value,
            ) {
                open_theme = true;
            }
        });
        if open_theme {
            self.open_theme_dialog();
        }
        ui.add_space(SP_4);
        // Font size and motion are one Interface group: two
        // choice rows in a single card, each row the label
        // column on the left and its segmented toggle on the
        // shared right edge, a hairline between. They used to
        // be separate groups whose control sat alone at the
        // top of an otherwise empty card, which read as loose
        // words rather than settings.
        group_label(ui, t, &crate::i18n::t("appearance.interface"));
        settings_card(ui, t, |ui| {
            let percents = [85_u32, 100, 115];
            let labels: Vec<String> =
                ["appearance.font_small", "appearance.font_default", "appearance.font_large"]
                    .iter()
                    .map(|key| crate::i18n::t(key))
                    .collect();
            let options: Vec<&str> = labels.iter().map(String::as_str).collect();
            let selected =
                percents.iter().position(|p| *p == self.settings.zoom_percent).unwrap_or(1);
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
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "appearance.font_size",
                rect,
                t,
            );
            if let Some(i) = clicked {
                // Applies from the next frame (the shell
                // applies the preference as the render zoom)
                // and persists like every other Appearance
                // choice.
                self.settings.zoom_percent = percents[i];
                let _ = self.persist_settings();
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
            let selected = settings.iter().position(|s| *s == self.settings.motion).unwrap_or(0);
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
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "appearance.motion",
                rect,
                t,
            );
            if let Some(i) = clicked {
                self.settings.motion = settings[i];
                let _ = self.persist_settings();
            }
            divider(ui, t);
            let mut doodle = self.settings.chat_doodle;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "appearance.doodle",
                t,
                &crate::i18n::t("appearance.doodle"),
                &crate::i18n::t("appearance.doodle_caption"),
                &mut doodle,
            );
            if doodle != self.settings.chat_doodle {
                self.settings.chat_doodle = doodle;
                let _ = self.persist_settings();
            }
        });
    }

    /// Opens the theme chooser dialog with the current
    /// choice staged. The native client offers this choice
    /// as a popup dialog (title, radios, Cancel and OK),
    /// never as a page, from both the Chats panel row and
    /// this page's row.
    pub(crate) fn open_theme_dialog(&mut self) {
        self.shell.theme_dialog_pick = self.shell.theme_choice;
        self.shell.theme_dialog_open = true;
    }

    /// Commits the dialog's staged pick through the same
    /// store path the choice has always used, and closes
    /// the dialog.
    fn commit_theme_dialog(&mut self, ctx: &egui::Context) {
        let pick = self.shell.theme_dialog_pick;
        self.shell.theme_dialog_open = false;
        if pick != self.shell.theme_choice {
            self.shell.theme_choice = pick;
            self.apply_theme_choice(ctx);
            let _ = self.persist_settings();
        }
    }

    /// The theme chooser dialog: a centered card over the
    /// shared dim, the title, one radio per theme in the
    /// native order (Light, Dark, System default), and the
    /// actions at the bottom right, Cancel as an accent
    /// text action and OK as the accent filled pill. The
    /// radios only stage the pick; OK commits it, and
    /// Cancel, Escape and a click on the dim discard it.
    pub(crate) fn draw_theme_dialog(&mut self, ctx: &egui::Context) {
        let t = self.shell.tokens;
        let Some(p) = crate::anim::modal_phase(
            ctx,
            "theme_dialog",
            self.shell.theme_dialog_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.shell.theme_dialog_open;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.shell.theme_dialog_open = false;
        }
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("theme_dialog_dim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(p);
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(rect, 0.0, crate::theme::modal_dim(p));
                if !exiting && resp.clicked() {
                    self.shell.theme_dialog_open = false;
                }
            });
        let mut commit = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("theme_dialog"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_opacity(p);
                ui.set_width(320.0);
                let frame = crate::theme::popup_frame(t).fill(crate::theme::popup_fill(t));
                frame.show(ui, |ui| {
                    ui.set_width(296.0);
                    ui.label(
                        egui::RichText::new(crate::i18n::t("appearance.theme"))
                            .font(crate::theme::semibold(20.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.add_space(8.0);
                    for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Auto] {
                        let label = match id {
                            ThemeId::Auto => crate::i18n::t("chats_page.theme_system_default"),
                            choice => choice.label().to_owned(),
                        };
                        if radio_row(
                            ui,
                            t,
                            self.shell.theme_dialog_pick == id,
                            None,
                            &label,
                            "",
                        ) {
                            self.shell.theme_dialog_pick = id;
                        }
                    }
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("common.ok"),
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            commit = true;
                        }
                        ui.add_space(16.0);
                        let cancel_resp = ui
                            .add(
                                egui::Label::new(
                                    egui::RichText::new(crate::i18n::t("common.cancel"))
                                        .font(crate::theme::medium(15.0))
                                        .color(rgb(t.accent)),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if cancel_resp.clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if commit {
            self.commit_theme_dialog(ctx);
        } else if cancel {
            self.shell.theme_dialog_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_app() -> App {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(crate::state::Args::parse(), &ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here and wants the plain demo shell.
        app.session.live = None;
        app.session.live_mode = false;
        app
    }

    /// Opening the dialog stages the current choice, and
    /// closing it without OK leaves the choice untouched:
    /// the dialog commits on OK only, like the native one.
    #[test]
    fn theme_dialog_stages_pick_and_discard_keeps_choice() {
        let mut app = demo_app();
        app.shell.theme_choice = ThemeId::Dark;
        app.open_theme_dialog();
        assert!(app.shell.theme_dialog_open);
        assert_eq!(app.shell.theme_dialog_pick, ThemeId::Dark);
        app.shell.theme_dialog_pick = ThemeId::Light;
        app.shell.theme_dialog_open = false;
        assert_eq!(app.shell.theme_choice, ThemeId::Dark);
    }

    /// OK commits the staged pick into the stored choice.
    /// The commit persists, like production, so the test
    /// commits the previous choice back before it ends:
    /// the suite shares one settings store on disk, and a
    /// theme left behind here would leak into other tests.
    #[test]
    fn theme_dialog_ok_commits_the_pick() {
        let mut app = demo_app();
        let ctx = egui::Context::default();
        let before = app.shell.theme_choice;
        let other = if before == ThemeId::Light { ThemeId::Dark } else { ThemeId::Light };
        app.open_theme_dialog();
        app.shell.theme_dialog_pick = other;
        app.commit_theme_dialog(&ctx);
        assert!(!app.shell.theme_dialog_open);
        assert_eq!(app.shell.theme_choice, other);
        app.open_theme_dialog();
        app.shell.theme_dialog_pick = before;
        app.commit_theme_dialog(&ctx);
        assert_eq!(app.shell.theme_choice, before);
    }
}
