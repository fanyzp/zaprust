//! Interactive and system-card bubble geometry: list and
//! button blocks, event cards and order summaries.

use super::*;
use eframe::egui::{self, Color32, FontId};

/// Interactive message geometry, shared by the
/// measure, paint and hit-test passes so the three can never
/// disagree: an action row (a buttons-message choice, a list
/// message's opener) is a 41 px pitch, a 1 px hairline over a
/// 40 px row, spanning the bubble's full width the way the
/// official client draws it; a footer takes an 18 px line, a
/// floor that a wrapped line grows past.
pub(super) const BUTTON_ROW_PITCH: f32 = 41.0;
pub(super) const INTERACTIVE_LINE_H: f32 = 18.0;

/// A single-line element of an interactive block (a
/// button line, a section title, a footer) laid out to
/// `galley_h`: its height with the line's breathing room,
/// floored at the 18 px line these elements have always
/// taken, so a wrapped line grows the block instead of
/// painting over the next element.
pub(super) fn interactive_line_h(galley_h: f32) -> f32 {
    (galley_h + 2.0).max(INTERACTIVE_LINE_H)
}

pub(super) fn buttons_block_h(count: usize, footer_h: f32) -> f32 {
    count as f32 * BUTTON_ROW_PITCH + footer_h
}

/// The stacked height of a list message's in-bubble block:
/// the footer line plus the single opener row. The sections
/// themselves no longer stack inside the bubble (the opener
/// opens the selection sheet, like the official client), so
/// they contribute nothing here.
pub(super) fn list_block_h(footer_h: f32) -> f32 {
    footer_h + BUTTON_ROW_PITCH
}

/// Height of a photo tile of width `w` for an image of aspect
/// `aspect` (width over height): the photo's own proportions,
/// clamped so a sliver or a tower never breaks the stream.
/// Without a known aspect the tile keeps the long-standing
/// 300 by 200 card proportion.
/// One metadata line of the event card (when, location,
/// link, tallies): 12 px text on an 18 px row.
pub(crate) const EVENT_LINE_H: f32 = 18.0;
/// The event card's RSVP button row height.
pub(crate) const EVENT_RSVP_H: f32 = 32.0;
/// The event card's guest stepper row height.
pub(crate) const EVENT_GUESTS_H: f32 = 24.0;

/// Height of an event description laid out at the card's
/// inner width, capped at three lines (the paint pass clips
/// to the same height, so the two passes agree by
/// construction). Zero for an empty description.
pub(crate) fn event_desc_h(ui: &egui::Ui, description: &str, w: f32, color: Color32) -> f32 {
    if description.trim().is_empty() {
        return 0.0;
    }
    let g = layout_text(
        ui,
        &core::bidi::display(description),
        FontId::proportional(INNER_BODY_SIZE),
        color,
        w,
    );
    let rows = g.rows.len().max(1);
    if rows <= 3 {
        g.size().y
    } else {
        g.size().y / rows as f32 * 3.0
    }
}

/// Whether the event card shows the guest stepper: the event
/// allows extra guests, I am going, and it is not canceled.
pub(crate) fn event_show_guests(
    extra_guests: bool,
    my_rsvp: Option<core::model::EventRsvp>,
    canceled: bool,
) -> bool {
    extra_guests && my_rsvp == Some(core::model::EventRsvp::Going) && !canceled
}

/// Height of one event metadata row (when, location, link)
/// laid out at the card's inner text width: the wrapped
/// galley's height plus the row's 2 px text offset, never
/// less than the standard line. A long when (a cross-day
/// event names both dates) or a long location wraps into
/// its own space instead of over the next row. Shared by
/// the measure, click and paint passes.
pub(crate) fn event_row_h(ui: &egui::Ui, text: &str, w: f32, color: Color32) -> f32 {
    let g = layout_text(
        ui,
        &core::bidi::display(text),
        FontId::proportional(INNER_BODY_SIZE),
        color,
        w,
    );
    (g.size().y + 2.0).max(EVENT_LINE_H)
}

/// The event card's total content height from its parts, the
/// single formula the measure, click and paint passes share:
/// name, when row, optional location row, optional
/// description, optional link row, tally line, the RSVP row
/// (unless canceled) and the guest row (when shown). A row
/// height of 0 marks an absent row.
pub(crate) fn event_card_h(
    name_h: f32,
    when_h: f32,
    location_h: f32,
    desc_h: f32,
    link_h: f32,
    canceled: bool,
    show_guests: bool,
) -> f32 {
    let mut h = name_h + 6.0 + when_h;
    if location_h > 0.0 {
        h += 2.0 + location_h;
    }
    if desc_h > 0.0 {
        h += 6.0 + desc_h;
    }
    if link_h > 0.0 {
        h += 2.0 + link_h;
    }
    h += 8.0 + EVENT_LINE_H;
    if !canceled {
        h += 8.0 + EVENT_RSVP_H;
    }
    if show_guests {
        h += 6.0 + EVENT_GUESTS_H;
    }
    h
}

/// The event card's tally line: the nonzero counts in Going /
/// Maybe / Not going order, or the no-responses label.
pub(crate) fn event_tally_line(going: u32, maybe: u32, not_going: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if going > 0 {
        parts.push(crate::i18n::tf("event.count_going", "count", &going.to_string()));
    }
    if maybe > 0 {
        parts.push(crate::i18n::tf("event.count_maybe", "count", &maybe.to_string()));
    }
    if not_going > 0 {
        parts.push(crate::i18n::tf("event.count_not_going", "count", &not_going.to_string()));
    }
    if parts.is_empty() {
        crate::i18n::t("event.no_responses")
    } else {
        parts.join(" · ")
    }
}

/// Draws one message: the bubble hugs its content, rounds at
/// the shared bubble radius, carries the tail when it opens
/// its sender run, and the time + ticks sit inside the
/// bubble at the bottom right. Painted manually because egui
/// frames always stretch to the available width, which is
/// exactly what made earlier versions look off. Returns an
/// action when the bubble was clicked (voice notes and
/// view-once photos are interactive).
/// The order card's summary line: the item count, the
/// total, and the status word when the payload stated one.
/// Shared by the measure and paint passes so the two can
/// never disagree about the card's width.
pub(super) fn order_summary_line(
    item_count: u32,
    total_amount_1000: i64,
    currency: &str,
    status: &str,
) -> String {
    let mut line = format!(
        "{} \u{b7} {}",
        crate::business::order_items_text(item_count),
        crate::live::format_money(total_amount_1000, currency),
    );
    if let Some(word) = crate::business::order_status_word(status) {
        line.push_str(" \u{b7} ");
        line.push_str(&word);
    }
    line
}
