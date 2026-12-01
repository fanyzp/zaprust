//! Pickers and media sending: the emoji/GIF/sticker picker, the forward picker, and the media send paths behind them.

use super::*;

impl App {
    pub(crate) fn draw_picker(&mut self, ctx: &egui::Context) {
        // Motion: the picker fades/rises in when it opens and
        // plays the same run back, shorter, when it closes.
        let now = ctx.input(|i| i.time);
        if self.picker.open && !self.anim.picker_was_open {
            self.anim.picker = Some(self.fresh_anim(crate::motion::dur::SLIDE, ctx));
            self.anim.picker_closing = false;
            // A fresh opening re-reads the archive's sticker
            // scan: stickers received since the last opening
            // join the synced sections' resolution table.
            self.picker.synced_sticker_refs = None;
        }
        if !self.picker.open && self.anim.picker_was_open {
            self.anim.picker = Some(self.fresh_anim(crate::motion::dur::EXIT, ctx));
            self.anim.picker_closing = true;
        }
        self.anim.picker_was_open = self.picker.open;
        if !self.picker.open && !self.anim.picker_closing {
            return;
        }
        let run_p = crate::motion::Anim::drive(&mut self.anim.picker, ctx, now);
        if self.anim.picker_closing && self.anim.picker.is_none() {
            self.anim.picker_closing = false;
            return;
        }
        // Visual openness: the entrance run drives it 0 to 1,
        // the exit run drives it 1 back to 0.
        let picker_p = if self.anim.picker_closing { 1.0 - run_p } else { run_p };
        let picker_slide = if self.motion.slides() {
            (1.0 - picker_p) * crate::motion::PICKER_RISE_PX
        } else {
            0.0
        };
        // Refresh sticker packs each time the picker is drawn (cheap:
        // a directory listing of small PNG packs).
        let root = crate::extras::feature_state_dir().join("stickers");
        let _ = stickers::ensure_default_pack(&root);
        if let Ok(packs) = stickers::list_packs(&root) {
            self.picker.sticker_packs = packs;
        }
        let screen = ctx.content_rect();
        let t = self.tokens;
        // Fake-frost underlay behind the panel: the panel's outer
        // size is its 340 px content plus the popup frame's
        // margins, and the underlay rect pads it a little on every
        // side. Painted on the background layer, it deepens the
        // frost under the near-opaque panel fill so stream text
        // stops bleeding through in two layers; it slides with
        // the panel so the two never separate mid-animation.
        let underlay = egui::Rect::from_min_size(
            egui::Pos2::new(
                screen.left() + 430.0 - 10.0,
                screen.bottom() - 470.0 + picker_slide - 10.0,
            ),
            Vec2::new(364.0 + 20.0, 360.0 + 20.0),
        );
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            underlay,
            CornerRadius::same(crate::theme::RADIUS_PANEL),
            crate::theme::glass_underlay(t),
        );
        egui::Area::new(egui::Id::unique("media_picker"))
            .fixed_pos(egui::Pos2::new(
                screen.left() + 430.0,
                screen.bottom() - 470.0 + picker_slide,
            ))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    if picker_p < 0.999 {
                        ui.set_opacity(picker_p);
                    }
                    ui.set_width(340.0);
                    ui.set_height(340.0);
                    match self.picker.tab.as_str() {
                        "gif" => self.picker_gif_tab(ui),
                        "stickers" => self.picker_stickers_tab(ui),
                        _ => self.picker_emoji_tab(ui, t),
                    }
                    // One tab row for every tab, along the
                    // bottom, so the panel's chrome stays put
                    // as the user switches tabs.
                    crate::widgets::soft_separator(ui, t);
                    let active = self.picker.tab.clone();
                    self.picker_tab_row(ui, t, &active);
                });
            });
    }

    /// The one tab row for the whole picker, along the bottom
    /// for every tab: Emoji (always present) plus the
    /// feature-owned tabs as shared chips (one tab treatment,
    /// the pill family's Chip size), with the close button
    /// pinned right. Switching to the GIF tab kicks its trending
    /// fetch when nothing has loaded yet, as the old emoji-pane
    /// row did.
    fn picker_tab_row(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens, active: &str) {
        ui.horizontal(|ui| {
            if crate::widgets::chip(ui, &crate::i18n::t("emoji.tab"), active == "emoji", t)
                .clicked()
            {
                self.picker.tab = "emoji".to_owned();
            }
            for tab in Self::picker_tabs() {
                if crate::widgets::chip(ui, &tab.label, active == tab.tab_id, t).clicked() {
                    self.picker.tab = tab.tab_id.clone();
                    if tab.tab_id == "gif" && self.picker.giphy_items.is_empty() {
                        self.start_giphy_trending();
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::X,
                    26.0,
                    &crate::i18n::t("common.close"),
                    None,
                )
                .clicked()
                {
                    self.picker.open = false;
                }
            });
        });
    }

    /// The emoji tab: the shared search pill on top, the Recent
    /// strip, then the categorized grid. The tab row lives
    /// outside the panes now (draw_picker paints it along the
    /// bottom for all three tabs). GIF and Stickers stay
    /// feature-gated exactly as before.
    fn picker_emoji_tab(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        // The picker is the color-emoji font's first-need
        // surface: opening it drives the lazy install, so the
        // device face is registered here first if the frame
        // loop has not landed it yet.
        crate::emoji_font::poll_lazy_install(ui.ctx());
        // Search field: the shared search pill, the same field
        // the list panels use. Filtering lowercases the
        // query on change.
        let search = crate::widgets::search_pill(
            ui,
            t,
            egui::Id::unique("emoji_search"),
            &crate::i18n::t("emoji.search_hint"),
            &mut self.picker.emoji_search,
        );
        if search.changed() {
            self.picker.emoji_search = self.picker.emoji_search.to_lowercase();
        }
        ui.add_space(SP_1);
        let query = self.picker.emoji_search.trim().to_owned();
        let recents = self.picker.emoji_recents.clone();
        crate::widgets::show_scroll_area(ui, "emoji_grid", egui::ScrollArea::vertical(), |ui| {
            let mut used: Option<String> = None;
            if query.is_empty() && !recents.is_empty() {
                section_label(ui, t, &crate::i18n::t("emoji.recent"));
                ui.horizontal_wrapped(|ui| {
                    for emoji in recents.iter().take(crate::rich_ui::emoji::RECENT_CAP) {
                        if emoji_button(ui, emoji) {
                            used = Some(emoji.clone());
                        }
                    }
                });
                ui.add_space(SP_1_5);
            }
            for group in crate::rich_ui::emoji::GROUPS {
                let hits: Vec<&(&str, &str)> =
                    group.emoji.iter().filter(|e| emoji::matches(e, &query)).collect();
                if hits.is_empty() {
                    continue;
                }
                if query.is_empty() {
                    section_label(ui, t, &crate::i18n::t(group.label_key));
                }
                ui.horizontal_wrapped(|ui| {
                    for emoji in hits {
                        if emoji_button(ui, emoji.0) {
                            used = Some((*emoji.0).to_owned());
                        }
                    }
                });
                ui.add_space(SP_1_5);
            }
            if let Some(emoji) = used {
                emoji::note_used(&mut self.picker.emoji_recents, &emoji);
                self.composer.draft.push_str(&emoji);
            }
        });
    }

    fn picker_gif_tab(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        let pool = self.credentials.pool_for(giphy::KEY_SLOT);
        match giphy::tab_state(&pool, self.picker.giphy_rejected) {
            giphy::TabState::NeedsKey | giphy::TabState::KeyRejected => {
                // The no-key state (matches the reference design):
                // explain, link the developer portal, and route to
                // the CENTRAL credentials UI, never a per-feature
                // key field.
                egui::Frame::new()
                    .fill(rgb(t.bg_panel_alt))
                    .corner_radius(crate::theme::RADIUS_SMALL)
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("pickers.gif_needs_key"))
                                .size(15.0)
                                .strong(),
                        );
                        if self.picker.giphy_rejected {
                            ui.label(
                                RichText::new(crate::i18n::t("pickers.gif_key_rejected"))
                                    .size(12.0)
                                    .color(rgb(t.danger)),
                            );
                        }
                        ui.label(
                            RichText::new(
                                "ZapRust uses your own GIPHY key, stored once in the \
                                 central credential store; features never keep their \
                                 own keys.",
                            )
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                        );
                        ui.hyperlink_to("Get a key at developers.giphy.com", GIPHY_DEVELOPERS_URL);
                        if crate::widgets::button(
                            ui,
                            t,
                            "Open Settings > AI",
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            self.screen = crate::state::Screen::Settings;
                            self.picker.open = false;
                        }
                    });
            }
            giphy::TabState::Ready => {
                ui.horizontal(|ui| {
                    crate::widgets::text_field(
                        ui,
                        t,
                        &mut self.picker.giphy_query,
                        "Search GIFs",
                        130.0,
                    );
                    if crate::widgets::button(ui, t, "Search", crate::widgets::Btn::Secondary)
                        .clicked()
                    {
                        self.start_giphy_search();
                    }
                    if crate::widgets::button(ui, t, "Trending", crate::widgets::Btn::Secondary)
                        .clicked()
                    {
                        self.start_giphy_trending();
                    }
                });
                if self.picker.giphy_items.is_empty() {
                    if self.picker.giphy_responded {
                        // A result arrived and it was empty: that
                        // is an answer, not a wait, so it gets the
                        // plain empty text instead of a spinner
                        // that would promise more is coming.
                        ui.label(
                            RichText::new(crate::i18n::t("picker.empty"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                    } else {
                        // The fetch-in-flight row: the shared
                        // loading row, so waiting reads as waiting.
                        crate::widgets::loading_row(
                            ui,
                            &crate::i18n::t("picker.loading"),
                            14.0,
                            t.text_secondary,
                        );
                    }
                }
                let items = self.picker.giphy_items.clone();
                let now = ui.ctx().input(|i| i.time);
                crate::widgets::show_scroll_area(
                    ui,
                    "giphy_grid",
                    egui::ScrollArea::vertical(),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for item in &items {
                                let loaded =
                                    self.picker.giphy_textures.contains_key(&item.preview_url);
                                if loaded {
                                    // Loaded tiles keep the GIF label.
                                    let btn = egui::Button::new(RichText::new("GIF"))
                                        .min_size(Vec2::new(76.0, 56.0));
                                    if tile_add(ui, t, |ui| ui.add(btn))
                                        .on_hover_text(&item.title)
                                        .clicked()
                                    {
                                        self.send_gif(item);
                                    }
                                } else {
                                    // Pending preview: a pulsing skeleton
                                    // tile (the pulse breathes on a slow
                                    // sine so the grid reads as loading,
                                    // not as broken buttons).
                                    let pulse = 0.55
                                        + 0.3
                                            * f32::sin(
                                                (now * crate::motion::SKELETON_PULSE_RATE) as f32,
                                            );
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(76.0, 56.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(8),
                                        egui::Color32::from_rgba_unmultiplied(
                                            rgb(t.bg_panel_alt).r(),
                                            rgb(t.bg_panel_alt).g(),
                                            rgb(t.bg_panel_alt).b(),
                                            (255.0 * pulse) as u8,
                                        ),
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(8),
                                        egui::Stroke::new(1.0_f32, rgb(t.border)),
                                        egui::StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "GIF",
                                        egui::FontId::proportional(10.0),
                                        rgb(t.text_faint),
                                    );
                                }
                            }
                        });
                    },
                );
            }
        }
    }

    /// The stickers tab's synced sections: the account's
    /// favorite stickers and its recent stickers, resolved
    /// against the references the archive recorded for the
    /// messages that carried them. A filehash the archive
    /// holds no reference for is skipped: there is nothing to
    /// fetch it with, and a tile that cannot ever paint or
    /// send would be a dead control. Both sections show only
    /// when non-empty.
    fn synced_sticker_sections(&mut self, ui: &mut egui::Ui) {
        // Resolve the archive scan once per picker opening
        // (draw_picker clears the cache as the picker opens).
        if self.picker.synced_sticker_refs.is_none() {
            let rows = self
                .live
                .as_ref()
                .and_then(|s| s.store.as_ref())
                .and_then(|store| store.sticker_refs_by_filehash().ok())
                .unwrap_or_default();
            self.picker.synced_sticker_refs = Some(rows);
        }
        let scan = self.picker.synced_sticker_refs.clone().unwrap_or_default();
        // Both sections follow the scan's newest-first order:
        // favorites by their newest archived occurrence, and
        // recents as the scan minus the occurrences the
        // synced removals cover (a removal covers the uses
        // at or before its own point; a later use is recent
        // again), bounded so the section
        // stays a strip.
        let favorites: Vec<String> = scan
            .iter()
            .map(|(hash, _, _)| hash.clone())
            .filter(|hash| self.synced_sticker_favorites.contains(hash))
            .collect();
        let recents: Vec<String> = scan
            .iter()
            .filter(|(hash, _, ts)| {
                !crate::live::recent_sticker_suppressed(
                    &self.synced_recent_sticker_removals,
                    hash,
                    *ts,
                )
            })
            .map(|(hash, _, _)| hash.clone())
            .take(SYNCED_RECENTS_CAP)
            .collect();
        if !favorites.is_empty() {
            ui.label(RichText::new(crate::i18n::t("pickers.favorites")).size(12.0).strong());
            self.synced_sticker_row(ui, &favorites, &scan);
        }
        if !recents.is_empty() {
            ui.label(RichText::new(crate::i18n::t("pickers.recents")).size(12.0).strong());
            self.synced_sticker_row(ui, &recents, &scan);
        }
        if !favorites.is_empty() || !recents.is_empty() {
            ui.add_space(SP_2_5);
        }
    }

    /// One synced section's tiles. A resolved tile with no
    /// bytes yet queues its by-reference fetch on first sight
    /// (once: the in-flight and failed sets remember); when
    /// the bytes land, the tile paints the sticker, and a
    /// click sends it through the picker's sticker send.
    fn synced_sticker_row(
        &mut self,
        ui: &mut egui::Ui,
        hashes: &[String],
        scan: &[(String, backend::StickerRef, i64)],
    ) {
        let t = self.tokens;
        let mut to_fetch: Vec<(String, backend::StickerRef)> = Vec::new();
        let mut to_send: Option<Vec<u8>> = None;
        ui.horizontal_wrapped(|ui| {
            for hash in hashes {
                let texture_id = self.picker.synced_sticker_textures.get(hash).map(|h| h.id());
                if texture_id.is_none()
                    && !self.picker.synced_sticker_bytes.contains_key(hash)
                    && !self.picker.synced_sticker_fetching.contains(hash)
                    && !self.picker.synced_sticker_failed.contains(hash)
                {
                    if let Some((_, reference, _)) = scan.iter().find(|(h, _, _)| h == hash) {
                        to_fetch.push((hash.clone(), reference.clone()));
                    }
                }
                let clicked = match texture_id {
                    Some(id) => tile_add(ui, t, |ui| {
                        ui.add(egui::Button::image(egui::load::SizedTexture::new(
                            id,
                            Vec2::new(52.0, 52.0),
                        )))
                        .clicked()
                    }),
                    None => tile_add(ui, t, |ui| {
                        // The pack tiles' skeleton language: a
                        // resting placeholder while the bytes
                        // are on their way.
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(52.0, 52.0), egui::Sense::click());
                        ui.painter().rect_filled(rect, CornerRadius::same(8), rgb(t.bg_panel_alt));
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "Sticker",
                            egui::FontId::proportional(10.0),
                            rgb(t.text_faint),
                        );
                        resp.clicked()
                    }),
                };
                if clicked {
                    // A click sends only when the bytes are
                    // already in; a tile still fetching has
                    // nothing to send yet.
                    if let Some(bytes) = self.picker.synced_sticker_bytes.get(hash) {
                        to_send = Some(bytes.clone());
                    }
                }
            }
        });
        for (filehash, sticker_ref) in to_fetch {
            if self.send_backend_outcome(backend::BackendCommand::FetchStickerByRef {
                filehash: filehash.clone(),
                sticker_ref,
            }) {
                self.picker.synced_sticker_fetching.insert(filehash);
            }
        }
        if let Some(bytes) = to_send {
            self.send_sticker_bytes(ui.ctx(), bytes);
        }
    }

    fn picker_stickers_tab(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        let root = crate::extras::feature_state_dir().join("stickers");
        let packs = self.picker.sticker_packs.clone();
        // The synced sections sit above the local packs,
        // separate from them: favorites and recents are the
        // account's stickers, the packs below are this
        // device's files.
        if self.live_mode {
            self.synced_sticker_sections(ui);
        }
        if packs.is_empty() {
            ui.label(crate::i18n::t("pickers.no_packs_yet"));
        }
        // Stickers with no texture yet, queued for the preview
        // worker after the draw. The draw path only binds
        // already-decoded textures; reading and decoding happen
        // on the worker (see extras::request_sticker_previews).
        let mut missing: Vec<std::path::PathBuf> = Vec::new();
        for pack in &packs {
            ui.label(RichText::new(&pack.name).size(12.0).strong());
            ui.horizontal_wrapped(|ui| {
                for sticker in &pack.stickers {
                    let name = sticker
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let texture_id = self.picker.sticker_textures.get(sticker).map(|h| h.id());
                    if texture_id.is_none()
                        && !self.picker.sticker_pending.contains(sticker)
                        && !self.picker.sticker_failures.still_failed(sticker)
                    {
                        missing.push(sticker.clone());
                    }
                    let clicked = match texture_id {
                        Some(id) => tile_add(ui, t, |ui| {
                            ui.add(egui::Button::image(egui::load::SizedTexture::new(
                                id,
                                Vec2::new(52.0, 52.0),
                            )))
                            .on_hover_text(&name)
                            .clicked()
                        }),
                        None => tile_add(ui, t, |ui| {
                            // No art yet: the tile speaks the
                            // picker's skeleton language instead of
                            // wearing a stock button (a pending
                            // preview pulses like the GIF tiles, a
                            // failed one rests static), and it
                            // still sends on click, as before.
                            let failed = self.picker.sticker_failures.still_failed(sticker);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(52.0, 52.0), egui::Sense::click());
                            // The same pulse the GIF skeleton
                            // tiles breathe on (a failed preview
                            // rests at full strength instead).
                            let now = ui.ctx().input(|i| i.time);
                            let pulse = if failed {
                                1.0
                            } else {
                                0.55 + 0.3
                                    * f32::sin((now * crate::motion::SKELETON_PULSE_RATE) as f32)
                            };
                            let base = rgb(t.bg_panel_alt);
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(8),
                                egui::Color32::from_rgba_unmultiplied(
                                    base.r(),
                                    base.g(),
                                    base.b(),
                                    (255.0 * pulse) as u8,
                                ),
                            );
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(8),
                                egui::Stroke::new(1.0_f32, rgb(t.border)),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "Sticker",
                                egui::FontId::proportional(10.0),
                                rgb(t.text_faint),
                            );
                            resp.on_hover_text(&name).clicked()
                        }),
                    };
                    if clicked {
                        self.send_sticker(ui.ctx(), sticker, &name);
                    }
                }
            });
            ui.horizontal(|ui| {
                if crate::widgets::button(ui, t, "Delete pack", crate::widgets::Btn::Danger)
                    .clicked()
                {
                    // Deleting a pack removes files with no
                    // undo: it confirms through the shared modal
                    // (section 24), which also speaks the result.
                    self.ui_confirm = Some(crate::state::UiConfirm::DeleteStickerPack {
                        dir: pack.dir.clone(),
                        name: pack.name.clone(),
                    });
                }
            });
        }
        self.request_sticker_previews(missing);
        ui.add_space(SP_2_5);
        ui.label(
            RichText::new(crate::i18n::t("pickers.new_pack_name"))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        ui.horizontal(|ui| {
            crate::widgets::text_field(ui, t, &mut self.picker.sticker_new_pack, "", 220.0);
            if crate::widgets::button(ui, t, "New pack", crate::widgets::Btn::Secondary).clicked()
                && !self.picker.sticker_new_pack.trim().is_empty()
            {
                let name = self.picker.sticker_new_pack.clone();
                match stickers::create_pack(&root, &name) {
                    Ok(_) => self.picker.sticker_new_pack.clear(),
                    Err(e) => self.notice = Some(Notice::error(e)),
                }
            }
        });
        ui.label(
            RichText::new(crate::i18n::t("pickers.new_sticker_text"))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        ui.horizontal(|ui| {
            crate::widgets::text_field(ui, t, &mut self.picker.sticker_new_text, "", 220.0);
            if crate::widgets::button(ui, t, "Add text sticker", crate::widgets::Btn::Secondary)
                .clicked()
            {
                if let Some(first) = packs.first() {
                    let text = self.picker.sticker_new_text.clone();
                    match stickers::add_text_sticker(&first.dir, &text) {
                        Ok(_) => self.picker.sticker_new_text.clear(),
                        Err(e) => self.notice = Some(Notice::error(e)),
                    }
                } else {
                    self.notice = Some(Notice::info("Create a pack first.".to_owned()));
                }
            }
        });
        ui.label(
            RichText::new(crate::i18n::t("pickers.text_stickers_first_pack"))
                .size(10.0)
                .color(rgb(self.tokens.text_faint)),
        );
    }

    /// Photos for the forward picker's target rows, resolved
    /// up front through the shared funnel: the resolver needs
    /// `&mut App`, and the rows paint inside closures that
    /// only borrow the painter. One entry per target chat
    /// whose picture the funnel resolves (a DM's portrait, a
    /// group's or channel's own picture in a live session);
    /// every other row keeps the painted fallback it has
    /// today.
    pub(crate) fn forward_photos(
        &mut self,
        ctx: &egui::Context,
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let current = self.selected_chat;
        let chats: Vec<core::model::Chat> =
            self.chats.iter().filter(|c| c.id != current).cloned().collect();
        let mut photos = std::collections::HashMap::new();
        for chat in &chats {
            if let Some(tex) = self.chat_avatar_photo(ctx, chat) {
                photos.insert(chat.id, tex);
            }
        }
        photos
    }

    /// The forward target picker: a small popup listing the other
    /// chats; one tap forwards the message exactly once (there is
    /// no multi-target fan-out, by design).
    pub(crate) fn draw_forward_picker(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        if let Some(id) = self.forward_from {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("forward_snap"), id));
        }
        let Some(fwd_p) = crate::anim::popup_phase(
            ctx,
            "forward_picker",
            self.forward_from.is_some(),
            self.motion,
        ) else {
            return;
        };
        let exiting = self.forward_from.is_none();
        let Some(msg_id) = ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("forward_snap"))) else {
            return;
        };
        let current = self.selected_chat;
        let photos = self.forward_photos(ctx);
        // Each target carries its stored title (the avatar's
        // initials paint from it, unchanged), its display
        // title (the self chat's "(You)" form) for the row
        // text, and its resolved photo when the funnel has
        // one.
        let targets: Vec<(u64, String, String, u8, bool, Option<egui::TextureId>)> = self
            .chats
            .iter()
            .filter(|c| c.id != current)
            .map(|c| {
                (
                    c.id,
                    c.title.clone(),
                    self.display_chat_title(c),
                    c.avatar_seed,
                    c.kind == core::model::ChatKind::Group,
                    photos.get(&c.id).copied(),
                )
            })
            .collect();
        let mut chosen: Option<u64> = None;
        let mut close = false;
        egui::Area::new(egui::Id::unique("forward_picker"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if fwd_p < 0.999 {
                    ui.set_opacity(fwd_p);
                }
                show_popup(self.popup_frame(), self.tokens, ui, |ui| {
                    ui.set_width(260.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("forward.title")).size(12.0).strong(),
                        );
                        ui.add_space(SP_1);
                        crate::widgets::show_scroll_area(
                            ui,
                            "forward_targets",
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .auto_shrink([false, true]),
                            |ui| {
                                for (id, title, display_title, seed, group, photo) in &targets {
                                    // One row, one click target:
                                    // the avatar slot is part of
                                    // the row itself, painted in
                                    // the resting state at the
                                    // same size and position it
                                    // has on hover, and covered by
                                    // the row's wash and click.
                                    let row = crate::widgets::list_row(
                                        ui,
                                        t,
                                        ("forward_target", *id),
                                        36.0,
                                        false,
                                        egui::Sense::click(),
                                    );
                                    let center =
                                        egui::pos2(row.rect.left() + 13.0, row.rect.center().y);
                                    // A chat with a resolved
                                    // photo wears it, clipped to
                                    // the disc the same way the
                                    // chat list's photo branch
                                    // paints it. The rest keep
                                    // the same no-photo avatar
                                    // the chat list paints for
                                    // this chat (initials on the
                                    // seed disc, the group glyph
                                    // for groups, the silhouette
                                    // for identifier titles), at
                                    // the radius the 26 px slot
                                    // actually holds.
                                    if let Some(tex) = photo {
                                        crate::widgets::paint_photo_avatar(
                                            ui.painter(),
                                            center,
                                            13.0,
                                            *tex,
                                        );
                                    } else if *group {
                                        crate::widgets::paint_avatar(
                                            ui.painter(),
                                            center,
                                            13.0,
                                            true,
                                            *seed,
                                        );
                                    } else {
                                        crate::widgets::paint_initials_avatar(
                                            ui.painter(),
                                            center,
                                            13.0,
                                            title,
                                            *seed,
                                        );
                                    }
                                    ui.painter().text(
                                        egui::pos2(row.rect.left() + 36.0, row.rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        crate::widgets::ellipsize(
                                            ui,
                                            display_title,
                                            crate::theme::medium(12.0),
                                            (row.rect.right() - 10.0 - (row.rect.left() + 36.0))
                                                .max(0.0),
                                        ),
                                        crate::theme::medium(12.0),
                                        rgb(t.text_primary),
                                    );
                                    if row
                                        .response
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        chosen = Some(*id);
                                    }
                                }
                            },
                        );
                        crate::widgets::soft_separator(ui, t);
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::X),
                            &crate::i18n::t("common.cancel"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        crate::anim::menu_transform(
            ctx,
            egui::Id::unique("forward_picker"),
            ctx.content_rect().center(),
            fwd_p,
        );
        if let Some(target) = chosen {
            self.do_forward(msg_id, target);
            close = true;
        }
        if close {
            self.forward_from = None;
        }
    }

    /// Sends a GIF as an image message (the demo path of the
    /// GIF entry point below).
    pub(crate) fn send_media_message(&mut self, caption: &str) {
        self.sent_counter += 1;
        let msg = Message {
            kind: MessageKind::Image { caption: caption.to_owned(), view_once: false },
            ..Message::mine(900 + self.sent_counter, String::new(), "19:36")
        };
        self.conversation.push(msg.clone());
        let chat_id = self.selected_chat;
        if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(msg);
            chat.preview = caption.to_owned();
        }
        self.picker.open = false;
    }

    /// Sends one sticker from the picker. Demo: a sticker
    /// bubble in the demo conversation. Live: the pack file is
    /// converted to a 512x512 WebP and sent through the
    /// backend; the echo bubble is replaced by the backend's
    /// own upsert when it lands.
    pub(crate) fn send_sticker(&mut self, ctx: &egui::Context, path: &std::path::Path, name: &str) {
        if !self.live_mode {
            self.send_demo_sticker(path, name);
            return;
        }
        let Some(jid) = self.live_jid(self.selected_chat) else {
            self.notice = Some(Notice::info(crate::i18n::t("attach.open_live_first")));
            return;
        };
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.notice = Some(Notice::error(format!("Could not read the sticker file: {e}")));
                return;
            }
        };
        let webp = match sticker_webp(&bytes) {
            Ok(w) => w,
            Err(e) => {
                self.notice = Some(Notice::error(format!("Sticker: {e}")));
                return;
            }
        };
        self.send_sticker_webp(ctx, jid, webp);
        self.picker.open = false;
    }

    /// Sends one sticker whose WebP bytes are already in hand:
    /// a synced favorite or recent, whose bytes were fetched
    /// by reference, so there is no pack file to read or
    /// convert. Live only; the caller checks the mode.
    pub(crate) fn send_sticker_bytes(&mut self, ctx: &egui::Context, webp: Vec<u8>) {
        let Some(jid) = self.live_jid(self.selected_chat) else {
            self.notice = Some(Notice::info(crate::i18n::t("attach.open_live_first")));
            return;
        };
        self.send_sticker_webp(ctx, jid, webp);
        self.picker.open = false;
    }

    /// The live sticker send's shared tail: the WebP goes out
    /// as a sticker media send, and the local echo is a
    /// sticker bubble whose texture is seeded from the very
    /// bytes sent, so the echo paints the sticker at once
    /// instead of waiting for a fetch of the message it
    /// becomes.
    fn send_sticker_webp(&mut self, ctx: &egui::Context, jid: String, webp: Vec<u8>) {
        let texture = crate::media::decode_photo(ctx, &webp);
        let proto_id = backend::mint_message_id();
        let dispatched = self.send_backend_outcome(backend::BackendCommand::SendMedia {
            chat_jid: jid.clone(),
            send_id: Some(proto_id.clone()),
            kind: backend::MediaKind::Sticker,
            data: webp,
            mime: "image/webp".to_owned(),
            caption: String::new(),
            file_name: None,
            gif_playback: false,
            seconds: 0,
            view_once: false,
            ephemeral_secs: self.ephemeral_secs_of(self.selected_chat),
        });
        let echo_id =
            self.echo_live_media(self.selected_chat, MessageKind::Sticker, "Sticker", &proto_id);
        if !dispatched {
            self.fail_chat_sending_echo(&jid, &proto_id);
        }
        if let Some(tex) = texture {
            // The texture binds to the echo's own id, the photo
            // echo's seeding arrangement.
            self.media.textures.insert(echo_id, tex);
        }
    }

    /// The demo sticker send: files the sticker as a sticker
    /// bubble in the demo conversation, not as a photo, and
    /// carries the picker's decoded texture over to the
    /// bubble's id when the picker has one, so the bubble
    /// paints the sticker it sent. Mirrors
    /// [`App::send_media_message`]'s demo bookkeeping.
    fn send_demo_sticker(&mut self, path: &std::path::Path, name: &str) {
        self.sent_counter += 1;
        let id = 900 + self.sent_counter;
        let msg =
            Message { kind: MessageKind::Sticker, ..Message::mine(id, String::new(), "19:36") };
        self.conversation.push(msg.clone());
        let chat_id = self.selected_chat;
        if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(msg);
            chat.preview = format!("Sticker: {name}");
        }
        if let Some(tex) = self.picker.sticker_textures.get(path) {
            let tex = tex.clone();
            self.media.textures.insert(id, tex);
        }
        self.picker.open = false;
    }

    /// Sends one GIF from the picker. Demo: the canned image
    /// bubble. Live: WhatsApp GIF-style messages are MP4 videos
    /// with the GIF playback flag, so the item's MP4 rendition is
    /// downloaded on a worker thread and sent when it lands; an
    /// item without an MP4 rendition is refused honestly.
    pub(crate) fn send_gif(&mut self, item: &giphy::GifItem) {
        if !self.live_mode {
            self.send_media_message(&format!("GIF: {}", item.gif_url));
            return;
        }
        let Some(jid) = self.live_jid(self.selected_chat) else {
            self.notice = Some(Notice::info(crate::i18n::t("attach.open_live_first")));
            return;
        };
        // One media download at a time: overwriting the slot would
        // silently drop the first GIF's result (logic review F20).
        if self.picker.media_fetch_rx.is_some() {
            self.notice = Some(Notice::info("Still fetching the previous GIF.".to_owned()));
            return;
        }
        let Some(mp4_url) = item.mp4_url.clone() else {
            self.notice = Some(Notice::info(
                "This GIF has no video version, so it cannot be sent in live mode.".to_owned(),
            ));
            return;
        };
        let title = item.title.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.picker.media_fetch_rx = Some(rx);
        self.picker.open = false;
        // The MP4 fetch runs on its thread and can take
        // seconds; until it lands in the extras poll, the send
        // reads as in flight instead of as silence. The poll
        // clears or replaces this.
        self.notice = Some(Notice::busy("Sending GIF…".to_owned()));
        let spawned =
            std::thread::Builder::new().name("zaprust-gif-send".to_owned()).spawn(move || {
                let result = giphy::fetch_mp4(&mp4_url).map_err(|e| e.to_string());
                let _ = tx.send(crate::extras::MediaFetchResult { jid, title, result });
            });
        if spawned.is_err() {
            // No worker, no result: the send did not happen.
            // Say so as an error and drop the channel,
            // instead of leaving the Busy notice standing over
            // a send that will never complete.
            self.picker.media_fetch_rx = None;
            self.notice = Some(Notice::error("GIF: the fetch worker could not start.".to_owned()));
        }
    }

    /// Finishes a live GIF send once its MP4 bytes are in: sends
    /// the video (GIF playback on) and echoes a local bubble.
    pub(crate) fn complete_live_gif_send(&mut self, jid: &str, title: &str, bytes: Vec<u8>) {
        let proto_id = backend::mint_message_id();
        let dispatched = self.send_backend_outcome(backend::BackendCommand::SendMedia {
            chat_jid: jid.to_owned(),
            send_id: Some(proto_id.clone()),
            kind: backend::MediaKind::Video,
            data: bytes,
            mime: "video/mp4".to_owned(),
            caption: title.to_owned(),
            file_name: None,
            gif_playback: true,
            seconds: 0,
            view_once: false,
            ephemeral_secs: self.ephemeral_secs_for_jid(jid),
        });
        self.echo_live_media(
            crate::live::jid_id(jid),
            MessageKind::Video { caption: title.to_owned(), view_once: false, secs: 0 },
            title,
            &proto_id,
        );
        if !dispatched {
            self.fail_chat_sending_echo(jid, &proto_id);
        }
    }

    /// Pushes the local echo for a live media send into the live
    /// mirror and the archive, filed under the protocol ID minted
    /// at compose time (the pattern `send_live_text` uses): the
    /// backend upsert for the same message replaces the row when
    /// it arrives, and a quit before it lands cannot lose a send
    /// the server already accepted. Returns the echo's app ID so
    /// callers can bind pixels to the same bubble.
    pub(crate) fn echo_live_media(
        &mut self,
        chat_id: u64,
        kind: MessageKind,
        body: &str,
        proto_id: &str,
    ) -> u64 {
        self.sent_counter += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        // The echo expires on the chat's timer just like the
        // backend upsert that replaces it.
        let timer = self.ephemeral_secs_of(chat_id);
        let expires_at =
            if timer > 0 { u64::try_from(now + i64::from(timer)).unwrap_or(0) } else { 0 };
        let jid = self.live_jid(chat_id);
        let echo_id = jid
            .as_ref()
            .map_or(9_000_000 + self.sent_counter, |j| crate::live::message_id(j, proto_id));
        let echo = Message {
            kind: kind.clone(),
            delivery: Some(core::model::Delivery::Sending),
            expires_at,
            ..Message::mine(echo_id, body.to_owned(), "…")
        };
        if jid.is_some() {
            self.protocol_ids.insert(echo_id, proto_id.to_owned());
        }
        self.push_local_message(chat_id, now, echo);
        if let Some(session) = &mut self.live {
            if let (Some(store), Some(jid)) = (&session.store, &jid) {
                let mut archived = backend::LiveMessage::text(
                    proto_id.to_owned(),
                    jid.clone(),
                    None,
                    body.to_owned(),
                    now,
                    true,
                );
                archived.kind = live_kind_for_media_echo(&kind);
                archived.delivery = Some(backend::DeliveryState::Sending);
                archived.view_once = matches!(
                    &kind,
                    MessageKind::Image { view_once: true, .. }
                        | MessageKind::Video { view_once: true, .. }
                );
                if let MessageKind::Document { name, .. } = &kind {
                    archived.document_name = Some(name.clone());
                }
                if timer > 0 {
                    archived.expires_at = now + i64::from(timer);
                }
                let _ = store.upsert_message(&archived, 0);
            }
        }
        if self.selected_chat == chat_id {
            self.sync_conversation();
        }
        echo_id
    }
}

/// The archive kind a live media echo is filed under: the
/// persisted form of the echo's bubble kind, so a restart
/// restores the same bubble the mirror showed.
fn live_kind_for_media_echo(kind: &MessageKind) -> backend::LiveMessageKind {
    use backend::{LiveMessageKind, MediaKind};
    match kind {
        MessageKind::Image { caption, .. } => LiveMessageKind::Media {
            media: MediaKind::Photo,
            caption: caption.clone(),
            seconds: 0,
            size_bytes: 0,
        },
        MessageKind::Video { caption, secs, .. } => LiveMessageKind::Media {
            media: MediaKind::Video,
            caption: caption.clone(),
            seconds: *secs,
            size_bytes: 0,
        },
        MessageKind::Document { name, size_bytes, .. } => LiveMessageKind::Media {
            media: MediaKind::Document,
            caption: name.clone(),
            seconds: 0,
            size_bytes: *size_bytes,
        },
        MessageKind::Voice { secs, .. } => LiveMessageKind::Media {
            media: MediaKind::Voice,
            caption: String::new(),
            seconds: *secs,
            size_bytes: 0,
        },
        MessageKind::Audio { name, secs, size_bytes } => LiveMessageKind::Media {
            media: MediaKind::Audio,
            caption: name.clone(),
            seconds: *secs,
            size_bytes: *size_bytes,
        },
        MessageKind::Sticker => LiveMessageKind::Media {
            media: MediaKind::Sticker,
            caption: String::new(),
            seconds: 0,
            size_bytes: 0,
        },
        MessageKind::Location { name, latitude, longitude } => LiveMessageKind::Location {
            name: name.clone(),
            latitude: *latitude,
            longitude: *longitude,
        },
        MessageKind::Contact { name, phone } => {
            LiveMessageKind::Contact { name: name.clone(), phone: phone.clone() }
        }
        _ => LiveMessageKind::Other(String::new()),
    }
}

/// The most recents the picker's synced Recents section
/// shows: the section is a strip above the local packs, not
/// a second archive browser.
const SYNCED_RECENTS_CAP: usize = 40;

/// Converts a sticker image (the packs render PNG) into the WebP
/// form WhatsApp stickers use: square 512x512, transparent
/// background preserved, image fitted inside without distortion.
/// Where a Giphy API key is obtained (the picker links here).
const GIPHY_DEVELOPERS_URL: &str = "https://developers.giphy.com";

pub(crate) fn sticker_webp(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("not a readable image: {e}"))?;
    let fitted = img.resize(512, 512, image::imageops::FilterType::Lanczos3);
    let mut canvas = image::RgbaImage::new(512, 512);
    let x = (512u32.saturating_sub(fitted.width())) / 2;
    let y = (512u32.saturating_sub(fitted.height())) / 2;
    image::imageops::overlay(&mut canvas, &fitted.to_rgba8(), i64::from(x), i64::from(y));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut out, image::ImageFormat::WebP)
        .map_err(|e| format!("WebP encode failed: {e}"))?;
    Ok(out.into_inner())
}

/// A small caps section label inside the emoji grid (Recent,
/// Smileys & People, ...).
fn section_label(ui: &mut egui::Ui, t: core::theme::Tokens, label: &str) {
    ui.label(RichText::new(label).size(10.0).strong().color(rgb(t.text_secondary)));
}

/// One emoji cell of the grid: a frameless button that inserts into
/// the draft on click (the caller records the recent use). The cell
/// is a fixed square so the wrapped rows lay out as an even grid
/// regardless of each glyph's own advance width (color glyphs from
/// the device emoji font are a full em wide, the monochrome
/// fallback's are not).
fn emoji_button(ui: &mut egui::Ui, emoji: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(emoji).size(19.0)).frame(false).min_size(Vec2::splat(33.0)),
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::sticker_webp;
    use super::MessageKind;
    use crate::state::{App, Args};

    /// A demo-mode app with the popup motion off, so the
    /// forward picker paints at its final geometry right
    /// away (the same harness shape as the context menu
    /// tests in menus.rs).
    fn picker_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        // The test constructor keeps App::new out of live
        // mode, so no real session starts against this
        // machine's data dir; the test owns the state from
        // here and wants the plain demo roster.
        let mut app = App::new(Args::for_test(), ctx);
        app.live = None;
        app.live_mode = false;
        app.motion = crate::motion::MotionSetting::Off;
        app.chats = core::model::demo_chats();
        app.selected_chat = 1;
        app
    }

    fn run_picker(app: &mut App, ctx: &egui::Context, time: f64) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.draw_forward_picker(ctx));
        // No renderer will ever apply this frame's texture
        // deltas; clear them so dropping the output is quiet.
        out.textures_delta.clear();
        out
    }

    fn paints_texture(out: &egui::FullOutput, tex: egui::TextureId) -> bool {
        out.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Mesh(mesh) => mesh.texture_id == tex,
            _ => false,
        })
    }

    fn paints_text(out: &egui::FullOutput, text: &str) -> bool {
        out.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Text(t) => t.galley.job.text == text,
            _ => false,
        })
    }

    /// A staged live session (the literal mirrors the one in
    /// the demo_avatars gate tests): no backend behind it,
    /// just the session state the avatar funnel reads.
    fn staged_session() -> crate::live::LiveSession {
        use std::collections::{HashMap, HashSet};
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel::<backend::BackendCommand>();
        let (_evt_tx, evt_rx) = std::sync::mpsc::channel::<backend::BackendEvent>();
        crate::live::LiveSession {
            saved_contacts: HashMap::new(),
            saved_contact_forms: HashMap::new(),
            retired_contact_forms: HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: HashSet::new(),
            chat_positions: HashMap::new(),
            pending_archive: None,
            channels: backend::BackendChannels { commands: cmd_tx, events: evt_rx },
            status: crate::live::LinkStatus::Linked,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            account: String::new(),
            connected_at: None,
            syncing: false,
            sync_last_activity: None,
            synced_once: false,
            sync_percent: None,
            sync_completed_at: None,
            sync_finishing: false,
            roster_generation: 0,
            archive_starred_generation: 0,
            seeded_unread: HashSet::new(),
            msg_index: HashMap::new(),
            msg_index_complete: HashSet::new(),
            ephemeral_index: std::collections::BTreeMap::new(),
            store: None,
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake: false,
            logout_requested: false,
            flags: HashMap::new(),
            engaged_chats: HashSet::new(),
            photo_refs: HashMap::new(),
            voice_refs: HashMap::new(),
            video_refs: HashMap::new(),
            video_thumbs: HashMap::new(),
            poster_refs: HashMap::new(),
            video_dims: HashMap::new(),
            document_refs: HashMap::new(),
            gif_videos: HashSet::new(),
            sticker_anim: HashMap::new(),
            sticker_thumbs: HashMap::new(),
            document_thumbs: HashMap::new(),
            location_thumbs: HashMap::new(),
            preview_thumbs: HashMap::new(),
            view_once_ids: HashSet::new(),
            verified_names: HashMap::new(),
            verified_levels: HashMap::new(),
            verified_checked: HashSet::new(),
            sticker_refs: HashMap::new(),
            photo_thumbs: HashMap::new(),
            message_mentions: HashMap::new(),
            names: HashMap::new(),
            avatar_bytes: HashMap::new(),
            media_thumb_budget: crate::live::ByteBudget::default(),
            avatar_byte_budget: crate::live::ByteBudget::default(),
            avatar_missing: HashMap::new(),
            avatar_requested: HashSet::new(),
            history: HashMap::new(),
            channel_meta: HashMap::new(),
            channel_infos: HashMap::new(),
            server_ids: HashMap::new(),
            channel_history: HashMap::new(),
            pending_channel_votes: HashMap::new(),
            channels_list_requested: false,
            channel_info_requested: HashSet::new(),
            history_armed: HashSet::new(),
            paged_chats: HashSet::new(),
            paged_to_start: HashSet::new(),
            poll_ballots: HashMap::new(),
            event_ballots: HashMap::new(),
        }
    }

    /// A demo sticker send files a sticker bubble, not a
    /// photo: the demo conversation shows the same kind the
    /// live echo and the received-message path use.
    #[test]
    fn demo_sticker_files_as_a_sticker_bubble() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let before = app.conversation.len();
        app.send_sticker(&ctx, std::path::Path::new("star.png"), "Star");
        assert_eq!(app.conversation.len(), before + 1);
        let sent = app.conversation.last().expect("the sticker is filed");
        assert!(matches!(sent.kind, MessageKind::Sticker), "got {:?}", sent.kind);
    }

    #[test]
    fn sticker_webp_produces_a_512_square_webp() {
        // A small non-square PNG, like the packs render.
        let img = image::RgbaImage::from_pixel(100, 50, image::Rgba([200, 30, 30, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png encode");
        let webp = sticker_webp(&png.into_inner()).expect("conversion");
        let decoded = image::load_from_memory(&webp).expect("webp decodes");
        assert_eq!((decoded.width(), decoded.height()), (512, 512));
    }

    #[test]
    fn sticker_webp_rejects_non_image_bytes() {
        assert!(sticker_webp(b"not an image").is_err());
    }

    /// The forward picker's DM rows: a contact whose portrait
    /// the chat list paints (the shared funnel resolves it)
    /// must wear that portrait in the picker too, not the
    /// initials disc.
    #[test]
    fn forward_picker_paints_a_dm_targets_portrait() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let dexter = app
            .chats
            .iter()
            .find(|c| c.title == "Dexter Morgan")
            .expect("the demo set carries Dexter")
            .clone();
        let portrait = app
            .chat_avatar_photo(&ctx, &dexter)
            .expect("control: the funnel resolves the portrait the chat list paints");
        app.forward_from = Some(9001);
        // The first frame only sizes the popup area; the rows
        // are readable on the second.
        let _ = run_picker(&mut app, &ctx, 0.0);
        let painted = run_picker(&mut app, &ctx, 0.05);
        assert!(paints_text(&painted, "Dexter Morgan"), "control: the picker painted its rows");
        assert!(
            paints_texture(&painted, portrait),
            "the DM row wears the portrait, not the initials disc"
        );
        assert!(!paints_text(&painted, "DM"), "no initials disc for a contact with a photo");
    }

    /// The forward picker's group and channel rows in a live
    /// session: the funnel resolves a group's and a channel's
    /// own picture through their JIDs (the chat list paints
    /// them), so the picker rows must wear those pictures
    /// instead of the group glyph and the initials disc.
    #[test]
    fn forward_picker_paints_live_group_and_channel_photos() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        let group_jid = "120363000000000003@g.us";
        let channel_jid = "120363000000000005@newsletter";
        let mut session = staged_session();
        session.jids.insert(3, group_jid.to_owned());
        session.jids.insert(5, channel_jid.to_owned());
        app.live = Some(session);
        app.live_mode = true;
        let group_tex = ctx.load_texture(
            "fwd-test-group",
            egui::ColorImage::new([4, 4], vec![egui::Color32::from_rgb(200, 40, 40); 16]),
            egui::TextureOptions::default(),
        );
        let group_photo = group_tex.id();
        app.media.live_avatar_textures.insert(group_jid.to_owned(), group_tex);
        let channel_tex = ctx.load_texture(
            "fwd-test-channel",
            egui::ColorImage::new([4, 4], vec![egui::Color32::from_rgb(40, 40, 200); 16]),
            egui::TextureOptions::default(),
        );
        let channel_photo = channel_tex.id();
        app.media.live_avatar_textures.insert(channel_jid.to_owned(), channel_tex);
        let group = app.chats.iter().find(|c| c.id == 3).expect("demo group").clone();
        let channel = app.chats.iter().find(|c| c.id == 5).expect("demo channel").clone();
        assert_eq!(
            app.chat_avatar_photo(&ctx, &group),
            Some(group_photo),
            "control: the funnel resolves the group's own picture"
        );
        assert_eq!(
            app.chat_avatar_photo(&ctx, &channel),
            Some(channel_photo),
            "control: the funnel resolves the channel's own picture"
        );
        app.forward_from = Some(9001);
        let _ = run_picker(&mut app, &ctx, 0.0);
        let painted = run_picker(&mut app, &ctx, 0.05);
        assert!(paints_texture(&painted, group_photo), "the group row wears its own picture");
        assert!(paints_texture(&painted, channel_photo), "the channel row wears its own picture");
    }

    /// The resolver behind the rows: for every target it
    /// returns exactly what the shared funnel resolves for
    /// that chat, and it invents nothing for a chat with no
    /// photo anywhere.
    #[test]
    fn forward_photos_match_the_funnel_for_every_target() {
        let ctx = egui::Context::default();
        let mut app = picker_app(&ctx);
        // A DM with no portrait anywhere joins the roster as
        // the no-photo control.
        let mut no_photo =
            app.chats.iter().find(|c| c.title == "David Kim").expect("demo DM").clone();
        no_photo.id = 990;
        no_photo.title = "Zed Noportrait".to_owned();
        app.chats.push(no_photo);
        let photos = app.forward_photos(&ctx);
        let selected = app.selected_chat;
        let chats: Vec<core::model::Chat> = app.chats.clone();
        for chat in chats.iter().filter(|c| c.id != selected) {
            assert_eq!(
                photos.get(&chat.id).copied(),
                app.chat_avatar_photo(&ctx, chat),
                "row {} resolves exactly what the funnel resolves",
                chat.title
            );
        }
        let dexter = chats.iter().find(|c| c.title == "Dexter Morgan").expect("demo DM");
        assert!(photos.contains_key(&dexter.id), "a DM portrait resolves in demo mode");
        let group =
            chats.iter().find(|c| c.kind == core::model::ChatKind::Group).expect("demo group");
        assert!(!photos.contains_key(&group.id), "demo groups have no photo to resolve");
        assert!(!photos.contains_key(&990), "nothing is invented for a photo-less DM");
        assert!(!photos.contains_key(&app.selected_chat), "the open chat is not a target");
    }
}
