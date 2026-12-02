//! The tail of the bubble paint pass: the label strip,
//! the meta row (star, time, ticks), the reaction strip
//! and the hover chevron, split out of message_bubble
//! at step 8b. The blocks are verbatim; returns the
//! number of reaction rows the strip wrapped into.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_tail(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    response: &egui::Response,
    rect: Rect,
    bubble_color: Color32,
    msg_tags: Vec<crate::labels::ChatTag>,
    meta_text: &String,
    meta_w: f32,
    ticks: usize,
    sending: bool,
    failed: bool,
    kind_h: f32,
) -> usize {
    let msg = frame.msg;
    let t = frame.t;
    let text_color = frame.text_color;
    let small_font = frame.small_font.clone();
    let pad_x = frame.pad_x;
    let pad_top = frame.pad_top;
    let pad_bottom = frame.pad_bottom;
    let sender_h = frame.sender_h;
    let quote_h = frame.quote_h;
    let mut reaction_rows = 1usize;
    // The label strip: the message's tags as chips on
    // their own line under the content (the measure pass
    // reserved the height whenever tags exist).
    if !msg_tags.is_empty() {
        let strip_y = rect.top() + pad_top + sender_h + quote_h + kind_h + 15.0;
        let mut tx = rect.left() + pad_x;
        for tag in &msg_tags {
            tx = crate::labels::paint_label_tag(painter, ui, tx, strip_y, tag, t) + 6.0;
        }
    }

    let meta_y = rect.bottom() - pad_bottom - 12.0;
    let tick_color =
        if msg.delivery == Some(Delivery::Read) { rgb(t.tick_read) } else { rgb(t.text_faint) };
    let meta_color = if failed { rgb(t.danger) } else { rgb(t.text_faint) };
    let mut mx = rect.right() - pad_x - meta_w;
    if msg.starred {
        crate::icons::draw(
            painter,
            crate::icons::Icon::Star,
            Pos2::new(mx + 5.5, meta_y + 6.0),
            crate::icons::SIZE_BADGE,
            rgb(t.text_faint),
            bubble_color,
        );
        mx += 15.0;
    }
    let g = layout_text(ui, &meta_text, small_font.clone(), meta_color, meta_w + 4.0);
    painter.galley(Pos2::new(mx, meta_y), g, meta_color);
    mx += measure_text(ui, &meta_text, small_font.clone()) + 4.0;
    if ticks > 0 {
        paint_ticks(painter, mx, meta_y + 3.0, ticks, tick_color);
    } else if sending {
        paint_clock(painter, Pos2::new(mx + clock_span() / 2.0, meta_y + 6.0), rgb(t.text_faint));
    }

    if !msg.reactions.is_empty() {
        // The strip wraps at the bubble's width: a pill
        // that no longer fits starts a new row below, so
        // the strip never runs past the bubble's edge.
        let pills: Vec<(String, f32)> = msg
            .reactions
            .iter()
            .map(|(emoji, count)| {
                let label = format!("{emoji} {count}");
                let w = measure_text(ui, &label, small_font.clone()) + 13.0;
                (label, w)
            })
            .collect();
        let widths: Vec<f32> = pills.iter().map(|(_, w)| *w).collect();
        let max_w = (rect.width() - REACTION_STRIP_INSET * 2.0).max(0.0);
        let strip = reaction_strip_layout(&widths, max_w);
        let first_y = rect.bottom() - 9.0;
        for ((label, w), &(row, x_off)) in pills.iter().zip(&strip) {
            let pill = Rect::from_min_size(
                Pos2::new(
                    rect.left() + REACTION_STRIP_INSET + x_off,
                    first_y + row as f32 * REACTION_ROW_PITCH,
                ),
                Vec2::new(*w, REACTION_PILL_H),
            );
            painter.rect_filled(
                pill,
                CornerRadius::same((pill.height() / 2.0).round() as u8),
                rgb(t.bg_panel_alt),
            );
            let g = layout_text(ui, label, small_font.clone(), text_color, *w);
            painter.galley(Pos2::new(pill.left() + 6.5, pill.top() + 3.0), g, text_color);
        }
        reaction_rows = strip.last().map_or(1, |last| last.0 + 1);
    }

    // Hover chevron: the glyph fades in at the bubble's
    // top-right corner while the pointer is over the
    // bubble; clicking it opens the context menu (the
    // dispatch sits with the click handling above). The
    // chevron is the icon font's glyph, the same one the
    // scroll-to-bottom button draws. It carries no disc:
    // the corner fade in the bubble's own fill dissolves
    // whatever sits at the corner under it, and the glyph
    // itself paints in the primary text colour, so it
    // stays legible over text, cards and photos alike.
    let chev = crate::anim::hover_factor(ui, ("bubble_chevron", msg.id), response.hovered());
    if chev > 0.01 {
        let cr = chevron_rect(rect);
        paint_chevron_fade(painter, rect, bubble_color, f32::from(BUBBLE_RADIUS), chev);
        crate::icons::draw(
            painter,
            crate::icons::Icon::ChevronDown,
            cr.center(),
            crate::icons::SIZE_ROW,
            faded(rgb(t.text_primary), chev),
            bubble_color,
        );
        if response.interact_pointer_pos().is_some_and(|p| cr.contains(p)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    reaction_rows
}
