//! The composer: the floating glass pill (Composer B: attach
//! and emoji buttons plus the text input, with the
//! send/microphone morph in its own always-reserved slot
//! outside the pill), the accessory lines above it, and the
//! send path.

use super::*;

impl App {
    /// Closes every composer-attached floating surface: the media
    /// picker and the attach menu. These surfaces are mutually
    /// exclusive BY STATE:
    /// at most one of them is open at any moment, so two
    /// translucent panels can never stack over the stream (the
    /// overlap came from a floating
    /// bar rendering through the open emoji picker). Every open
    /// site below routes through here first.
    pub(crate) fn close_composer_surfaces(&mut self) {
        self.conversation.picker.open = false;
        self.conversation.composer.rich_menu_open = false;
    }

    /// Whether the unknown-business safety card belongs
    /// over the composer, and for which chat: the open
    /// conversation is a DM whose peer is a business (a
    /// fetched business profile says so), is not in the
    /// saved contacts, is not blocked, has no outgoing
    /// message in the loaded window (the user has not
    /// replied), and was not dismissed with the keep
    /// action. When every condition but the profile holds,
    /// the profile fetch is armed instead and its answer
    /// decides on a later frame: an unproven business never
    /// shows the card.
    fn unknown_business_safety_card(&mut self) -> Option<u64> {
        let chat_id = self.chatlist.selected_chat;
        let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id)?;
        if chat.kind != core::model::ChatKind::Dm {
            return None;
        }
        let jid = self.live_jid(chat_id)?;
        let session = self.session.live.as_ref()?;
        let saved = session.saved_contacts.contains_key(&jid)
            || session
                .saved_contact_forms
                .get(&jid)
                .is_some_and(|c| session.saved_contacts.contains_key(c));
        if saved
            || self.session.blocked_chats.contains(&chat_id)
            || self.panels.business.safety_card_dismissed.contains(&chat_id)
            || self.conversation.conversation.iter().any(|m| m.is_mine())
        {
            return None;
        }
        if matches!(self.panels.business.profiles.get(&jid), Some(Some(_))) {
            return Some(chat_id);
        }
        self.ensure_business_profile(&jid);
        None
    }

    /// The unknown-business safety card itself: a full-width
    /// card pinned over the composer, its text on the left
    /// and the two outline pills on the right, Block in the
    /// danger tone with the block glyph, Keep in the accent
    /// tone with the check-circle glyph, the native card's
    /// anatomy. Returns the pick (true: block, false: keep)
    /// for the caller to apply once the composer Area's
    /// paint is done.
    fn safety_card_row(&self, ui: &mut egui::Ui, t: Tokens) -> Option<bool> {
        let width = ui.available_width();
        let block_label = crate::i18n::t("conversation.safety_block");
        let keep_label = crate::i18n::t("conversation.safety_keep");
        let label_font = crate::theme::medium(14.0);
        let label_w = |ui: &egui::Ui, s: &str| {
            ui.ctx()
                .fonts_mut(|f| f.layout_no_wrap(s.to_owned(), label_font.clone(), Color32::WHITE))
                .size()
                .x
        };
        let block_w = 12.0 + 18.0 + 6.0 + label_w(ui, &block_label) + 14.0;
        let keep_w = 12.0 + 18.0 + 6.0 + label_w(ui, &keep_label) + 14.0;
        let buttons_w = block_w + 10.0 + keep_w;
        let pad = 16.0;
        let job = egui::text::LayoutJob::simple(
            core::bidi::display(&crate::i18n::t("conversation.unknown_business_safety")),
            FontId::proportional(15.0),
            rgb(t.text_primary),
            width - pad * 2.0 - buttons_w - 16.0,
        );
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let card_h = (galley.size().y + 28.0).max(56.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, card_h), Sense::hover());
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(16),
            rgb(t.bubble_in),
            Stroke::new(1.0, rgb(t.border)),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            Pos2::new(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
            galley,
            rgb(t.text_primary),
        );
        let mut action = None;
        let mid_y = rect.center().y;
        let block_rect = egui::Rect::from_min_size(
            Pos2::new(rect.right() - pad - buttons_w, mid_y - 18.0),
            Vec2::new(block_w, 36.0),
        );
        let keep_rect = egui::Rect::from_min_size(
            Pos2::new(block_rect.right() + 10.0, mid_y - 18.0),
            Vec2::new(keep_w, 36.0),
        );
        for (brect, icon, label, tone, is_block) in [
            (block_rect, crate::icons::Icon::Block, block_label, t.danger, true),
            (keep_rect, crate::icons::Icon::CheckCircle, keep_label, t.accent, false),
        ] {
            let resp =
                ui.interact(brect, egui::Id::unique(("safety_card_btn", is_block)), Sense::click());
            painter.rect(
                brect,
                CornerRadius::same(18),
                if resp.hovered() {
                    rgb(core::theme::hover_step(t.bubble_in))
                } else {
                    rgb(t.bubble_in)
                },
                Stroke::new(1.0, rgb(t.border)),
                egui::StrokeKind::Inside,
            );
            crate::icons::draw(
                painter,
                icon,
                Pos2::new(brect.left() + 21.0, mid_y),
                18.0,
                rgb(tone),
                rgb(t.bubble_in),
            );
            painter.text(
                Pos2::new(brect.left() + 36.0, mid_y),
                egui::Align2::LEFT_CENTER,
                &label,
                label_font.clone(),
                rgb(tone),
            );
            if resp.clicked() {
                action = Some(is_block);
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        action
    }

    /// Draws the floating composer stack and measures it: the
    /// measured height becomes the stream's bottom clearance
    /// on the next frame (see draw_conversation).
    pub(crate) fn draw_composer(
        &mut self,
        ui: &mut egui::Ui,
        full_rect: egui::Rect,
        t: Tokens,
        now: f64,
        engaged: &mut bool,
    ) {
        // Chat-open autofocus: when the
        // conversation pane starts drawing the composer for a
        // chat it was not drawing it for on the previous frame
        // (a selection switch, or the pane appearing), the text
        // field takes keyboard focus so the user can type at
        // once. The transition is consumed here, on this one
        // frame, whether or not the gates below let it through:
        // a blocked open never turns into a later steal on some
        // repaint. The bookkeeping rides in the egui data map
        // because the selection paths that lead here are several
        // (the chat list's own switch, `select_chat_now`, search
        // results) and they all converge on this draw.
        let ctx = ui.ctx().clone();
        let frame = ctx.cumulative_frame_nr();
        let seen_key = egui::Id::unique("composer_focus_seen");
        let previous = ctx.data_mut(|d| d.get_persisted::<(u64, u64)>(seen_key));
        let open_transition =
            composer_open_transition(previous, self.chatlist.selected_chat, frame);
        ctx.data_mut(|d| d.insert_persisted(seen_key, (self.chatlist.selected_chat, frame)));
        // Focus discipline: a modal or a composer-attached
        // surface already owns the keyboard on an open frame,
        // and a field the user is already typing in (the chat
        // list search, the settings search, any other text
        // field) is never stolen from. The in-chat search strip
        // counts as a surface here: it arms its own field.
        let focus_block = if self.shell.ui_confirm.is_some()
            || self.panels.my_profile_open
            || self.conversation.forward_from.is_some()
            || self.session.code_prompt.is_some()
            || self.conversation.photo_editor.is_some()
            || self.panels.new_chat.open
        {
            Some(ComposerFocusBlock::Modal)
        } else if self.conversation.picker.open
            || self.conversation.composer.rich_menu_open
            || self.chatlist.header_menu_open
            || self.shell.account_menu_open
            || self.conversation.chat_search.open
        {
            Some(ComposerFocusBlock::Surface)
        } else if ctx.memory(|m| m.focused()).is_some_and(|id| id != composer_input_id()) {
            Some(ComposerFocusBlock::OtherField)
        } else {
            None
        };
        let autofocus = composer_autofocus(open_transition, focus_block);
        // The quick-reply chooser's keyboard gate, decided
        // from the draft and caret the previous frame left:
        // while a slash fragment is open and the chooser has
        // not been dismissed for this exact draft, Enter
        // belongs to the chooser. The field must not turn it
        // into a newline and the send path must not read it as
        // a send, or the keystroke that should pick a reply
        // sends the raw fragment instead. The chooser itself
        // is drawn at the end of this function from the
        // current draft and caret.
        let qr_gate_open = self.session.live.is_some()
            && !self.panels.business.quick_replies.is_empty()
            && self.conversation.composer.staged.is_empty()
            && ctx.data(|d| d.get_temp::<String>(qr_dismissed_id())).as_deref()
                != Some(self.conversation.composer.draft.as_str())
            && crate::live::quick_reply_fragment(draft_prefix_at_caret(
                &self.conversation.composer.draft,
                ctx.data(|d| d.get_temp::<Option<usize>>(qr_caret_id())).flatten(),
            ))
            .is_some_and(|(_, frag)| {
                !crate::live::quick_reply_matches_for(&self.panels.business.quick_replies, frag)
                    .is_empty()
            });
        // A chooser pick last frame left a caret placement
        // behind: apply it to the field's stored state before
        // the field draws, so the caret lands after the
        // inserted reply text instead of wherever the fragment
        // left it.
        if let Some(n) = ctx.data_mut(|d| d.remove_temp::<usize>(qr_pending_cursor_id())) {
            if let Some(mut state) = egui::text_edit::TextEditState::load(&ctx, composer_input_id())
            {
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(n),
                )));
                state.store(&ctx, composer_input_id());
            }
        }
        // Composer: a FLOATING pill (the 2026 "liquid glass" chat
        // bar), detached from every edge, flat fill with one
        // uniform hairline edge, messages scroll underneath it.
        // egui has no backdrop blur, so the glass feel is a
        // slightly translucent elevated fill.
        let fmargin = side_margin(full_rect.width());
        // Fake-frost underlay for the composer zone: a
        // soft chat-background rect under the whole
        // floating stack deepens the frosted read where
        // messages scroll beneath it. Sized from last
        // frame's measured stack height, like the
        // clearance the stream reserves.
        // The pill's radius derives from the morph disc's
        // diameter, so the pill and the disc stay concentric
        // at every font scale: half the disc is the pill's
        // corner radius, and the underlay under it sits one
        // concentric step (6 px) further out.
        let disc_d = morph_disc_d(composer_line_height(ui));
        let pill_r = (disc_d / 2.0).round() as u8;
        let underlay = egui::Rect::from_min_max(
            Pos2::new(
                full_rect.left() + fmargin - 6.0,
                full_rect.bottom() - (COMPOSER_LIFT + 6.0) - self.conversation.composer.stack_h,
            ),
            Pos2::new(
                full_rect.right() - fmargin + 6.0,
                full_rect.bottom() - (COMPOSER_LIFT - 6.0),
            ),
        );
        ui.painter().rect_filled(
            underlay,
            CornerRadius::same(pill_r + 6),
            crate::theme::glass_underlay(t),
        );
        // The unknown-business safety card rides at the top
        // of the composer stack when its trigger holds (see
        // unknown_business_safety_card); its action is
        // collected during the Area's paint and applied after
        // it, like the stack's other actions.
        let safety_card = self.unknown_business_safety_card();
        let mut safety_action: Option<bool> = None;
        // The Area below positions itself from its stored
        // size; seed the width this frame dictates (the
        // set_width inside) so a window shrink cannot leave
        // it positioned from the wider layout's width.
        super::seed_area_width(
            ui.ctx(),
            egui::Id::unique("composer_float"),
            egui::Order::Foreground,
            full_rect.width() - fmargin * 2.0,
        );
        let composer_area = egui::Area::new(egui::Id::unique("composer_float"))
            .fixed_pos(Pos2::new(full_rect.left() + fmargin, full_rect.bottom() - COMPOSER_LIFT))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                ui.set_width(full_rect.width() - fmargin * 2.0);
                if safety_card.is_some() {
                    safety_action = self.safety_card_row(ui, t);
                    ui.add_space(8.0);
                }
                {
                    // Set inside the row from the text
                    // input's state; the focus ring is
                    // painted after the row, below, and the
                    // send runs there too, because the
                    // morph button lives outside the pill.
                    let mut input_focused = false;
                    let mut enter_send = false;
                    let mut input_changed = false;
                    let mut has_text = false;
                    let mut send_clicked = false;
                    // Composer B: one horizontal row. The
                    // glass pill (the attach and emoji
                    // buttons and
                    // the text input, with the reply and
                    // editing bars above the input) takes
                    // the width left after the external
                    // button's slot. The slot is ALWAYS
                    // reserved at the morph disc's diameter
                    // plus its gap, so
                    // the pill's width never changes when
                    // the button morphs between microphone
                    // and send: zero reflow. The floor is the
                    // pill's own hard parts (its margins, the
                    // two icon buttons, and a minimal field),
                    // not 160: with the info dock inline at
                    // the zone minimum the conversation
                    // column is 190 wide, and a 160 floor
                    // plus the slot would paint the morph
                    // disc into the dock.
                    let pill_w = (ui.available_width() - (disc_d + 8.0)).max(120.0);
                    let pill_rect = {
                        // The pill is the flagship glass
                        // surface: the panel-alt base
                        // tinted toward the seed at the
                        // text-bearing glass alpha, so the
                        // messages scrolling underneath
                        // tint it faintly without staying
                        // legible through it.
                        let pill = egui::Frame::new()
                            .fill(crate::theme::glass_text_tint(t, t.bg_panel_alt))
                            .corner_radius(CornerRadius::same(pill_r))
                            .stroke(Stroke::new(1.0_f32, rgb(t.border)))
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.set_width(pill_w - 24.0);
                                // Staged media bar: the attach flow's
                                // waiting files. Thumbnails for
                                // photos, an icon tile for documents,
                                // a per-file remove badge, and the
                                // view-once toggle for a single
                                // photo or video.
                                if !self.conversation.composer.staged.is_empty() {
                                    ui.horizontal(|ui| {
                                        let mut remove: Option<usize> = None;
                                        let mut edit: Option<usize> = None;
                                        for (i, item) in
                                            self.conversation.composer.staged.iter().enumerate()
                                        {
                                            // A staged photo's tile is
                                            // the photo editor's entry
                                            // (section 25): the tile
                                            // itself clicks open on it.
                                            let editable =
                                                crate::attach::staged_photo_editable(item);
                                            let (tile, tile_resp) = ui.allocate_exact_size(
                                                Vec2::splat(44.0),
                                                if editable {
                                                    Sense::click()
                                                } else {
                                                    Sense::hover()
                                                },
                                            );
                                            let tile_rect = tile.intersect(ui.clip_rect());
                                            // The remove badge sits on the
                                            // tile's top-right corner: a
                                            // click there is the badge's,
                                            // never the editor's.
                                            let badge_c = Pos2::new(
                                                tile_rect.right() - 2.0,
                                                tile_rect.top() + 2.0,
                                            );
                                            let tile_resp = tile_resp
                                                .on_hover_text(crate::i18n::t(
                                                    "composer.edit_photo",
                                                ))
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if editable
                                                && tile_resp.clicked()
                                                && tile_resp
                                                    .interact_pointer_pos()
                                                    .is_some_and(|p| p.distance(badge_c) > 10.0)
                                            {
                                                edit = Some(i);
                                            }
                                            if let Some(tex) = &item.thumb {
                                                ui.painter().image(
                                                    tex.id(),
                                                    tile_rect,
                                                    egui::Rect::from_min_max(
                                                        Pos2::ZERO,
                                                        Pos2::new(1.0, 1.0),
                                                    ),
                                                    Color32::WHITE,
                                                );
                                            } else {
                                                ui.painter().rect_filled(
                                                    tile_rect,
                                                    CornerRadius::same(crate::theme::RADIUS_MICRO),
                                                    rgb(t.bg_panel_alt),
                                                );
                                                crate::icons::draw(
                                                    ui.painter(),
                                                    crate::icons::Icon::Document,
                                                    tile_rect.center(),
                                                    crate::icons::SIZE_CONTROL,
                                                    rgb(t.text_secondary),
                                                    rgb(t.bg_panel_alt),
                                                );
                                            }
                                            ui.painter().rect_stroke(
                                                tile_rect,
                                                CornerRadius::same(crate::theme::RADIUS_MICRO),
                                                Stroke::new(1.0_f32, rgb(t.border)),
                                                egui::StrokeKind::Inside,
                                            );
                                            // Remove badge: a small disc
                                            // at the tile's top-right (its
                                            // centre was computed with the
                                            // tile above).
                                            let badge_resp = ui
                                                .allocate_rect(
                                                    egui::Rect::from_center_size(
                                                        badge_c,
                                                        Vec2::splat(16.0),
                                                    ),
                                                    Sense::click(),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            ui.painter().circle_filled(
                                                badge_c,
                                                8.0,
                                                rgb(t.bg_panel),
                                            );
                                            ui.painter().rect_stroke(
                                                egui::Rect::from_center_size(
                                                    badge_c,
                                                    Vec2::splat(16.0),
                                                ),
                                                CornerRadius::same(crate::theme::RADIUS_MICRO),
                                                Stroke::new(1.0_f32, rgb(t.border)),
                                                egui::StrokeKind::Inside,
                                            );
                                            crate::icons::draw(
                                                ui.painter(),
                                                crate::icons::Icon::X,
                                                badge_c,
                                                crate::icons::SIZE_BADGE,
                                                rgb(t.text_secondary),
                                                rgb(t.bg_panel),
                                            );
                                            if badge_resp.clicked() {
                                                remove = Some(i);
                                            }
                                        }
                                        if let Some(i) = remove {
                                            let item = self.conversation.composer.staged.remove(i);
                                            // Unstaging ends the item's life: a
                                            // pasted temp file backing it is
                                            // deleted (picked files are not).
                                            crate::attach::discard_pasted_temp(&item.path);
                                        }
                                        if let Some(i) = edit {
                                            self.open_photo_editor(i);
                                        }
                                        if self.conversation.composer.staged.len() == 1
                                            && self.conversation.composer.staged[0].kind
                                                != crate::state::StagedKind::Document
                                        {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let on = self.conversation.composer.staged[0]
                                                        .view_once;
                                                    let (tog, tog_resp) = ui.allocate_exact_size(
                                                        Vec2::splat(30.0),
                                                        Sense::click(),
                                                    );
                                                    let tog_resp = tog_resp
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .on_hover_text(crate::i18n::t(
                                                            "attach.view_once",
                                                        ));
                                                    let shown = crate::anim::swap_factor(
                                                        ui,
                                                        "staged_view_once",
                                                        on,
                                                        self.settings.motion,
                                                    );
                                                    if shown > 0.001 {
                                                        ui.painter().circle_filled(
                                                            tog.center(),
                                                            14.0,
                                                            fade(rgb(t.accent), shown),
                                                        );
                                                    }
                                                    let col = if on {
                                                        rgb(t.on_accent())
                                                    } else {
                                                        rgb(t.text_secondary)
                                                    };
                                                    crate::icons::draw(
                                                        ui.painter(),
                                                        crate::icons::Icon::LooksOne,
                                                        tog.center(),
                                                        crate::icons::SIZE_MENU,
                                                        col,
                                                        rgb(t.bg_panel_alt),
                                                    );
                                                    if tog_resp.clicked() {
                                                        self.conversation.composer.staged[0]
                                                            .view_once = !on;
                                                    }
                                                },
                                            );
                                        }
                                    });
                                    ui.add_space(SP_HALF);
                                }
                                if let Some((qid, qsender, qsnapshot)) =
                                    self.conversation.composer.reply_to.clone()
                                {
                                    // The bar shows the quote as
                                    // it stands now, not as it was
                                    // when the reply was armed: an
                                    // edited target shows its
                                    // edited text, a deleted one
                                    // its placeholder (see
                                    // `quote_excerpt_now`).
                                    let qbody = self.quote_excerpt_now(qid, &qsnapshot);
                                    // The reply bar is an inner
                                    // card inside the pill (the
                                    // depth rule: the
                                    // composer surface, then
                                    // exactly one card), filled
                                    // with the pill's own inner-card
                                    // step, and it speaks the quote
                                    // block's grammar (see
                                    // bubble.rs): a 3 px bar in the
                                    // sender's color on the card's
                                    // edge, the sender's name in
                                    // the sender's color, the
                                    // quoted text under it.
                                    let qs_color = crate::widgets::sender_color(&qsender, t);
                                    composer_card(ui, t, |ui| {
                                        ui.horizontal(|ui| {
                                            let (bar, _) = ui.allocate_exact_size(
                                                Vec2::new(3.0, 30.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius::same(2),
                                                qs_color,
                                            );
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&qsender)
                                                        .font(crate::theme::semibold(
                                                            crate::bubble::INNER_TITLE_SIZE,
                                                        ))
                                                        .color(qs_color),
                                                );
                                                ui.label(
                                                    RichText::new(crate::widgets::truncate_chars(
                                                        &qbody, 64,
                                                    ))
                                                    .size(crate::bubble::INNER_BODY_SIZE)
                                                    .color(rgb(t.text_secondary)),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if crate::widgets::icon_button(
                                                        ui,
                                                        t,
                                                        crate::icons::Icon::X,
                                                        24.0,
                                                        &crate::i18n::t("common.cancel"),
                                                        None,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.conversation.composer.reply_to = None;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(SP_HALF);
                                }
                                if let Some((cid, csender, csnapshot)) =
                                    self.conversation.composer.comment_to.clone()
                                {
                                    // The comment bar takes the
                                    // reply bar's treatment (one
                                    // inner card, one sender color
                                    // bar on its edge): the two
                                    // accessory bars are siblings.
                                    // Its heading names the act,
                                    // not just the author, because a
                                    // comment is not a quote: the
                                    // send goes out threaded under
                                    // the post, not quoting it.
                                    let cbody = self.quote_excerpt_now(cid, &csnapshot);
                                    let cs_color = crate::widgets::sender_color(&csender, t);
                                    composer_card(ui, t, |ui| {
                                        ui.horizontal(|ui| {
                                            let (bar, _) = ui.allocate_exact_size(
                                                Vec2::new(3.0, 30.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius::same(2),
                                                cs_color,
                                            );
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(crate::i18n::tf(
                                                        "composer.commenting_on",
                                                        "name",
                                                        &csender,
                                                    ))
                                                    .font(crate::theme::semibold(
                                                        crate::bubble::INNER_TITLE_SIZE,
                                                    ))
                                                    .color(cs_color),
                                                );
                                                ui.label(
                                                    RichText::new(crate::widgets::truncate_chars(
                                                        &cbody, 64,
                                                    ))
                                                    .size(crate::bubble::INNER_BODY_SIZE)
                                                    .color(rgb(t.text_secondary)),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if crate::widgets::icon_button(
                                                        ui,
                                                        t,
                                                        crate::icons::Icon::X,
                                                        24.0,
                                                        &crate::i18n::t("common.cancel"),
                                                        None,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.conversation.composer.comment_to =
                                                            None;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(SP_HALF);
                                }
                                if self.conversation.composer.editing_id.is_some() {
                                    // The edit bar takes the reply
                                    // bar's treatment exactly (one
                                    // inner card, one sender color
                                    // bar on its edge): the two
                                    // accessory bars are siblings
                                    // and must not speak two
                                    // dialects. The color is the
                                    // edited message's sender
                                    // color from the same source
                                    // the bubble quote uses
                                    // (sender_color over the
                                    // sender name, empty for my own
                                    // messages, as in bubble.rs).
                                    // The label says what is
                                    // happening and the icon button
                                    // cancels the edit for real.
                                    let edit_color = self
                                        .conversation
                                        .composer
                                        .editing_id
                                        .and_then(|eid| {
                                            self.conversation
                                                .conversation
                                                .iter()
                                                .find(|m| m.id == eid)
                                        })
                                        .map_or_else(
                                            || crate::widgets::sender_color("", t),
                                            |m| {
                                                crate::widgets::sender_color(
                                                    m.sender.as_deref().unwrap_or(""),
                                                    t,
                                                )
                                            },
                                        );
                                    composer_card(ui, t, |ui| {
                                        ui.horizontal(|ui| {
                                            let (bar, _) = ui.allocate_exact_size(
                                                Vec2::new(3.0, 18.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius::same(2),
                                                edit_color,
                                            );
                                            ui.label(
                                                RichText::new(crate::i18n::t(
                                                    "conversation.editing_message",
                                                ))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if crate::widgets::icon_button(
                                                        ui,
                                                        t,
                                                        crate::icons::Icon::X,
                                                        24.0,
                                                        &crate::i18n::t("common.cancel"),
                                                        None,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.conversation.composer.editing_id =
                                                            None;
                                                        self.conversation.composer.draft.clear();
                                                        let _ = self.persist_settings();
                                                    }
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(SP_HALF);
                                }
                                // The input row is allocated at an
                                // exact height computed from the
                                // CURRENT draft (see
                                // composer_row_height). A plain
                                // with_layout row is offered the
                                // floating Area's height, which the
                                // Area carries over from the last
                                // frame, and the row reports that
                                // offered height back as its own:
                                // once a multiline draft had grown
                                // the pill, the row (and so the
                                // pill) stayed that tall after the
                                // draft was cleared or sent, with
                                // the icons floating in the middle
                                // of the empty box. An exact
                                // allocation makes the height a
                                // pure function of the draft, so
                                // the pill shrinks back the frame
                                // the draft does.
                                let staged_active = !self.conversation.composer.staged.is_empty();
                                let rec_secs =
                                    (self.settings.motion.duration(crate::motion::dur::HOVER)
                                        / 1000.0) as f32;
                                let rec_p = crate::anim::scalar(
                                    ui,
                                    "rec_bar_p",
                                    if self.media.recorder.is_some() { 1.0 } else { 0.0 },
                                    rec_secs,
                                );
                                // The plus and emoji controls sit
                                // tight: the row's item spacing is
                                // one 4pt step, not the global 8,
                                // so the two glyphs read as one
                                // cluster (the owner's composer
                                // ruling). Set before the width
                                // computation below, which reads
                                // the same spacing.
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let line_height = composer_line_height(ui);
                                let (field_rows, field_h) = if rec_p > 0.001 {
                                    (1, composer_field_height(1, line_height))
                                } else {
                                    let active_text: &str = if staged_active {
                                        &self.conversation.composer.staged_caption
                                    } else {
                                        &self.conversation.composer.draft
                                    };
                                    // The width the text field
                                    // will get inside the row:
                                    // the row's width minus the
                                    // icon buttons ahead of it
                                    // (36 px each plus one item
                                    // spacing each) and the
                                    // field's own 8 px reserve,
                                    // mirroring the desired_width
                                    // call below.
                                    let icons = 2.0;
                                    let consumed = icons * (36.0 + ui.spacing().item_spacing.x);
                                    // The 80 floor yields at
                                    // narrow columns (the
                                    // dock-inline minimum
                                    // leaves the field what
                                    // the icons do not take);
                                    // at ordinary widths the
                                    // computed width is far
                                    // above either floor.
                                    let field_w =
                                        (ui.available_width() - consumed - 8.0).max(24.0);
                                    let rows = composer_visual_rows(
                                        ui,
                                        active_text,
                                        (field_w - 8.0).max(1.0),
                                        line_height,
                                    );
                                    (rows, composer_field_height(rows, line_height))
                                };
                                let row_h = composer_row_height(field_rows, line_height);
                                // Bottom-aligned, not centred: as
                                // the field grows line by line, the
                                // attach and emoji buttons stay on
                                // the pill's bottom line with the
                                // morph slot outside, instead of
                                // riding up half a line per added
                                // line while the slot stays put.
                                ui.allocate_ui_with_layout(
                                    Vec2::new(ui.available_width(), row_h),
                                    Layout::left_to_right(Align::Max),
                                    |ui| {
                                        if composer_icon(
                                            ui,
                                            crate::icons::Icon::Attach,
                                            t,
                                            &crate::i18n::t("attach.menu"),
                                        ) {
                                            if self.conversation.composer.rich_menu_open {
                                                self.conversation.composer.rich_menu_open = false;
                                            } else {
                                                self.close_composer_surfaces();
                                                self.conversation.composer.rich_menu_open = true;
                                            }
                                        }
                                        if composer_icon(
                                            ui,
                                            crate::icons::Icon::Smile,
                                            t,
                                            &crate::i18n::t("picker.title"),
                                        ) {
                                            if self.conversation.picker.open {
                                                self.conversation.picker.open = false;
                                            } else {
                                                self.close_composer_surfaces();
                                                self.conversation.picker.open = true;
                                            }
                                        }
                                        if rec_p > 0.001 {
                                            // The recording bar takes the
                                            // input row: pulsing dot, the
                                            // running timer, the live level
                                            // waveform, cancel and stop. It
                                            // crossfades in over the input.
                                            ui.scope(|ui| {
                                                if rec_p < 0.999 {
                                                    ui.set_opacity(rec_p);
                                                }
                                                draw_recording_bar(self, ui, t, now, engaged);
                                            });
                                            has_text = false;
                                        } else {
                                            // While media is staged the
                                            // input row IS the caption
                                            // field, WhatsApp-style; the
                                            // draft returns once the stage
                                            // clears. (staged_active is
                                            // computed above the row, with
                                            // the row height.)
                                            let text = if staged_active {
                                                &mut self.conversation.composer.staged_caption
                                            } else {
                                                &mut self.conversation.composer.draft
                                            };
                                            // No local style override: the
                                            // composer text inherits the global
                                            // text style and field look from the
                                            // finishing layer in theme.rs. The
                                            // TextEdit paints no background of
                                            // its own (custom Frame::NONE), so
                                            // the pill fill below is the only
                                            // surface and stays as designed.
                                            let edit = egui::TextEdit::multiline(text)
                                                .id(composer_input_id())
                                                .hint_text(if staged_active {
                                                    crate::i18n::t("attach.caption_hint")
                                                } else {
                                                    crate::i18n::t("conversation.type_message")
                                                })
                                                .desired_rows(clamped_composer_rows(field_rows))
                                                .desired_width(
                                                    (ui.available_width() - 8.0).max(24.0),
                                                )
                                                .frame(
                                                    egui::Frame::NONE
                                                        .inner_margin(Margin::symmetric(4, 6)),
                                                );
                                            // While the quick-reply
                                            // chooser owns Enter (the
                                            // gate at the top of this
                                            // draw), the field's own
                                            // Enter-to-newline handling
                                            // stands down too: the
                                            // keystroke picks a reply,
                                            // and a stray newline in
                                            // the draft would end the
                                            // fragment before the
                                            // chooser could read it.
                                            let edit = if qr_gate_open {
                                                edit.return_key(None::<egui::KeyboardShortcut>)
                                            } else {
                                                edit
                                            };
                                            // Past the row cap the field
                                            // scrolls internally instead
                                            // of growing the pill: the
                                            // scroll area is exactly the
                                            // field height the row was
                                            // sized for, and the text
                                            // edit's scroll-to-cursor
                                            // keeps the caret visible
                                            // while typing. The
                                            // min-scrolled height must be
                                            // zeroed: egui's 64 px default
                                            // would floor a one-line
                                            // field at 64 px tall.
                                            let edit_output = crate::widgets::show_scroll_area(
                                                ui,
                                                "composer_field",
                                                egui::ScrollArea::vertical()
                                                    .max_height(field_h)
                                                    .min_scrolled_height(0.0)
                                                    .auto_shrink([true, true]),
                                                |ui| edit.show(ui),
                                            )
                                            .inner;
                                            let response = edit_output.response.clone();
                                            // The caret the chooser
                                            // reads its fragment
                                            // against, kept in temp
                                            // data for the chooser
                                            // draw at the end of this
                                            // function and for the
                                            // next frame's Enter gate.
                                            let caret_now =
                                                edit_output.cursor_range.map(|range| -> usize {
                                                    range.primary.index.into()
                                                });
                                            ui.ctx().data_mut(|d| {
                                                d.insert_temp(qr_caret_id(), caret_now);
                                            });
                                            // The chat-open autofocus
                                            // decided at the top of
                                            // this draw: land the
                                            // caret in the field (the
                                            // draft and caption fields
                                            // are this same field, so
                                            // an edit or reply state
                                            // keeps the focus here).
                                            if autofocus {
                                                response.request_focus();
                                            }
                                            input_focused = response.has_focus();
                                            // Spell-check underlines:
                                            // painted over the laid-out
                                            // draft from the edit's own
                                            // galley, clipped to the text
                                            // rect, so they track
                                            // wrapping and scrolling
                                            // exactly.
                                            if self.settings.spell_check && !staged_active {
                                                self.paint_spell_underlines(ui, &edit_output, t);
                                            }
                                            // Replace text with emoji:
                                            // a completed emoticon in
                                            // the draft becomes its
                                            // emoji as the user types
                                            // (see `replace_emoticons`).
                                            if self.settings.replace_emoticons
                                                && !staged_active
                                                && response.changed()
                                            {
                                                let replaced = replace_emoticons(
                                                    &self.conversation.composer.draft,
                                                );
                                                if replaced != self.conversation.composer.draft {
                                                    self.conversation.composer.draft = replaced;
                                                }
                                            }
                                            // Read-by-action: focusing or
                                            // typing in the composer is a
                                            // real read action (see live.rs).
                                            if response.gained_focus() || response.changed() {
                                                *engaged = true;
                                            }
                                            enter_send = self.settings.enter_sends
                                                && !qr_gate_open
                                                && response.has_focus()
                                                && ui.input(|i| {
                                                    i.key_pressed(egui::Key::Enter)
                                                        && !i.modifiers.shift
                                                });
                                            // Ctrl+V with a picture on the
                                            // clipboard: egui-winit delivers it
                                            // as PasteImage (text pastes stay
                                            // native Paste events).
                                            let pasted_images: Vec<egui::ColorImage> =
                                                ui.input(|i| {
                                                    i.events
                                                        .iter()
                                                        .filter_map(|e| match e {
                                                            egui::Event::PasteImage(img) => {
                                                                Some((**img).clone())
                                                            }
                                                            _ => None,
                                                        })
                                                        .collect()
                                                });
                                            for img in pasted_images {
                                                self.stage_pasted_image(ui.ctx(), img);
                                            }
                                            has_text = if staged_active {
                                                // Staged files send even
                                                // without a caption.
                                                true
                                            } else {
                                                !self.conversation.composer.draft.trim().is_empty()
                                            };
                                            input_changed = response.changed();
                                        }
                                    },
                                );
                            });
                        pill.response.rect
                    };
                    // The morph button gets its own small Area in
                    // the reserved slot: bottom-aligned with the
                    // pill however tall the pill grows (reply
                    // bar, multi-line draft), and the pill never
                    // moves because its width already excludes
                    // the slot.
                    let recording = self.media.recorder.is_some();
                    egui::Area::new(egui::Id::unique("composer_action"))
                        .fixed_pos(Pos2::new(pill_rect.right() + 8.0, pill_rect.bottom() - disc_d))
                        .order(egui::Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            // The slot's disc is exactly as tall
                            // as the one-line pill (see
                            // morph_disc_d), so its top and
                            // bottom edges meet the pill's, and
                            // its centre sits on the pill's
                            // centreline; when the pill grows,
                            // the disc stays on the bottom line.
                            // Send: a round accent button with an
                            // up-arrow glyph (the owner's choice,
                            // replacing the paper plane). Empty
                            // draft: a plain microphone in a
                            // hover circle. While a recording
                            // runs the slot shows the red stop
                            // disc instead.
                            let disc_r = disc_d / 2.0;
                            let (srect, sresp) =
                                ui.allocate_exact_size(Vec2::splat(disc_d), Sense::click());
                            let sresp = sresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let sc = srect.center();
                            // Motion: the send button pulses once per send.
                            let pulse_p = crate::motion::Anim::drive(
                                &mut self.shell.anim.send_pulse,
                                ui.ctx(),
                                now,
                            );
                            // sin(pi * p) is 0 at rest (p = 1),
                            // so the button is steady when idle.
                            let pulse_r = disc_r - 3.0 * (pulse_p * std::f32::consts::PI).sin();
                            if recording {
                                ui.painter().circle_filled(
                                    sc,
                                    disc_r,
                                    rgb(if sresp.is_pointer_button_down_on() {
                                        core::theme::pressed_step(t.danger)
                                    } else {
                                        t.danger
                                    }),
                                );
                                crate::icons::draw(
                                    ui.painter(),
                                    crate::icons::Icon::Stop,
                                    sc,
                                    crate::icons::SIZE_CONTROL * (disc_d / 38.0),
                                    rgb(t.on_danger()),
                                    rgb(t.danger),
                                );
                            } else {
                                // The microphone and the send
                                // button morph into each other
                                // instead of swapping in one
                                // frame: the accent disc grows out
                                // of (or shrinks back into) the
                                // mic's hover circle while the two
                                // glyphs crossfade and
                                // counter-scale. The morph target
                                // is the composer's one rule: an
                                // empty draft shows the mic, focused
                                // or not, and the send disc appears
                                // only when there is something to
                                // send. Focus alone never morphs
                                // the slot, because the field
                                // autofocuses on every chat open:
                                // a focus-driven morph would hide
                                // the mic in exactly the state it
                                // exists for.
                                let swap = crate::anim::swap_factor(
                                    ui,
                                    "composer_send_swap",
                                    has_text,
                                    self.settings.motion,
                                );
                                if swap < 0.999 {
                                    let mic_a = 1.0 - swap;
                                    // The mic is a real button, not a
                                    // bare glyph on the chat
                                    // background: it rests on the same
                                    // filled disc surface as the
                                    // app's other round icon buttons
                                    // (a panel-alt fill with a
                                    // hairline edge), crossfading to
                                    // the hover and pressed fills
                                    // under the pointer through the
                                    // shared factors like every other
                                    // control. The whole surface
                                    // fades with the send morph.
                                    let hov = crate::anim::hover_factor(
                                        ui,
                                        ("composer_slot", sresp.id),
                                        sresp.hovered(),
                                    );
                                    let press = crate::anim::press_factor(
                                        ui,
                                        ("composer_slot", sresp.id),
                                        sresp.is_pointer_button_down_on(),
                                    );
                                    let mic_fill = core::theme::mix(
                                        core::theme::mix(
                                            t.bg_panel_alt,
                                            core::theme::hover_step(t.bg_panel_alt),
                                            hov,
                                        ),
                                        core::theme::pressed_step(t.bg_panel_alt),
                                        press,
                                    );
                                    ui.painter().circle_filled(
                                        sc,
                                        disc_r,
                                        fade(rgb(mic_fill), mic_a),
                                    );
                                    ui.painter().circle_stroke(
                                        sc,
                                        disc_r,
                                        Stroke::new(1.0_f32, fade(rgb(t.border), mic_a)),
                                    );
                                    let mic_col = rgb(t.text_secondary);
                                    crate::icons::draw(
                                        ui.painter(),
                                        crate::icons::Icon::Mic,
                                        sc,
                                        crate::icons::SIZE_CONTROL
                                            * (disc_d / 38.0)
                                            * (1.0 - 0.25 * swap),
                                        Color32::from_rgba_unmultiplied(
                                            mic_col.r(),
                                            mic_col.g(),
                                            mic_col.b(),
                                            (255.0 * mic_a) as u8,
                                        ),
                                        rgb(t.bg_panel_alt),
                                    );
                                }
                                if swap > 0.001 {
                                    // The send disc answers the
                                    // pointer like the mic it morphs
                                    // with: the accent crossfades to
                                    // its hover step under the
                                    // pointer and to its pressed step
                                    // while held, through the same
                                    // shared factors.
                                    let hov = crate::anim::hover_factor(
                                        ui,
                                        ("composer_slot", sresp.id),
                                        sresp.hovered(),
                                    );
                                    let press = crate::anim::press_factor(
                                        ui,
                                        ("composer_slot", sresp.id),
                                        sresp.is_pointer_button_down_on(),
                                    );
                                    let send_fill = core::theme::mix(
                                        core::theme::mix(
                                            t.accent,
                                            core::theme::hover_step(t.accent),
                                            hov,
                                        ),
                                        core::theme::pressed_step(t.accent),
                                        press,
                                    );
                                    ui.painter().circle_filled(sc, pulse_r * swap, rgb(send_fill));
                                    // The send glyph is the icon
                                    // font's up arrow (the owner's
                                    // choice over the reference
                                    // client's paper plane), the
                                    // same family as the mic it
                                    // morphs with, sized at the
                                    // proportion the plane held in
                                    // the old disc; it scales up
                                    // from three-quarter size as it
                                    // fades in.
                                    let gs = 0.7 + 0.3 * swap;
                                    let arrow = Color32::from_rgba_unmultiplied(
                                        255,
                                        255,
                                        255,
                                        (255.0 * swap) as u8,
                                    );
                                    crate::icons::draw(
                                        ui.painter(),
                                        crate::icons::Icon::ArrowUp,
                                        sc,
                                        21.0 * (disc_d / 38.0) * gs,
                                        arrow,
                                        rgb(send_fill),
                                    );
                                }
                            }
                            send_clicked = sresp.clicked();
                        });
                    if send_clicked && recording {
                        // The stop disc ends and sends the note.
                        self.finish_recording(engaged);
                    } else if send_clicked && !has_text && !recording {
                        // The mic starts a voice recording. An
                        // empty draft is the mic's whole state,
                        // focused or not (the field autofocuses
                        // on open), so no focus condition gates
                        // this: the glyph the slot paints is the
                        // action the click performs.
                        self.start_recording();
                    }
                    if has_text && (send_clicked || enter_send) && !recording {
                        self.shell.anim.send_pulse =
                            Some(self.fresh_anim(crate::motion::dur::PULSE, ui.ctx()));
                    }
                    if !recording && (send_clicked || (enter_send && has_text)) {
                        // Set when the send below is stopped by an
                        // armed comment target whose post is gone:
                        // the draft and the target then stay in
                        // place instead of being cleared as sent.
                        let mut comment_send_blocked = false;
                        if !self.conversation.composer.staged.is_empty() {
                            self.send_staged(engaged);
                        } else {
                            let raw = self
                                .conversation
                                .composer
                                .draft
                                .trim()
                                .trim_end_matches('\n')
                                .to_owned();
                            if !raw.is_empty() {
                                // Quick replies expand in
                                // the composer popup while
                                // typing (below), never
                                // invisibly at send time: what
                                // sends is the visible text.
                                let body = raw;
                                // The reply target is honored only
                                // while its message is in the open
                                // conversation: the per-chat parking
                                // keeps it local, and this check is
                                // the boundary behind the parking, so
                                // a foreign quote can neither ride on
                                // the wire nor decorate the local echo.
                                let reply_in_chat = self
                                    .conversation
                                    .composer
                                    .reply_to
                                    .as_ref()
                                    .is_some_and(|(id, _, _)| self.in_open_conversation(*id));
                                if let Some(edit_id) = self.conversation.composer.editing_id.take()
                                {
                                    // Editing one of my
                                    // messages replaces
                                    // the send entirely.
                                    self.apply_edit(edit_id, &body);
                                } else if self.session.live_mode
                                    && self.conversation.composer.comment_to.is_some()
                                    && crate::live::comment::live_comment_target(self).is_none()
                                {
                                    // The armed comment's post has
                                    // left the open conversation
                                    // (deleted, or expired in a
                                    // disappearing chat): the send
                                    // stops here. Falling through
                                    // to the plain send would
                                    // publish the text as an
                                    // ordinary announcement instead
                                    // of a comment, a different
                                    // destination than the one the
                                    // banner shows. The draft and
                                    // the armed target stay in
                                    // place; the user cancels
                                    // comment mode explicitly.
                                    comment_send_blocked = true;
                                } else if self.session.live_mode
                                    && self.conversation.composer.comment_to.is_some()
                                    && crate::live::comment::live_comment_target(self).is_some()
                                {
                                    // A comment armed on an
                                    // announcement post replaces
                                    // the plain send entirely: the
                                    // text goes out as an encrypted
                                    // comment on that post, and the
                                    // echo carries the parent
                                    // linkage (see send_live_comment).
                                    crate::live::comment::send_live_comment(self, &body);
                                    self.conversation.composer.comment_to.take();
                                    self.conversation.composer.reply_to = None;
                                    self.set_typing(false);
                                } else if self.session.live_mode {
                                    // Resolve the reply target's protocol
                                    // id and author JID so the quote rides
                                    // on the wire (extendedText context),
                                    // not just on the local echo.
                                    let quoted = self.live_quote_for_reply();
                                    // The echo carries the same
                                    // excerpt the wire just took
                                    // (resolved at send time by
                                    // `live_quote_for_reply`), so
                                    // the local quote cannot show
                                    // text the sent quote does
                                    // not, most importantly a body
                                    // deleted since the reply was
                                    // armed.
                                    let wire_excerpt = quoted.as_ref().map(|q| q.excerpt.clone());
                                    self.send_live_text(&body, quoted);
                                    // Attach the quote
                                    // context to the local
                                    // echo; the backend's
                                    // own upsert replaces it.
                                    if let Some((_, qs, qb)) =
                                        self.conversation.composer.reply_to.take()
                                    {
                                        if reply_in_chat {
                                            if let Some(echo) =
                                                self.conversation.conversation.last_mut()
                                            {
                                                echo.quoted_sender = Some(qs);
                                                echo.quoted_body = Some(wire_excerpt.unwrap_or(qb));
                                            }
                                        }
                                    }
                                    self.set_typing(false);
                                } else {
                                    self.conversation.sent_counter += 1;
                                    // In a disappearing chat the
                                    // demo send runs on the real
                                    // clock (see demo_send_stamp).
                                    let (stamp, expires_at) = self.demo_send_stamp();
                                    let mut msg = Message {
                                        delivery: Some(Delivery::Delivered),
                                        expires_at,
                                        ..Message::mine(
                                            900 + self.conversation.sent_counter,
                                            body.clone(),
                                            stamp.clone(),
                                        )
                                    };
                                    if let Some((cid, _, _)) =
                                        self.conversation.composer.comment_to.take()
                                    {
                                        if self.in_open_conversation(cid) {
                                            msg.comment_parent = Some(cid);
                                        }
                                    }
                                    if let Some((qid, qs, qb)) =
                                        self.conversation.composer.reply_to.take()
                                    {
                                        if reply_in_chat {
                                            msg.quoted_sender = Some(qs);
                                            // Resolved at send time
                                            // like the live quote, so
                                            // a target edited or
                                            // deleted since the reply
                                            // was armed is not quoted
                                            // with its stale text.
                                            msg.quoted_body =
                                                Some(self.quote_excerpt_now(qid, &qb));
                                        }
                                    }
                                    self.conversation.conversation.push(msg.clone());
                                    let chat_id = self.chatlist.selected_chat;
                                    if let Some(chat) =
                                        self.chatlist.chats.iter_mut().find(|c| c.id == chat_id)
                                    {
                                        chat.messages.push(msg);
                                        chat.preview = body;
                                        chat.time = stamp;
                                        chat.sync_preview_from_last();
                                    } else if let Some(chat) = self
                                        .conversation
                                        .detached_chat
                                        .as_mut()
                                        .filter(|c| c.id == chat_id)
                                    {
                                        // Sending inside the
                                        // announcement view
                                        // updates the detached
                                        // copy the same way.
                                        chat.messages.push(msg);
                                        chat.preview = body;
                                        chat.time = stamp;
                                        chat.sync_preview_from_last();
                                    }
                                }
                                // Read-by-action: sending
                                // a reply reads the chat.
                                *engaged = true;
                            }
                            if !comment_send_blocked {
                                self.conversation.composer.draft.clear();
                                // The sent draft leaves the
                                // persisted set with the send, or a
                                // restart would resurrect it.
                                let _ = self.persist_settings();
                            }
                        }
                    }
                    // Typing presence: composing
                    // while the draft is non-empty
                    // (live mode, toggle-gated).
                    if input_changed && self.session.live_mode {
                        self.set_typing(!self.conversation.composer.draft.trim().is_empty());
                    }
                    // Draft persistence: the settings document
                    // carries the parked drafts plus the open
                    // one, so a draft typed here survives a
                    // restart. While media is staged the input
                    // edits the staged caption instead, which is
                    // not a draft and changes nothing here.
                    if input_changed && self.conversation.composer.staged.is_empty() {
                        let _ = self.persist_settings();
                    }
                    // A recording that ran into the cap auto-sends:
                    // the capture stopped growing, so the honest end
                    // of the note is sending it, not dropping audio.
                    if self.media.recorder.as_ref().is_some_and(crate::recorder::Recorder::capped) {
                        self.finish_recording(engaged);
                    }
                    // Focus affordance: while the input
                    // holds the keyboard, the accent ring
                    // traces the pill, exactly the focus
                    // language the shared text field and
                    // the chat search pill already speak
                    // (1.5 px accent, inside stroke), so
                    // every text entry in the app shows
                    // focus the same way. The ring fades in
                    // and out on the shared factor instead of
                    // snapping on and off with the focus flag.
                    let focus_ring =
                        crate::anim::hover_factor(ui, "composer_focus_ring", input_focused);
                    if focus_ring > 0.001 {
                        ui.painter().rect_stroke(
                            pill_rect,
                            CornerRadius::same(pill_r),
                            Stroke::new(1.5_f32, fade(rgb(t.accent), focus_ring)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            });
        // The safety card's action, now that the Area's
        // borrows are done: Block runs the app's one block
        // flow (the same toggle the dock, the menus and the
        // shortcut run, backend command and rollback
        // included); Keep latches the dismissal for the
        // session. Either way the card is gone next frame:
        // a blocked chat fails the trigger, and so does a
        // dismissed one.
        if let (Some(chat_id), Some(block)) = (safety_card, safety_action) {
            if block {
                self.toggle_block_contact(chat_id);
            } else {
                self.panels.business.safety_card_dismissed.insert(chat_id);
            }
        }
        // The measured stack height becomes the scroll
        // area's bottom clearance on the next frame (see
        // the top of this function). The stored value
        // eases toward the measured one over a short run:
        // when the pill grows a line (or a panel opens
        // above it), the clearance, the frost underlay and
        // the scroll-to-bottom button glide to the new
        // height instead of jumping a whole line in one
        // frame. Motion Off stores the measurement as-is.
        let measured_stack_h = composer_area.response.rect.height();
        if self.settings.motion == crate::motion::MotionSetting::Off {
            self.conversation.composer.stack_h = measured_stack_h;
        } else {
            let secs = (self.settings.motion.duration(crate::motion::dur::HOVER) / 1000.0) as f32;
            self.conversation.composer.stack_h =
                crate::anim::scalar(ui, "composer_stack_h", measured_stack_h, secs);
        }

        // The quick-reply popup (parity P10, row 132): while
        // the draft's caret sits inside a slash fragment and
        // the account has synced replies, the matches float
        // above the composer. Picking one replaces the
        // fragment with the reply's text and leaves the draft
        // unsent for editing; nothing expands invisibly at
        // send time. In demo mode there is no synced set and
        // no popup: the slash stays a plain character.
        if self.session.live.is_some()
            && !self.panels.business.quick_replies.is_empty()
            && self.conversation.composer.staged.is_empty()
            && self.media.recorder.is_none()
        {
            let caret = ui.ctx().data(|d| d.get_temp::<Option<usize>>(qr_caret_id())).flatten();
            let prefix = draft_prefix_at_caret(&self.conversation.composer.draft, caret);
            let fragment = crate::live::quick_reply_fragment(prefix);
            let dismissed = ui.ctx().data(|d| d.get_temp::<String>(qr_dismissed_id())).as_deref()
                == Some(self.conversation.composer.draft.as_str());
            let matches = match fragment {
                Some(_) if !dismissed => {
                    crate::live::quick_reply_matches(&self.panels.business.quick_replies, prefix)
                }
                _ => Vec::new(),
            };
            if !matches.is_empty() {
                let (slash, _) = fragment.expect("matches imply a fragment");
                // Keyboard state for this exact prefix: the
                // selection resets whenever the fragment text
                // moves, so a fresh fragment always starts at
                // the first (most-used) match.
                let mut selected = {
                    let stored = ui.ctx().data(|d| d.get_temp::<(String, usize)>(qr_selected_id()));
                    match stored {
                        Some((key, idx)) if key == prefix => idx.min(matches.len() - 1),
                        _ => 0,
                    }
                };
                let (up, down, enter, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::Enter) && !i.modifiers.shift,
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if escape {
                    // Escape dismisses the chooser for this
                    // exact draft; typing on (which changes the
                    // draft) reopens it for the new fragment.
                    let draft = self.conversation.composer.draft.clone();
                    ui.ctx().data_mut(|d| d.insert_temp(qr_dismissed_id(), draft));
                }
                if down {
                    selected = (selected + 1) % matches.len();
                }
                if up {
                    selected = (selected + matches.len() - 1) % matches.len();
                }
                ui.ctx().data_mut(|d| {
                    d.insert_temp(qr_selected_id(), (prefix.to_owned(), selected));
                });
                let mut picked: Option<String> =
                    if enter { Some(matches[selected].message.clone()) } else { None };
                // Same stale-width seed as the composer float:
                // the popup's width is dictated from
                // the panel rect (the set_width inside, plus
                // the shared popup frame's 12 pt side margins).
                super::seed_area_width(
                    ui.ctx(),
                    egui::Id::unique("qr_popup"),
                    egui::Order::Foreground,
                    (full_rect.width() - fmargin * 2.0 - 90.0).max(200.0) + 24.0,
                );
                egui::Area::new(egui::Id::unique("qr_popup"))
                    .fixed_pos(Pos2::new(
                        full_rect.left() + fmargin,
                        full_rect.bottom()
                            - COMPOSER_LIFT
                            - self.conversation.composer.stack_h
                            - 8.0,
                    ))
                    .pivot(egui::Align2::LEFT_BOTTOM)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        crate::theme::popup_frame(t).show(ui, |ui| {
                            ui.set_width((full_rect.width() - fmargin * 2.0 - 90.0).max(200.0));
                            for (idx, reply) in matches.iter().enumerate() {
                                let preview = if reply.message.chars().count() <= 48 {
                                    reply.message.clone()
                                } else {
                                    crate::widgets::ellipsize_fit(&reply.message, |p| {
                                        p.chars().count() <= 48
                                    })
                                };
                                let label = format!("/{}  {}", reply.shortcut, preview);
                                // The keyboard selection wears
                                // the panel-alt step, the same
                                // resting highlight the app's
                                // other lists use, so the row
                                // Enter will pick is visible
                                // before the key lands.
                                let row_fill = if idx == selected {
                                    rgb(t.bg_panel_alt)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let row = egui::Frame::new()
                                    .fill(row_fill)
                                    .corner_radius(CornerRadius::same(crate::theme::RADIUS_MICRO))
                                    .inner_margin(Margin::symmetric(4, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (slot, _) = ui.allocate_exact_size(
                                                egui::vec2(16.0, 16.0),
                                                egui::Sense::hover(),
                                            );
                                            crate::icons::draw(
                                                ui.painter(),
                                                crate::icons::Icon::Bolt,
                                                slot.center(),
                                                crate::icons::SIZE_BADGE,
                                                rgb(t.accent),
                                                rgb(t.bg_panel),
                                            );
                                            ui.add(
                                                egui::Label::new(RichText::new(label).size(12.0))
                                                    .sense(egui::Sense::click()),
                                            )
                                            .clicked()
                                        })
                                        .inner
                                    });
                                if row.inner {
                                    picked = Some(reply.message.clone());
                                }
                            }
                        });
                    });
                if let Some(text) = picked {
                    // Replace only the fragment: the text
                    // before the slash and after the caret
                    // stays, the reply text lands where the
                    // fragment was, and the draft stays unsent
                    // for editing. The caret placement rides
                    // through temp data to the next draw (see
                    // the top of this function).
                    let caret_byte = prefix.len();
                    let before = &self.conversation.composer.draft[..slash];
                    let after = self.conversation.composer.draft[caret_byte..].to_owned();
                    let new_caret = before.chars().count() + text.chars().count();
                    self.conversation.composer.draft = format!("{before}{text}{after}");
                    ui.ctx().data_mut(|d| d.insert_temp(qr_pending_cursor_id(), new_caret));
                    let _ = self.persist_settings();
                }
            }
        }
    }
}

/// The tallest the composer text field may grow, in visual
/// rows: past this the field scrolls internally instead of
/// growing the pill.
pub(crate) const COMPOSER_MAX_ROWS: usize = 5;

/// Vertical space the text field's own frame adds around the
/// text: the `Margin::symmetric(4, 6)` inner margin on the
/// composer's text edit, top plus bottom. Provisional.
const COMPOSER_FIELD_MARGIN_Y: f32 = 12.0;

/// The height the composer input row is floored at: the
/// 36 px icon buttons it always contains.
const COMPOSER_ROW_MIN_H: f32 = 36.0;

/// The composer pill's vertical inner margins, top plus
/// bottom (the pill Frame is built with
/// `Margin::symmetric(12, 6)`). Provisional, like the field's.
const COMPOSER_PILL_MARGIN_Y: f32 = 12.0;

/// The composer text field's egui id, named explicitly so the
/// chat-open autofocus can request focus for the field before
/// it is drawn and can tell the field's own focus apart from
/// any other field's in the gate at the top of `draw_composer`.
pub(crate) fn composer_input_id() -> egui::Id {
    egui::Id::unique("composer_input")
}

/// Temp-data key for the composer caret (a character index),
/// written by the field's draw and read by the quick-reply
/// chooser and its Enter gate.
fn qr_caret_id() -> egui::Id {
    egui::Id::unique("qr_caret")
}

/// Temp-data key for the draft text the quick-reply chooser
/// was dismissed for (Escape): the chooser stays down for
/// exactly that draft and reopens when the draft changes.
fn qr_dismissed_id() -> egui::Id {
    egui::Id::unique("qr_dismissed_draft")
}

/// Temp-data key for the chooser's keyboard selection: the
/// prefix it belongs to and the selected row index.
fn qr_selected_id() -> egui::Id {
    egui::Id::unique("qr_selected")
}

/// Temp-data key for a caret placement a chooser pick asks
/// the next draw to apply to the field.
fn qr_pending_cursor_id() -> egui::Id {
    egui::Id::unique("qr_pending_cursor")
}

/// The emoticon table for replace-text-with-emoji: the
/// classic text faces and the heart, in the spellings the
/// native client converts. Matching is whole-token (see
/// [`replace_emoticons`]), so a spelling never fires inside
/// a longer word or an address.
const EMOTICONS: &[(&str, &str)] = &[
    (":-)", "🙂"),
    (":)", "🙂"),
    (":-(", "🙁"),
    (":(", "🙁"),
    (":-D", "😀"),
    (":D", "😀"),
    (";-)", "😉"),
    (";)", "😉"),
    (":-P", "😛"),
    (":P", "😛"),
    (":p", "😛"),
    (":-O", "😮"),
    (":O", "😮"),
    (":o", "😮"),
    (":'(", "😢"),
    (":')", "😂"),
    (":-*", "😘"),
    (":*", "😘"),
    (":-|", "😐"),
    (":|", "😐"),
    (":-/", "😕"),
    (":/", "😕"),
    ("B-)", "😎"),
    ("B)", "😎"),
    ("<3", "❤️"),
];

/// Replace text with emoji, the composer's conversion:
/// every whitespace-delimited token that is exactly one of
/// the [`EMOTICONS`] spellings becomes its emoji. Sentence
/// punctuation trailing the token (`.`, `,`, `!`, `?`)
/// stays behind the emoji, so "ok :)." converts and keeps
/// its full stop. A token still being typed converts the
/// moment a following space (or a later edit) completes
/// it, which is the native client's as-you-type feel; a
/// spelling fused into a word, a URL or a path never
/// converts, because the token is not exactly a spelling.
fn replace_emoticons(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for chunk in text.split_inclusive(char::is_whitespace) {
        let (token, rest) = match chunk.find(char::is_whitespace) {
            Some(at) => chunk.split_at(at),
            None => (chunk, ""),
        };
        const SENTENCE_PUNCT: [char; 4] = ['.', ',', '!', '?'];
        let trail_at = token
            .find(|c| SENTENCE_PUNCT.contains(&c))
            .filter(|at| token[*at..].chars().all(|c| SENTENCE_PUNCT.contains(&c)))
            .unwrap_or(token.len());
        let (core, trail) = token.split_at(trail_at);
        match EMOTICONS.iter().find(|(spelling, _)| *spelling == core) {
            Some((_, emoji)) => {
                out.push_str(emoji);
                out.push_str(trail);
            }
            None => out.push_str(token),
        }
        out.push_str(rest);
    }
    out
}

/// The draft up to the caret, the text the quick-reply
/// fragment is read from: a fragment the caret has moved
/// past is finished, and text after the caret never opens
/// or extends one. Without a known caret the whole draft
/// counts.
fn draft_prefix_at_caret(draft: &str, caret_chars: Option<usize>) -> &str {
    match caret_chars {
        Some(n) => {
            let byte = draft.char_indices().nth(n).map(|(b, _)| b).unwrap_or(draft.len());
            &draft[..byte]
        }
        None => draft,
    }
}

/// Why the chat-open autofocus must not run on an open frame:
/// something else already owns the keyboard, and focus is only
/// ever taken on the open transition itself, never stolen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComposerFocusBlock {
    /// A modal dialog is open (a confirm, the profile editor,
    /// the forward picker, a code prompt, a builder form).
    Modal,
    /// A menu or popover surface is open (the emoji picker, the
    /// attach menu, a header or account menu, the in-chat
    /// search strip, which arms its own field).
    Surface,
    /// Another text field holds focus (the chat list search,
    /// the settings search, any other input the user is
    /// typing in).
    OtherField,
}

/// The chat-open autofocus decision: focus is
/// requested only on the discrete open transition and only
/// when nothing blocks it. A repaint, however long after the
/// open, is not a transition and never focuses.
pub(crate) fn composer_autofocus(open_transition: bool, block: Option<ComposerFocusBlock>) -> bool {
    open_transition && block.is_none()
}

/// Whether this composer draw is the open transition for
/// `chat`: the previous draw (chat id and frame number, kept
/// in the egui data map by `draw_composer`) named a different
/// chat, or did not happen on the immediately preceding frame
/// (the pane was showing something else: the chat list in the
/// single-pane layout, Settings, a channel's follower bar), or
/// never happened at all.
pub(crate) fn composer_open_transition(
    previous: Option<(u64, u64)>,
    chat: u64,
    frame: u64,
) -> bool {
    match previous {
        None => true,
        Some((prev_chat, prev_frame)) => prev_chat != chat || prev_frame + 1 != frame,
    }
}

/// The morph slot's disc diameter: exactly the one-line
/// pill's height, computed from the same values that size
/// the pill (the one-line row height plus the pill's own
/// vertical margins), so the disc and the pill cannot drift
/// apart. The owner's ruling: the old 38 px disc floated
/// inside the 52 px pill's height, visibly smaller than the
/// surface it belongs to; at this diameter the disc's edges
/// meet the pill's and its centre sits on the pill's
/// centreline at every font size.
fn morph_disc_d(line_height: f32) -> f32 {
    composer_row_height(1, line_height) + COMPOSER_PILL_MARGIN_Y
}

fn clamped_composer_rows(visual_rows: usize) -> usize {
    visual_rows.clamp(1, COMPOSER_MAX_ROWS)
}

/// The text field's height for a draft occupying
/// `visual_rows` wrapped lines at `line_height`: the clamped
/// row count times the line height, plus the field frame's
/// vertical margins. A pure function of the current draft:
/// an empty draft is one row, and a draft that shrinks back
/// to one row returns this to the one-line height on the
/// same frame, whatever it grew to before.
fn composer_field_height(visual_rows: usize, line_height: f32) -> f32 {
    clamped_composer_rows(visual_rows) as f32 * line_height + COMPOSER_FIELD_MARGIN_Y
}

/// The input row's height: the field height, floored at the
/// icon buttons' height, so a one-line draft yields exactly
/// the shipped one-line pill (a 36 px row inside the pill's
/// own margins).
fn composer_row_height(visual_rows: usize, line_height: f32) -> f32 {
    composer_field_height(visual_rows, line_height).max(COMPOSER_ROW_MIN_H)
}

/// The composer's line height, computed the way egui's text
/// edit computes it: the Body font's row height plus the
/// style's extra line spacing.
fn composer_line_height(ui: &egui::Ui) -> f32 {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    ui.fonts_mut(|f| f.row_height(&font_id)) + ui.spacing().extra_text_line_spacing
}

/// How many visual (wrapped) rows `text` occupies at
/// `wrap_width`, laid out with the same job the text edit
/// builds for itself: the Body font, the same line height,
/// trailing whitespace kept. An empty draft is one row.
fn composer_visual_rows(ui: &egui::Ui, text: &str, wrap_width: f32, line_height: f32) -> usize {
    if text.is_empty() {
        return 1;
    }
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        font_id,
        ui.style().visuals.text_color(),
        wrap_width,
    );
    job.halign = Align::LEFT;
    job.keep_trailing_whitespace = true;
    for section in &mut job.sections {
        section.format.line_height = Some(line_height);
    }
    ui.fonts_mut(|f| f.layout_job(job)).rows.len().max(1)
}

/// A round hoverable icon button used inside the composer pill.
/// Returns true when clicked. Delegates to the shared
/// [`crate::widgets::icon_button`] so the composer gets the same
/// hover wash, pressed step, hand cursor and tooltip treatment as
/// every other icon button in the app (at 36 px the shared icon
/// scale works out to the same 21 px glyph this drew by hand).
fn composer_icon(ui: &mut egui::Ui, icon: crate::icons::Icon, t: Tokens, tooltip: &str) -> bool {
    crate::widgets::icon_button(ui, t, icon, 36.0, tooltip, None).clicked()
}

/// The composer's accessory-bar card: the reply bar and the edit
/// bar both sit on this one surface inside the pill. The fill is
/// the pill's own inner-card step (one pressed step below the
/// pill's bg_panel_alt fill), the same derivation
/// `bubble::inner_card_fill` applies to a bubble's fill, so the
/// composer nests exactly one card deep under its surface, 1:1
/// with the stream's quote cards (the depth rule). The
/// radius is the bubble inner card's radius for the same reason.
fn composer_card(ui: &mut egui::Ui, t: Tokens, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(rgb(core::theme::pressed_step(t.bg_panel_alt)))
        .corner_radius(CornerRadius::same(crate::bubble::INNER_CARD_RADIUS))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, content);
}

/// `color` at `f` of its own alpha, for crossfades between two
/// states of one control (the composer's microphone/send morph).
/// Callers pass opaque colors, so scaling the alpha channel is
/// the whole fade.
fn fade(color: Color32, f: f32) -> Color32 {
    let a = (f32::from(color.a()) * f.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// The live recording bar: a pulsing red dot, the running timer,
/// the level waveform as it fills, and cancel/stop controls. It
/// draws in place of the composer input while a voice note records.
fn draw_recording_bar(app: &mut App, ui: &mut egui::Ui, t: Tokens, now: f64, engaged: &mut bool) {
    let secs = app.media.recorder.as_ref().map_or(0, |r| r.elapsed_secs());
    let levels = app.media.recorder.as_ref().map_or(Vec::new(), |r| r.levels(24));
    let mut cancel = false;
    let mut stop = false;
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        // The pulsing red dot: a soft two-beat breathing alpha so
        // the bar reads as live without any hard blink.
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        let pulse = 0.55 + 0.45 * f32::sin((now * crate::motion::RECORDING_PULSE_RATE) as f32);
        let red = rgb(t.danger);
        ui.painter().circle_filled(dot.center(), 5.5, fade(red, pulse));
        let label = format!("{:02}:{:02}", secs / 60, secs % 60);
        ui.label(
            RichText::new(label).font(crate::theme::semibold(12.0)).color(rgb(t.text_primary)),
        );
        // The level waveform grows across whatever width the row
        // still has, leaving room for the two controls.
        let wave_w = (ui.available_width() - 84.0).max(60.0);
        let (wave, _) = ui.allocate_exact_size(Vec2::new(wave_w, 22.0), Sense::hover());
        let bars = levels.len().max(1);
        let bw = wave.width() / bars as f32;
        for (i, level) in levels.iter().enumerate() {
            let h = (wave.height() * level.clamp(0.04, 1.0)).max(2.0);
            let x = wave.left() + i as f32 * bw;
            let rect = egui::Rect::from_min_size(
                Pos2::new(x + 0.5, wave.center().y - h / 2.0),
                Vec2::new((bw - 1.5).max(1.0), h),
            );
            ui.painter().rect_filled(rect, CornerRadius::same(2), rgb(t.accent));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Discard wears the delete glyph, not the generic
            // close glyph: the control throws the recording
            // away, and the X stays with the non-destructive
            // dismissals (the reply and edit bars) whose state
            // survives being closed.
            if crate::widgets::icon_button(
                ui,
                t,
                crate::icons::Icon::Delete,
                30.0,
                &crate::i18n::t("attach.recording_cancel"),
                None,
            )
            .clicked()
            {
                cancel = true;
            }
            // Stop: the red disc that ends and sends the note,
            // mirroring the morph slot's recording state.
            let (srect, sresp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
            let sresp = sresp.on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().circle_filled(
                srect.center(),
                14.0,
                rgb(if sresp.is_pointer_button_down_on() {
                    core::theme::pressed_step(t.danger)
                } else {
                    t.danger
                }),
            );
            crate::icons::draw(
                ui.painter(),
                crate::icons::Icon::Stop,
                srect.center(),
                crate::icons::SIZE_MENU,
                rgb(t.on_danger()),
                rgb(t.danger),
            );
            if sresp.clicked() {
                stop = true;
            }
        });
    });
    if cancel {
        app.cancel_recording();
    } else if stop {
        app.finish_recording(engaged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The line height the shipped theme produces for the
    // Body font (14 px Inter): the value the layout probe
    // measured in the running app, where a one-line field is
    // 29 px tall including its 12 px of frame margins.
    const LINE_H: f32 = 17.0;

    #[test]
    fn empty_draft_is_the_one_line_pill() {
        assert_eq!(composer_field_height(1, LINE_H), 29.0);
        // The row is floored at the 36 px icon buttons, so a
        // one-line (or degenerate zero-row) draft yields
        // exactly the one-line row the shipped pill has.
        assert_eq!(composer_row_height(1, LINE_H), 36.0);
        assert_eq!(composer_row_height(0, LINE_H), 36.0);
    }

    #[test]
    fn multiline_draft_grows_one_line_at_a_time() {
        assert_eq!(composer_field_height(2, LINE_H), 46.0);
        assert_eq!(composer_row_height(2, LINE_H), 46.0);
        assert_eq!(composer_row_height(3, LINE_H), 63.0);
    }

    #[test]
    fn growth_is_capped_at_the_max_rows() {
        assert_eq!(composer_row_height(12, LINE_H), composer_row_height(COMPOSER_MAX_ROWS, LINE_H));
        assert_eq!(composer_field_height(12, LINE_H), 97.0);
    }

    #[test]
    fn autofocus_fires_only_on_an_unblocked_open_transition() {
        // The open frame itself, nothing in the way: focus.
        assert!(composer_autofocus(true, None));
        // Any later repaint of the same open chat: never.
        assert!(!composer_autofocus(false, None));
        // A blocked open is refused outright; the transition is
        // consumed by the caller either way, so a block can
        // never become a delayed steal once it lifts.
        for block in
            [ComposerFocusBlock::Modal, ComposerFocusBlock::Surface, ComposerFocusBlock::OtherField]
        {
            assert!(!composer_autofocus(true, Some(block)), "{block:?} must block");
            assert!(!composer_autofocus(false, Some(block)));
        }
    }

    #[test]
    fn open_transition_is_a_switch_or_a_reappearance() {
        // First draw ever: the pane opens.
        assert!(composer_open_transition(None, 7, 100));
        // Same chat, consecutive frame: a repaint, no transition.
        assert!(!composer_open_transition(Some((7, 99)), 7, 100));
        // A different chat on the next frame: the switch.
        assert!(composer_open_transition(Some((7, 99)), 8, 100));
        // Same chat after a gap (the pane was not drawn in
        // between): the pane appearing again is an open.
        assert!(composer_open_transition(Some((7, 90)), 7, 100));
    }

    #[test]
    fn caret_prefix_bounds_the_quick_reply_fragment() {
        // No known caret: the whole draft is the prefix.
        assert_eq!(draft_prefix_at_caret("hi /h", None), "hi /h");
        // The caret ends the prefix, counting characters.
        assert_eq!(draft_prefix_at_caret("hi /h there", Some(5)), "hi /h");
        assert_eq!(draft_prefix_at_caret("héllo /h", Some(8)), "héllo /h");
        // A caret past the end clamps to the whole draft.
        assert_eq!(draft_prefix_at_caret("hi", Some(99)), "hi");
        assert_eq!(draft_prefix_at_caret("hi", Some(0)), "");
    }

    #[test]
    fn emoticons_convert_as_whole_tokens() {
        assert_eq!(replace_emoticons("hello :)"), "hello 🙂");
        assert_eq!(replace_emoticons(":-) :-( :D ;)"), "🙂 🙁 😀 😉");
        assert_eq!(replace_emoticons("<3"), "❤️");
        assert_eq!(replace_emoticons("great :P!"), "great 😛!");
        // Sentence punctuation stays behind the emoji.
        assert_eq!(replace_emoticons("ok :)."), "ok 🙂.");
        // Fused spellings never convert: not inside a word,
        // a path, a URL or a time.
        assert_eq!(replace_emoticons("a:)b"), "a:)b");
        assert_eq!(replace_emoticons("see http://x.id/a:) now"), "see http://x.id/a:) now");
        assert_eq!(replace_emoticons("jam 12:30 :)"), "jam 12:30 🙂");
        // Plain text and real emoji pass through untouched.
        assert_eq!(replace_emoticons("no faces here"), "no faces here");
        assert_eq!(replace_emoticons("already 🙂 done"), "already 🙂 done");
    }

    #[test]
    fn cleared_draft_returns_to_one_line() {
        // The height functions are stateless: whatever the
        // draft grew to while typing, one visual row always
        // maps back to the one-line height, so clearing the
        // draft (or sending it) shrinks the pill on the same
        // frame.
        assert_eq!(composer_row_height(5, LINE_H), 97.0);
        assert_eq!(composer_row_height(1, LINE_H), 36.0);
    }
}
