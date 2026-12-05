//! The Chats settings page: the native Chat settings
//! panel. Display holds the theme row (a chevron whose
//! value label names the current choice; the click opens
//! the native theme chooser dialog, the popup the native
//! client shows for this choice, not a page) and the
//! default chat
//! background row (a chevron onto the Appearance page's
//! doodle toggle, the conversation background the app
//! actually has; per-chat themes are not a surface the
//! app offers). Chat settings holds the toggles: spell
//! check (with the personal dictionary), replace text
//! with emoji, enter to send, and autoplay animated
//! images. Every row is wired to the behavior it names.
//!
//! Keep chats archived is not on this panel, and it is
//! not in the Archived panel either: the native Chat
//! settings panel does not carry it (the vendored WA
//! Web chats settings drawer and the settings hierarchy
//! list no archive row, and the owner's native Chat
//! frame shows none), and the native Archived panel is
//! its back header, the explainer and the rows only.
//! The explainer names the switch's real home: Settings
//! > Chats on the phone. On this client the setting has
//! no switch; the persisted key and the behavior it
//! drives are unchanged.
//!
//! UNVERIFIED / deferred: the native panel also carries
//! three media rows, "Media upload quality",
//! "Auto-download quality" and "Auto-download media".
//! All three are omitted here on purpose, not forgotten:
//! no backing behavior exists for any of them in this
//! app (no upload-quality setting and no auto-download
//! setting anywhere in the tree), and the standing rule
//! is that a row with no behavior behind it does not
//! ship. They stay omitted until a real behavior lands;
//! the same record lives in docs/FEATURE-MATRIX.md.

use super::*;

impl App {
    /// The Chat panel's back step, shared by both layouts:
    /// it closes the open settings page and the destination
    /// together, so the wide layout returns to the settings
    /// panel list beside the placeholder and the single-pane
    /// layout swaps the page back for the panel list (its
    /// frame keys off `settings_page_open`).
    pub(crate) fn chats_back(&mut self) {
        self.shell.settings_page_open = false;
        self.shell.settings_dest_open = false;
    }

    /// The native header for this panel: a back arrow
    /// returning to the settings panel list and the title
    /// "Chat", not the shared bare page title. Returns true
    /// when the back arrow was clicked (the back step has
    /// already run; the caller stops drawing the page).
    fn chats_header(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) -> bool {
        let mut back = false;
        ui.horizontal(|ui| {
            if crate::widgets::icon_button(
                ui,
                t,
                crate::icons::Icon::ArrowBack,
                32.0,
                &crate::i18n::t("common.back"),
                None,
            )
            .clicked()
            {
                back = true;
            }
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::t("chats_page.title"))
                    .font(crate::theme::semibold(crate::theme::TEXT_HEADING)),
            );
        });
        if back {
            self.chats_back();
        }
        back
    }

    pub(crate) fn page_chats(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        if self.chats_header(ui, t) {
            return;
        }
        ui.add_space(SP_4);
        chats_group_label(ui, t, &crate::i18n::t("chats_page.display"));
        let mut jump: Option<(&'static str, &'static str)> = None;
        let mut open_theme = false;
        chats_group(ui, |ui| {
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
                // The native client answers this row with
                // its theme chooser dialog, not a page jump.
                open_theme = true;
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "chats.chat_background",
                t,
                &crate::i18n::t("chats_page.chat_background"),
                // The native row is a bare title plus
                // chevron, with no second line: the doodle
                // caption stays on the Appearance page the
                // row jumps to, not on this row.
                "",
            ) {
                jump = Some(("Appearance", "appearance.doodle"));
            }
        });
        ui.add_space(SP_4);
        chats_group_label(ui, t, &crate::i18n::t("chats_page.chat_settings"));
        chats_group(ui, |ui| {
            self.spell_section(ui, t);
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
                let _ = self.persist_settings();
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
                let _ = self.persist_settings();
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
                let _ = self.persist_settings();
            }
        });
        self.resync_app_state_card(ui, t);
        if open_theme {
            self.open_theme_dialog();
        }
        if let Some((tab, id)) = jump {
            let now = ui.ctx().input(|i| i.time);
            self.open_setting(tab, id, now);
        }
    }

    /// The Sync group on the Chats page: the repair action
    /// for synced state that has drifted, shown under its own
    /// group label below the chat settings card.
    fn resync_app_state_card(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        chats_group_label(ui, t, &crate::i18n::t("chats_page.sync"));
        chats_group(ui, |ui| {
            // The repair action for synced state that has
            // drifted: the button is live only while a linked
            // session can act and no resync is already running,
            // and a run in flight reads as waiting through the
            // shared loading row like every other wait in the
            // app. The outcome lands as a notice (the trigger
            // leaves a Busy one standing), so the result is
            // visible wherever the user has navigated to by the
            // time the run finishes.
            let running = self.session.live.as_ref().is_some_and(|s| s.app_state_resyncing);
            let can_resync = self.can_resync_app_state();
            let mut resync = false;
            if running {
                row_hl(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "chats.resync_app_state",
                    t,
                    &crate::i18n::t("chats_page.resync_app_state"),
                    &crate::i18n::t("chats_page.resync_app_state_caption"),
                    |ui| {
                        crate::widgets::loading_row(
                            ui,
                            &crate::i18n::t("chats_page.resyncing"),
                            14.0,
                            t.text_secondary,
                        );
                    },
                );
            } else {
                row_hl(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "chats.resync_app_state",
                    t,
                    &crate::i18n::t("chats_page.resync_app_state"),
                    &crate::i18n::t("chats_page.resync_app_state_caption"),
                    |ui| {
                        if crate::widgets::button_enabled(
                            ui,
                            t,
                            &crate::i18n::t("chats_page.resync"),
                            crate::widgets::Btn::Secondary,
                            can_resync,
                        )
                        .clicked()
                        {
                            resync = true;
                        }
                    },
                );
            }
            if resync {
                self.start_app_state_resync();
            }
        });
    }

    /// The spell check row and, behind its expansion
    /// affordance, the personal dictionary editor.
    fn spell_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let mut v = self.settings.spell_check;
        let mut expanded = self.settings.spell_dict_expanded;
        spell_row(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            t,
            &crate::i18n::t("chats_page.spell_check"),
            &crate::i18n::t("chats_page.spell_check_caption"),
            &mut v,
            &mut expanded,
        );
        if expanded != self.settings.spell_dict_expanded {
            self.settings.spell_dict_expanded = expanded;
        }
        if v != self.settings.spell_check {
            self.settings.spell_check = v;
            let _ = self.persist_settings();
        }
        // The personal dictionary lives behind the spell
        // row's own expansion affordance: hidden by
        // default, so the panel's four toggle rows stay
        // contiguous as native has them, and revealed
        // only when the user expands the spell row.
        if self.settings.spell_check && self.settings.spell_dict_expanded {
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
                let _ = self.persist_settings();
            }
        }
    }
}

/// The Chats page's section label: the native panel's
/// section lines are semibold at the 14 px step in the
/// secondary tone. The shared group_label paints the
/// same line in the regular face; this page mirrors the
/// native weight locally until the settings family
/// unifies the helper.
fn chats_group_label(ui: &mut egui::Ui, t: core::theme::Tokens, text: &str) {
    ui.label(RichText::new(text).font(crate::theme::semibold(14.0)).color(rgb(t.text_secondary)));
    ui.add_space(SP_2);
}

/// One group of rows on the Chats page: flat on the
/// panel, closed by air alone. The native panel carries
/// no hairline between its sections (the reference frame
/// shows the next section label after plain space), so
/// this page does not draw the shared settings_card
/// closing line; the spacing keeps that helper's rhythm
/// (SP_4 of air on each side of where the line sat).
fn chats_group(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    body(ui);
    ui.add_space(SP_4);
    ui.add_space(SP_4);
}

/// The spell check toggle row: the shared switch row's
/// grammar plus the personal dictionary's expansion
/// affordance on the row itself. While spell check is on,
/// a chevron sits left of the switch; a click on the
/// chevron's zone expands or collapses the dictionary
/// editor under the row, and a click anywhere else on the
/// row toggles the switch, exactly like the other rows.
/// While spell check is off there is no dictionary to
/// expand, so the row is the plain switch row.
#[allow(clippy::too_many_arguments)]
fn spell_row(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    on: &mut bool,
    expanded: &mut bool,
) {
    let id = "chats.spell_check";
    let width = ui.available_width();
    let label_w = (width - 208.0).max(120.0);
    let height = row_height(ui, title, desc, label_w);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("switch_row", id), response.hovered());
    let press =
        crate::anim::press_factor(ui, ("switch_row", id), response.is_pointer_button_down_on());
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
            label_column(ui, t, title, desc);
        },
    );
    let expand_rect = egui::Rect::from_min_size(
        Pos2::new(rect.right() - crate::widgets::SWITCH_W - 8.0 - 32.0, rect.center().y - 16.0),
        Vec2::new(32.0, 32.0),
    );
    if *on {
        crate::icons::draw(
            ui.painter(),
            if *expanded { crate::icons::Icon::ChevronUp } else { crate::icons::Icon::ChevronDown },
            expand_rect.center(),
            crate::icons::SIZE_TAB,
            rgb(t.text_secondary),
            rgb(t.bg_panel),
        );
    }
    let srect = egui::Rect::from_min_size(
        Pos2::new(
            rect.right() - crate::widgets::SWITCH_W,
            rect.center().y - crate::widgets::SWITCH_H / 2.0,
        ),
        Vec2::new(crate::widgets::SWITCH_W, crate::widgets::SWITCH_H),
    );
    crate::widgets::switch_hosted(
        ui,
        srect,
        t,
        *on,
        response.id,
        response.hovered(),
        response.is_pointer_button_down_on(),
        response.has_focus(),
    );
    let pointer_pos = response.interact_pointer_pos();
    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        let on_expand = *on && pointer_pos.is_some_and(|pos| expand_rect.contains(pos));
        if on_expand {
            *expanded = !*expanded;
        } else {
            *on = !*on;
        }
    }
    paint_highlight(ui, hl, motion, id, rect, t);
}

#[cfg(test)]
mod tests {
    /// The demo dataset in the state a `--demo` launch
    /// builds, the same install the blocked page's tests
    /// use.
    fn demo_app(ctx: &egui::Context) -> crate::state::App {
        let mut app = crate::state::App::new(crate::state::Args::parse(), ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.notice = None;
        app.chatlist.chats = core::model::demo_chats();
        app
    }

    #[test]
    fn chats_back_closes_the_page_in_both_layouts() {
        // The wide layout keys the open page off
        // settings_dest_open and the single-pane layout off
        // settings_page_open; the one back action must
        // clear both so the panel list returns either way.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        app.shell.settings_page_open = true;
        app.shell.settings_dest_open = true;
        app.chats_back();
        assert!(!app.shell.settings_page_open);
        assert!(!app.shell.settings_dest_open);
    }

    #[test]
    fn personal_dictionary_starts_collapsed() {
        // The dictionary is hidden behind the spell row's
        // expansion affordance by default, so a fresh panel
        // shows the four native toggle rows contiguous.
        let ctx = egui::Context::default();
        let app = demo_app(&ctx);
        assert!(!app.settings.spell_dict_expanded);
    }
}
