//! The measure pass of message_bubble: per-kind width and
//! height, split out of the entry at step 8b. The match arms
//! are verbatim; the shared locals arrive through the frame.

use super::*;

/// What the measure pass settles: the body galley, the
/// content width and kind height it drove, and the media
/// caption whose height the entry settles at the final
/// inner width.
pub(super) struct MeasureOut {
    pub(super) body_galley: std::sync::Arc<egui::Galley>,
    pub(super) content_w: f32,
    pub(super) kind_h: f32,
    pub(super) media_caption: Option<(String, bool)>,
    /// The last body row's width when the body was measured
    /// by the math layout (which produces rows, not a galley):
    /// the entry's inline-meta decision reads it in place of
    /// the body galley's last row.
    pub(super) body_last_line_w: Option<f32>,
}

pub(super) fn measure_kind(
    ui: &mut egui::Ui,
    frame: &BubbleFrame,
    media: &MediaCtx,
    content_w: f32,
) -> MeasureOut {
    let msg = frame.msg;
    let t = frame.t;
    let mine = frame.mine;
    let inner_max = frame.inner_max;
    let body_font = frame.body_font.clone();
    let text_color = frame.text_color;
    let secondary = frame.secondary;
    let mention_color = frame.mention_color;
    let body_text = frame.body_text;
    let embed = &frame.embed;
    let layout = frame.layout;
    let mut content_w = content_w;
    let body_galley;
    let kind_h;
    // Photo and video tiles paint at the bubble's final inner
    // width, which is only known after the width pass below:
    // those arms record their caption here and their height is
    // settled once `inner_w` exists (see the fix-up after the
    // match). The bool is `is_video` (the tile's aspect source).
    let mut media_caption: Option<(String, bool)> = None;
    let mut body_last_line_w: Option<f32> = None;
    match &msg.kind {
        MessageKind::Unavailable => {
            // The undecryptable placeholder: the standard
            // sentence, derived from the kind (the body is
            // empty by construction), in the oblique face and
            // the secondary color, never the sender's text
            // styling. It registers no selection and offers
            // no content action.
            body_galley = layout_text(
                ui,
                &crate::i18n::t("message.undecryptable"),
                FontId::new(crate::theme::TEXT_BODY, egui::FontFamily::Name("oblique".into())),
                secondary,
                inner_max,
            );
            content_w = content_w.max(body_galley.size().x);
            kind_h = body_galley.size().y;
        }
        MessageKind::Text | MessageKind::System | MessageKind::Notice(_) => {
            // A Meta AI body carrying formulas measures through
            // the math layout (typeset images flowed with the
            // text); the galley local stays an empty placeholder
            // for the passes that only read it on the plain path.
            let math_layout = if frame.meta_ai && crate::latex::has_math(body_text) {
                crate::latex::body_layout(
                    ui,
                    msg.id,
                    body_text,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_max,
                    Some(crate::theme::TEXT_BODY * BODY_LEADING),
                    &layout.mention_spans,
                )
            } else {
                None
            };
            if let Some(math) = &math_layout {
                body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
                content_w = content_w.max(math.size.x);
                if let Some(e) = &embed {
                    content_w = content_w.max(e.natural_w);
                }
                kind_h = math.size.y + embed.as_ref().map_or(0.0, |e| e.card_h + 6.0);
                body_last_line_w = Some(math.last_line_w);
            } else {
                let est = crate::markdown::measure_for_mentions(
                    ui,
                    msg.id,
                    body_text,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    &layout.mention_spans,
                );
                body_galley = crate::markdown::galley_leading_for_mentions(
                    ui,
                    msg.id,
                    body_text,
                    crate::theme::TEXT_BODY,
                    text_color,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_max,
                    Some(crate::theme::TEXT_BODY * BODY_LEADING),
                    &layout.mention_spans,
                );
                content_w = content_w.max(body_galley.size().x.min(est.max(body_galley.size().x)));
                if let Some(e) = &embed {
                    content_w = content_w.max(e.natural_w);
                }
                kind_h = body_galley.size().y + embed.as_ref().map_or(0.0, |e| e.card_h + 6.0);
            }
        }
        MessageKind::Image { caption: _, view_once: true }
            if media.view_once_unavailable && !media.view_once_opened =>
        {
            // Sealed on this device: the special-message row,
            // not a media card (see paint_view_once_special_row).
            let sentence = crate::i18n::t("view_once.photo");
            let (w, h) = view_once_special_size(ui, &sentence, inner_max);
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(w);
            kind_h = h;
        }
        MessageKind::Image { caption: _, view_once: true } => {
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(222.0);
            kind_h = VIEW_ONCE_THUMB;
        }
        MessageKind::Image { caption, view_once: false } => {
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            let tile_w = 300.0_f32.min(inner_max);
            content_w = content_w.max(tile_w);
            media_caption = Some((core::bidi::display(caption), false));
            kind_h = 0.0;
        }
        MessageKind::Sticker if media.view_once && media.view_once_opened => {
            // A spent view-once sticker collapses to its
            // receipt, like a spent view-once photo.
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(170.0);
            kind_h = 34.0;
        }
        MessageKind::Sticker => {
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            let (w, h) = sticker_dims(media.photo_aspect);
            content_w = content_w.max(w);
            kind_h = h;
        }
        MessageKind::Video { caption, view_once, .. } => {
            if *view_once && media.view_once_unavailable && !media.view_once_opened {
                // Sealed on this device: the special-message
                // row, not a media card.
                let sentence = crate::i18n::t("view_once.video");
                let (w, h) = view_once_special_size(ui, &sentence, inner_max);
                body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
                content_w = content_w.max(w);
                kind_h = h;
            } else if *view_once {
                body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
                content_w = content_w.max(222.0);
                kind_h = VIEW_ONCE_THUMB;
            } else {
                body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
                let tile_w = 300.0_f32.min(inner_max);
                content_w = content_w.max(tile_w);
                // The tile's height follows the frame's own
                // aspect (from its poster), exactly like a
                // photo's: a fixed height stretched any frame
                // that was not the card's shape into a smear.
                // Both are settled at the final inner width
                // below, the width the paint pass draws at.
                media_caption = Some((core::bidi::display(caption), true));
                kind_h = 0.0;
            }
        }
        MessageKind::Voice { .. } if media.view_once && media.view_once_opened => {
            // A spent view-once voice note collapses to its
            // receipt, like a spent view-once photo.
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(170.0);
            kind_h = 34.0;
        }
        MessageKind::Voice { .. }
            if media.view_once && media.view_once_unavailable && !media.view_once_opened =>
        {
            // A view-once voice note on the live path is the
            // sealed special-message row, not a player:
            // view-once content stays on the phone.
            let sentence = crate::i18n::t("view_once.voice");
            let (w, h) = view_once_special_size(ui, &sentence, inner_max);
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(w);
            kind_h = h;
        }
        MessageKind::Voice { .. } => {
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            content_w = content_w.max(264.0_f32.min(inner_max));
            kind_h = VOICE_H;
        }
        MessageKind::Document { name, .. } => {
            // The reference wireframe's document card: an icon disc,
            // the file name over the human size, a download button
            // on received files, the caption below. The document's
            // own preview image rides as a banner above the row
            // when the payload embedded one. The text below the
            // card is the sender's caption; an uncaptioned
            // document's body repeats its name (search names the
            // file) and is not painted twice.
            let col_w =
                (inner_max - 2.0 * DOC_CARD_PAD_X - DOC_DISC - DOC_GAP - doc_dl_w(mine)).max(80.0);
            let name_g = layout_text(ui, name, crate::theme::semibold(15.0), text_color, col_w);
            let size_g = layout_text(
                ui,
                frame.derived.doc_sub.as_deref().unwrap_or(""),
                FontId::proportional(12.0),
                secondary,
                col_w,
            );
            let caption_below = if msg.body == *name { "" } else { msg.body.as_str() };
            body_galley = layout_text(
                ui,
                &core::bidi::display(caption_below),
                body_font.clone(),
                text_color,
                inner_max,
            );
            let row_w = DOC_DISC + DOC_GAP + name_g.size().x.max(size_g.size().x) + doc_dl_w(mine);
            content_w = content_w
                .max(
                    (row_w + 2.0 * DOC_CARD_PAD_X).max(220.0 + 2.0 * DOC_CARD_PAD_X).min(inner_max),
                )
                .max(body_galley.size().x);
            let has_thumb = media.document_thumb.is_some();
            kind_h = doc_card_h(has_thumb)
                + (DOC_ROW_H.max(name_g.size().y + size_g.size().y + 4.0) - DOC_ROW_H)
                + if caption_below.is_empty() { 0.0 } else { body_galley.size().y + 4.0 };
        }
        MessageKind::Audio { name, .. } => {
            // An audio file's card: the document card's grammar
            // with a speaker disc, the format name over duration
            // and size. It is a file, not a voice note: no
            // waveform, no playback pill.
            let col_w =
                (inner_max - 2.0 * DOC_CARD_PAD_X - DOC_DISC - DOC_GAP - doc_dl_w(mine)).max(80.0);
            let name_g = layout_text(ui, name, crate::theme::semibold(15.0), text_color, col_w);
            let size_g = layout_text(
                ui,
                frame.derived.audio_sub.as_deref().unwrap_or(""),
                FontId::proportional(12.0),
                secondary,
                col_w,
            );
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            let row_w = DOC_DISC + DOC_GAP + name_g.size().x.max(size_g.size().x) + doc_dl_w(mine);
            content_w = content_w.max(
                (row_w + 2.0 * DOC_CARD_PAD_X).max(220.0 + 2.0 * DOC_CARD_PAD_X).min(inner_max),
            );
            kind_h = doc_card_h(false)
                + (DOC_ROW_H.max(name_g.size().y + size_g.size().y + 4.0) - DOC_ROW_H);
        }
        MessageKind::Poll { question, options, .. } => {
            body_galley = layout_text(
                ui,
                &core::bidi::display(question),
                body_font.clone(),
                text_color,
                inner_max,
            );
            let mut w = body_galley.size().x;
            let mut rows_h = 0.0;
            for (opt_idx, (label, _votes)) in options.iter().enumerate() {
                let votes_w = measure_text(
                    ui,
                    frame.derived.poll_vote_texts.get(opt_idx).map_or("", String::as_str),
                    FontId::proportional(12.0),
                );
                let ow =
                    measure_text(ui, label, FontId::proportional(INNER_BODY_SIZE)) + votes_w + 44.0;
                w = w.max(ow);
                // The row's height follows the label's wrap at
                // the width the paint pass will give it: the
                // narrower of the bubble cap and the width this
                // option itself drives the bubble to (its
                // single-line measure plus the votes and the
                // row's fixed elements, less the paint indent).
                // A fixed row height put the vote bar through
                // the second line of any label that wrapped.
                let wrap_w = (ow - 60.0).min(inner_max - 60.0).max(40.0);
                let lg = layout_text(
                    ui,
                    label,
                    FontId::proportional(INNER_BODY_SIZE),
                    text_color,
                    wrap_w,
                );
                rows_h += poll_option_row_h(lg.size().y);
            }
            content_w = content_w.max(w.max(250.0).min(inner_max));
            kind_h = body_galley.size().y + 8.0 + rows_h;
        }
        MessageKind::Event {
            name,
            description,
            location,
            join_link,
            scheduled_call,
            extra_guests,
            canceled,
            my_rsvp,
            ..
        } => {
            body_galley = layout_text(
                ui,
                &core::bidi::display(name),
                body_font.clone(),
                text_color,
                inner_max,
            );
            let desc_h = event_desc_h(ui, description, inner_max, text_color);
            let show_guests = event_show_guests(*extra_guests, *my_rsvp, *canceled);
            // The RSVP row needs room for three buttons; the
            // card never goes narrower than that.
            content_w =
                content_w.max(body_galley.size().x).max(if *canceled { 0.0 } else { 280.0 });
            let when = frame.derived.event_when.as_deref().unwrap_or("");
            // The metadata rows lay out at the final inner
            // width in the paint pass; grow the card to their
            // single-line widths (plus the icon indent and
            // slack, the location card's trick) so the measure
            // pass's wrap is the paint pass's wrap.
            let row_font = FontId::proportional(INNER_BODY_SIZE);
            content_w = content_w.max(measure_text(ui, when, row_font.clone()) + 26.0);
            if !location.is_empty() {
                content_w = content_w.max(measure_text(ui, location, row_font.clone()) + 26.0);
            }
            if !join_link.is_empty() {
                let label = if *scheduled_call {
                    crate::i18n::t("event.join_call")
                } else {
                    join_link.clone()
                };
                content_w = content_w.max(measure_text(ui, &label, row_font) + 26.0);
            }
            let when_h = event_row_h(ui, when, inner_max - 20.0, text_color);
            let location_h = if location.is_empty() {
                0.0
            } else {
                event_row_h(ui, location, inner_max - 20.0, text_color)
            };
            let link_h = if join_link.is_empty() {
                0.0
            } else if *scheduled_call {
                event_row_h(ui, &crate::i18n::t("event.join_call"), inner_max - 20.0, text_color)
            } else {
                event_row_h(ui, join_link, inner_max - 20.0, text_color)
            };
            kind_h = event_card_h(
                body_galley.size().y,
                when_h,
                location_h,
                desc_h,
                link_h,
                *canceled,
                show_guests,
            );
        }
        MessageKind::Location { name, .. } => {
            let title = if name.is_empty() { "Location" } else { name.as_str() };
            // The paint pass lays the title at inner width
            // less the 34 px pin-disc offset, so the measure
            // lays it at that same width and the height
            // follows the wrapped galley: a fixed height put
            // the coordinates row through the title's second
            // line whenever the name wrapped. The payload's
            // own map snapshot rides above the row when it
            // carried one, at a fixed banner height.
            body_galley =
                layout_text(ui, title, body_font.clone(), text_color, (inner_max - 34.0).max(40.0));
            let coords = frame.derived.location_coords.as_deref().unwrap_or("");
            let cw = measure_text(ui, coords, FontId::proportional(12.0));
            content_w = content_w.max((body_galley.size().x + 44.0).max(cw + 44.0));
            kind_h = body_galley.size().y
                + 22.0
                + if media.location_thumb.is_some() { 106.0 } else { 0.0 };
        }
        MessageKind::Contact { name, phone } => {
            // The paint pass lays the name at inner width
            // less the 40 px disc offset, so the measure lays
            // it at that same width and the height follows
            // the wrapped galley: a fixed height put the
            // number row through the name's second line
            // whenever the name wrapped.
            body_galley =
                layout_text(ui, name, body_font.clone(), text_color, (inner_max - 40.0).max(40.0));
            let pw = measure_text(ui, phone, FontId::proportional(12.0));
            content_w = content_w.max((body_galley.size().x + 52.0).max(pw + 52.0));
            kind_h = body_galley.size().y + 22.0;
        }
        MessageKind::Order { .. } => {
            // The order card: a receipt disc, the title, and
            // the summary line (items, total, status). The
            // width follows the summary's measure so a long
            // total never wraps.
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            let summary = frame.derived.order_summary.as_deref().unwrap_or("");
            let sw = measure_text(ui, summary, FontId::proportional(12.0));
            content_w = content_w.max((sw + 52.0).max(190.0));
            kind_h = 42.0;
        }
        MessageKind::Carousel { body, cards } => {
            body_galley = crate::markdown::galley_leading_for(
                ui,
                msg.id,
                &core::bidi::display(body),
                crate::theme::TEXT_BODY,
                text_color,
                rgb(t.bg_panel_alt),
                mention_color,
                inner_max,
                Some(crate::theme::TEXT_BODY * BODY_LEADING),
            );
            let shown = cards.len().min(CAROUSEL_MAX_CARDS);
            let row_w = (shown.min(CAROUSEL_CARDS_PER_ROW) as f32 * 158.0).min(316.0);
            content_w = content_w.max(body_galley.size().x.max(row_w));
            // Cards wrap two per row: the rows stack with an
            // 8 px gap, each row at the uniform card height.
            let rows = shown.div_ceil(CAROUSEL_CARDS_PER_ROW);
            kind_h = body_galley.size().y
                + if cards.is_empty() {
                    0.0
                } else {
                    6.0 + rows as f32 * carousel_card_h(ui, cards, text_color, secondary)
                        + (rows - 1) as f32 * 8.0
                        + 8.0
                };
        }
        MessageKind::Buttons { footer, buttons, .. } => {
            // The body is WhatsApp-formatted text and takes
            // the markdown path, like a plain text body: the
            // plain layout showed the raw markers.
            body_galley = crate::markdown::galley_leading_for_mentions(
                ui,
                msg.id,
                body_text,
                crate::theme::TEXT_BODY,
                text_color,
                rgb(t.bg_panel_alt),
                mention_color,
                inner_max,
                Some(crate::theme::TEXT_BODY * BODY_LEADING),
                &layout.mention_spans,
            );
            // A button row spans the bubble's full width; its
            // label (icon plus text, centred) sets a floor on
            // the content width so a long label never starts
            // life ellipsized.
            let widest = buttons
                .iter()
                .map(|b| measure_text(ui, &b.text, FontId::proportional(15.0)) + 26.0)
                .fold(0.0, f32::max);
            content_w = content_w.max(body_galley.size().x.max((widest + 24.0).min(inner_max)));
            let footer_h = if footer.is_empty() {
                0.0
            } else {
                interactive_line_h(
                    layout_text(ui, footer, FontId::proportional(12.0), secondary, inner_max)
                        .size()
                        .y,
                )
            };
            kind_h = body_galley.size().y + 6.0 + buttons_block_h(buttons.len(), footer_h);
        }
        MessageKind::ListMsg { description, button_label, footer, .. } => {
            // Title and description are WhatsApp-formatted
            // text and take the markdown path, like a plain
            // text body.
            body_galley = crate::markdown::galley_leading_for_mentions(
                ui,
                msg.id,
                body_text,
                crate::theme::TEXT_BODY,
                text_color,
                rgb(t.bg_panel_alt),
                mention_color,
                inner_max,
                Some(crate::theme::TEXT_BODY * BODY_LEADING),
                &layout.mention_spans,
            );
            // The block's elements are laid out at the width
            // the paint pass will give them: this arm's final
            // content width, capped at the bubble cap. The
            // description is measured at that same width: at
            // the wider inner_max it wraps to fewer lines than
            // the paint pass gives it, and the bubble comes up
            // short.
            let opener_w =
                measure_text(ui, &list_opener_label(button_label), FontId::proportional(15.0))
                    + 26.0;
            content_w = content_w.max(body_galley.size().x.max((opener_w + 24.0).min(inner_max)));
            let wrap_w = content_w.min(inner_max);
            let desc_h = if description.is_empty() {
                0.0
            } else {
                crate::markdown::galley_leading_for(
                    ui,
                    msg.id,
                    &core::bidi::display(description),
                    12.0,
                    secondary,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    wrap_w,
                    None,
                )
                .size()
                .y + 4.0
            };
            let footer_h = if footer.is_empty() {
                0.0
            } else {
                interactive_line_h(
                    layout_text(ui, footer, FontId::proportional(12.0), secondary, wrap_w).size().y,
                )
            };
            kind_h = body_galley.size().y + desc_h + 6.0 + list_block_h(footer_h);
        }
        MessageKind::Unsupported { .. } => {
            // The not-supported line is the whole text, in the
            // official client's form: one line, no per-kind
            // subtitle under it. (The conversation stream
            // renders this kind as a centered system row; this
            // arm covers any other surface that still paints
            // it as a bubble.)
            body_galley = layout_text(
                ui,
                &crate::i18n::t("conversation.unsupported"),
                body_font.clone(),
                secondary,
                inner_max,
            );
            content_w = content_w.max(body_galley.size().x);
            kind_h = body_galley.size().y;
        }
    }
    MeasureOut { body_galley, content_w, kind_h, media_caption, body_last_line_w }
}
