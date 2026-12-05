//! The About settings page: version, updates and people.

use super::*;

impl App {
    /// The Updates group on the About page: current status, a
    /// manual check button, and the one-click update offer. System
    /// package installs get a link to the release page instead of a
    /// swap button, because the app cannot (and must not) overwrite
    /// files owned by the system package manager.
    fn updates_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        use crate::update::UpdatePhase;
        let ctx = ui.ctx().clone();
        let (_, install_kind) = crate::update::install_location();
        let busy =
            matches!(self.services.update.phase, UpdatePhase::Checking | UpdatePhase::Downloading);
        let mut check_now = false;
        let mut update_now = false;
        let mut restart_now = false;
        group_label(ui, t, "Updates");
        settings_card(ui, t, |ui| {
            let status: String = match &self.services.update.phase {
                // The status row states the phase, nothing
                // more.
                UpdatePhase::Idle => "Not checked yet.".to_owned(),
                UpdatePhase::Checking => "Checking for updates...".to_owned(),
                UpdatePhase::UpToDate => "You are on the latest version.".to_owned(),
                UpdatePhase::Available => match &self.services.update.release {
                    Some(r) => format!("Version {} is available.", r.version),
                    None => "A new version is available.".to_owned(),
                },
                UpdatePhase::Downloading => "Downloading the update...".to_owned(),
                UpdatePhase::Ready => {
                    "The update is installed. Restart WhatsHeaven to finish.".to_owned()
                }
                UpdatePhase::Failed(e) => e.user_message(),
            };
            // The busy phases render through the shared loading
            // row, so a check or download in flight reads as
            // waiting like every other wait in the app instead of
            // as static status text.
            let waiting = matches!(
                self.services.update.phase,
                UpdatePhase::Checking | UpdatePhase::Downloading
            );
            // A failure speaks in the danger token like every
            // other failure in the app, not in the secondary voice
            // of an ordinary status.
            let failed = matches!(self.services.update.phase, UpdatePhase::Failed(_));
            if waiting {
                // The loading row is spinner plus text at
                // natural width: with the downloading text it
                // reaches the title at the minimum window, so
                // there it stacks under the label.
                let title_w = text_w(ui, "Status", 15.0);
                let control_w = 14.0 + ui.spacing().item_spacing.x + text_w(ui, &status, 14.0);
                let control = |ui: &mut egui::Ui| {
                    crate::widgets::loading_row(ui, &status, 14.0, t.text_secondary);
                };
                if super::single_control_row_stacks(ui.available_width(), title_w, control_w) {
                    super::row_hl_stacked(
                        ui,
                        &mut self.settings.settings_highlight,
                        self.settings.motion,
                        "about.status",
                        t,
                        "Status",
                        "",
                        control,
                    );
                } else {
                    row_hl(
                        ui,
                        &mut self.settings.settings_highlight,
                        self.settings.motion,
                        "about.status",
                        t,
                        "Status",
                        "",
                        control,
                    );
                }
            } else {
                row_hl_wrapped_text(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "about.status",
                    t,
                    "Status",
                    "",
                    &status,
                    15.0,
                    if failed { t.danger } else { t.text_secondary },
                );
            }
            if failed {
                self.draw_error_actions(ui, &status, None, "settings: check for updates");
            }
            divider(ui, t);
            // The check button is wide: at the minimum
            // window it would paint over the title's tail
            // sitting beside it, so there it stacks under
            // the label like the privacy rows do.
            let title_w = ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    "Version check".into(),
                    egui::FontId::proportional(15.0),
                    egui::Color32::WHITE,
                )
                .size()
                .x
            });
            let button_w = crate::widgets::button_width(ui, "Check for updates");
            let control = |ui: &mut egui::Ui| {
                if crate::widgets::button_enabled(
                    ui,
                    t,
                    "Check for updates",
                    crate::widgets::Btn::Secondary,
                    !busy,
                )
                .clicked()
                {
                    check_now = true;
                }
            };
            if super::single_control_row_stacks(ui.available_width(), title_w, button_w) {
                super::row_hl_stacked(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "about.check_updates",
                    t,
                    "Version check",
                    "",
                    control,
                );
            } else {
                row_hl(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "about.check_updates",
                    t,
                    "Version check",
                    "",
                    control,
                );
            }
            divider(ui, t);
            let mut auto = self.services.update.auto_check;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "about.auto_check",
                t,
                "Automatic checks",
                "",
                &mut auto,
            );
            if auto != self.services.update.auto_check {
                self.services.update.auto_check = auto;
                let _ = self.persist_settings();
            }
            if self.services.update.phase == UpdatePhase::Available {
                divider(ui, t);
                if install_kind == core::update::InstallKind::SystemPackage {
                    // The link is vertically centred on the
                    // wrapped text block, and at the minimum
                    // window its left edge lands on the
                    // description's glyphs: there it stacks
                    // under the text instead. The
                    // text extent the predicate wants is the
                    // label column's cap, the widest a wrapped
                    // line can be.
                    let link_w = text_w(ui, "Open the release page", 15.0);
                    let control = |ui: &mut egui::Ui| {
                        ui.hyperlink_to("Open the release page", crate::update::release_page_url());
                    };
                    if super::single_control_row_stacks(ui.available_width(), 120.0, link_w) {
                        row_with_stacked(
                            ui,
                            t,
                            "Installed by your system",
                            "This copy came from a system package, so WhatsHeaven \
                             cannot replace it by itself. Get the new version \
                             from the release page instead.",
                            control,
                        );
                    } else {
                        row_with(
                            ui,
                            t,
                            "Installed by your system",
                            "This copy came from a system package, so WhatsHeaven \
                             cannot replace it by itself. Get the new version \
                             from the release page instead.",
                            control,
                        );
                    }
                } else {
                    row_with(ui, t, "Update", "", |ui| {
                        if crate::widgets::button(ui, t, "Update now", crate::widgets::Btn::Primary)
                            .clicked()
                        {
                            update_now = true;
                        }
                    });
                }
            }
            if self.services.update.phase == UpdatePhase::Ready {
                divider(ui, t);
                row_with(ui, t, "Finish", "", |ui| {
                    if crate::widgets::button(ui, t, "Restart now", crate::widgets::Btn::Primary)
                        .clicked()
                    {
                        restart_now = true;
                    }
                });
            }
        });
        if check_now {
            self.start_update_check(&ctx, true);
        }
        if update_now {
            self.start_update_download(&ctx);
        }
        if restart_now {
            self.restart_into_update();
        }
    }

    pub(crate) fn page_about(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, "About");
        let repo = core::crash::GITHUB_REPO;
        let repo_url = format!("https://github.com/{repo}");
        let mut report_bug = false;
        group_label(ui, t, "App");
        settings_card(ui, t, |ui| {
            // The mode label paints at natural width from
            // the right edge: the test-mode string is long
            // enough to reach the title at the minimum
            // window, so there the control stacks under the
            // label instead.
            let mode_label = if self.session.live_mode {
                if self.session.live.as_ref().is_some_and(|s| s.fake) {
                    "Live mode (test mode)"
                } else {
                    "Live mode"
                }
            } else {
                "Demo mode"
            };
            let title_w = text_w(ui, "WhatsHeaven", 15.0);
            let control_w =
                crate::icons::SIZE_ROW + ui.spacing().item_spacing.x + text_w(ui, mode_label, 15.0);
            let control = |ui: &mut egui::Ui| {
                if let Some(tex) = crate::widgets::brand_texture(ui.ctx(), t) {
                    ui.image((tex, egui::Vec2::splat(crate::icons::SIZE_ROW)));
                }
                ui.label(RichText::new(mode_label).color(rgb(t.text_secondary)));
            };
            if super::single_control_row_stacks(ui.available_width(), title_w, control_w) {
                row_with_stacked(ui, t, "WhatsHeaven", "", control);
            } else {
                row_with_text_control(ui, t, "WhatsHeaven", "", control);
            }
            divider(ui, t);
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "about.version",
                t,
                "Version",
                "",
                |ui| {
                    ui.label(RichText::new(version_label()).color(rgb(t.text_secondary)));
                },
            );
            divider(ui, t);
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "about.license",
                t,
                "License",
                "",
                |ui| {
                    ui.label(RichText::new("MIT").color(rgb(t.text_secondary)));
                },
            );
            divider(ui, t);
            // The link is wider than the title at the
            // minimum window, so there it stacks under the
            // label instead of painting over it.
            let link_text = format!("github.com/{repo}");
            let title_w = text_w(ui, "Repository", 15.0);
            let link_w = text_w(ui, &link_text, 15.0);
            let control = |ui: &mut egui::Ui| {
                ui.hyperlink_to(link_text.clone(), &repo_url);
            };
            if super::single_control_row_stacks(ui.available_width(), title_w, link_w) {
                super::row_hl_stacked(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "about.repository",
                    t,
                    "Repository",
                    "",
                    control,
                );
            } else {
                row_hl(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "about.repository",
                    t,
                    "Repository",
                    "",
                    control,
                );
            }
        });
        ui.add_space(SP_4);
        self.updates_section(ui, t);
        ui.add_space(SP_4);
        group_label(ui, t, "People");
        settings_card(ui, t, |ui| {
            // The creator is a fact, not a link farm: the
            // name stands as plain text (the Repository row
            // above is the page's one GitHub link), the
            // Contributors row that repeated the same repo
            // is gone, and the bug report keeps its function
            // at secondary weight instead of a primary call
            // to action.
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "about.created_by",
                t,
                "Created by",
                "",
                |ui| {
                    ui.label(RichText::new("t3z4").color(rgb(t.text_secondary)));
                },
            );
            divider(ui, t);
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "about.report_bug",
                t,
                "Report a bug",
                "",
                |ui| {
                    if crate::widgets::button(ui, t, "Report a bug", crate::widgets::Btn::Secondary)
                        .clicked()
                    {
                        report_bug = true;
                    }
                },
            );
        });
        ui.add_space(SP_4);
        group_label(ui, t, "Built with");
        settings_card(ui, t, |ui| {
            // The main libraries WhatsHeaven stands on, named
            // plainly: the protocol library does the WhatsApp
            // wire work, everything on screen is the app's own.
            let built_with: [(&str, &str); 7] = [
                ("egui and eframe", "The immediate-mode UI toolkit every screen is drawn with."),
                ("whatsapp-rust", "The WhatsApp protocol library the backend speaks through."),
                ("rusqlite and SQLCipher", "The encrypted local archive for chats and messages."),
                ("tokio", "The async runtime under the backend's network work."),
                ("keyring", "OS credential storage for saved keys."),
                ("image", "Photo, video poster and sticker decoding."),
                ("ureq", "The small HTTPS client behind update checks and downloads."),
            ];
            let last = built_with.len() - 1;
            for (i, (name, role)) in built_with.iter().enumerate() {
                row_with(ui, t, name, role, |_| {});
                if i != last {
                    divider(ui, t);
                }
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, "Legal");
        settings_card(ui, t, |ui| {
            row_with(
                ui,
                t,
                "Unofficial client",
                "WhatsHeaven is an unofficial client. It is not affiliated with, \
                 endorsed by, or sponsored by WhatsApp LLC or Meta Platforms, Inc. \
                 \"WhatsApp\" is a trademark of its respective owner.",
                |_| {},
            );
        });
        if report_bug {
            let url = core::crash::bug_issue_url();
            crate::crash_ui::open_or_copy(self, ui, &url);
        }
    }
}

/// The natural single-line width of `text` at `size`, for
/// the stacking predicates: a settings row's control paints
/// left from the row's right edge at its natural width, so
/// that width decides whether it would reach the label
/// (items 96-100).
fn text_w(ui: &mut egui::Ui, text: &str, size: f32) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.into(), egui::FontId::proportional(size), egui::Color32::WHITE)
            .size()
            .x
    })
}
