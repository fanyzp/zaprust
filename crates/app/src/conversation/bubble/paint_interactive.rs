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
        MessageKind::Buttons { footer, buttons } => {
            // Body text, then one chip per button (row
            // 19). On a received message the chips are the
            // answer control, painted in the accent; on my
            // own they are static labels, because there is
            // nothing to answer.
            let g = layout_text(ui, body_text, body_font.clone(), text_color, inner_w);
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
            for button in buttons {
                let chip =
                    Rect::from_min_size(Pos2::new(x, cy), Vec2::new(inner_w, INTERACTIVE_CHIP_H));
                // One inner card, fill only: inner cards
                // take no border stroke in either direction;
                // the fill step is the depth.
                painter.rect_filled(chip, CornerRadius::same(8), inner_card_fill(t, mine));
                let label_color = if mine { secondary } else { rgb(t.accent) };
                // One line per chip, ellipsized to the
                // chip: a wrapped label painted past the
                // chip's fixed height into the next one.
                let label = ellipsize_lines(
                    ui,
                    &button.text,
                    FontId::proportional(15.0),
                    inner_w - 16.0,
                    1,
                );
                let g = layout_text(
                    ui,
                    &label,
                    FontId::proportional(15.0),
                    label_color,
                    inner_w - 16.0,
                );
                let gx = x + ((inner_w - g.size().x) / 2.0).max(0.0);
                let gy = cy + ((INTERACTIVE_CHIP_H - g.size().y) / 2.0).max(0.0);
                painter.galley(Pos2::new(gx, gy), g, label_color);
                cy += INTERACTIVE_CHIP_H + INTERACTIVE_GAP;
            }
            if !footer.is_empty() {
                let g =
                    layout_text(ui, footer, FontId::proportional(12.0), rgb(t.text_faint), inner_w);
                painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.text_faint));
            }
        }
        MessageKind::ListMsg { description, button_label, footer, sections } => {
            // Title, description, then the sections of
            // rows. On a received message the
            // rows are the answer control; on my own they
            // are static text.
            let g = layout_text(ui, body_text, body_font.clone(), text_color, inner_w);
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
                let g =
                    layout_text(ui, description, FontId::proportional(12.0), secondary, inner_w);
                let desc_h = g.size().y;
                cy += 4.0;
                painter.galley(Pos2::new(x, cy), g, secondary);
                cy += desc_h;
            }
            cy += 6.0;
            if !button_label.is_empty() {
                let g = layout_text(
                    ui,
                    button_label,
                    FontId::proportional(12.0),
                    rgb(t.accent),
                    inner_w,
                );
                let line_h = interactive_line_h(g.size().y);
                painter.galley(Pos2::new(x, cy + 1.0), g, rgb(t.accent));
                cy += line_h;
            }
            for section in sections {
                if !section.title.is_empty() {
                    let g = layout_text(
                        ui,
                        &section.title,
                        FontId::proportional(12.0),
                        rgb(t.text_faint),
                        inner_w,
                    );
                    let line_h = interactive_line_h(g.size().y);
                    painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.text_faint));
                    cy += line_h;
                }
                for row in &section.rows {
                    let title_g = layout_text(
                        ui,
                        &row.title,
                        FontId::proportional(15.0),
                        text_color,
                        inner_w - 16.0,
                    );
                    let title_h = title_g.size().y;
                    let desc_g = if row.description.is_empty() {
                        None
                    } else {
                        Some(layout_text(
                            ui,
                            &row.description,
                            FontId::proportional(12.0),
                            secondary,
                            inner_w - 16.0,
                        ))
                    };
                    let desc_h = desc_g.as_ref().map_or(0.0, |g| g.size().y);
                    let h = list_row_h_for(title_h, desc_h);
                    // The row card paints in both directions:
                    // the same content never floats on the
                    // bubble in one direction and sits on a
                    // card in the other.
                    let row_rect = Rect::from_min_size(Pos2::new(x, cy), Vec2::new(inner_w, h));
                    painter.rect_filled(row_rect, CornerRadius::same(8), inner_card_fill(t, mine));
                    painter.galley(Pos2::new(x + 8.0, cy + 3.0), title_g, text_color);
                    if let Some(g) = desc_g {
                        painter.galley(Pos2::new(x + 8.0, cy + 3.0 + title_h), g, secondary);
                    }
                    cy += h;
                }
            }
            if !footer.is_empty() {
                let g =
                    layout_text(ui, footer, FontId::proportional(12.0), rgb(t.text_faint), inner_w);
                painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.text_faint));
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
