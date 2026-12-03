//! The Privacy & Security settings page: receipts, presence, account privacy.

use super::*;

impl App {
    pub(crate) fn page_privacy(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.privacy"));
        group_label(ui, t, &crate::i18n::t("privacy.receipts_group"));
        settings_card(ui, t, |ui| {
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
            divider(ui, t);
            let mut lp = self.settings.link_previews;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.link_previews",
                t,
                &crate::i18n::t("privacy.link_previews"),
                &crate::i18n::t("privacy.link_previews_caption"),
                &mut lp,
            );
            if lp != self.settings.link_previews {
                // Persisted here; the per-frame sync in
                // `poll_workers` hands the new value to the
                // running backend, and to the next session when
                // none is running.
                self.settings.link_previews = lp;
                self.persist_settings();
            }
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("privacy.default_timer"));
        let scoped = ui.scope(|ui| {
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
                    if radio_row(
                        ui,
                        t,
                        self.settings.default_ephemeral_secs == secs,
                        None,
                        &label,
                        "",
                    ) {
                        // Dispatch first: the flip
                        // and its persist land only once the
                        // command has left, so a dead channel
                        // keeps the known default instead of a
                        // value no answer can reconcile.
                        let sent = !self.session.live_mode
                            || self.send_backend_outcome(
                                backend::BackendCommand::SetDefaultDisappearingTimer {
                                    duration_secs: secs,
                                },
                            );
                        if sent {
                            self.settings.default_ephemeral_secs = secs;
                            self.persist_settings();
                        }
                    }
                }
            });
        });
        paint_highlight(
            ui,
            &mut self.settings.settings_highlight,
            self.settings.motion,
            "privacy.default_timer",
            scoped.response.rect,
            t,
        );
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("privacy.account"));
        if self.session.live_mode && !self.session.privacy_state.is_empty() {
            // These genuinely round-trip to WhatsApp through the
            // library's privacy API while linked.
            let state = self.session.privacy_state.clone();
            let contacts = self.privacy_contact_options();
            let exception_lists = self.session.privacy_exception_lists.clone();
            let exceptions_open = self.session.privacy_exceptions_open.clone();
            let mut cycle: Vec<(&str, String)> = Vec::new();
            let mut exception_edits: Vec<(&str, Vec<String>)> = Vec::new();
            let mut open_editor: Option<&str> = None;
            let call_adds_label = crate::i18n::t("privacy.call_adds");
            let messages_label = crate::i18n::t("privacy.messages_row");
            let defense_label = crate::i18n::t("privacy.defense_mode");
            let rows: [(&str, &str); 8] = [
                ("Last seen", "last"),
                ("Online", "online"),
                ("Profile photo", "profile"),
                ("About", "status"),
                ("Group adds", "groupadd"),
                (call_adds_label.as_str(), "calladd"),
                (messages_label.as_str(), "messages"),
                (defense_label.as_str(), "defense"),
            ];
            let scoped = ui.scope(|ui| {
                settings_card(ui, t, |ui| {
                    for (label, key) in rows {
                        let current = state.get(key).cloned().unwrap_or_else(|| "-".to_owned());
                        // The rows the protocol gives an
                        // exception list carry a second button
                        // that opens the list editor: cycling
                        // alone can never express it. The
                        // backend's SetPrivacyExceptions accepts
                        // last, profile, status and groupadd;
                        // status has its own audience editor
                        // below, so the list editor serves the
                        // other three.
                        let listable = matches!(key, "last" | "profile" | "groupadd");
                        let value_label = crate::live::privacy_value_label(&current);
                        let exceptions_label = crate::i18n::t("privacy.set_exceptions");
                        // The two buttons together are wider
                        // than the row's control reserve: at
                        // narrow widths they stack under the
                        // label instead of painting across it.
                        let mut control_w = crate::widgets::button_width(ui, &value_label);
                        if listable {
                            control_w += ui.spacing().item_spacing.x
                                + crate::widgets::button_width(ui, &exceptions_label);
                        }
                        // A stacked pair wider
                        // than the row itself splits onto
                        // two right-aligned lines; on one
                        // line it paints past the row's
                        // left edge.
                        let pair_split =
                            listable && two_button_pair_splits(ui.available_width(), control_w);
                        let control = |ui: &mut egui::Ui| {
                            if pair_split {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if crate::widgets::button(
                                            ui,
                                            t,
                                            &value_label,
                                            crate::widgets::Btn::Secondary,
                                        )
                                        .clicked()
                                        {
                                            cycle.push((key, label.to_owned()));
                                        }
                                    },
                                );
                            } else if crate::widgets::button(
                                ui,
                                t,
                                &value_label,
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                cycle.push((key, label.to_owned()));
                            }
                            if pair_split {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if crate::widgets::button(
                                            ui,
                                            t,
                                            &exceptions_label,
                                            crate::widgets::Btn::Secondary,
                                        )
                                        .clicked()
                                        {
                                            open_editor = Some(key);
                                        }
                                    },
                                );
                            } else if listable
                                && crate::widgets::button(
                                    ui,
                                    t,
                                    &exceptions_label,
                                    crate::widgets::Btn::Secondary,
                                )
                                .clicked()
                            {
                                // Opening the editor is UI state
                                // only: nothing is recorded and
                                // nothing is sent, so merely
                                // looking at the editor cannot
                                // flip the category to its
                                // exception-list value on the
                                // account. The dispatch happens
                                // on a contact toggle below.
                                open_editor = Some(key);
                            }
                        };
                        // A lone value button stacks on the
                        // same rule: the title's
                        // widest wrapped line is its natural
                        // width capped at the label column's
                        // 120, and a button reaching it paints
                        // over its glyphs (the long call-adds
                        // title with the Known contacts value
                        // at the minimum window).
                        let stacks = if listable {
                            two_button_row_stacks(ui.available_width(), control_w)
                        } else {
                            let title_w = ui
                                .fonts_mut(|f| {
                                    f.layout_no_wrap(
                                        label.to_owned(),
                                        egui::FontId::proportional(16.0),
                                        egui::Color32::WHITE,
                                    )
                                    .size()
                                    .x
                                })
                                .min(120.0);
                            single_control_row_stacks(ui.available_width(), title_w, control_w)
                        };
                        if stacks && pair_split {
                            row_with_stacked_pair(ui, t, label, "", control);
                        } else if stacks {
                            row_with_stacked(ui, t, label, "", control);
                        } else {
                            row_with(ui, t, label, "", control);
                        }
                        if listable
                            && (current == "contact_blacklist"
                                || exceptions_open.as_deref() == Some(key))
                        {
                            // The exception editor, inline under
                            // its row while the category wears
                            // the exception-list value or the
                            // user has opened it by hand: one
                            // checkbox per person offered by
                            // privacy_contact_options (DM partners
                            // plus saved contacts), each toggle
                            // re-sends the whole list as it now
                            // stands.
                            ui.label(
                                RichText::new(crate::i18n::t("privacy.exceptions_caption"))
                                    .size(14.0)
                                    .color(rgb(t.text_secondary)),
                            );
                            let chosen = exception_lists.get(key).cloned().unwrap_or_default();
                            for (jid, name) in &contacts {
                                // The mirror names people in
                                // the forms their picks were
                                // recorded in, the rows carry
                                // current canonical keys: the
                                // checked state and the toggle
                                // compare through the session's
                                // stored-JID resolution, so an
                                // exception recorded under a
                                // number a re-point has since
                                // retired still checks its
                                // person's row, and unchecking
                                // the row removes that entry.
                                let checked = self.privacy_exception_contains(&chosen, jid);
                                if crate::widgets::checkbox_row(ui, t, checked, name) {
                                    let next =
                                        self.privacy_exception_toggled(&chosen, jid, checked);
                                    exception_edits.push((key, next));
                                }
                            }
                        }
                        divider(ui, t);
                    }
                    ui.label(
                        RichText::new(crate::i18n::t("privacy.live_note"))
                            .size(14.0)
                            .color(rgb(t.text_faint)),
                    );
                });
            });
            for id in ["privacy.call_adds", "privacy.messages_row", "privacy.defense_mode"] {
                paint_highlight(
                    ui,
                    &mut self.settings.settings_highlight,
                    self.settings.motion,
                    id,
                    scoped.response.rect,
                    t,
                );
            }
            for (category, label) in cycle {
                self.request_cycle_privacy(category, &label);
            }
            if let Some(category) = open_editor {
                self.session.privacy_exceptions_open = Some(category.to_owned());
            }
            for (category, jids) in exception_edits {
                self.set_privacy_exceptions(category, jids);
            }
            ui.add_space(SP_4);
            self.status_privacy_section(ui, t);
        } else {
            settings_card(ui, t, |ui| {
                ui.label(
                    RichText::new(
                        "Last seen & online, profile photo, About, and group adds are \
                         managed on your phone in WhatsApp > Settings > Privacy. When \
                         WhatsHeaven is linked, this page shows and edits them here for real.",
                    )
                    .size(14.0)
                    .color(rgb(t.text_secondary)),
                );
            });
        }
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("privacy.blocked"));
        settings_card(ui, t, |ui| {
            let count = self.session.blocked_chats.len();
            let caption = if count == 0 {
                crate::i18n::t("privacy.blocked_none")
            } else {
                crate::i18n::tf("privacy.blocked_count", "count", &count.to_string())
            };
            let mut open = false;
            row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "privacy.blocked",
                t,
                &crate::i18n::t("privacy.blocked"),
                &caption,
                |ui| {
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("common.open"),
                        crate::widgets::Btn::Secondary,
                    )
                    .clicked()
                    {
                        open = true;
                    }
                },
            );
            if open {
                self.panels.settings_blocked_open = true;
            }
        });
        ui.add_space(SP_4);
        // The lock section is a search target (privacy.lock_code):
        // the jump's highlight paints over the section's scope,
        // like the default timer's and the status section's.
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
        ui.add_space(SP_4);
        group_label(ui, t, "Security");
        settings_card(ui, t, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("privacy.two_step_note"))
                    .size(14.0)
                    .color(rgb(t.text_secondary)),
            );
        });
    }

    /// The status privacy section of Privacy & Security: who
    /// may see my status updates. The three audiences are the
    /// protocol's own (my contacts, my contacts except a list,
    /// only share with a list); picking one writes the
    /// account's status-privacy record through the backend, and
    /// the list modes edit their list here, one checkbox per
    /// person offered by privacy_contact_options (DM partners
    /// plus saved contacts), each toggle re-sending the record
    /// as it now stands. The Updates composer computes each
    /// post's audience from the same mirror this section edits.
    fn status_privacy_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        group_label(ui, t, &crate::i18n::t("privacy.status_privacy"));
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

    /// The lock code section of Privacy & Security: create,
    /// change or remove the local lock code, the app-lock
    /// switch it enables, and Lock now. Changing or removing
    /// asks for the current code inline; the outcome is
    /// stated inline on failure and as a notice on success.
    /// The caption states the code's bounds (see
    /// core::lockcode): a window gate, not encryption.
    fn lock_code_section(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        group_label(ui, t, &crate::i18n::t("privacy.lock_group"));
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
                    self.persist_settings();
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
                    self.persist_settings();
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
                    self.persist_settings();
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
                    self.persist_settings();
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
