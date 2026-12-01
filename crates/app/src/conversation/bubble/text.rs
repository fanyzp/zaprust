//! Text layout and the meta row (ticks, clock, edited and
//! placeholder labels) for message bubbles.

use crate::theme::rgb;
use core::model::Delivery;
use core::theme::Tokens;
use eframe::egui::{self, Color32, FontId, Pos2};

pub(super) fn layout_text(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    wrap: f32,
) -> std::sync::Arc<egui::Galley> {
    ui.ctx().fonts_mut(|f| f.layout(text.to_owned(), font, color, wrap))
}

pub(super) fn measure_text(ui: &egui::Ui, text: &str, font: FontId) -> f32 {
    ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x)
}

/// A media caption is message text in its own right: its
/// highlight paints under the galley and the galley registers
/// for the stream's hit tests, so a caption selects and copies
/// the same way a text body does.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_caption_galley(
    ui: &egui::Ui,
    painter: &egui::Painter,
    message_id: u64,
    galley: &std::sync::Arc<egui::Galley>,
    origin: Pos2,
    text: &str,
    text_color: Color32,
    t: &Tokens,
) {
    let highlights = crate::conversation::selection::highlights_for(ui, message_id);
    if !highlights.is_empty() {
        crate::conversation::selection::paint_highlight(
            painter,
            galley,
            origin,
            &highlights,
            rgb(t.accent).gamma_multiply(0.35),
        );
    }
    crate::conversation::selection::register(ui, message_id, galley, origin, text);
    painter.galley(origin, galley.clone(), text_color);
}

pub(crate) fn tick_count(delivery: Option<Delivery>) -> usize {
    match delivery {
        Some(Delivery::Read | Delivery::Delivered) => 2,
        Some(Delivery::Sent) => 1,
        _ => 0,
    }
}

/// The size the bubble meta row draws its status glyphs at:
/// the icon grid's row step, so the ticks and the pending
/// clock read at a glance beside the 12 px meta text instead
/// of sitting at the grid's smallest badge size.
pub(crate) const META_GLYPH_SIZE: f32 = crate::icons::SIZE_ROW;

/// The horizontal span `paint_ticks` centres the tick glyph
/// in: the glyph's em at the meta size, plus room for the
/// second check's overhang on the pair. The meta measure
/// reserves exactly this span (see `meta_glyph_reserve`), so
/// measure and paint can never drift apart.
pub(crate) fn tick_span(count: usize) -> f32 {
    META_GLYPH_SIZE + if count >= 2 { 4.0 } else { 2.0 }
}

/// The horizontal span `paint_clock` centres the clock glyph
/// in, on the same footing as the tick span.
pub(crate) fn clock_span() -> f32 {
    META_GLYPH_SIZE + 4.0
}

/// What the meta row reserves for its status glyph, beyond
/// the meta text itself: the 4 px gap after the text, the
/// glyph's span, and the slack the row has always carried on
/// the bubble's edge side.
pub(crate) fn meta_glyph_reserve(sending: bool, ticks: usize) -> f32 {
    if sending {
        clock_span() + 7.5
    } else if ticks > 0 {
        tick_span(ticks) + 7.5
    } else {
        0.0
    }
}

/// Whether a message's display time is the placeholder a
/// live echo carries until its server timestamp lands: the
/// single ellipsis character. The placeholder is not a time
/// and never paints as one (see the meta text below).
pub(crate) fn is_placeholder_time(time: &str) -> bool {
    time == "\u{2026}"
}

/// The meta row's text: the message time, with the failure
/// and edited prefixes ahead of it. A placeholder time
/// contributes no text at all: a sending message shows the
/// clock alone, and a settled one shows its ticks alone,
/// while the prefixes still paint on their own.
pub(crate) fn meta_display_text(failed: bool, edited: bool, time: &str) -> String {
    let time = if is_placeholder_time(time) { "" } else { time };
    if failed {
        if time.is_empty() {
            "Not sent".to_owned()
        } else {
            format!("Not sent  {time}")
        }
    } else if edited {
        if time.is_empty() {
            "edited".to_owned()
        } else {
            format!("edited  {time}")
        }
    } else {
        time.to_owned()
    }
}

/// Paints the delivery ticks (one for sent, two for delivered
/// or read) from the shared icon font: the Material `done` and
/// `done_all` glyphs, the same family as every other icon in
/// the app. Shared with the chat list, whose snippet paints the
/// same ticks for an outgoing last message.
pub(crate) fn paint_ticks(painter: &egui::Painter, x0: f32, y: f32, count: usize, color: Color32) {
    let icon = if count >= 2 { crate::icons::Icon::DoneAll } else { crate::icons::Icon::Done };
    let span = tick_span(count);
    crate::icons::draw(
        painter,
        icon,
        Pos2::new(x0 + span / 2.0, y + 3.5),
        META_GLYPH_SIZE,
        color,
        color,
    );
}

/// Paints the small clock shown while a message is still
/// sending, in place of the ticks: the icon font's `schedule`
/// glyph, at the meta glyph size like the ticks it replaces.
pub(crate) fn paint_clock(painter: &egui::Painter, center: Pos2, color: Color32) {
    crate::icons::draw(
        painter,
        crate::icons::Icon::Schedule,
        center,
        META_GLYPH_SIZE,
        color,
        color,
    );
}
