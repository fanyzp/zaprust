//! Per-kind paint for the text and media bubbles of
//! message_bubble: the undecryptable placeholder, text
//! with its link embed, photos, stickers, videos and
//! voice notes, split out of the entry at step 8b. The
//! arms are verbatim; the shared locals arrive through
//! the frame and the parameter list. Returns the action
//! the voice waveform's drag-to-seek asked for, if any
//! (the one paint arm that produces one).

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_media(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    media: MediaCtx,
    x: f32,
    mut y: f32,
    inner_w: f32,
) -> Option<BubbleAction> {
    let msg = frame.msg;
    let t = frame.t;
    let mine = frame.mine;
    let small_font = frame.small_font.clone();
    let text_color = frame.text_color;
    let secondary = frame.secondary;
    let mention_color = frame.mention_color;
    let body_text = frame.body_text;
    let embed = &frame.embed;
    let layout = frame.layout;
    let mut action = None;
    match &msg.kind {
        MessageKind::Unavailable => {
            // The undecryptable placeholder paints its
            // sentence directly: no markdown, no selection
            // registration, no highlights, so the stream's
            // text machinery never treats it as content.
            let g = layout_text(
                ui,
                &crate::i18n::t("message.undecryptable"),
                FontId::new(crate::theme::TEXT_BODY, egui::FontFamily::Name("oblique".into())),
                secondary,
                inner_w,
            );
            painter.galley(Pos2::new(x, y), g, secondary);
        }
        MessageKind::Text | MessageKind::System | MessageKind::Notice(_) => {
            // The link embed rides above the body text, the
            // way Telegram stacks it: the card is the
            // message's headline, the text its caption.
            if let Some(e) = &embed {
                paint_embed(ui, painter, e, media, x, y, inner_w, t, mine);
                y += e.card_h + 6.0;
            }
            // A Meta AI body carrying formulas paints its
            // math layout instead of the galley: words and
            // typeset formula images on shared baselines. It
            // registers no selection (the flow is not one
            // galley; see crate::latex), and the raw body
            // stays copyable through the context menu.
            let math_layout = if frame.meta_ai && crate::latex::has_math(body_text) {
                crate::latex::body_layout(
                    ui,
                    msg.id,
                    body_text,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_w,
                    Some(crate::theme::TEXT_BODY * BODY_LEADING),
                    &layout.mention_spans,
                )
            } else {
                None
            };
            if let Some(math) = &math_layout {
                math.paint(painter, Pos2::new(x, y));
            } else {
                let g = crate::markdown::galley_leading_for_mentions(
                    ui,
                    msg.id,
                    body_text,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_w,
                    Some(crate::theme::TEXT_BODY * BODY_LEADING),
                    &layout.mention_spans,
                );
                // Cross-message selection: the
                // highlight paints under the text, and the
                // galley registers for the stream's hit tests.
                let highlights = crate::conversation::selection::highlights_for(ui, msg.id);
                if !highlights.is_empty() {
                    crate::conversation::selection::paint_highlight(
                        painter,
                        &g,
                        Pos2::new(x, y),
                        &highlights,
                        rgb(t.accent).gamma_multiply(0.35),
                    );
                }
                crate::conversation::selection::register(ui, msg.id, &g, Pos2::new(x, y), body_text);
                painter.galley(Pos2::new(x, y), g, text_color);
            }
        }
        MessageKind::Image { caption: _, view_once: true }
            if media.view_once_unavailable && !media.view_once_opened =>
        {
            // Sealed on this device: the special-message
            // row (icon and standard sentence), no
            // thumbnail block, no open action.
            paint_view_once_special_row(
                ui,
                painter,
                x,
                y,
                inner_w,
                t,
                &crate::i18n::t("view_once.photo"),
            );
        }
        MessageKind::Image { caption: _, view_once: true } => {
            // View-once: a blurred thumbnail, an icon and a
            // label until opened; after that only the greyed
            // "Opened" receipt remains. An unavailable row
            // (reached here once it is opened elsewhere)
            // never paints a thumbnail: its bytes never
            // resolved on this device, so the row is the
            // icon and the label only.
            let opened = media.view_once_opened;
            let tex =
                if media.view_once_unavailable { None } else { media.photo_thumb.or(media.photo) };
            paint_view_once_row(
                ui,
                painter,
                x,
                y,
                inner_w,
                t,
                mine,
                tex,
                if opened { "Opened" } else { "Photo" },
                opened,
            );
        }
        MessageKind::Image { caption, view_once: false } => {
            let tile_h = photo_tile_h(media.photo_aspect, inner_w);
            let img_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, tile_h));
            // The tile paints the photo itself when its bytes
            // are here (or the demo fixture, where that is the
            // disclosed content). Until then it paints the
            // wire thumbnail the sender's client embedded:
            // the same photo at preview fidelity, never a
            // substitute image. With neither, it paints a
            // neutral placeholder that is plainly not a photo.
            let tex = match media.photo_tile {
                crate::media::PhotoTile::Real => media.own_photo,
                crate::media::PhotoTile::Demo => media.own_photo.or(media.photo),
                _ => None,
            }
            .or(media.photo_thumb);
            if let Some(tex) = tex {
                painter.image(
                    tex,
                    img_rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                painter.rect_filled(
                    img_rect,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    rgb(t.bg_panel_alt),
                );
                let center = img_rect.center();
                if media.photo_tile == crate::media::PhotoTile::Loading {
                    // A fetch in flight must read as waiting,
                    // never as the idle placeholder: the shared
                    // spinner sits in the tile instead of the
                    // glyph the idle tile wears.
                    let spinner_rect = Rect::from_center_size(center, Vec2::splat(20.0));
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spinner_rect)
                            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                    );
                    crate::widgets::spinner(&mut slot, 20.0);
                } else {
                    crate::icons::draw(
                        painter,
                        crate::icons::Icon::Image,
                        Pos2::new(center.x, center.y - 8.0),
                        crate::icons::SIZE_LARGE,
                        rgb(t.text_faint),
                        rgb(t.bg_panel_alt),
                    );
                }
                if media.photo_tile == crate::media::PhotoTile::Failed {
                    let g = layout_text(
                        ui,
                        &crate::i18n::t("photo.unavailable"),
                        FontId::proportional(10.0),
                        rgb(t.text_faint),
                        inner_w - 16.0,
                    );
                    painter.galley(
                        Pos2::new(center.x - g.size().x / 2.0, center.y + 10.0),
                        g,
                        rgb(t.text_faint),
                    );
                }
            }
            if !caption.is_empty() {
                let caption_display = core::bidi::display(caption);
                let g = crate::markdown::galley_leading_for(
                    ui,
                    msg.id,
                    &caption_display,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_w,
                    None,
                );
                paint_caption_galley(
                    ui,
                    painter,
                    msg.id,
                    &g,
                    Pos2::new(x, y + tile_h + 4.0),
                    &caption_display,
                    text_color,
                    &t,
                );
            }
        }
        MessageKind::Sticker if media.view_once && media.view_once_opened => {
            paint_opened_receipt(ui, painter, x, y, inner_w, t);
        }
        MessageKind::Sticker => {
            // A sticker paints at sticker size (its longest
            // side capped, its own aspect kept), never as a
            // photo card: no frame, no caption, no label.
            let (w, h) = sticker_dims(media.photo_aspect);
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
            if media.sticker_tile == crate::media::PhotoTile::Real {
                if let Some(tex) = media.own_photo {
                    painter.image(
                        tex,
                        rect,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            } else if media.sticker_tile == crate::media::PhotoTile::Loading {
                let spinner_rect = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
                let mut slot = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(spinner_rect)
                        .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                crate::widgets::spinner(&mut slot, 20.0);
            } else {
                painter.rect_filled(
                    rect,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    rgb(t.bg_panel_alt),
                );
                // A failed fetch paints the Info glyph, not
                // the generic image glyph: it is a state,
                // not a picture, and clicking the tile
                // retries (the voice note's failure glyph
                // swap is the same signal).
                let glyph = if media.sticker_tile == crate::media::PhotoTile::Failed {
                    crate::icons::Icon::Info
                } else {
                    crate::icons::Icon::Image
                };
                crate::icons::draw(
                    painter,
                    glyph,
                    rect.center(),
                    crate::icons::SIZE_LARGE,
                    rgb(t.text_faint),
                    rgb(t.bg_panel_alt),
                );
            }
        }
        MessageKind::Video { caption, view_once, secs } => {
            if *view_once && media.view_once_unavailable && !media.view_once_opened {
                // Sealed on this device: the special-message
                // row, no thumbnail block, no open action.
                paint_view_once_special_row(
                    ui,
                    painter,
                    x,
                    y,
                    inner_w,
                    t,
                    &crate::i18n::t("view_once.video"),
                );
            } else if *view_once {
                let opened = media.view_once_opened;
                // As with photos: an unavailable row paints
                // no thumbnail, opened or not.
                let tex = if media.view_once_unavailable { None } else { media.video_thumb };
                paint_view_once_row(
                    ui,
                    painter,
                    x,
                    y,
                    inner_w,
                    t,
                    mine,
                    tex,
                    if opened { "Opened" } else { "Video" },
                    opened,
                );
            } else {
                let tile_h = photo_tile_h(media.video_aspect, inner_w);
                let img_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, tile_h));
                painter.rect_filled(
                    img_rect,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    rgb(t.bg_panel_alt),
                );
                // The video's own thumbnail paints when its
                // bytes are here: a real frame of the video,
                // never a generated picture. Without one the
                // neutral panel above is the presentation.
                if media.video_tile == crate::media::VideoTile::Thumb {
                    if let Some(tex) = media.video_thumb {
                        painter.image(
                            tex,
                            img_rect,
                            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
                // Play glyph + duration chip, WhatsApp-style.
                let c = img_rect.center();
                painter.circle_filled(c, 22.0, rgb(t.accent));
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::Play,
                    c,
                    crate::icons::SIZE_CONTROL,
                    rgb(t.bg_panel),
                    rgb(t.accent),
                );
                let dur = format!("{}:{:02}", secs / 60, secs % 60);
                let g = layout_text(ui, &dur, FontId::proportional(10.0), text_color, 60.0);
                painter.galley(Pos2::new(x + 8.0, y + tile_h - 24.0), g, rgb(t.text_secondary));
                if media.video_gif {
                    // The badge rides the tile's top-left
                    // (the duration owns the bottom-left): a
                    // short strip rect at the top makes the
                    // shared badge painter land there.
                    let strip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, 26.0));
                    paint_tile_badge(ui, painter, strip, "GIF", t);
                }
                if !caption.is_empty() {
                    let caption_display = core::bidi::display(caption);
                    let g = crate::markdown::galley_leading_for(
                        ui,
                        msg.id,
                        &caption_display,
                        crate::theme::TEXT_BODY,
                        text_color,
                        rgb(t.bg_panel_alt),
                        mention_color,
                        inner_w,
                        None,
                    );
                    paint_caption_galley(
                        ui,
                        painter,
                        msg.id,
                        &g,
                        Pos2::new(x, y + tile_h + 4.0),
                        &caption_display,
                        text_color,
                        &t,
                    );
                }
            }
        }
        MessageKind::Voice { .. } if media.view_once && media.view_once_opened => {
            paint_opened_receipt(ui, painter, x, y, inner_w, t);
        }
        MessageKind::Voice { .. }
            if media.view_once && media.view_once_unavailable && !media.view_once_opened =>
        {
            paint_view_once_special_row(
                ui,
                painter,
                x,
                y,
                inner_w,
                t,
                &crate::i18n::t("view_once.voice"),
            );
        }
        MessageKind::Voice { secs, waveform } => {
            // WhatsApp layout: a round play button on the left,
            // the bar waveform beside it with the played portion
            // in the accent and the rest faint, the duration
            // under the waveform, and a speed pill at the right
            // while a playback session is active.
            let snap = media.voice;
            let (progress, playing) = snap.map_or((0.0, false), |s| (s.progress, s.playing));
            let disc = Pos2::new(x + 20.0, y + 24.0);
            // A note whose bytes were requested but produced
            // no session (still fetching, or failed) wears a
            // muted disc instead of the accent one: it is not
            // playable right now, and the button must not
            // promise otherwise. Clicking it retries.
            let unavailable = if snap.is_none() { media.voice_fetch } else { None };
            match unavailable {
                Some(state) => {
                    let fill = inner_card_fill(t, mine);
                    painter.circle_filled(disc, 19.0, fill);
                    if state == crate::state::VoiceFetchState::Loading {
                        // The muted disc alone reads as
                        // disabled, not as working: the shared
                        // spinner rides on the disc while the
                        // bytes are in flight, so the wait
                        // reads as a wait.
                        let disc_rect = Rect::from_center_size(disc, Vec2::splat(38.0));
                        let mut slot = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(disc_rect)
                                .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                        );
                        crate::widgets::spinner(&mut slot, 17.0);
                    } else {
                        // Failed is the only other fetch state:
                        // the glyph swap to Info is its signal,
                        // and clicking the disc retries.
                        crate::icons::draw(
                            painter,
                            crate::icons::Icon::Info,
                            disc,
                            crate::icons::SIZE_CONTROL,
                            rgb(t.text_faint),
                            fill,
                        );
                    }
                }
                None => {
                    // The play disc is a neutral inner-card
                    // disc and the glyph carries the accent:
                    // the disc is a control on the bubble, not
                    // a second accent surface competing with
                    // the played waveform.
                    let fill = inner_card_fill(t, mine);
                    painter.circle_filled(disc, 19.0, fill);
                    crate::icons::draw(
                        painter,
                        if playing { crate::icons::Icon::Pause } else { crate::icons::Icon::Play },
                        disc,
                        crate::icons::SIZE_CONTROL,
                        rgb(t.accent),
                        fill,
                    );
                }
            }
            let wave = voice_wave_rect(x, y, inner_w, snap.is_some(), !mine && snap.is_none());
            let bar_x0 = wave.left();
            let bar_x1 = wave.right();
            let bar_cy = wave.center().y;
            let n = waveform.len().max(1);
            let pitch = ((bar_x1 - bar_x0) / n as f32).max(1.0);
            // Block bars: every bar is a 4 px block with a
            // near-square corner, whatever the pitch. Where
            // the pitch is tighter than the block, adjacent
            // blocks merge into one run, which is the block
            // look the waveform was picked for.
            let bar_w = 4.0;
            for (i, h) in waveform.iter().enumerate() {
                let bx = bar_x0 + (i as f32 + 0.5) * pitch;
                let bh = (h * 22.0).max(3.0);
                let played = (i as f32 + 0.5) / n as f32 <= progress;
                let color = if played { rgb(t.accent) } else { rgb(t.text_faint) };
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(bx - bar_w / 2.0, bar_cy - bh / 2.0),
                        Vec2::new(bar_w, bh),
                    ),
                    CornerRadius::same(1),
                    color,
                );
            }
            // The waveform is the scrubber: clicks on it are
            // dispatched by position with the bubble's click
            // handling above, and this strip adds drag-to-seek
            // plus a hover playhead line. It senses only the
            // strip, so drags starting anywhere else on the
            // bubble still scroll the stream.
            let wave_resp = ui
                .interact(
                    wave,
                    egui::Id::unique(("whatsheaven_voice_wave", msg.id)),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if wave_resp.hovered() || wave_resp.dragged() {
                if let Some(p) = wave_resp.interact_pointer_pos() {
                    let lx = p.x.clamp(wave.left(), wave.right());
                    painter.line_segment(
                        [Pos2::new(lx, wave.top() + 1.0), Pos2::new(lx, wave.bottom() - 1.0)],
                        Stroke::new(1.0_f32, rgb(t.text_primary)),
                    );
                }
            }
            if wave_resp.clicked() || wave_resp.dragged() {
                if let Some(p) = wave_resp.interact_pointer_pos() {
                    action = Some(BubbleAction::SeekVoice(msg.id, voice_seek_fraction(wave, p.x)));
                }
            }
            // Elapsed time while a session is active (the
            // engine's own consumed position), the total
            // duration otherwise; both as m:ss. Received notes
            // wear a small download chip in the top-right corner
            // while no playback session occupies it (the speed
            // pill parks there when one is).
            let shown_secs = match snap {
                Some(s) => s.elapsed_secs.round() as u32,
                None => *secs,
            };
            let dur = format!("{}:{:02}", shown_secs / 60, shown_secs % 60);
            let g = layout_text(ui, &dur, small_font.clone(), secondary, 48.0);
            painter.galley(Pos2::new(bar_x0, y + 33.0), g, secondary);
            if !mine && snap.is_none() {
                let dl = voice_dl_rect(x, y, inner_w);
                let resp = ui
                    .interact(dl, egui::Id::unique(("voice_dl", msg.id)), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                // The disc fill derives from the bubble fill
                // (the inner-card step), not the panel alt:
                // on an incoming bubble the panel alt is the
                // bubble's own color, which made the disc
                // invisible and the glyph read as clipped
                // against the bubble's right edge.
                let dl_base = core::theme::pressed_step(t.bubble_in);
                // The disc's hover and pressed steps crossfade
                // through the shared factors like every other
                // control, instead of snapping between fills.
                let hov = crate::anim::hover_factor(ui, ("voice_dl", msg.id), resp.hovered());
                let press = crate::anim::press_factor(
                    ui,
                    ("voice_dl", msg.id),
                    resp.is_pointer_button_down_on(),
                );
                let fill = rgb(core::theme::mix(
                    core::theme::mix(dl_base, core::theme::hover_step(dl_base), hov),
                    core::theme::pressed_step(dl_base),
                    press,
                ));
                painter.circle_filled(dl.center(), VOICE_DL / 2.0, fill);
                if media.downloading {
                    // The download is in flight: the chip
                    // spins (the shared spinner at the voice
                    // disc size) instead of offering the same
                    // download again.
                    let slot_rect = Rect::from_center_size(dl.center(), Vec2::splat(VOICE_DL));
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(slot_rect)
                            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                    );
                    crate::widgets::spinner(&mut slot, 17.0);
                } else {
                    crate::icons::draw(
                        painter,
                        crate::icons::Icon::Download,
                        dl.center(),
                        crate::icons::SIZE_ROW,
                        rgb(t.accent),
                        fill,
                    );
                }
            }
            if let Some(s) = snap {
                let prect = voice_pill_rect(x, y, inner_w);
                painter.rect_filled(
                    prect,
                    CornerRadius::same((prect.height() / 2.0).round() as u8),
                    inner_card_fill(t, mine),
                );
                let label = speed_label(s.speed);
                let g =
                    layout_text(ui, label, FontId::proportional(12.0), text_color, VOICE_PILL_W);
                painter.galley(
                    Pos2::new(
                        prect.center().x - g.size().x / 2.0,
                        prect.center().y - g.size().y / 2.0,
                    ),
                    g,
                    text_color,
                );
            }
        }
        _ => {}
    }
    action
}
