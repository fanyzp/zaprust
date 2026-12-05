//! The Privacy settings page: the native client's anatomy.
//! The personal-information section (last seen and online,
//! profile photo, About, status, read receipts), the
//! disappearing-messages section (the default timer), the
//! unlabelled rows (groups, calls, blocked contacts, app
//! lock), and the Advanced section. Every audience row is a
//! chevron row onto a radio picker sub-page rendered in
//! place of the row list, the native drill-in; the values
//! shown are the account's, fetched into `privacy_state`,
//! and a pick goes back through the same SetPrivacy path
//! the rows' cycling used. Two native Advanced rows are
//! absent on purpose: block-unknown-account messages and
//! call IP protection have no backing setting anywhere in
//! the backend or the library, and a switch that does
//! nothing does not ship (see the chats page's media rows
//! for the same rule).

use super::*;

impl App {
    pub(crate) fn page_privacy(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        // The sub-page drill inside the Privacy page: the
        // sub family's slide (see App::with_subpanel_slide), so
        // opening Last seen or the timer page slides it in over
        // the privacy list and Back slides the list back, the WA
        // drawer step, without disturbing the panel-level drill
        // that brought the Privacy page in.
        let sub = self.panels.privacy_subpage;
        let (key, depth) = match sub {
            Some(name) => (crate::shell::panel_key_str(name), 1),
            None => (0, 0),
        };
        self.with_subpanel_slide(ui, key, depth, |this, ui| {
            if let Some(sub) = sub {
                this.privacy_subpage(ui, t, sub);
            } else {
                this.privacy_home(ui, t);
            }
        });
    }

    /// The Privacy page's own list (the audience rows, the
    /// sections below them): what page_privacy shows while no
    /// sub-page is open.
    fn privacy_home(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.panel_privacy"));
        let state = self.session.privacy_state.clone();
        let status_value = self.status_audience_label();
        let mut open: Option<&'static str> = None;
        group_label(ui, t, &crate::i18n::t("privacy.who_can_see"));
        settings_card(ui, t, |ui| {
            let last_seen_value = format!(
                "{}, {}",
                audience_label(&state, "last"),
                audience_label(&state, "online"),
            );
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.last_seen",
                t,
                &crate::i18n::t("privacy.last_seen"),
                &last_seen_value,
            ) {
                open = Some("last_seen");
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.profile_photo",
                t,
                &crate::i18n::t("privacy.profile_photo"),
                &audience_label(&state, "profile"),
            ) {
                open = Some("profile");
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.about_row",
                t,
                &crate::i18n::t("privacy.about_row"),
                &audience_label(&state, "status"),
            ) {
                open = Some("about");
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.status_privacy",
                t,
                &crate::i18n::t("privacy.status_row"),
                &status_value,
            ) {
                open = Some("status");
            }
            divider(ui, t);
            let mut v = self.settings.read_receipts;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.read_receipts",
                t,
                &crate::i18n::t("privacy.read_receipts"),
                &crate::i18n::t("privacy.read_receipts_caption"),
                &mut v,
            );
            if v != self.settings.read_receipts {
                self.set_read_receipts(v);
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("privacy.disappearing_group"));
        settings_card(ui, t, |ui| {
            let timer_value =
                crate::extras::ephemeral_duration_label(self.settings.default_ephemeral_secs);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.default_timer",
                t,
                &crate::i18n::t("privacy.default_timer"),
                &timer_value,
            ) {
                open = Some("timer");
            }
        });
        ui.add_space(SP_4);
        let mut open_blocked = false;
        settings_card(ui, t, |ui| {
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.groups",
                t,
                &crate::i18n::t("privacy.groups_row"),
                &audience_label(&state, "groupadd"),
            ) {
                open = Some("groups");
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.call_adds",
                t,
                &crate::i18n::t("privacy.calls_row"),
                "",
            ) {
                open = Some("calls");
            }
            divider(ui, t);
            let count = self.session.blocked_chats.len();
            let blocked_value = if count == 0 {
                crate::i18n::t("privacy.blocked_none_value")
            } else {
                crate::i18n::tf("privacy.blocked_count", "count", &count.to_string())
            };
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.blocked",
                t,
                &crate::i18n::t("privacy.blocked"),
                &blocked_value,
            ) {
                open_blocked = true;
            }
            divider(ui, t);
            if nav_row(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.app_lock",
                t,
                &crate::i18n::t("privacy.app_lock"),
                &crate::i18n::t("privacy.app_lock_row_desc"),
            ) {
                open = Some("app_lock");
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("privacy.advanced_group"));
        settings_card(ui, t, |ui| {
            self.disable_link_previews_row(ui, t);
        });
        if open_blocked {
            self.panels.settings_blocked_open = true;
        }
        if let Some(sub) = open {
            self.panels.privacy_subpage = Some(sub);
        }
    }

    /// The Status row's value line, in the native wording:
    /// the plain audience name, or the list size for the two
    /// list audiences ("7 contacts excluded" is the native
    /// form for the except audience).
    fn status_audience_label(&self) -> String {
        let mode = self.panels.updates.status_privacy_mode.as_str();
        let count = self.panels.updates.status_privacy_list.len().to_string();
        match mode {
            "except" => crate::i18n::tf("privacy.status_excluded_count", "count", &count),
            "share_with" => crate::i18n::tf("privacy.status_shared_count", "count", &count),
            _ => crate::i18n::t("privacy.status_contacts"),
        }
    }

    /// The Advanced section's one wired row: link previews
    /// off, the native privacy framing of the app's link
    /// preview preference. The row is the switch row's
    /// grammar (the whole row toggles, the switch rides the
    /// shared right edge) with the native description, whose
    /// green Learn more link opens the Help Center through
    /// the system opener and never toggles. The preference
    /// persists here; the per-frame sync in `poll_workers`
    /// hands the new value to the running backend, and to
    /// the next session when none is running.
    fn disable_link_previews_row(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.disable_link_previews");
        let desc = crate::i18n::t("privacy.disable_link_previews_desc");
        let learn = crate::i18n::t("privacy.learn_more");
        let width = ui.available_width();
        let label_w = (width - 208.0).max(120.0);
        let height = row_height(ui, &title, &format!("{desc} {learn}"), label_w);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let id = "privacy.link_previews";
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
        let label_rect = switch_label_rect(rect, label_w);
        let mut learn_more = false;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(label_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(&title).size(16.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.label(RichText::new(&desc).size(14.0).color(rgb(t.text_secondary)));
                        ui.label(RichText::new(" ").size(14.0));
                        let link = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(&learn).size(14.0).color(rgb(t.accent)),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        learn_more = link.clicked();
                    });
                });
            },
        );
        let disabled = !self.settings.link_previews;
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
            disabled,
            response.id,
            response.hovered(),
            response.is_pointer_button_down_on(),
            response.has_focus(),
        );
        if learn_more {
            let _ = open::that("https://faq.whatsapp.com");
        } else if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.settings.link_previews = !self.settings.link_previews;
            let _ = self.persist_settings();
        }
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            id,
            rect,
            t,
        );
    }

    /// One Privacy sub-page in place of the row list: the
    /// radio pickers and the app-lock surface, each with
    /// its own back header, the blocked page's pattern.
    fn privacy_subpage(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens, sub: &'static str) {
        match sub {
            "last_seen" => self.privacy_last_seen_page(ui, t),
            "profile" => self.privacy_audience_page(ui, t, "profile", "privacy.profile_photo"),
            "about" => self.privacy_audience_page(ui, t, "status", "privacy.about_row"),
            "groups" => self.privacy_audience_page(ui, t, "groupadd", "privacy.groups_row"),
            "calls" => self.privacy_calls_page(ui, t),
            "status" => self.privacy_status_page(ui, t),
            "timer" => self.privacy_timer_page(ui, t),
            "app_lock" => self.privacy_app_lock_page(ui, t),
            _ => self.panels.privacy_subpage = None,
        }
    }

    /// A sub-page's header: a back chevron to the Privacy
    /// row list and the page's own title, the blocked
    /// page's pattern. Returns true when back was clicked;
    /// the caller closes the sub-page and returns.
    fn privacy_subpage_header(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        title: &str,
    ) -> bool {
        let mut back = false;
        ui.horizontal(|ui| {
            if crate::widgets::icon_button(
                ui,
                t,
                crate::icons::Icon::ChevronLeft,
                28.0,
                &crate::i18n::t("common.back"),
                None,
            )
            .clicked()
            {
                back = true;
            }
            ui.label(RichText::new(title).font(crate::theme::semibold(crate::theme::TEXT_TITLE)));
        });
        ui.add_space(SP_4);
        back
    }

    /// The Last seen and online picker: the last-seen
    /// audience group (with its exception editor), the
    /// online audience group, and the native footnote.
    fn privacy_last_seen_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.last_seen");
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        group_label(ui, t, &crate::i18n::t("privacy.last_seen_group"));
        settings_card(ui, t, |ui| {
            self.privacy_audience_radios(ui, t, "last", &title);
        });
        group_label(ui, t, &crate::i18n::t("privacy.online_group"));
        settings_card(ui, t, |ui| {
            self.privacy_value_radios(ui, t, "online", &title);
        });
        ui.label(
            RichText::new(crate::i18n::t("privacy.last_seen_footnote"))
                .size(14.0)
                .color(rgb(t.text_secondary)),
        );
    }

    /// One audience picker page (profile photo, About,
    /// groups): the category's four audiences as radios,
    /// with the exception editor under the except audience.
    fn privacy_audience_page(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        category: &'static str,
        title_key: &'static str,
    ) {
        let title = crate::i18n::t(title_key);
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        settings_card(ui, t, |ui| {
            self.privacy_audience_radios(ui, t, category, &title);
        });
    }

    /// The Calls picker: who can add this account to a
    /// call, the calladd category's three audiences. (The
    /// native page's silence-unknown-callers switch has no
    /// backing setting in the backend or the library, so
    /// it is not rendered; see the module note.)
    fn privacy_calls_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.calls_row");
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        settings_card(ui, t, |ui| {
            self.privacy_value_radios(ui, t, "calladd", &title);
        });
    }

    /// Plain radio rows for one category's audiences (the
    /// categories without an exception list: online,
    /// calladd). A pick goes through
    /// [`App::request_set_privacy`]; the displayed selection
    /// always comes from `privacy_state`, so a pick the
    /// server has not confirmed yet does not move the radio.
    fn privacy_value_radios(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        category: &'static str,
        confirm_label: &str,
    ) {
        let current = self.session.privacy_state.get(category).cloned().unwrap_or_default();
        let mut pick: Option<&'static str> = None;
        for &value in crate::live::privacy_audiences(category) {
            let label = crate::live::privacy_value_label(value);
            if radio_row(ui, t, current == value, None, &label, "") {
                pick = Some(value);
            }
        }
        if let Some(value) = pick {
            if value != current {
                self.request_set_privacy(category, value, confirm_label);
            }
        }
    }

    /// The four-audience radio group of one listable
    /// category (last, profile, status, groupadd): the
    /// three plain audiences plus "My contacts except…",
    /// which reveals the exception-list editor under the
    /// radios. Opening the editor is UI state only: nothing
    /// is recorded and nothing is sent, so merely looking
    /// at the editor cannot flip the category to its
    /// exception-list value on the account. A contact
    /// toggle re-sends the whole list as it now stands
    /// through [`App::set_privacy_exceptions`], the dispatch
    /// that sets the category to `contact_blacklist` with
    /// exactly that list.
    fn privacy_audience_radios(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        category: &'static str,
        confirm_label: &str,
    ) {
        let current = self.session.privacy_state.get(category).cloned().unwrap_or_default();
        let editor_open = current == "contact_blacklist"
            || self.session.privacy_exceptions_open.as_deref() == Some(category);
        let mut pick: Option<&'static str> = None;
        let mut open_editor = false;
        let mut close_editor = false;
        for value in ["all", "contacts", "contact_blacklist", "none"] {
            let label = crate::live::privacy_value_label(value);
            let selected =
                if value == "contact_blacklist" { editor_open } else { current == value };
            if radio_row(ui, t, selected, None, &label, "") {
                if value == "contact_blacklist" {
                    open_editor = true;
                } else {
                    pick = Some(value);
                    close_editor = true;
                }
            }
        }
        let mut exception_edits: Vec<Vec<String>> = Vec::new();
        if editor_open {
            ui.add_space(SP_2);
            ui.label(
                RichText::new(crate::i18n::t("privacy.exceptions_caption"))
                    .size(14.0)
                    .color(rgb(t.text_secondary)),
            );
            ui.add_space(SP_1);
            let contacts = self.privacy_contact_options();
            let chosen =
                self.session.privacy_exception_lists.get(category).cloned().unwrap_or_default();
            for (jid, name) in &contacts {
                // The mirror names people in the forms their
                // picks were recorded in, the rows carry
                // current canonical keys: the checked state
                // and the toggle compare through the
                // session's stored-JID resolution, so an
                // exception recorded under a number a
                // re-point has since retired still checks its
                // person's row, and unchecking the row
                // removes that entry.
                let checked = self.privacy_exception_contains(&chosen, jid);
                if crate::widgets::checkbox_row(ui, t, checked, name) {
                    exception_edits.push(self.privacy_exception_toggled(&chosen, jid, checked));
                }
            }
        }
        if let Some(value) = pick {
            if value != current {
                self.request_set_privacy(category, value, confirm_label);
            }
        }
        if open_editor {
            self.session.privacy_exceptions_open = Some(category.to_owned());
        } else if close_editor && self.session.privacy_exceptions_open.as_deref() == Some(category)
        {
            self.session.privacy_exceptions_open = None;
        }
        for next in exception_edits {
            self.set_privacy_exceptions(category, next);
        }
    }

    /// The default-timer picker: the native caption and
    /// the four durations as radios. Dispatch first: the
    /// flip and its persist land only once the command has
    /// left, so a dead channel keeps the known default
    /// instead of a value no answer can reconcile.
    fn privacy_timer_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.default_timer");
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        settings_card(ui, t, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("privacy.default_timer_caption"))
                    .size(14.0)
                    .color(rgb(t.text_secondary)),
            );
            ui.add_space(SP_1);
            for (i, secs) in core::model::EPHEMERAL_OPTIONS.into_iter().enumerate() {
                if i > 0 {
                    divider_inset(ui, t, 34.0);
                }
                let label = crate::extras::ephemeral_duration_label(secs);
                if radio_row(ui, t, self.settings.default_ephemeral_secs == secs, None, &label, "")
                {
                    let sent = !self.session.live_mode
                        || self.send_backend_outcome(
                            backend::BackendCommand::SetDefaultDisappearingTimer {
                                duration_secs: secs,
                            },
                        );
                    if sent {
                        self.settings.default_ephemeral_secs = secs;
                        let _ = self.persist_settings();
                    }
                }
            }
        });
    }

    /// The Status picker page: the status audience editor
    /// (see [`App::status_privacy_section`]) under its own
    /// back header.
    fn privacy_status_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.status_row");
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        self.status_privacy_section(ui, t);
    }

    /// The App lock page: the lock code surface (see
    /// [`App::lock_code_section`]) under its own back
    /// header. The lock section is a search target
    /// (privacy.lock_code): the jump's highlight paints
    /// over the section's scope, like the status
    /// section's.
    fn privacy_app_lock_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let title = crate::i18n::t("privacy.app_lock");
        if self.privacy_subpage_header(ui, t, &title) {
            self.panels.privacy_subpage = None;
            return;
        }
        let scoped = ui.scope(|ui| {
            self.lock_code_section(ui, t);
        });
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            "privacy.lock_code",
            scoped.response.rect,
            t,
        );
    }

    /// The status privacy editor of the Status picker page:
    /// who may see my status updates. The three audiences
    /// are the protocol's own (my contacts, my contacts
    /// except a list, only share with a list); picking one
    /// writes the account's status-privacy record through
    /// the backend, and the list modes edit their list
    /// here, one checkbox per person offered by
    /// privacy_contact_options (DM partners plus saved
    /// contacts), each toggle re-sending the record as it
    /// now stands. The Updates composer computes each
    /// post's audience from the same mirror this section
    /// edits.
    fn status_privacy_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let mode = self.panels.updates.status_privacy_mode.clone();
        let list = self.panels.updates.status_privacy_list.clone();
        let contacts = self.privacy_contact_options();
        let mut change: Option<(String, Vec<String>)> = None;
        let scoped = ui.scope(|ui| {
            settings_card(ui, t, |ui| {
                ui.label(
                    RichText::new(crate::i18n::t("privacy.status_privacy_caption"))
                        .size(14.0)
                        .color(rgb(t.text_secondary)),
                );
                ui.add_space(SP_1);
                for (i, (value, key)) in [
                    ("contacts", "privacy.status_contacts"),
                    ("except", "privacy.status_except"),
                    ("share_with", "privacy.status_share_with"),
                ]
                .into_iter()
                .enumerate()
                {
                    if i > 0 {
                        divider_inset(ui, t, 34.0);
                    }
                    let label = crate::i18n::t(key);
                    if radio_row(ui, t, mode == value, None, &label, "") {
                        change = Some((value.to_owned(), list.clone()));
                    }
                }
                if mode != "contacts" {
                    divider(ui, t);
                    for (jid, name) in &contacts {
                        let checked = list.contains(jid);
                        if crate::widgets::checkbox_row(ui, t, checked, name) {
                            let mut next = list.clone();
                            if checked {
                                next.retain(|j| j != jid);
                            } else {
                                next.push(jid.clone());
                            }
                            change = Some((mode.clone(), next));
                        }
                    }
                }
            });
        });
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            "privacy.status_privacy",
            scoped.response.rect,
            t,
        );
        if let Some((mode, jids)) = change {
            self.set_status_privacy(&mode, jids);
        }
    }

    /// The lock code surface of the App lock page: create,
    /// change or remove the local lock code, the app-lock
    /// switch it enables, and Lock now. Changing or removing
    /// asks for the current code inline; the outcome is
    /// stated inline on failure and as a notice on success.
    /// The caption states the code's bounds (see
    /// core::lockcode): a window gate, not encryption.
    fn lock_code_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let has_code = self.session.lock_code.is_some();
        let mut action: Option<&'static str> = None;
        settings_card(ui, t, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("privacy.lock_caption"))
                    .size(14.0)
                    .color(rgb(t.text_secondary)),
            );
            ui.add_space(SP_2);
            if has_code {
                crate::widgets::text_field_password(
                    ui,
                    t,
                    &mut self.session.lock_current_entry,
                    &crate::i18n::t("locked.current_hint"),
                    240.0,
                );
                ui.add_space(SP_1);
            }
            crate::widgets::text_field_password(
                ui,
                t,
                &mut self.session.lock_new_entry,
                &crate::i18n::t("locked.new_code_hint"),
                240.0,
            );
            if let Some(key) = self.session.lock_form_error {
                ui.add_space(SP_1);
                ui.label(RichText::new(crate::i18n::t(key)).size(14.0).color(rgb(t.danger)));
            }
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                if has_code {
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("privacy.change_code"),
                        crate::widgets::Btn::Secondary,
                    )
                    .clicked()
                    {
                        action = Some("change");
                    }
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("privacy.remove_code"),
                        crate::widgets::Btn::Danger,
                    )
                    .clicked()
                    {
                        action = Some("remove");
                    }
                } else if crate::widgets::button(
                    ui,
                    t,
                    &crate::i18n::t("locked.create_code"),
                    crate::widgets::Btn::Primary,
                )
                .clicked()
                {
                    action = Some("create");
                }
            });
            if has_code {
                divider(ui, t);
                let mut v = self.session.app_lock_enabled;
                switch_row_hl(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    "privacy.app_lock",
                    t,
                    &crate::i18n::t("privacy.app_lock"),
                    &crate::i18n::t("privacy.app_lock_caption"),
                    &mut v,
                );
                if v != self.session.app_lock_enabled {
                    self.session.app_lock_enabled = v;
                    let _ = self.persist_settings();
                }
                divider(ui, t);
                row_with(ui, t, &crate::i18n::t("privacy.lock_now"), "", |ui| {
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("privacy.lock_now"),
                        crate::widgets::Btn::Secondary,
                    )
                    .clicked()
                    {
                        action = Some("lock_now");
                    }
                });
            }
        });
        match action {
            Some("create") => {
                if self.session.lock_new_entry.chars().count() < core::lockcode::MIN_CODE_LEN {
                    self.session.lock_form_error = Some("locked.too_short");
                } else {
                    self.session.lock_code =
                        Some(core::lockcode::LockCode::new(&self.session.lock_new_entry.clone()));
                    let _ = self.persist_settings();
                    self.session.lock_new_entry.clear();
                    self.session.lock_form_error = None;
                    self.shell.notice = Some(Notice::info(crate::i18n::t("privacy.lock_set")));
                }
            }
            Some("change") => {
                if !self
                    .session
                    .lock_code
                    .as_ref()
                    .is_some_and(|c| c.verify(&self.session.lock_current_entry))
                {
                    self.session.lock_form_error = Some("locked.wrong_code");
                } else if self.session.lock_new_entry.chars().count() < core::lockcode::MIN_CODE_LEN
                {
                    self.session.lock_form_error = Some("locked.too_short");
                } else {
                    self.session.lock_code =
                        Some(core::lockcode::LockCode::new(&self.session.lock_new_entry.clone()));
                    let _ = self.persist_settings();
                    self.session.lock_current_entry.clear();
                    self.session.lock_new_entry.clear();
                    self.session.lock_form_error = None;
                    self.shell.notice = Some(Notice::info(crate::i18n::t("privacy.lock_changed")));
                }
            }
            Some("remove") => {
                if !self
                    .session
                    .lock_code
                    .as_ref()
                    .is_some_and(|c| c.verify(&self.session.lock_current_entry))
                {
                    self.session.lock_form_error = Some("locked.wrong_code");
                } else {
                    self.session.lock_code = None;
                    self.session.app_lock_enabled = false;
                    let _ = self.persist_settings();
                    self.session.lock_current_entry.clear();
                    self.session.lock_new_entry.clear();
                    self.session.lock_form_error = None;
                    self.shell.notice = Some(Notice::info(crate::i18n::t("privacy.lock_removed")));
                }
            }
            Some("lock_now") => {
                self.session.app_locked_now = true;
                self.session.code_entry.clear();
                self.session.code_error = None;
            }
            _ => {}
        }
    }
}

/// One audience row's value line: the fetched value's
/// plain name, in the wording WhatsApp itself uses (see
/// [`crate::live::privacy_value_label`]). A category the
/// session has not fetched yet shows the unknown mark,
/// never a guessed audience.
fn audience_label(state: &std::collections::BTreeMap<String, String>, key: &str) -> String {
    state
        .get(key)
        .map(|value| crate::live::privacy_value_label(value))
        .unwrap_or_else(|| "-".to_owned())
}
