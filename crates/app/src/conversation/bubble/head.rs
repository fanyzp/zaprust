//! The head of the bubble paint pass: the group sender
//! name and the reply quote block, split out of
//! message_bubble at step 8b. The blocks are verbatim;
//! returns the y below the head.

use super::*;

pub(super) fn paint_head(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    media: &MediaCtx,
    x: f32,
    mut y: f32,
    inner_w: f32,
) -> f32 {
    let msg = frame.msg;
    let t = frame.t;
    let mine = frame.mine;
    let secondary = frame.secondary;
    let show_sender = frame.show_sender;
    let sender_h = frame.sender_h;
    let quote_h = frame.quote_h;
    let quote = &frame.quote;
    if show_sender {
        let name = msg.sender.as_deref().unwrap_or("");
        let name_color = media.sender_color.unwrap_or_else(|| sender_color(name, t));
        let g = layout_text(ui, name, FontId::proportional(12.0), name_color, inner_w);
        painter.galley(Pos2::new(x, y), g, name_color);
        y += sender_h;
    }
    if let Some(q) = &quote {
        // The quote block in the shared inner-card grammar:
        // the stepped fill, a 3 px bar in the quoted sender's
        // color, their name in that color, then the quoted
        // text. Same for incoming and outgoing, DM and group.
        let qs_color = media
            .quoted_color
            .unwrap_or_else(|| sender_color(msg.quoted_sender.as_deref().unwrap_or(""), t));
        let block = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, q.h));
        painter.rect_filled(block, CornerRadius::same(INNER_CARD_RADIUS), inner_card_fill(t, mine));
        painter.rect_filled(
            Rect::from_min_size(block.min, Vec2::new(3.0, block.height())),
            CornerRadius { nw: INNER_CARD_RADIUS, ne: 0, se: 0, sw: INNER_CARD_RADIUS },
            qs_color,
        );
        let text_w = inner_w - QUOTE_INSET;
        let name_g =
            layout_text(ui, &q.name, crate::theme::semibold(INNER_TITLE_SIZE), qs_color, text_w);
        let name_h = name_g.size().y;
        painter.galley(Pos2::new(x + 10.0, y + 4.0), name_g, qs_color);
        let body_g2 =
            layout_text(ui, &q.body, FontId::proportional(INNER_BODY_SIZE), secondary, text_w);
        painter.galley(Pos2::new(x + 10.0, y + 4.0 + name_h), body_g2, secondary);
        y += quote_h;
    }
    y
}
