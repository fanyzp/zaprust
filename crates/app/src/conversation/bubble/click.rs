//! The click dispatch of message_bubble: which
//! BubbleAction a primary click on the bubble asks for,
//! split out of the entry at step 8b. The match arms are
//! verbatim; the shared locals arrive through the frame
//! and the parameter list.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn click_action(
    ui: &mut egui::Ui,
    frame: &BubbleFrame,
    media: &MediaCtx,
    response: &egui::Response,
    body_galley: &std::sync::Arc<egui::Galley>,
    rect: Rect,
    inner_w: f32,
) -> Option<BubbleAction> {
    let msg = frame.msg;
    let mine = frame.mine;
    let text_color = frame.text_color;
    let pad_x = frame.pad_x;
    let pad_top = frame.pad_top;
    let sender_h = frame.sender_h;
    let quote_h = frame.quote_h;
    match msg.kind {
        MessageKind::Voice { .. }
            if media.view_once && media.view_once_unavailable && !media.view_once_opened =>
        {
            // The unavailable placeholder is not a
            // player: no playback, seek, or save on
            // the live path.
            None
        }
        MessageKind::Voice { .. } => {
            // A click on the speed pill cycles the rate; a
            // click on the waveform seeks; a click on the
            // download chip (received notes, no active
            // session) saves the audio; a click anywhere
            // else toggles playback.
            let vx = rect.left() + pad_x;
            let vy = rect.top() + pad_top + sender_h + quote_h;
            let pos = response.interact_pointer_pos();
            let on_pill = media.voice.is_some()
                && pos.is_some_and(|p| voice_pill_rect(vx, vy, inner_w).contains(p));
            let on_dl = !mine
                && media.voice.is_none()
                && pos.is_some_and(|p| voice_dl_rect(vx, vy, inner_w).contains(p));
            let wave = voice_wave_rect(
                vx,
                vy,
                inner_w,
                media.voice.is_some(),
                !mine && media.voice.is_none(),
            );
            if on_pill {
                Some(BubbleAction::CycleVoiceSpeed(msg.id))
            } else if on_dl {
                Some(BubbleAction::Download(msg.id))
            } else if let Some(p) = pos.filter(|p| wave.contains(*p)) {
                Some(BubbleAction::SeekVoice(msg.id, voice_seek_fraction(wave, p.x)))
            } else {
                Some(BubbleAction::ToggleVoice(msg.id))
            }
        }
        MessageKind::Document { .. } if !mine && !media.view_once => {
            response.interact_pointer_pos().and_then(|pos| {
                let dx = rect.left() + pad_x + DOC_CARD_PAD_X;
                let dy = rect.top()
                    + pad_top
                    + sender_h
                    + quote_h
                    + if media.document_thumb.is_some() {
                        DOC_THUMB_H + DOC_CARD_PAD_Y
                    } else {
                        DOC_CARD_PAD_Y
                    };
                doc_dl_rect(dx, dy, inner_w - 2.0 * DOC_CARD_PAD_X)
                    .contains(pos)
                    .then_some(BubbleAction::Download(msg.id))
            })
        }
        MessageKind::Audio { .. } if !mine && !media.view_once => {
            response.interact_pointer_pos().and_then(|pos| {
                let dx = rect.left() + pad_x + DOC_CARD_PAD_X;
                let dy = rect.top() + pad_top + sender_h + quote_h + DOC_CARD_PAD_Y;
                doc_dl_rect(dx, dy, inner_w - 2.0 * DOC_CARD_PAD_X)
                    .contains(pos)
                    .then_some(BubbleAction::Download(msg.id))
            })
        }
        MessageKind::Sticker if media.sticker_tile == crate::media::PhotoTile::Failed => {
            Some(BubbleAction::RetrySticker(msg.id))
        }
        MessageKind::Location { latitude, longitude, .. } => {
            Some(BubbleAction::OpenLocation(latitude, longitude))
        }
        MessageKind::Image { view_once: true, .. } | MessageKind::Video { view_once: true, .. }
            if !media.view_once_opened && !media.view_once_unavailable =>
        {
            Some(BubbleAction::OpenViewOnce(msg.id))
        }
        MessageKind::Image { view_once: false, .. } => Some(BubbleAction::OpenPhoto(msg.id)),
        MessageKind::Video { view_once: false, .. } => Some(BubbleAction::OpenPhoto(msg.id)),
        MessageKind::Order { .. } => Some(BubbleAction::OpenOrder(msg.id)),
        MessageKind::Poll { ref options, .. } => {
            // Rows start below the question galley;
            // each row is as tall as its label's
            // wrap (the measure and paint passes'
            // shared heights), so a tap lands on
            // the option it visually hit.
            response.interact_pointer_pos().and_then(|pos| {
                let mut row_top =
                    rect.top() + pad_top + sender_h + quote_h + body_galley.size().y + 8.0;
                let mut hit = None;
                if pos.y >= row_top {
                    for (idx, (label, _)) in options.iter().enumerate() {
                        let lh = layout_text(
                            ui,
                            label,
                            FontId::proportional(INNER_BODY_SIZE),
                            text_color,
                            inner_w - 60.0,
                        )
                        .size()
                        .y;
                        let rh = poll_option_row_h(lh);
                        if pos.y < row_top + rh {
                            hit = Some(BubbleAction::Vote(msg.id, idx));
                            break;
                        }
                        row_top += rh;
                    }
                }
                hit
            })
        }
        MessageKind::Unsupported { .. } => {
            // Nothing in an unsupported bubble is
            // actionable: its payload is precisely
            // the content no handler exists for.
            None
        }
        MessageKind::Buttons { ref buttons, .. } if !mine => {
            // A tap on a choice chip answers the
            // message; the chip geometry is
            // the shared interactive layout above.
            response.interact_pointer_pos().and_then(|pos| {
                if pos.x < rect.left() + pad_x || pos.x > rect.right() - pad_x {
                    return None;
                }
                let top = rect.top() + pad_top + sender_h + quote_h + body_galley.size().y + 6.0;
                if pos.y < top {
                    return None;
                }
                let idx = ((pos.y - top) / (INTERACTIVE_CHIP_H + INTERACTIVE_GAP)) as usize;
                let within = pos.y - top - idx as f32 * (INTERACTIVE_CHIP_H + INTERACTIVE_GAP);
                if idx < buttons.len() && within <= INTERACTIVE_CHIP_H {
                    let button = &buttons[idx];
                    // A button carrying an action
                    // payload does that action; a
                    // plain button is a quick reply,
                    // answered by its wire id.
                    Some(match &button.action {
                        Some(core::model::ButtonAction::Url(url)) => {
                            BubbleAction::OpenExternal(url.clone())
                        }
                        Some(core::model::ButtonAction::Call(number)) => {
                            BubbleAction::OpenExternal(format!("tel:{number}"))
                        }
                        Some(core::model::ButtonAction::CopyCode(code)) => {
                            BubbleAction::CopyText(code.clone())
                        }
                        None => BubbleAction::InteractiveChoice(
                            msg.id,
                            false,
                            button.id.clone(),
                            button.text.clone(),
                        ),
                    })
                } else {
                    None
                }
            })
        }
        MessageKind::ListMsg { ref description, ref button_label, ref sections, .. } if !mine => {
            // A tap on a row answers with that row:
            // walk the same stacked
            // geometry the paint pass lays out. The
            // walk computes a hit instead of
            // returning early: a return inside this
            // closure exits the whole bubble draw,
            // which skipped the paint pass for the
            // click's frame.
            response.interact_pointer_pos().and_then(|pos| {
                let mut hit = None;
                if pos.x >= rect.left() + pad_x && pos.x <= rect.right() - pad_x {
                    let desc_h = if description.is_empty() {
                        0.0
                    } else {
                        layout_text(
                            ui,
                            description,
                            FontId::proportional(12.0),
                            text_color,
                            inner_w,
                        )
                        .size()
                        .y + 4.0
                    };
                    let mut y = rect.top()
                        + pad_top
                        + sender_h
                        + quote_h
                        + body_galley.size().y
                        + desc_h
                        + 6.0;
                    // The button label line heads
                    // the rows; it is not itself a
                    // choice.
                    if !button_label.is_empty() {
                        let g = layout_text(
                            ui,
                            button_label,
                            FontId::proportional(12.0),
                            text_color,
                            inner_w,
                        );
                        y += interactive_line_h(g.size().y);
                    }
                    for section in sections {
                        if !section.title.is_empty() {
                            let g = layout_text(
                                ui,
                                &section.title,
                                FontId::proportional(12.0),
                                text_color,
                                inner_w,
                            );
                            y += interactive_line_h(g.size().y);
                        }
                        for row in &section.rows {
                            let title_h = layout_text(
                                ui,
                                &row.title,
                                FontId::proportional(15.0),
                                text_color,
                                inner_w - 16.0,
                            )
                            .size()
                            .y;
                            let desc_h = if row.description.is_empty() {
                                0.0
                            } else {
                                layout_text(
                                    ui,
                                    &row.description,
                                    FontId::proportional(12.0),
                                    text_color,
                                    inner_w - 16.0,
                                )
                                .size()
                                .y
                            };
                            let h = list_row_h_for(title_h, desc_h);
                            if pos.y >= y && pos.y < y + h {
                                hit = Some(BubbleAction::InteractiveChoice(
                                    msg.id,
                                    true,
                                    row.id.clone(),
                                    row.title.clone(),
                                ));
                                break;
                            }
                            y += h;
                        }
                        if hit.is_some() {
                            break;
                        }
                    }
                }
                hit
            })
        }
        MessageKind::Event {
            ref description,
            ref location,
            ref join_link,
            scheduled_call,
            canceled,
            extra_guests,
            my_rsvp,
            ..
        } => {
            // The card's zones, in paint order (the
            // shared layout formula): the join link
            // row opens the link, the three RSVP
            // buttons answer, and the guest stepper
            // adjusts my extra guests.
            response.interact_pointer_pos().and_then(|pos| {
                let content_top = rect.top() + pad_top + sender_h + quote_h;
                let content_x = rect.left() + pad_x;
                let desc_h = event_desc_h(ui, description, inner_w, text_color);
                let show_guests = event_show_guests(extra_guests, my_rsvp, canceled);
                let when = frame.derived.event_when.as_deref().unwrap_or("");
                let when_h = event_row_h(ui, when, inner_w - 20.0, text_color);
                let mut y = content_top + body_galley.size().y + 6.0 + when_h;
                if !location.is_empty() {
                    y += 2.0 + event_row_h(ui, location, inner_w - 20.0, text_color);
                }
                if desc_h > 0.0 {
                    y += 6.0 + desc_h;
                }
                if !join_link.is_empty() {
                    let label = if scheduled_call {
                        crate::i18n::t("event.join_call")
                    } else {
                        join_link.clone()
                    };
                    let link_h = event_row_h(ui, &label, inner_w - 20.0, text_color);
                    let link_top = y + 2.0;
                    if pos.y >= link_top && pos.y < link_top + link_h && pos.x >= content_x {
                        return Some(BubbleAction::OpenJoinLink(join_link.clone()));
                    }
                    y += 2.0 + link_h;
                }
                if canceled {
                    return None;
                }
                let btn_top = y + 8.0 + EVENT_LINE_H + 8.0;
                if pos.y >= btn_top && pos.y < btn_top + EVENT_RSVP_H {
                    let bw = (inner_w - 12.0) / 3.0;
                    let rel = pos.x - content_x;
                    if rel >= 0.0 {
                        let idx = (rel / (bw + 6.0)) as i32;
                        let within = rel - idx as f32 * (bw + 6.0);
                        if (0..3).contains(&idx) && within <= bw {
                            return Some(BubbleAction::Rsvp(
                                msg.id,
                                [
                                    core::model::EventRsvp::Going,
                                    core::model::EventRsvp::Maybe,
                                    core::model::EventRsvp::NotGoing,
                                ][idx as usize],
                            ));
                        }
                    }
                    return None;
                }
                if show_guests {
                    let g_top = btn_top + EVENT_RSVP_H + 6.0;
                    if pos.y >= g_top && pos.y < g_top + EVENT_GUESTS_H {
                        if pos.x >= content_x && pos.x < content_x + 26.0 {
                            return Some(BubbleAction::EventGuests(msg.id, -1));
                        }
                        if pos.x >= content_x + inner_w - 26.0 && pos.x < content_x + inner_w {
                            return Some(BubbleAction::EventGuests(msg.id, 1));
                        }
                    }
                }
                None
            })
        }
        MessageKind::Text | MessageKind::System => {
            // The link embed card rides above the body text;
            // a click on the card opens its URL, the action
            // the card's button-like paint promises. Clicks
            // on the text itself stay with the text
            // (selection), and the target still passes the
            // shared scheme allowlist when the action lands.
            let embed = frame.embed.as_ref()?;
            let preview = msg.link_preview.as_ref()?;
            let pos = response.interact_pointer_pos()?;
            let card = Rect::from_min_size(
                Pos2::new(rect.left() + pad_x, rect.top() + pad_top + sender_h + quote_h),
                Vec2::new(inner_w, embed.card_h),
            );
            card.contains(pos).then(|| BubbleAction::OpenExternal(preview.url.clone()))
        }
        _ => None,
    }
}

/// Opens a sender-controlled external target (an event's
/// join link, a template button's link or call target) in
/// the system opener, on the user's own click only, when
/// its scheme is allowed: only the web schemes and `tel:`
/// (the template call button's own construction). A target
/// with no scheme, or any other scheme, is refused here
/// rather than handed to whatever local handler claims it.
pub(crate) fn open_external_target(target: &str) {
    let Some((scheme, _)) = target.split_once(':') else {
        return;
    };
    if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "tel") {
        let _ = open::that(target);
    }
}
