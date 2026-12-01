//! The Chats settings page: the native Chat settings
//! panel. Display holds the theme row (a chevron onto the
//! Appearance page's real theme choice, its value label
//! naming the current choice) and the default chat
//! background row (a chevron onto the Appearance page's
//! doodle toggle, the conversation background the app
//! actually has; per-chat themes are not a surface the
//! app offers). Chat settings holds the toggles: spell
//! check (with the personal dictionary), replace text
//! with emoji, enter to send, and autoplay animated
//! images. Every row is wired to the behavior it names.
//!
//! Keep chats archived is not on this panel: the native
//! panel does not carry it. Its switch lives in the
//! Archived panel it describes (see chat_list.rs), and
//! the persisted key and behavior are unchanged.

use super::*;

impl App {
    pub(crate) fn page_chats(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.chats"));
        group_label(ui, t, &crate::i18n::t("chats_page.display"));
        let mut jump: Option<(&'static str, &'static str)> = None;
        settings_card(ui, t, |ui| {
            let theme_value = match self.shell.theme_choice {
                ThemeId::Auto => crate::i18n::t("chats_page.theme_system_default"),
                choice => choice.label().to_owned(),
            };
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.theme",
                t,
                &crate::i18n::t("appearance.theme"),
                &theme_value,
            ) {
                jump = Some(("Appearance", "appearance.theme"));
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.chat_background",
                t,
                &crate::i18n::t("chats_page.chat_background"),
                &crate::i18n::t("appearance.doodle_caption"),
            ) {
                jump = Some(("Appearance", "appearance.doodle"));
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("chats_page.chat_settings"));
        settings_card(ui, t, |ui| {
            let mut v = self.settings.spell_check;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.spell_check",
                t,
                &crate::i18n::t("chats_page.spell_check"),
                &crate::i18n::t("chats_page.spell_check_caption"),
                &mut v,
            );
            if v != self.settings.spell_check {
                self.settings.spell_check = v;
                self.persist_settings();
            }
            if self.settings.spell_check {
                divider(ui, t);
                ui.label(
                    egui::RichText::new(crate::i18n::t("chats_page.spell_personal"))
                        .size(14.0)
                        .color(rgb(t.text_secondary)),
                );
                let response = crate::widgets::text_field(
                    ui,
                    t,
                    &mut self.settings.spell_personal_text,
                    &crate::i18n::t("chats_page.spell_personal_hint"),
                    ui.available_width(),
                );
                if response.changed() {
                    // The personal dictionary is a word list:
                    // comma or whitespace separated, stored
                    // sorted and deduplicated, and the live
                    // checker follows at once.
                    let mut words: Vec<String> = self
                        .settings
                        .spell_personal_text
                        .split(|c: char| c == ',' || c.is_whitespace())
                        .map(|w| w.trim().to_owned())
                        .filter(|w| !w.is_empty())
                        .collect();
                    words.sort();
                    words.dedup();
                    self.settings.spell_personal = words;
                    if let Some(checker) = &mut self.settings.spell_checker {
                        checker.set_personal(&self.settings.spell_personal);
                    }
                    self.persist_settings();
                }
            }
            divider(ui, t);
            let mut v = self.settings.replace_emoticons;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.replace_emoticons",
                t,
                &crate::i18n::t("chats_page.replace_emoticons"),
                &crate::i18n::t("chats_page.replace_emoticons_caption"),
                &mut v,
            );
            if v != self.settings.replace_emoticons {
                self.settings.replace_emoticons = v;
                self.persist_settings();
            }
            divider(ui, t);
            let mut v = self.settings.enter_sends;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.enter_sends",
                t,
                &crate::i18n::t("chats_page.enter_sends"),
                &crate::i18n::t("chats_page.enter_sends_caption"),
                &mut v,
            );
            if v != self.settings.enter_sends {
                self.settings.enter_sends = v;
                self.persist_settings();
            }
            divider(ui, t);
            let mut v = self.settings.animated_autoplay;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.animated_autoplay",
                t,
                &crate::i18n::t("chats_page.animated_autoplay"),
                &crate::i18n::t("chats_page.animated_autoplay_caption"),
                &mut v,
            );
            if v != self.settings.animated_autoplay {
                self.settings.animated_autoplay = v;
                self.persist_settings();
            }
        });
        if let Some((tab, id)) = jump {
            let now = ui.ctx().input(|i| i.time);
            self.open_setting(tab, id, now);
        }
    }
}

/// One native chevron row: the title and its current
/// value stacked on the left, the chevron on the shared
/// right edge. The whole row is the click target (the
/// switch rows' grammar: hover and press washes, the
/// search-jump highlight) and the click is reported to
/// the caller, which owns the destination.
#[allow(clippy::too_many_arguments)]
fn nav_row(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    t: core::theme::Tokens,
    title: &str,
    value: &str,
) -> bool {
    let width = ui.available_width();
    let label_w = (width - 208.0).max(120.0);
    let height = row_height(ui, title, value, label_w);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("nav_row", id), response.hovered());
    let press =
        crate::anim::press_factor(ui, ("nav_row", id), response.is_pointer_button_down_on());
    if press > 0.001 {
        let fill =
            core::theme::mix(t.bg_panel_alt, core::theme::pressed_step(t.bg_panel_alt), press);
        ui.painter().rect_filled(rect, crate::theme::RADIUS_MICRO, rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(t.bg_panel, t.bg_panel_alt, hov);
        ui.painter().rect_filled(rect, crate::theme::RADIUS_MICRO, rgb(fill));
    }
    let label_rect =
        egui::Rect::from_min_max(rect.min, Pos2::new(rect.left() + label_w, rect.bottom()));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            label_column(ui, t, title, value);
        },
    );
    crate::icons::draw(
        ui.painter(),
        crate::icons::Icon::ChevronRight,
        Pos2::new(rect.right() - 14.0, rect.center().y),
        crate::icons::SIZE_TAB,
        rgb(t.text_secondary),
        rgb(t.bg_panel),
    );
    paint_highlight(ui, hl, motion, id, rect, t);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
