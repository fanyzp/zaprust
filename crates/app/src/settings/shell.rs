use super::*;
use crate::state::App;
use crate::theme::{rgb, SP_1, SP_2, SP_2_5, SP_3, SP_3_5, SP_SECTION};

impl App {
    pub(crate) fn draw_simple_list_panel(&mut self, root: &mut egui::Ui, title: &str) {
        let t = self.tokens();
        let panel = egui::Panel::left("simple_list")
            .exact_size(280.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                ui.label(
                    RichText::new(title).font(crate::theme::semibold(crate::theme::TEXT_HEADING)),
                );
                ui.add_space(SP_2_5);
                for item in panel_items(title) {
                    let selected = false;
                    let icon: Option<crate::icons::Icon> = None;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    // Selected is the steady panel-alt fill;
                    // hover and press are the eased washes, so
                    // the row under the pointer never reads as
                    // the selected one.
                    if selected {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(crate::theme::RADIUS_SMALL),
                            rgb(t.bg_panel_alt),
                        );
                    } else {
                        let hov = crate::anim::hover_factor(
                            ui,
                            ("settings_simple_row", item),
                            response.hovered(),
                        );
                        if hov > 0.001 {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(crate::theme::RADIUS_SMALL),
                                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                            );
                        }
                        let press = crate::anim::press_factor(
                            ui,
                            ("settings_simple_row", item),
                            response.is_pointer_button_down_on(),
                        );
                        if press > 0.001 {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(crate::theme::RADIUS_SMALL),
                                crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
                            );
                        }
                    }
                    let label_color =
                        if selected { rgb(t.text_primary) } else { rgb(t.text_secondary) };
                    let mut text_x = rect.left() + 12.0;
                    if let Some(icon) = icon {
                        crate::icons::draw(
                            ui.painter(),
                            icon,
                            Pos2::new(rect.left() + 21.0, rect.center().y),
                            crate::icons::SIZE_ROW,
                            if selected { rgb(t.accent) } else { rgb(t.text_secondary) },
                            rgb(t.bg_panel),
                        );
                        text_x = rect.left() + 40.0;
                    }
                    ui.painter().text(
                        Pos2::new(text_x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        tab_label(item),
                        FontId::proportional(15.0),
                        label_color,
                    );
                }
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
    }

    pub(crate) fn draw_settings(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        self.shell.settings_painted_frame = Some(root.ctx().cumulative_frame_nr());
        if self.shell.single_pane {
            self.draw_settings_single_pane(root, t);
            return;
        }
        // Two-pane: the settings panel replaces the chat list
        // at the standard list-panel width, and a picked row's
        // page drills into that same panel (the native drill:
        // the panel's content swaps from the menu list to the
        // page, and the page's back step returns to the list).
        // The content area on the right never carries a
        // settings page: it keeps the empty conversation
        // placeholder in every settings state. While the Edit
        // profile panel is open it takes the left panel's
        // place instead (the native S5 layout: the editor
        // stays in the list zone).
        let width = crate::state::list_panel_width(root.ctx().content_rect().width());
        let profile_open = self.panels.my_profile_open;
        let page_open =
            !profile_open && (self.shell.settings_dest_open || self.panels.settings_blocked_open);
        // The drill key for the panel slide: the landing is
        // depth 0, every page drilled into is depth 1, and the
        // key names the page so a page-to-page step (Privacy to
        // its blocked list) slides forward too. The blocked
        // list is Privacy's own sub-page, so it sits one depth
        // deeper: the step in slides forward and the step back
        // out slides back, instead of both reading as forward.
        let (page_key, page_depth) = if profile_open {
            (crate::shell::panel_key_str("profile"), 1)
        } else if self.panels.settings_blocked_open {
            (crate::shell::panel_key_str("blocked"), 2)
        } else if page_open {
            (crate::shell::panel_key_str(self.settings.settings_tab), 1)
        } else {
            (0, 0)
        };
        let mut profile_intents = crate::profile::MyProfileIntents::default();
        let panel = egui::Panel::left("settings_panel")
            .exact_size(width)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                profile_intents = self.with_panel_slide(ui, page_key, page_depth, |this, ui| {
                    let mut intents = crate::profile::MyProfileIntents::default();
                    if profile_open {
                        intents = this.settings_my_profile_body(ui, t);
                    } else if page_open {
                        this.settings_panel_page(ui, t);
                    } else {
                        this.settings_panel_body(ui, t);
                    }
                    intents
                });
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        self.apply_my_profile_intents(profile_intents);
        // The native landing state: the ordinary Chats empty
        // state on the right while Settings is open, the same
        // placeholder the conversation pane shows when no
        // chat is selected.
        self.draw_conversation_placeholder(root);
    }

    /// A picked row's page inside the two-pane left panel:
    /// the shared back header (chevron plus the row's title)
    /// over the page, and its back step closes the
    /// destination so the panel shows the menu list again.
    /// The Chats page and the blocked-contacts page draw
    /// their own back headers, so the shared one is skipped
    /// for them, the same rule the single-pane layout uses.
    fn settings_panel_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        if !self.panels.settings_blocked_open && self.settings.settings_tab != "Chats" {
            ui.horizontal(|ui| {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::ChevronLeft,
                    32.0,
                    &crate::i18n::t("common.back"),
                    None,
                )
                .clicked()
                {
                    self.shell.settings_dest_open = false;
                    self.shell.settings_page_open = false;
                }
                ui.add_space(SP_1);
                ui.label(
                    RichText::new(tab_label(self.settings.settings_tab))
                        .font(crate::theme::semibold(19.0)),
                );
            });
            ui.add_space(SP_3_5);
        }
        self.settings_page(ui, t, true);
    }

    /// Single-pane Settings: the panel takes the whole width
    /// (its header chevron leaves Settings for the chats);
    /// picking a row swaps the panel for that row's page, and
    /// the page's chevron steps back to the panel. The
    /// two-step pattern the old full-screen settings used,
    /// generalized to the panel.
    fn draw_settings_single_pane(&mut self, root: &mut egui::Ui, t: core::theme::Tokens) {
        if self.panels.my_profile_open {
            // Single-pane: the Edit profile panel takes the
            // whole width, like every settings sub-panel in
            // this layout; its back arrow returns to the
            // settings landing.
            let mut profile_intents = crate::profile::MyProfileIntents::default();
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel))
                        .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
                )
                .show(root, |ui| {
                    profile_intents = self.with_panel_slide(
                        ui,
                        crate::shell::panel_key_str("profile"),
                        1,
                        |this, ui| this.settings_my_profile_body(ui, t),
                    );
                });
            self.apply_my_profile_intents(profile_intents);
            self.shell.settings_painted_frame = None;
            return;
        }
        if !self.shell.settings_page_open {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel))
                        .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
                )
                .show(root, |ui| {
                    self.with_panel_slide(ui, 0, 0, |this, ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ChevronLeft,
                            32.0,
                            &crate::i18n::t("settings.back_chats"),
                            None,
                        )
                        .clicked()
                        {
                            this.shell.screen = crate::state::Screen::Chats;
                        }
                        this.settings_panel_body(ui, t);
                    });
                });
            // A panel frame ends the page visit: clearing the
            // painted frame makes the next page frame count as
            // a reopen in draw_settings.
            self.shell.settings_painted_frame = None;
            return;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_app))
                    .inner_margin(Margin::symmetric(28, SP_SECTION as i8)),
            )
            .show(root, |ui| {
                let (page_key, page_depth) = if self.panels.settings_blocked_open {
                    (crate::shell::panel_key_str("blocked"), 2)
                } else {
                    (crate::shell::panel_key_str(self.settings.settings_tab), 1)
                };
                self.with_panel_slide(ui, page_key, page_depth, |this, ui| {
                    // The Chats page draws its own native header
                    // (back arrow plus "Chat", whose back step is
                    // App::chats_back), so the shared single-pane
                    // header would double it; every other page
                    // keeps the shared header.
                    if this.settings.settings_tab != "Chats" {
                        ui.horizontal(|ui| {
                            if crate::widgets::icon_button(
                                ui,
                                t,
                                crate::icons::Icon::ChevronLeft,
                                32.0,
                                &crate::i18n::t("common.back"),
                                None,
                            )
                            .clicked()
                            {
                                this.shell.settings_page_open = false;
                            }
                            ui.add_space(SP_1);
                            ui.label(
                                RichText::new(tab_label(this.settings.settings_tab))
                                    .font(crate::theme::semibold(19.0)),
                            );
                        });
                        ui.add_space(SP_3_5);
                    }
                    this.settings_page(ui, t, false);
                });
            });
    }

    /// The Edit profile panel's body in the settings flow:
    /// the profile editor drawn into the panel the settings
    /// layout is hosting (the left panel, or the full width
    /// in single-pane mode), with the account's phone number
    /// from the same read-back the Account page reads.
    fn settings_my_profile_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
    ) -> crate::profile::MyProfileIntents {
        let mode = self.my_profile_mode();
        let phone = self.own_phone_number();
        let username = self.own_username();
        crate::profile::draw_my_profile_body(
            ui,
            t,
            &mut self.panels.my_profile,
            mode,
            crate::profile::MyProfileRows {
                username: if username.is_empty() { None } else { Some(username.as_str()) },
                phone: phone.as_deref(),
            },
        )
    }

    /// Applies the Edit profile panel's intents after its
    /// draw (the pattern the modal host used). The panel
    /// has no save button: a committed field editor raises
    /// `save`, a photo removal raises `remove_photo`, and
    /// a photo pick that actually landed raises it too;
    /// all three persist at once through the in-place
    /// save, and the panel stays open. The back arrow's
    /// close intent returns to the settings landing by
    /// clearing the open flag.
    fn apply_my_profile_intents(&mut self, intents: crate::profile::MyProfileIntents) {
        if intents.pick_photo {
            let picked_before = self.panels.my_profile.picked_photo.clone();
            let path_before = self.panels.my_profile.photo_path.clone();
            self.pick_my_profile_photo();
            let landed = self.panels.my_profile.picked_photo != picked_before
                || self.panels.my_profile.photo_path != path_before;
            if landed {
                self.save_my_profile_in_place();
            }
        }
        if intents.save || intents.remove_photo {
            self.save_my_profile_in_place();
        }
        if intents.close {
            self.panels.my_profile_open = false;
        }
    }

    /// The account name the panel header titles itself with:
    /// the profile's own name once seeded, else the account
    /// read-back's name, else the signed-in session's label,
    /// else the demo account's name (the same fallback chain
    /// the account modal's header uses).
    pub(super) fn settings_account_name(&self) -> String {
        let own = self.panels.my_profile.name.trim();
        if !own.is_empty() {
            return own.to_owned();
        }
        if let Some(account) = &self.panels.my_profile.account {
            if !account.name.trim().is_empty() {
                return account.name.clone();
            }
        }
        if self.session.live_mode {
            return self.session.live.as_ref().map_or_else(
                || "Live account".to_owned(),
                |s| {
                    if s.account.is_empty() {
                        "Live account".to_owned()
                    } else {
                        s.account.clone()
                    }
                },
            );
        }
        "t3z4".to_owned()
    }

    /// The settings panel's body, shared by the two-pane
    /// left panel and the single-pane full-width panel: the
    /// account name as the title, the search field under it,
    /// the centred avatar block, the menu rows the search
    /// keeps, and the red Log out row pinned to the bottom.
    fn settings_panel_body(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let name = self.settings_account_name();
        let name = crate::widgets::ellipsize(
            ui,
            &name,
            crate::theme::semibold(22.0),
            ui.available_width(),
        );
        ui.label(RichText::new(name).font(crate::theme::semibold(22.0)));
        ui.add_space(SP_2_5);
        crate::widgets::text_field(
            ui,
            t,
            &mut self.settings.settings_search,
            &crate::i18n::t("settings.panel_search"),
            ui.available_width().max(120.0),
        );
        ui.add_space(SP_2);
        let query = self.settings.settings_search.trim().to_lowercase();
        // The Log out row pins to the panel's bottom; the
        // scroll area above it takes what remains.
        let logout_h = 52.0;
        let scroll_h = (ui.available_height() - logout_h).max(80.0);
        crate::widgets::show_scroll_area_at_panel_edge(
            ui,
            "settings_panel",
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(scroll_h),
            |ui| {
                if query.is_empty() {
                    self.settings_avatar_block(ui, t);
                    ui.add_space(SP_3);
                }
                let rows = panel_rows_for_query(&query);
                for row in rows {
                    let selected = self.shell.settings_dest_open
                        && row.tab.is_some()
                        && row.tab == Some(self.settings.settings_tab);
                    let dot = row.id == "help" && self.update_available();
                    if settings_panel_row(ui, t, row, selected, dot) {
                        match row.tab {
                            Some(tab) => {
                                self.settings.settings_tab = tab;
                                // Row navigation leaves the blocked
                                // page: it belongs to Privacy &
                                // Security's flow, not to the panel.
                                self.panels.settings_blocked_open = false;
                                self.shell.settings_dest_open = true;
                                // In single-pane mode this swaps the
                                // panel for the page (ignored in
                                // two-pane mode).
                                self.shell.settings_page_open = true;
                            }
                            None => {
                                // The Profile row opens the Edit
                                // profile panel in this same panel
                                // zone (see draw_settings).
                                self.open_my_profile();
                            }
                        }
                    }
                }
                if !query.is_empty() {
                    self.settings_search_result_list(ui, t, &query);
                }
            },
        );
        // Log out, in red, at the panel's bottom: the row
        // parks the same house confirmation the account menu
        // parks, and its confirm button performs the real
        // logout. With no linked session there is nothing to
        // log out of, so the row stays inert, as the account
        // menu's row stays hidden there.
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), logout_h), Sense::click());
        let hov = crate::anim::hover_factor(ui, "settings_logout_row", response.hovered());
        if hov > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
            );
        }
        crate::icons::draw(
            ui.painter(),
            crate::icons::Icon::LogOut,
            Pos2::new(rect.left() + 22.0, rect.center().y),
            crate::icons::SIZE_MENU,
            rgb(t.danger),
            rgb(t.bg_panel),
        );
        ui.painter().text(
            Pos2::new(rect.left() + 52.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t("account.log_out"),
            FontId::proportional(16.0),
            rgb(t.danger),
        );
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && self.can_log_out()
        {
            self.shell.ui_confirm = Some(crate::state::UiConfirm::LogOut);
        }
    }

    /// The panel's centred identity block: the thought
    /// bubble over a large own avatar. The bubble carries
    /// the profile's about line (the existing status text)
    /// when one is set, and the native placeholder line
    /// otherwise. The whole block is the account surface's
    /// entry point: it opens the account modal (My Profile,
    /// connection, log out, quit), the door the old profile
    /// header row carried, so every account action stays
    /// reachable from the panel. The opening frame is
    /// recorded so the modal's outside-click check does not
    /// read this click as a dismissal.
    fn settings_avatar_block(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let about = self.panels.my_profile.about.trim();
        let bubble_text = if about.is_empty() {
            crate::i18n::t("settings.panel_mood_hint")
        } else {
            about.to_owned()
        };
        let bubble_font = FontId::proportional(14.0);
        let text_w = ui.ctx().fonts_mut(|f| {
            f.layout_no_wrap(bubble_text.clone(), bubble_font.clone(), egui::Color32::WHITE)
                .size()
                .x
        });
        let bubble_w = (text_w + 36.0).min(ui.available_width());
        let bubble_h = 34.0;
        // The native avatar disc spans about a third of the
        // panel's width (measured on the native refs: a
        // ~150 px disc across the ~450 px settings panel of
        // image-c45aab2e.png), so the radius follows the
        // panel width instead of a fixed size.
        let avatar_r = ui.available_width() / 6.0;
        // The thought bubble's tail is two descending dots
        // between the pill and the disc (measured on the
        // same refs): a larger dot tucked under the pill,
        // then a smaller one, both sized off the disc.
        let dot_big_r = avatar_r * 0.15;
        let dot_small_r = avatar_r * 0.075;
        let tail_h = dot_big_r * 2.0 + dot_small_r * 2.0 + 4.0;
        let total_h = bubble_h + tail_h + avatar_r * 2.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), total_h), Sense::click());
        let bubble = egui::Rect::from_min_size(
            Pos2::new(rect.center().x - bubble_w / 2.0, rect.top()),
            Vec2::new(bubble_w, bubble_h),
        );
        ui.painter().rect_filled(
            bubble,
            CornerRadius::same((bubble_h / 2.0) as u8),
            rgb(t.bg_panel_alt),
        );
        // The thought bubble's tail: two descending dots,
        // the larger tucked under the pill and the smaller
        // below it, pointing at the avatar.
        let dot_big_c = Pos2::new(rect.center().x, bubble.bottom() + dot_big_r * 0.55);
        ui.painter().circle_filled(dot_big_c, dot_big_r, rgb(t.bg_panel_alt));
        ui.painter().circle_filled(
            Pos2::new(rect.center().x, dot_big_c.y + dot_big_r + 2.0 + dot_small_r),
            dot_small_r,
            rgb(t.bg_panel_alt),
        );
        let shown =
            crate::widgets::ellipsize(ui, &bubble_text, bubble_font.clone(), bubble_w - 24.0);
        ui.painter().text(
            bubble.center(),
            egui::Align2::CENTER_CENTER,
            shown,
            bubble_font,
            rgb(t.text_secondary),
        );
        crate::profile::paint_my_avatar_disc(
            ui.painter(),
            Pos2::new(rect.center().x, rect.top() + bubble_h + tail_h + avatar_r),
            avatar_r,
            &self.panels.my_profile,
            t,
        );
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.shell.account_menu_open = true;
            self.shell.account_menu_open_frame = Some(ui.ctx().cumulative_frame_nr());
        }
    }

    /// The registry results under the panel's filtered rows
    /// while a query is typed, grouped under the native
    /// panel's rows (see `panel_row_for_tab`): the old
    /// full-screen category taxonomy no longer groups
    /// anything. Results are an index only: activating one
    /// switches the page and highlights the row there; no
    /// control is ever duplicated here.
    fn settings_search_result_list(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        query: &str,
    ) {
        let results = settings_search_results(query);
        let mut activate: Option<(&'static str, &'static str)> = None;
        let mut any = false;
        for row in SETTINGS_PANEL_ROWS {
            let matches: Vec<&(&'static str, &'static str, String)> = results
                .iter()
                .filter(|c| panel_row_for_tab(c.0).is_some_and(|r| r.id == row.id))
                .collect();
            if matches.is_empty() {
                continue;
            }
            any = true;
            ui.add_space(SP_2);
            group_label(ui, t, &crate::i18n::t(row.title_key));
            for (matches_tab, id, title) in &matches {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
                let hov =
                    crate::anim::hover_factor(ui, ("settings_search_row", *id), response.hovered());
                if hov > 0.001 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(crate::theme::RADIUS_MICRO),
                        crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                    );
                }
                let press = crate::anim::press_factor(
                    ui,
                    ("settings_search_row", *id),
                    response.is_pointer_button_down_on(),
                );
                if press > 0.001 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(crate::theme::RADIUS_MICRO),
                        crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
                    );
                }
                ui.painter().text(
                    Pos2::new(rect.left() + 12.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(12.0),
                    rgb(t.text_secondary),
                );
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    activate = Some((matches_tab, id));
                }
            }
            ui.add_space(SP_2);
        }
        if !any && panel_rows_for_query(query).is_empty() {
            ui.label(
                RichText::new(crate::i18n::t("settings.no_match"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some((tab, id)) = activate {
            self.open_setting(tab, id, ui.ctx().input(|i| i.time));
        }
    }

    /// The selected category's page in its scroll area, shared
    /// by the two-pane layout (inside the left panel, under
    /// the shared back header) and the single-pane layout
    /// (the whole width). `at_panel_edge` is the two-pane
    /// case: the page's bar then hugs the left panel's right
    /// edge (see `show_scroll_area_at_panel_edge`); the
    /// single-pane page sits in its own wider frame, where
    /// the plain area stands.
    fn settings_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens, at_panel_edge: bool) {
        // A tab switch (or the blocked page opening or closing)
        // crossfades the page in on the motion system's SWITCH
        // run, the way screen switches fade in the shell: the
        // nav column beside it never fades, only the page does.
        // The key is compared before the page draws, and the nav
        // is drawn earlier in the same frame, so a click's first
        // frame of the new page already starts at zero.
        let key = (self.settings.settings_tab, self.panels.settings_blocked_open);
        match self.shell.anim.settings_key {
            None => self.shell.anim.settings_key = Some(key),
            Some(prev) if prev != key => {
                self.shell.anim.settings_key = Some(key);
                self.shell.anim.settings_fade =
                    Some(self.fresh_anim(crate::motion::dur::SWITCH, ui.ctx()));
            }
            _ => {}
        }
        let now = ui.ctx().input(|i| i.time);
        let fade_p = crate::motion::Anim::drive_with(
            &mut self.shell.anim.settings_fade,
            ui.ctx(),
            now,
            crate::motion::ease_wa_signature,
        );
        let page_area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        let page_body = |ui: &mut egui::Ui| {
            if fade_p < 0.999 {
                ui.set_opacity(fade_p);
            }
            // The page itself is a vertical stack whatever
            // layout the hosting scroll area inherits, so
            // force it here.
            ui.vertical(|ui| {
                // The 680 cap holds when the window offers
                // it; below that the column takes what the
                // window actually has, so the page shrinks
                // instead of clipping at the window edge
                // under display scaling.
                ui.set_max_width(ui.available_width().min(680.0));
                // The Shortcuts visit ends the same way:
                // showing any other page re-arms the page's
                // once-per-visit raise of the shortcuts
                // dialog.
                if self.settings.settings_tab != "Shortcuts" {
                    self.shell.shortcuts_page_seen = false;
                }
                if self.panels.settings_blocked_open {
                    // The blocked-contacts page lives inside
                    // the settings panel (reached from Privacy
                    // & Security): a left list panel like every
                    // secondary surface, never a full screen.
                    self.page_blocked(ui, t);
                } else {
                    // Settings pages carry the reference
                    // client's 24 px content inset: the page
                    // title, the section headers and the row
                    // titles all share that one left axis, and
                    // controls end the same distance from the
                    // right edge. The blocked page above is a
                    // list panel and keeps the list geometry.
                    egui::Frame::new().inner_margin(Margin::symmetric(24, 0)).show(ui, |ui| {
                        match self.settings.settings_tab {
                            "Account" => self.page_account(ui, t),
                            "Appearance" => self.page_appearance(ui, t),
                            "Chats" => self.page_chats(ui, t),
                            "Notifications" => self.page_notifications(ui, t),
                            "Privacy & Security" => self.page_privacy(ui, t),
                            "Shortcuts" => self.page_shortcuts(ui, t),
                            "Help" => self.page_help(ui, t),
                            _ => self.page_about(ui, t),
                        }
                    });
                }
                ui.add_space(SP_3);
            });
        };
        if at_panel_edge {
            crate::widgets::show_scroll_area_at_panel_edge(
                ui,
                "settings_page",
                page_area,
                page_body,
            );
        } else {
            crate::widgets::show_scroll_area(ui, "settings_page", page_area, page_body);
        }
    }

    /// Jumps to one settings row, the search field's
    /// activation: switch to the row's page, open it (in
    /// single-pane mode the page replaces the category list),
    /// arm the row highlight, and clear the search field.
    pub(crate) fn open_setting(&mut self, tab: &'static str, id: &'static str, now: f64) {
        self.settings.settings_tab = tab;
        self.panels.settings_blocked_open = false;
        // The jump lands on the surface that paints the row:
        // every registered row anchors on its page's top level
        // except the lock code, which lives inside the app
        // lock subpage. Open that subpage for it, and clear
        // any stale subpage for the rest, or the highlight
        // would fire on a surface that is not on screen.
        self.panels.privacy_subpage =
            if id == "privacy.lock_code" { Some("app_lock") } else { None };
        self.shell.settings_dest_open = true;
        self.shell.settings_page_open = true;
        self.settings.settings_highlight =
            Some(SettingHighlight { id, started: now, scroll: true });
        self.settings.settings_search.clear();
    }
}
