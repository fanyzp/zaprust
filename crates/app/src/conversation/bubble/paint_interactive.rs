//! Per-kind paint for the interactive-template bubbles
//! of message_bubble: carousels, button and list
//! messages, and the unsupported placeholder, split out
//! of the entry at step 8b. The arms are verbatim; the
//! shared locals arrive through the frame and the
//! parameter list.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_interactive(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    x: f32,
    y: f32,
    inner_w: f32,
) {
    let msg = frame.msg;
    let t = frame.t;
    let mine = frame.mine;
    let body_font = frame.body_font.clone();
    let text_color = frame.text_color;
    let secondary = frame.secondary;
    let mention_color = frame.mention_color;
    let body_text = frame.body_text;
    match &msg.kind {
        MessageKind::Carousel { body, cards } => {
            // Render-only carousel: body text, then the
            // cards (title, body, static button labels),
            // two per row up to the painted cap.
            // Business-template buttons are inert, the
            // protocol actions are not safe to synthesize.
            let g = crate::markdown::galley_leading_for(
                ui,
                msg.id,
                &core::bidi::display(body),
                crate::theme::TEXT_BODY,
                text_color,
                rgb(t.bg_panel_alt),
                mention_color,
                inner_w,
                None,
            );
            let body_h = g.size().y;
            painter.galley(Pos2::new(x, y), g, text_color);
            let cy = y + body_h + 6.0;
            // The cards share one height, sized by the
            // tallest card's real content (the measure
            // pass's helper), and the button block anchors
            // to the card's bottom: wrapped text grows the
            // card instead of painting over the rows below.
            let card_h = carousel_card_h(ui, cards, text_color, secondary);
            let block_max = cards
                .iter()
                .take(CAROUSEL_MAX_CARDS)
                .map(|c| carousel_block_h(c.buttons.len().min(CAROUSEL_MAX_BUTTONS_PER_CARD)))
                .fold(0.0, f32::max);
            for (index, card) in cards.iter().take(CAROUSEL_MAX_CARDS).enumerate() {
                let cx = x + (index % CAROUSEL_CARDS_PER_ROW) as f32 * 158.0;
                let cy = cy + (index / CAROUSEL_CARDS_PER_ROW) as f32 * (card_h + 8.0);
                let card_rect = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(150.0, card_h));
                // The card is the bubble's ONE inner card:
                // its fill is the bubble's own pressed step
                // and it carries no border stroke, so depth
                // comes from the fill step alone.
                painter.rect_filled(
                    card_rect,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    inner_card_fill(t, mine),
                );
                let mut title_h = 0.0;
                if !card.title.is_empty() {
                    let g =
                        layout_text(ui, &card.title, FontId::proportional(12.0), text_color, 134.0);
                    title_h = g.size().y;
                    painter.galley(Pos2::new(cx + 8.0, cy + 7.0), g, text_color);
                }
                if !card.body.is_empty() {
                    let g =
                        layout_text(ui, &card.body, FontId::proportional(12.0), secondary, 134.0);
                    painter.galley(
                        Pos2::new(cx + 8.0, cy + 27.0 + (title_h - 16.0).max(0.0)),
                        g,
                        secondary,
                    );
                }
                // Template buttons cannot be tapped (their
                // actions are not safe to synthesize), so they
                // render as muted plain text lines inside the
                // card, never in the accent color the app
                // reserves for real actions, and never as a
                // second filled or stroked surface: the card
                // is the bubble's only inner level.
                let mut by = cy + card_h - 2.0 - block_max;
                for button in card.buttons.iter().take(CAROUSEL_MAX_BUTTONS_PER_CARD) {
                    // One line per label, ellipsized to the
                    // card: a wrapped label spilled out of
                    // the 15 px line.
                    let label = ellipsize_lines(ui, button, FontId::proportional(12.0), 118.0, 1);
                    let g = layout_text(
                        ui,
                        &label,
                        FontId::proportional(12.0),
                        rgb(t.text_secondary),
                        118.0,
                    );
                    painter.galley(Pos2::new(cx + 12.0, by + 1.0), g, rgb(t.text_secondary));
                    by += 17.0;
                }
            }
        }
        MessageKind::Buttons { footer, buttons, .. } => {
            // Body text in the markdown path (the plain
            // layout showed the raw markers), the footer,
            // then one native action row per button: a
            // hairline over a full-bubble-width row, the
            // button's icon and label centred in the accent.
            // On a received message the rows are the answer
            // control; on my own they are static labels,
            // because there is nothing to answer.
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
                &frame.layout.mention_spans,
            );
            let body_h = g.size().y;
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
            let mut cy = y + body_h + 6.0;
            if !footer.is_empty() {
                let g =
                    layout_text(ui, footer, FontId::proportional(12.0), rgb(t.text_faint), inner_w);
                let line_h = interactive_line_h(g.size().y);
                painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.text_faint));
                cy += line_h;
            }
            let label_color = if mine { secondary } else { rgb(t.accent) };
            for button in buttons {
                cy += paint_action_row(
                    ui,
                    painter,
                    frame,
                    x,
                    inner_w,
                    cy,
                    button_icon(button),
                    &button.text,
                    label_color,
                    !mine,
                );
            }
        }
        MessageKind::ListMsg { description, button_label, footer, .. } => {
            // Title and description in the markdown path,
            // the footer, then the single opener row: a
            // hairline over a full-bubble-width row with the
            // list icon and the label centred in the accent.
            // The sections live behind the opener, in the
            // selection sheet, the way the official client
            // keeps them; they no longer stack inside the
            // bubble. On my own message the row is a static
            // label.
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
                &frame.layout.mention_spans,
            );
            let body_h = g.size().y;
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
            let mut cy = y + body_h;
            if !description.is_empty() {
                let g = crate::markdown::galley_leading_for(
                    ui,
                    msg.id,
                    &core::bidi::display(description),
                    12.0,
                    secondary,
                    rgb(t.bg_panel_alt),
                    mention_color,
                    inner_w,
                    None,
                );
                let desc_h = g.size().y;
                cy += 4.0;
                painter.galley(Pos2::new(x, cy), g, secondary);
                cy += desc_h;
            }
            cy += 6.0;
            if !footer.is_empty() {
                let g =
                    layout_text(ui, footer, FontId::proportional(12.0), rgb(t.text_faint), inner_w);
                let line_h = interactive_line_h(g.size().y);
                painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.text_faint));
                cy += line_h;
            }
            if !button_label.is_empty() {
                paint_action_row(
                    ui,
                    painter,
                    frame,
                    x,
                    inner_w,
                    cy,
                    crate::icons::Icon::ListBulleted,
                    button_label,
                    if mine { secondary } else { rgb(t.accent) },
                    !mine,
                );
            }
        }
        MessageKind::Unsupported { .. } => {
            // The explicit not-supported line alone, in the
            // secondary color because it is the client's
            // notice, not the sender's words. No per-kind
            // subtitle: the official client shows none.
            let g = layout_text(
                ui,
                &crate::i18n::t("conversation.unsupported"),
                body_font.clone(),
                secondary,
                inner_w,
            );
            painter.galley(Pos2::new(x, y), g, secondary);
        }
        _ => {}
    }
}

/// The icon a button row carries, by what activating the
/// button does: a quick reply wears the reply arrow, a link
/// button the open-in-new arrow, a call button the phone, a
/// copy button the copy glyph. All four are the icon set's
/// own glyphs, the same ones the rest of the app draws.
fn button_icon(button: &core::model::MsgButton) -> crate::icons::Icon {
    match &button.action {
        None => crate::icons::Icon::Reply,
        Some(core::model::ButtonAction::Url(_)) => crate::icons::Icon::OpenInNew,
        Some(core::model::ButtonAction::Call(_)) => crate::icons::Icon::Phone,
        Some(core::model::ButtonAction::CopyCode(_)) => crate::icons::Icon::Copy,
    }
}

/// Paints one native action row at `cy` and returns its
/// pitch: a hairline across the bubble's full width over a
/// row whose icon and label sit centred as one group, the
/// official client's button anatomy. A live row (a received
/// message's) washes under the pointer and offers the hand
/// cursor; the hit test in the click pass walks the same
/// pitch, so what paints is what answers.
#[allow(clippy::too_many_arguments)]
fn paint_action_row(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    x: f32,
    inner_w: f32,
    cy: f32,
    icon: crate::icons::Icon,
    label: &str,
    color: Color32,
    live: bool,
) -> f32 {
    let t = frame.t;
    let bubble_left = x - frame.pad_x;
    let bubble_w = inner_w + 2.0 * frame.pad_x;
    let row =
        Rect::from_min_size(Pos2::new(bubble_left, cy), Vec2::new(bubble_w, BUTTON_ROW_PITCH));
    if live && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| row.contains(p)) {
        painter.rect_filled(row, 0.0, rgb(t.bg_panel_alt));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.hline(
        bubble_left..=bubble_left + bubble_w,
        cy + 0.5,
        egui::Stroke::new(1.0, rgb(t.border)),
    );
    // One line per row, ellipsized to the row: a wrapped
    // label painted past the row's fixed height into the
    // next one.
    let label = ellipsize_lines(ui, label, FontId::proportional(15.0), bubble_w - 72.0, 1);
    let g = layout_text(ui, &label, FontId::proportional(15.0), color, bubble_w - 72.0);
    let group_w = 20.0 + 6.0 + g.size().x;
    let gx = bubble_left + ((bubble_w - group_w) / 2.0).max(0.0);
    let center_y = cy + BUTTON_ROW_PITCH / 2.0 + 0.5;
    let bg = rgb(if frame.mine { t.bubble_out } else { t.bubble_in });
    crate::icons::draw(
        painter,
        icon,
        Pos2::new(gx + 10.0, center_y),
        crate::icons::SIZE_MENU,
        color,
        bg,
    );
    painter.galley(Pos2::new(gx + 26.0, center_y - g.size().y / 2.0), g, color);
    BUTTON_ROW_PITCH
}
