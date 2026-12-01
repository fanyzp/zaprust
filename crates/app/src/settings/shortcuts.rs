//! The Shortcuts settings page and the Keyboard shortcuts
//! dialog it opens. Like the reference client, the settings
//! list entry opens a modal dialog: two columns of label and
//! key-cap rows over a dim, scrollable, with one green OK
//! button. The rows render from the same table the shortcut
//! handler answers (crate::shortcuts::SHORTCUTS), so the
//! dialog cannot promise a chord the app does not honor, or
//! hide one it does.

use super::*;
use crate::shortcuts::{Shortcut, ShortcutSection};

impl App {
    pub(crate) fn page_shortcuts(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.shortcuts"));
        // The page is the dialog's door: showing it raises the
        // modal once per visit (any other page ends the visit,
        // see settings_page), and a settings-search jump to a
        // shortcut row raises it again for that visit.
        if !self.shortcuts_page_seen {
            self.shortcuts_page_seen = true;
            self.shortcuts_open = true;
        }
        if self.settings_highlight.as_ref().is_some_and(|h| h.id.starts_with("shortcut_")) {
            self.shortcuts_open = true;
        }
        settings_card(ui, t, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
            let hov = crate::anim::hover_factor(ui, "shortcuts_open_row", response.hovered());
            if hov > 0.001 {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(crate::theme::RADIUS_MICRO),
                    crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                );
            }
            ui.painter().text(
                Pos2::new(rect.left() + 12.0, rect.center().y - 9.0),
                egui::Align2::LEFT_CENTER,
                crate::i18n::t("shortcuts.title"),
                FontId::proportional(14.0),
                rgb(t.text_primary),
            );
            ui.painter().text(
                Pos2::new(rect.left() + 12.0, rect.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                crate::i18n::t("shortcuts.launcher_caption"),
                FontId::proportional(12.0),
                rgb(t.text_secondary),
            );
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.shortcuts_open = true;
            }
        });
        ui.add_space(SP_2);
        ui.label(
            RichText::new(crate::i18n::t("shortcuts.note")).size(12.0).color(rgb(t.text_faint)),
        );
    }

    /// The Keyboard shortcuts modal: a dim over the app, a
    /// centered dark panel with the title, the two-column
    /// scrollable row list (the Calls rows under their own
    /// heading), and the green OK pill at the bottom right.
    /// Clicking the dim or pressing Escape closes it too; the
    /// Escape half lives in the shortcut handler, which stands
    /// down for everything else while the dialog is open.
    pub(crate) fn draw_shortcuts_dialog(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let t = self.tokens();
        let mut close = false;
        egui::Area::new(egui::Id::unique("shortcuts_dim"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ui.ctx().content_rect();
                let resp = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, 0.0, crate::theme::modal_dim(1.0));
                if resp.clicked() {
                    close = true;
                }
            });
        egui::Area::new(egui::Id::unique("shortcuts_dialog"))
            .pivot(egui::Align2::CENTER_CENTER)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let screen = ui.ctx().content_rect();
                let width = (screen.width() - 48.0).clamp(320.0, 880.0);
                let height = (screen.height() - 48.0).clamp(280.0, 640.0);
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .corner_radius(CornerRadius::same(crate::theme::RADIUS_PANEL))
                    .inner_margin(Margin::symmetric(28, 24))
                    .show(ui, |ui| {
                        ui.set_width(width - 56.0);
                        ui.set_height(height - 48.0);
                        ui.label(
                            RichText::new(crate::i18n::t("shortcuts.title"))
                                .font(crate::theme::semibold(20.0))
                                .color(rgb(t.text_primary)),
                        );
                        ui.add_space(SP_3);
                        let body_h = (height - 48.0 - 120.0).max(120.0);
                        egui::ScrollArea::vertical()
                            .id_salt("shortcuts_dialog_scroll")
                            .max_height(body_h)
                            .show(ui, |ui| {
                                let main: Vec<&Shortcut> = crate::shortcuts::SHORTCUTS
                                    .iter()
                                    .filter(|s| s.section == ShortcutSection::Main)
                                    .collect();
                                shortcut_columns(
                                    ui,
                                    t,
                                    &mut self.settings_highlight,
                                    self.motion,
                                    &main,
                                );
                                ui.add_space(SP_4);
                                ui.label(
                                    RichText::new(crate::i18n::t("shortcuts.calls"))
                                        .font(crate::theme::semibold(crate::theme::TEXT_HEADING))
                                        .color(rgb(t.text_primary)),
                                );
                                ui.add_space(SP_3);
                                let calls: Vec<&Shortcut> = crate::shortcuts::SHORTCUTS
                                    .iter()
                                    .filter(|s| s.section == ShortcutSection::Calls)
                                    .collect();
                                shortcut_columns(
                                    ui,
                                    t,
                                    &mut self.settings_highlight,
                                    self.motion,
                                    &calls,
                                );
                            });
                        ui.add_space(SP_3);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("shortcuts.ok"),
                                crate::widgets::Btn::Primary,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.shortcuts_open = false;
        }
    }
}

/// The dialog's two-column row block: the first half of the
/// rows fills the left column, the rest the right, the
/// reference dialog's reading order.
fn shortcut_columns(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    rows: &[&Shortcut],
) {
    let half = rows.len().div_ceil(2);
    ui.columns(2, |cols| {
        for (col, chunk) in cols.iter_mut().zip([&rows[..half], &rows[half..]]) {
            for shortcut in chunk {
                shortcut_row(col, t, hl, motion, shortcut);
            }
        }
    });
}

/// One dialog row: the action label on the left, its key-cap
/// chips right-aligned. A settings-search highlight armed for
/// this row paints here, like every other settings row.
fn shortcut_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    shortcut: &Shortcut,
) {
    // The 12 px right inset keeps the key caps clear of the
    // dialog's scroll bar, which floats over the content's
    // right edge.
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new((ui.available_width() - 12.0).max(0.0), 40.0),
        Sense::hover(),
    );
    paint_highlight(ui, hl, motion, shortcut.id, rect, t);
    ui.painter().text(
        Pos2::new(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::i18n::t(shortcut.label_key),
        FontId::proportional(13.5),
        rgb(t.text_primary),
    );
    // The key caps: one chip per chord part, laid out from
    // the row's right edge backwards so the sequence reads
    // left to right in chord order.
    let parts: Vec<&str> = shortcut.chord.split('+').collect();
    let mut x = rect.right();
    for part in parts.iter().rev() {
        let chip_w = 14.0 + part.chars().count() as f32 * 7.0;
        x -= chip_w;
        let chip = egui::Rect::from_min_size(
            Pos2::new(x, rect.center().y - 11.0),
            Vec2::new(chip_w, 22.0),
        );
        ui.painter().rect(
            chip,
            CornerRadius::same(5),
            rgb(t.bg_panel_alt),
            egui::Stroke::new(1.0, rgb(t.border)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            chip.center(),
            egui::Align2::CENTER_CENTER,
            *part,
            FontId::proportional(11.0),
            rgb(t.text_secondary),
        );
        x -= 4.0;
    }
}
