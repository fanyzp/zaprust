//! Crash-safety UI: the "WhatsHeaven crashed last time" banner, the
//! full-report viewer, and the shared open-a-URL helper (cross-platform
//! via the `open` crate; falls back to copying the URL + a note).

use crate::state::{App, Notice, NoticeKind};
use crate::theme::{rgb, SP_1_5, SP_2_5, SP_HALF};
use eframe::egui::{self, CornerRadius, Pos2, RichText, Vec2};

/// Opens `url` in the system browser. On failure, copies the URL to
/// the clipboard and sets a notice telling the user what happened.
pub(crate) fn open_or_copy(app: &mut App, ui: &egui::Ui, url: &str) {
    open_or_copy_with(app, ui, url, |url: &str| open::that(url));
}

/// [`open_or_copy`] for callers that hold the egui context but
/// no `Ui` (a dialog applying its action flags after its draw
/// closures have closed).
pub(crate) fn open_or_copy_ctx(app: &mut App, ctx: &egui::Context, url: &str) {
    if open::that(url).is_err() {
        ctx.copy_text(url.to_owned());
        app.shell.notice = Some(Notice::info(
            "Could not open a browser, the link was copied to your clipboard.".to_owned(),
        ));
    }
}

/// [`open_or_copy`] with the system opener injected, so the
/// fallback is exercisable in tests that have no browser.
fn open_or_copy_with(
    app: &mut App,
    ui: &egui::Ui,
    url: &str,
    opener: impl Fn(&str) -> std::io::Result<()>,
) {
    if opener(url).is_err() {
        ui.ctx().copy_text(url.to_owned());
        app.shell.notice = Some(Notice::info(
            "Could not open a browser, the link was copied to your clipboard.".to_owned(),
        ));
    }
}

/// The two-action row itself, without side effects: surfaces
/// drawn inside closures that cannot touch `App` render this
/// row, collect the two flags, and apply them afterwards with
/// the same copy/open calls [`App::draw_error_actions`] uses.
/// Returns `(copy_clicked, report_clicked)`.
pub(crate) fn error_action_row(ui: &mut egui::Ui, accent: egui::Color32) -> (bool, bool) {
    let mut copy = false;
    let mut report = false;
    ui.horizontal(|ui| {
        if error_text_action(ui, &crate::i18n::t("error.copy_details"), accent) {
            copy = true;
        }
        ui.add_space(SP_2_5);
        if error_text_action(ui, &crate::i18n::t("error.report"), accent) {
            report = true;
        }
    });
    (copy, report)
}

/// One small text action in an error surface's action row: a
/// plain accent label with a click sense and the pointing
/// hand, no fill and no new chrome (house design: quiet,
/// native-feeling). Returns true when clicked.
fn error_text_action(ui: &mut egui::Ui, label: &str, color: egui::Color32) -> bool {
    ui.add(
        egui::Label::new(RichText::new(label).size(12.0).color(color)).sense(egui::Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

impl App {
    /// Whether the "copied" confirmation is still fresh
    /// enough to show next to an error surface's actions.
    pub(crate) fn error_copied_fresh(&self) -> bool {
        matches!(self.shell.error_copied_at, Some(at) if at.elapsed() < std::time::Duration::from_secs(4))
    }

    /// The shared auditable-error affordance: the two actions
    /// every error surface offers, rendered the same way
    /// everywhere. Copy puts the composed report on the
    /// clipboard and confirms inline, next to the actions, so
    /// the error itself stays on screen and can still be
    /// reported afterwards; Report opens the prefilled GitHub
    /// issue in the browser (through the shared open-or-copy
    /// helper) and sends nothing by itself.
    pub(crate) fn draw_error_actions(
        &mut self,
        ui: &mut egui::Ui,
        message: &str,
        source: Option<&str>,
        context: &str,
    ) {
        let report = self.error_report_for(message, source, context);
        let t = self.tokens();
        let (copy, report_it) = error_action_row(ui, rgb(t.accent));
        if self.error_copied_fresh() {
            ui.label(
                RichText::new(crate::i18n::t("error.copied"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if copy {
            ui.ctx().copy_text(report.to_text());
            self.shell.error_copied_at = Some(std::time::Instant::now());
        }
        if report_it {
            let url = report.issue_url();
            open_or_copy(self, ui, &url);
        }
    }

    /// Banners on the main screens, drawn as overlays above the
    /// screen: a Busy or Error notice and the crash banner stack
    /// as cards inside the banner column (see
    /// [`App::banner_column`]), and an Info notice floats as a
    /// toast at the bottom-right.
    pub(crate) fn draw_banners(&mut self, root: &mut egui::Ui) {
        self.draw_banners_impl(root, false);
    }

    /// The column the top banners are contained in, so a banner
    /// never stretches across the conversation: on the main
    /// screens it is the left column (rail + list panel, the
    /// fixed native widths); in single-pane mode the list is
    /// the whole window, so the column is too. On the connect
    /// screen it is the screen's own centered column, the one
    /// its content flows in. Every top banner shares this one
    /// column and one card geometry inside it.
    fn banner_column(&self, area: egui::Rect, on_connect: bool) -> egui::Rect {
        if on_connect {
            let col_w = if crate::connect::connect_wide(area.width()) {
                crate::connect::WIDE_W
            } else {
                crate::connect::COL_W.min(area.width())
            };
            egui::Rect::from_min_size(
                Pos2::new(area.center().x - col_w / 2.0, area.top()),
                Vec2::new(col_w, area.height()),
            )
        } else if self.shell.single_pane {
            area
        } else {
            egui::Rect::from_min_size(
                area.min,
                Vec2::new(
                    crate::state::RAIL_WIDTH
                        + crate::state::list_panel_width(area.width()),
                    area.height(),
                ),
            )
        }
    }

    /// The connect screen's banner pass. Two differences from the
    /// main screens, both from the owner's v1.1.0 report: the crash
    /// banner is NOT an overlay here (the connect column renders it
    /// in flow, so it can never paint over the screen's header),
    /// and a notice that only repeats the failed start's reason is
    /// not painted either, because the failed-start panel inside
    /// the card already shows that text in flow. The crash details
    /// modal still draws: it is a real modal, dimmed and centred,
    /// on every screen.
    pub(crate) fn draw_banners_on_connect(&mut self, root: &mut egui::Ui) {
        self.draw_banners_impl(root, true);
    }

    fn draw_banners_impl(&mut self, root: &mut egui::Ui, on_connect: bool) {
        let t = self.tokens();
        let area = root.max_rect();
        // One geometry for the whole top stack: a popup-frame
        // card, capped at the crash banner's long-standing
        // width, centered inside the banner column with the
        // usual 12.0 margins, stacked from the top with an 8.0
        // gap. No banner spans the window any more.
        let column = self.banner_column(area, on_connect);
        let card_w = (column.width() - 24.0).min(560.0);
        let card_x = column.left() + (column.width() - card_w) / 2.0;
        let mut y = area.top() + 12.0;

        // A notice never paints while the crash details modal is
        // open.
        let notice = self.shell.notice.clone().filter(|_| {
            !self.shell.crash_details_open
                && !(on_connect && self.session.live_start_error.as_deref() == self.notice_str())
        });
        // Placement by kind: a Busy or Error notice is a
        // standing banner card at the top of the banner column;
        // an Info notice is a result toast and floats at the
        // window's bottom-right. The strip is drawn first so the
        // crash banner below stacks under it instead of over it.
        let strip_notice = notice.clone().filter(|n| n.kind != NoticeKind::Info);
        // An Error strip carries the auditable error report,
        // composed once here so the strip's two actions share
        // the exact text Copy and Report both use.
        let strip_report = strip_notice.as_ref().filter(|n| n.kind == NoticeKind::Error).map(|n| {
            self.error_report_for(
                n.report_message(),
                n.source.as_deref(),
                n.context.as_deref().unwrap_or("notice banner"),
            )
        });
        if let Some(notice) = &strip_notice {
            if let Some(strip_h) =
                self.draw_notice_strip(root, notice, strip_report.as_ref(), card_w, card_x, y)
            {
                y += strip_h + 8.0;
            }
        }

        if !on_connect && self.shell.crash_report.is_some() {
            // The crash banner shares the strip's geometry
            // exactly: the same card width, centered in the same
            // banner column, stacked under the strip.
            let size = Vec2::new(card_w, 86.0);
            let rect = egui::Rect::from_min_size(Pos2::new(card_x, y), size);
            egui::Area::new(egui::Id::unique("crash_banner"))
                .fixed_pos(rect.min)
                .order(egui::Order::Foreground)
                .show(root.ctx(), |ui| {
                    self.draw_crash_banner(ui, size.x);
                });
        }

        if let Some(notice) = notice.filter(|n| n.kind == NoticeKind::Info) {
            // The toast fades and slides like every popup
            // (popup_phase), anchored to the window's
            // bottom-right corner with the same 12.0 margin the
            // top banners keep from the window edges. It frames
            // through the shared popup frame and dismisses
            // through an icon button.
            let phase =
                crate::anim::popup_phase(root.ctx(), "notice_banner", true, self.settings.motion);
            if let Some(banner_p) = phase {
                let width = (area.width() - 24.0).min(420.0);
                let slide =
                    if self.settings.motion.slides() { (1.0 - banner_p) * 10.0 } else { 0.0 };
                let mut dismiss = false;
                egui::Area::new(egui::Id::unique("notice_toast"))
                    .pivot(egui::Align2::RIGHT_BOTTOM)
                    .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-12.0, -12.0 + slide))
                    .order(egui::Order::Foreground)
                    .show(root.ctx(), |ui| {
                        if banner_p < 0.999 {
                            ui.set_opacity(banner_p);
                        }
                        crate::theme::popup_frame(t).show(ui, |ui| {
                            ui.set_width(width - 24.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&notice.text).size(12.0));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if crate::widgets::icon_button(
                                            ui,
                                            t,
                                            crate::icons::Icon::X,
                                            28.0,
                                            &crate::i18n::t("common.close"),
                                            None,
                                        )
                                        .clicked()
                                        {
                                            dismiss = true;
                                        }
                                    },
                                );
                            });
                        });
                    });
                if dismiss {
                    self.shell.notice = None;
                }
            }
        }

        // Called unconditionally (while a report exists): the
        // modal's exit animation runs after its open flag drops,
        // and the phase machine inside decides whether anything
        // is drawn at all.
        if self.shell.crash_report.is_some() {
            self.draw_crash_details(root);
        }
    }

    /// The standing Busy / Error banner, drawn as a card at the
    /// top of the banner column (its width and left edge are the
    /// caller's card geometry) through the shared popup frame,
    /// like the crash banner and the toast. Applies its own
    /// actions when the frame closes: Copy puts the composed
    /// report on the clipboard, Report opens the prefilled
    /// issue, the close button dismisses the notice. Returns the
    /// height it painted at, or None while its popup phase is
    /// fully closed.
    fn draw_notice_strip(
        &mut self,
        root: &mut egui::Ui,
        notice: &Notice,
        strip_report: Option<&core::error_report::ErrorReport>,
        card_w: f32,
        card_x: f32,
        y: f32,
    ) -> Option<f32> {
        let t = self.tokens();
        let banner_p =
            crate::anim::popup_phase(root.ctx(), "notice_banner", true, self.settings.motion)?;
        let slide = if self.settings.motion.slides() { (1.0 - banner_p) * 10.0 } else { 0.0 };
        let mut flags = (false, false, false);
        let mut strip_h = 0.0;
        egui::Area::new(egui::Id::unique("notice_strip"))
            .fixed_pos(Pos2::new(card_x, y - slide))
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                if banner_p < 0.999 {
                    ui.set_opacity(banner_p);
                }
                let frame = crate::theme::popup_frame(t).show(ui, |ui| {
                    ui.set_width(card_w - 24.0);
                    flags = self.notice_strip_content(ui, notice, strip_report.is_some());
                });
                strip_h = frame.response.rect.height();
            });
        let (dismiss, copy_report, send_report) = flags;
        if let Some(report) = strip_report {
            if copy_report {
                root.ctx().copy_text(report.to_text());
                self.shell.error_copied_at = Some(std::time::Instant::now());
            } else if send_report {
                let url = report.issue_url();
                open_or_copy(self, root, &url);
            }
        }
        if dismiss {
            self.shell.notice = None;
        }
        Some(strip_h)
    }

    /// The strip card's content: the headline row (spinner for a
    /// Busy notice, the summary line, the close button) and, for
    /// an Error, the Copy / Report action row under it. Returns
    /// `(dismiss, copy, report)` for the caller to apply.
    /// The headline is a short summary, never the raw sentence:
    /// an Error headlines with the localized summary line and
    /// its own text stays behind the two actions, in the report
    /// they compose; a Busy notice's text is a live status line
    /// and headlines as itself.
    fn notice_strip_content(
        &self,
        ui: &mut egui::Ui,
        notice: &Notice,
        has_report: bool,
    ) -> (bool, bool, bool) {
        let t = self.tokens();
        let mut dismiss = false;
        let mut copy_report = false;
        let mut send_report = false;
        ui.horizontal(|ui| {
            if notice.kind == NoticeKind::Busy {
                crate::widgets::spinner(ui, 14.0);
                ui.add_space(SP_HALF);
            }
            let label = if notice.kind == NoticeKind::Error {
                RichText::new(crate::i18n::t("error.banner_title")).size(12.0).color(rgb(t.danger))
            } else {
                RichText::new(&notice.text).size(12.0)
            };
            ui.label(label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::X,
                    28.0,
                    &crate::i18n::t("common.close"),
                    None,
                )
                .clicked()
                {
                    dismiss = true;
                }
            });
        });
        if has_report {
            ui.add_space(SP_HALF);
            ui.horizontal(|ui| {
                if error_text_action(ui, &crate::i18n::t("error.copy_details"), rgb(t.accent)) {
                    copy_report = true;
                }
                ui.add_space(SP_2_5);
                if error_text_action(ui, &crate::i18n::t("error.report"), rgb(t.accent)) {
                    send_report = true;
                }
                if self.error_copied_fresh() {
                    ui.add_space(SP_2_5);
                    ui.label(
                        RichText::new(crate::i18n::t("error.copied"))
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                    );
                }
            });
        }
        (dismiss, copy_report, send_report)
    }

    /// The crash banner's content, shared by the overlay on the
    /// main screens and the in-flow slot in the connect column:
    /// a title, ONE human sentence, and the three actions. The
    /// raw panic text is never the banner's body; it stays inside
    /// the report, behind View details, Report, and Copy.
    /// Returns the height the banner painted at.
    pub(crate) fn draw_crash_banner(&mut self, ui: &mut egui::Ui, width: f32) -> f32 {
        let t = self.tokens();
        let mut action: Option<&str> = None;
        // The shared popup frame like every floating surface:
        // the danger voice lives in the title's screen, not in
        // a frame stroke (design standard, hairline discipline).
        let banner = crate::theme::popup_frame(t).show(ui, |ui| {
            ui.set_width(width - 24.0);
            ui.label(RichText::new(crate::i18n::t("crash.title")).strong());
            ui.label(
                RichText::new(crate::i18n::t("crash.body")).size(12.0).color(rgb(t.text_secondary)),
            );
            ui.add_space(SP_1_5);
            ui.horizontal(|ui| {
                if crate::widgets::button(
                    ui,
                    t,
                    &crate::i18n::t("crash.report"),
                    crate::widgets::Btn::Primary,
                )
                .clicked()
                {
                    action = Some("report");
                }
                if crate::widgets::button(
                    ui,
                    t,
                    &crate::i18n::t("crash.details"),
                    crate::widgets::Btn::Secondary,
                )
                .clicked()
                {
                    action = Some("details");
                }
                if crate::widgets::button(
                    ui,
                    t,
                    &crate::i18n::t("crash.dismiss"),
                    crate::widgets::Btn::Secondary,
                )
                .clicked()
                {
                    action = Some("dismiss");
                }
            });
        });
        match action {
            Some("report") => {
                if let Some(report) = self.shell.crash_report.clone() {
                    let url = core::crash::crash_issue_url(&report);
                    open_or_copy(self, ui, &url);
                }
                self.dismiss_crash();
            }
            Some("details") => {
                self.shell.crash_copied = false;
                self.shell.crash_details_open = true;
            }
            Some("dismiss") => self.dismiss_crash(),
            _ => {}
        }
        banner.response.rect.height()
    }

    fn dismiss_crash(&mut self) {
        if let Some(report) = &self.shell.crash_report {
            let dir = backend::data_dir().join("crashes");
            let _ = core::crash::mark_seen(&dir, report.timestamp_unix);
        }
        self.shell.crash_report = None;
        self.shell.crash_details_open = false;
        self.shell.crash_copied = false;
    }

    /// The crash details modal: compact and human. A title, one
    /// sentence naming the version that crashed, and the actions.
    /// The full report text (error, location, backtrace) is never
    /// the dialog body; it leaves only through Copy (clipboard)
    /// or Report on GitHub (the prefilled issue), by the user's
    /// choice. Copy confirms inside the dialog ("Copied"), never
    /// as a toast painted over it.
    fn draw_crash_details(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let Some(report) = self.shell.crash_report.clone() else {
            self.shell.crash_details_open = false;
            return;
        };
        // Visibility runs through the popup phase machine, like
        // every other modal: fade and scale in, the same motion
        // shorter on the way out. The report outlives the open
        // flag, so the exit run still has its content.
        let Some(det_p) = crate::anim::popup_phase(
            root.ctx(),
            "crash_details",
            self.shell.crash_details_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.shell.crash_details_open;
        let area = root.max_rect();
        root.painter().rect_filled(area, CornerRadius::ZERO, crate::theme::modal_dim(det_p));
        // The modal sizes to the window like the banners do:
        // the fixed width on wide windows, and never wider than
        // the window minus the same 12.0 side margins, so a
        // portrait window never clips it.
        let size = Vec2::new((area.width() - 24.0).min(460.0), 208.0);
        let rect = egui::Rect::from_center_size(area.center(), size);
        let mut close = false;
        let mut copy = false;
        let mut report_it = false;
        egui::Area::new(egui::Id::unique("crash_details"))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                if det_p < 0.999 {
                    ui.set_opacity(det_p);
                }
                let _modal = crate::theme::popup_frame(t).show(ui, |ui| {
                    ui.set_width(size.x - 24.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("crash.details_title"))
                                .size(15.0)
                                .strong(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                crate::icons::Icon::X,
                                28.0,
                                &crate::i18n::t("common.close"),
                                None,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(SP_1_5);
                    ui.label(
                        RichText::new(crate::i18n::tf(
                            "crash.details_body",
                            "version",
                            &report.app_version,
                        ))
                        .size(12.0)
                        .color(rgb(t.text_secondary)),
                    );
                    ui.add_space(SP_2_5);
                    ui.horizontal(|ui| {
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("crash.report"),
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            report_it = true;
                        }
                        let copy_label = crate::i18n::t(if self.shell.crash_copied {
                            "crash.copied"
                        } else {
                            "crash.copy"
                        });
                        if crate::widgets::button(
                            ui,
                            t,
                            &copy_label,
                            crate::widgets::Btn::Secondary,
                        )
                        .clicked()
                        {
                            copy = true;
                        }
                    });
                });
            });
        crate::anim::popup_transform(
            root.ctx(),
            egui::Id::unique("crash_details"),
            area.center(),
            det_p,
        );
        if copy && !exiting {
            root.ctx().copy_text(report.full_text());
            self.shell.crash_copied = true;
        }
        if report_it && !exiting {
            let url = core::crash::crash_issue_url(&report);
            open_or_copy(self, root, &url);
            self.dismiss_crash();
        }
        if close {
            self.shell.crash_details_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Args;

    const URL: &str = "https://example.invalid/whatsheaven-test-link";

    fn demo_app(ctx: &egui::Context) -> App {
        let mut app = App::new(Args::parse(), ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir (and left its failure notice
        // behind when that start refused); the test owns the
        // state from here and wants a clean demo shell.
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.notice = None;
        app
    }

    fn no_browser(_: &str) -> std::io::Result<()> {
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no opener in the test rig"))
    }

    fn browser(_: &str) -> std::io::Result<()> {
        Ok(())
    }

    fn run(
        app: &mut App,
        ctx: &egui::Context,
        opener: fn(&str) -> std::io::Result<()>,
    ) -> egui::FullOutput {
        ctx.begin_pass(egui::RawInput::default());
        egui::Area::new(egui::Id::unique("open-or-copy-test")).show(ctx, |ui| {
            open_or_copy_with(app, ui, URL, opener);
        });
        let mut out = ctx.end_pass();
        // No renderer will ever apply this frame's texture
        // deltas; clear them so dropping the output is quiet.
        out.textures_delta.clear();
        out
    }

    fn copied_texts(out: &egui::FullOutput) -> Vec<&str> {
        out.platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The About page's Report a bug action (and the crash
    /// banner's report link) reach the browser through
    /// open_or_copy: when the opener fails, the exact URL
    /// must land on the clipboard and the user must be told.
    #[test]
    fn a_failed_open_copies_the_url_and_says_so() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let out = run(&mut app, &ctx, no_browser);
        assert_eq!(copied_texts(&out), [URL], "the link lands on the clipboard instead");
        assert_eq!(
            app.notice_str(),
            Some("Could not open a browser, the link was copied to your clipboard.")
        );
    }

    /// The report an Error notice's actions carry: composed
    /// from the notice text, its source and context, the app
    /// version, and the demo session summary.
    #[test]
    fn an_error_report_from_a_notice_has_every_field() {
        let ctx = egui::Context::default();
        let app = demo_app(&ctx);
        let report = app.error_report_for(
            "Could not save the pasted image: disk full",
            Some("os error 28"),
            "attach: save pasted image",
        );
        let text = report.to_text();
        assert!(text.contains("Error: Could not save the pasted image: disk full"), "{text}");
        assert!(text.contains("Details: os error 28"), "{text}");
        assert!(text.contains("Where: attach: save pasted image"), "{text}");
        assert!(text.contains(&format!("App version: {}", env!("CARGO_PKG_VERSION"))), "{text}");
        assert!(text.contains("Session: mode=demo, connected=no, sync=not applicable"), "{text}");
        let url = report.issue_url();
        assert!(url.starts_with("https://github.com/t3z4/whatsheaven/issues/new?title="), "{url}");
    }

    /// When the opener succeeds, nothing is copied and no
    /// notice appears: the browser has the link.
    #[test]
    fn a_successful_open_leaves_clipboard_and_notice_alone() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let out = run(&mut app, &ctx, browser);
        assert!(copied_texts(&out).is_empty());
        assert_eq!(app.shell.notice, None);
    }
}
