//! The Features settings page: feature configuration (GIF
//! preferences and API keys). The features themselves are
//! built in and always available (qc1654 Item P); this page
//! holds only their genuine configuration.

use super::*;

/// Display label for a stored GIPHY content rating value. The
/// stored values stay the raw GIPHY codes (`giphy::fetch_params`
/// validates and the API expects them); only the rendering is
/// human. Unknown values fall back to the least permissive
/// label, matching the stored default.
pub(super) fn rating_label(stored: &str) -> &'static str {
    match stored {
        "pg" => "PG",
        "pg-13" => "PG-13",
        "r" => "R",
        _ => "General",
    }
}

impl App {
    /// The Features category: GIF preferences and API keys
    /// as plain configuration sections. There are no feature
    /// switches: export, stickers, and GIF search are built
    /// into the app and always available.
    pub(crate) fn page_features(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.features"));
        self.section_gif(ui, t);
        self.section_credentials(ui, t);
    }

    /// GIF search preferences (content rating, results per
    /// search), stored as the raw map `giphy::fetch_params`
    /// validates.
    fn section_gif(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        group_label(ui, t, "GIF search");
        let (limit, rating) = giphy::fetch_params(&self.giphy_prefs);
        let mut new_limit = limit;
        let mut new_rating = rating.clone();
        settings_card(ui, t, |ui| {
            form_row_hl(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "features.gif_rating",
                t,
                "Content rating",
                None,
                |ui| {
                    select(
                        ui,
                        "giphy_rating",
                        crate::widgets::form_control_w(ui),
                        rating_label(&new_rating),
                        |ui| {
                            for r in ["g", "pg", "pg-13", "r"] {
                                ui.selectable_value(&mut new_rating, r.to_owned(), rating_label(r));
                            }
                        },
                    );
                },
            );
            divider(ui, t);
            form_row_hl(
                ui,
                &mut self.settings_highlight,
                self.motion,
                "features.gif_limit",
                t,
                &crate::i18n::t("features.results_per_search"),
                None,
                |ui| {
                    let mut v = f64::from(new_limit);
                    if number_field(ui, t, &mut v, 1.0..=50.0, 96.0, 1.0).changed() {
                        new_limit = v as u32;
                    }
                },
            );
        });
        if new_limit != limit || new_rating != rating {
            self.giphy_prefs.insert("result_limit".to_owned(), serde_json::json!(new_limit));
            self.giphy_prefs.insert("rating".to_owned(), serde_json::json!(new_rating));
            self.persist_settings();
        }
    }

    /// Features declare the slots they need; values live in the
    /// OS keyring (or the 0600 fallback file), never in per-feature
    /// config files.
    pub(crate) fn section_credentials(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        ui.add_space(SP_4);
        group_label(ui, t, "API keys");
        let backend_name = self.credentials.backend_name();
        // A backend whose at-rest protection is weaker than its
        // name might suggest discloses it in the same breath
        // (privacy audit A10: the local secrets file holds the
        // keys unencrypted under its owner-only permissions, and
        // the user should not have to guess that).
        let storage_note = match self.credentials.storage_note() {
            Some(note) => format!(" {note}"),
            None => String::new(),
        };
        let key_hint = format!("Stored in: {backend_name}");
        let slots: Vec<(String, core::credentials::CredentialSlot)> =
            self.credentials.declared_slots().to_vec();
        settings_card(ui, t, |ui| {
            ui.label(
                RichText::new(format!("Stored in: {backend_name}.{storage_note}"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
            if slots.is_empty() {
                ui.label(RichText::new(crate::i18n::t("features.no_key_needed")).size(12.0));
            }
            for (owner, slot) in &slots {
                divider(ui, t);
                ui.label(RichText::new(format!("{} · {}", slot.label, owner)).size(12.0).strong());
                let keys = self.credentials.keys_for(&slot.id);
                if keys.is_empty() {
                    ui.label(
                        RichText::new(crate::i18n::t("features.no_keys_yet"))
                            .size(12.0)
                            .color(rgb(t.text_faint)),
                    );
                }
                let mut remove: Option<String> = None;
                for key in &keys {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(core::credentials::mask(key)).size(12.0).monospace(),
                        );
                        // A key row's only action is removal:
                        // a quiet danger-tinted icon, not a
                        // filled red pill on every row.
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::Delete,
                            28.0,
                            "Remove key",
                            Some(t.danger),
                        )
                        .clicked()
                        {
                            remove = Some(key.clone());
                        }
                    });
                }
                if let Some(key) = remove {
                    let _ = self.credentials.remove_key(&slot.id, &key);
                }
                form_row_hl(
                    ui,
                    &mut self.settings_highlight,
                    self.motion,
                    "features.api_keys",
                    t,
                    "API key",
                    Some(&key_hint),
                    |ui| {
                        let draft = self.credential_drafts.entry(slot.id.clone()).or_default();
                        let avail = ui.available_width();
                        let btn_w = ui.ctx().fonts_mut(|f| {
                            f.layout_no_wrap(
                                "Add key".to_owned(),
                                crate::theme::medium(12.0),
                                egui::Color32::WHITE,
                            )
                            .size()
                            .x
                        }) + 28.0;
                        let spacing = ui.spacing().item_spacing.x;
                        let mut add_clicked = false;
                        if crate::widgets::form_pair_stacks(avail, btn_w, spacing) {
                            ui.vertical(|ui| {
                                text_field_password(ui, t, draft, "Paste an API key", avail);
                                add_clicked = crate::widgets::button(
                                    ui,
                                    t,
                                    "Add key",
                                    crate::widgets::Btn::Primary,
                                )
                                .clicked();
                            });
                        } else {
                            text_field_password(
                                ui,
                                t,
                                draft,
                                "Paste an API key",
                                crate::widgets::form_pair_field_w(avail, btn_w, spacing),
                            );
                            add_clicked = crate::widgets::button(
                                ui,
                                t,
                                "Add key",
                                crate::widgets::Btn::Primary,
                            )
                            .clicked();
                        }
                        if add_clicked {
                            let value = self
                                .credential_drafts
                                .get(&slot.id)
                                .cloned()
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            if !value.is_empty() {
                                match self.credentials.add_key(&slot.id, value) {
                                    Ok(()) => {
                                        self.credential_drafts.remove(&slot.id);
                                    }
                                    Err(e) => {
                                        self.notice =
                                            Some(Notice::error(format!("Credential store: {e}")));
                                    }
                                }
                            }
                        }
                    },
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    /// Adjudication (cycle 11 settings lens, item 62
    /// candidate): the Features API-key pair at row width
    /// 400, composed verbatim from the page's own row (label
    /// column, the pair budget helper, the password field,
    /// the Add key button). The claim: form_pair_field_w
    /// returns a total width budget, but text_field_impl
    /// spends it as the TextEdit desired width inside a
    /// Frame with 10 px symmetric inner margin, so the
    /// painted field is budget + 20 and the button ends
    /// 20 px past the row's right edge.
    #[test]
    fn features_api_key_pair_fits_its_row() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let t = core::theme::Tokens::dark();
        let mut draft = String::new();
        let mut measured = None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(400.0, 80.0));
            let mut row_ui = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("adj62-row"),
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let (pair, row_rect) =
                crate::widgets::form_row(&mut row_ui, t, "API key", None, |ui| {
                    let avail = ui.available_width();
                    let btn_w = ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(
                            "Add key".to_owned(),
                            crate::theme::medium(12.0),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                    }) + 28.0;
                    let spacing = ui.spacing().item_spacing.x;
                    let budget = crate::widgets::form_pair_field_w(avail, btn_w, spacing);
                    assert!(
                        !crate::widgets::form_pair_stacks(avail, btn_w, spacing),
                        "row width 400 must take the side-by-side branch"
                    );
                    crate::widgets::text_field_password(
                        ui,
                        t,
                        &mut draft,
                        "Paste an API key",
                        budget,
                    );
                    let btn =
                        crate::widgets::button(ui, t, "Add key", crate::widgets::Btn::Primary);
                    (btn.rect, budget, avail, spacing)
                });
            measured = Some((pair, row_rect));
        });
        // No renderer applies this frame's texture deltas;
        // clear them so dropping the output is quiet.
        out.textures_delta.clear();
        let ((btn_rect, budget, avail, spacing), _row_rect) = measured.unwrap();
        // The returned row rect is the union of what
        // painted, so it grows with any overflow; the
        // invariants are stated against the width the row
        // was offered (400 from x = 0) and the control area
        // the label column left (400 - avail).
        let frame_w = btn_rect.left() - spacing - (400.0 - avail);
        assert!(
            btn_rect.right() <= 400.5,
            "the Add key button ends at {:.1}, past the offered row width 400.0 \
             (avail {avail:.1}, budget {budget:.1}, painted frame {frame_w:.1})",
            btn_rect.right()
        );
        assert!(
            (frame_w - budget).abs() <= 0.5,
            "the painted field is {frame_w:.1} wide, its budget is {budget:.1}"
        );
    }
}
