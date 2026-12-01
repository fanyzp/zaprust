//! Message bubble rendering, painted manually so bubbles hug their
//! content the way WhatsApp's do (see the function docs).

use crate::theme::rgb;
use crate::widgets::sender_color;
use core::model::{Chat, ChatKind, Delivery, Message, MessageKind};
use core::theme::Tokens;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2,
};

fn layout_text(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    wrap: f32,
) -> std::sync::Arc<egui::Galley> {
    ui.ctx().fonts_mut(|f| f.layout(text.to_owned(), font, color, wrap))
}

fn measure_text(ui: &egui::Ui, text: &str, font: FontId) -> f32 {
    ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x)
}

/// A media caption is message text in its own right: its
/// highlight paints under the galley and the galley registers
/// for the stream's hit tests, so a caption selects and copies
/// the same way a text body does.
#[allow(clippy::too_many_arguments)]
fn paint_caption_galley(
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

/// What a click on a bubble asked the app to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BubbleAction {
    /// Toggle voice-note playback for this message id.
    ToggleVoice(u64),
    /// Cycle the voice-note playback speed pill for this message id.
    CycleVoiceSpeed(u64),
    /// Seek this message's voice playback to a fraction (0.0 to 1.0)
    /// of its duration, starting playback there when no session is
    /// active for the message.
    SeekVoice(u64, f32),
    /// Open the view-once photo viewer for this message id.
    OpenViewOnce(u64),
    /// Open the regular photo viewer for this message id (albums
    /// and single photos the viewer can reopen freely).
    OpenPhoto(u64),
    /// Download this message's media to disk (documents, voice
    /// notes, photos received from the other side).
    Download(u64),
    /// Retry this sticker's failed display fetch (clicking the
    /// failed sticker tile is its retry gesture).
    RetrySticker(u64),
    /// Open this location's coordinates externally (the system
    /// browser at the map).
    OpenLocation(f64, f64),
    /// Open the order details dialog for this order message.
    OpenOrder(u64),
    /// Vote for poll option `usize` in the poll message `u64`.
    Vote(u64, usize),
    /// Answer an interactive message: the message
    /// id, whether the choice came from a list's rows rather
    /// than buttons, and the choice's wire id and display
    /// text.
    InteractiveChoice(u64, bool, String, String),
    /// Answer the event message `u64` with this response.
    Rsvp(u64, core::model::EventRsvp),
    /// Change my extra-guest count on the event message `u64`
    /// by this delta (the card's stepper).
    EventGuests(u64, i32),
    /// Open this event's join link externally (the system
    /// browser), on the user's own click only.
    OpenJoinLink(String),
    /// Open this target with the system handler (a template
    /// button's link, or a `tel:` target for its call button),
    /// on the user's own click only.
    OpenExternal(String),
    /// Copy this text to the clipboard (a template button's
    /// code), on the user's own click only.
    CopyText(String),
    /// Secondary click: open the message context menu.
    ContextMenu(u64),
}

/// Interactive message geometry, shared by the
/// measure, paint and hit-test passes so the three can never
/// disagree: a choice chip is 30 px tall with a 4 px gap, a
/// list row is 26 px (36 with a description line) and a
/// section title or footer takes an 18 px line, each of
/// those a floor that a wrapped line grows past.
const INTERACTIVE_CHIP_H: f32 = 30.0;
const INTERACTIVE_GAP: f32 = 4.0;
const INTERACTIVE_LINE_H: f32 = 18.0;

/// One list row's height for a title laid out to `title_h`
/// and a description laid out to `desc_h` (0 when the row
/// has none): the title, the description under it, and the
/// row's padding, floored at the heights one-line rows have
/// always taken (36 px with a description, 26 without). A
/// fixed height put the description through a wrapped
/// title's second line. Measure, paint and the hit test
/// share this, fed by each pass's own galleys.
fn list_row_h_for(title_h: f32, desc_h: f32) -> f32 {
    if desc_h > 0.0 {
        (3.0 + title_h + desc_h + 3.0).max(36.0)
    } else {
        (3.0 + title_h + 3.0).max(26.0)
    }
}

/// A single-line element of an interactive block (the open
/// button line, a section title, a footer) laid out to
/// `galley_h`: its height with the line's breathing room,
/// floored at the 18 px line these elements have always
/// taken, so a wrapped line grows the block instead of
/// painting over the next element.
fn interactive_line_h(galley_h: f32) -> f32 {
    (galley_h + 2.0).max(INTERACTIVE_LINE_H)
}

/// One poll option row's height for a label laid out to
/// `label_h`: the label, a 5 px gap, the 4 px vote bar and
/// the breathing room under it, floored at the 36 px the
/// one-line row has always taken. Measure and paint share
/// this so the bar can never land on a wrapped second line.
fn poll_option_row_h(label_h: f32) -> f32 {
    (label_h + 16.0).max(36.0)
}

/// The most carousel cards a bubble paints, and the most
/// buttons one card paints: every card and button the payload
/// carries, up to caps that keep a hostile or malformed
/// payload from growing a bubble without bound. Cards lay
/// out two per row, the width a bubble has.
const CAROUSEL_MAX_CARDS: usize = 10;
const CAROUSEL_MAX_BUTTONS_PER_CARD: usize = 10;
const CAROUSEL_CARDS_PER_ROW: usize = 2;

/// The carousel cards' uniform height: the tallest card's
/// content at the cards' fixed text width (title, body and
/// the button block), floored at the 118 px the cards have
/// always taken so short content keeps its exact geometry.
/// The heights come from real galleys: the fixed height let
/// a wrapped title paint over the body and a wrapped body
/// paint over the buttons.
fn carousel_card_h(
    ui: &egui::Ui,
    cards: &[core::model::CarouselCard],
    text_color: Color32,
    secondary: Color32,
) -> f32 {
    let mut block_max = 0.0_f32;
    for card in cards.iter().take(CAROUSEL_MAX_CARDS) {
        block_max =
            block_max.max(carousel_block_h(card.buttons.len().min(CAROUSEL_MAX_BUTTONS_PER_CARD)));
    }
    let mut card_h = 118.0_f32;
    for card in cards.iter().take(CAROUSEL_MAX_CARDS) {
        let title_h = if card.title.is_empty() {
            0.0
        } else {
            layout_text(ui, &card.title, FontId::proportional(12.0), text_color, 134.0).size().y
        };
        let body_h = if card.body.is_empty() {
            0.0
        } else {
            layout_text(ui, &card.body, FontId::proportional(12.0), secondary, 134.0).size().y
        };
        // The body starts at the fixed +27 offset, pushed
        // down by however far the title wrapped past its
        // first line; the button block (uniform across the
        // row, anchored to the card's bottom) follows with
        // a 6 px gap and a 2 px bottom margin.
        let need = 27.0 + (title_h - 16.0).max(0.0) + body_h + 6.0 + block_max + 2.0;
        card_h = card_h.max(need);
    }
    card_h
}

/// The carousel button block's height for `n` painted
/// buttons (chips of 15 px with 2 px gaps), shared by the
/// measure helper and the paint pass.
fn carousel_block_h(n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        n as f32 * 15.0 + (n - 1) as f32 * 2.0
    }
}

fn buttons_block_h(count: usize, footer_h: f32) -> f32 {
    count as f32 * (INTERACTIVE_CHIP_H + INTERACTIVE_GAP) + footer_h
}

/// The stacked height of a list message's interactive
/// block (the open button line, the section titles, the
/// rows and the footer), with every element laid out at
/// `wrap_w`, the width the paint pass will give it: a
/// wrapped title, section line or footer grows the block
/// instead of painting over the element below it.
#[allow(clippy::too_many_arguments)]
fn list_block_h(
    ui: &egui::Ui,
    sections: &[core::model::MsgListSection],
    button_label: &str,
    footer: &str,
    wrap_w: f32,
    text_color: Color32,
    secondary: Color32,
) -> f32 {
    let mut h = 0.0;
    if !button_label.is_empty() {
        let g = layout_text(ui, button_label, FontId::proportional(12.0), text_color, wrap_w);
        h += interactive_line_h(g.size().y);
    }
    for section in sections {
        if !section.title.is_empty() {
            let g = layout_text(ui, &section.title, FontId::proportional(12.0), secondary, wrap_w);
            h += interactive_line_h(g.size().y);
        }
        for row in &section.rows {
            let title_h =
                layout_text(ui, &row.title, FontId::proportional(15.0), text_color, wrap_w - 16.0)
                    .size()
                    .y;
            let desc_h = if row.description.is_empty() {
                0.0
            } else {
                layout_text(
                    ui,
                    &row.description,
                    FontId::proportional(12.0),
                    secondary,
                    wrap_w - 16.0,
                )
                .size()
                .y
            };
            h += list_row_h_for(title_h, desc_h);
        }
    }
    if !footer.is_empty() {
        let g = layout_text(ui, footer, FontId::proportional(12.0), secondary, wrap_w);
        h += interactive_line_h(g.size().y);
    }
    h
}

/// Playback snapshot for one voice message: how far through it the
/// player is, whether it is audibly playing right now, and the rate
/// chosen on the speed pill.
#[derive(Clone, Copy)]
pub(crate) struct VoiceSnap {
    /// Progress through the message, 0.0 to 1.0.
    pub(crate) progress: f32,
    /// True while playing; false while paused mid-message.
    pub(crate) playing: bool,
    /// Playback rate shown on the speed pill (1.0, 1.5 or 2.0).
    pub(crate) speed: f32,
    /// Seconds of the note the output has actually consumed,
    /// read from the playback engine (not derived from the
    /// declared duration).
    pub(crate) elapsed_secs: f32,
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

pub(crate) fn photo_tile_h(aspect: Option<f32>, w: f32) -> f32 {
    match aspect {
        Some(a) if a > 0.05 && a < 20.0 => (w / a).clamp(90.0, 340.0),
        _ => PHOTO_TILE_FALLBACK_H,
    }
}

/// Tile height when a photo's aspect is unknown: the
/// long-standing 300 by 200 card proportion's height.
const PHOTO_TILE_FALLBACK_H: f32 = 200.0;

/// The cover-crop UV window for painting a texture of size
/// `tex_size` into a cell of size `cell`: the texture fills
/// the cell and its overflow is cropped symmetrically, so the
/// image is never stretched out of its own proportions.
fn cover_uv(cell: Vec2, tex_size: Vec2) -> Rect {
    let tex_aspect = tex_size.x / tex_size.y.max(1.0);
    let cell_aspect = cell.x / cell.y.max(1.0);
    if tex_aspect > cell_aspect {
        let w = cell_aspect / tex_aspect;
        let x0 = (1.0 - w) / 2.0;
        Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + w, 1.0))
    } else {
        let h = tex_aspect / cell_aspect;
        let y0 = (1.0 - h) / 2.0;
        Rect::from_min_max(Pos2::new(0.0, y0), Pos2::new(1.0, y0 + h))
    }
}

/// A sticker's paint size: its longest side capped at 160 px
/// with its own aspect kept; a square 140 px until the sticker
/// is decoded and its aspect is known.
pub(crate) fn sticker_dims(aspect: Option<f32>) -> (f32, f32) {
    match aspect {
        Some(a) if a > 0.05 && a < 20.0 => {
            if a >= 1.0 {
                (160.0, 160.0 / a)
            } else {
                (160.0 * a, 160.0)
            }
        }
        _ => (140.0, 140.0),
    }
}

/// Media state a bubble needs from the app: the demo photo texture and
/// this message's voice playback snapshot.
#[derive(Clone, Default)]
pub(crate) struct MediaCtx {
    /// Demo photo texture id, once created.
    pub(crate) photo: Option<egui::TextureId>,
    /// This message's own photo texture id, when the photo came
    /// from disk and its pixels were decoded; wins over the demo
    /// photo.
    pub(crate) own_photo: Option<egui::TextureId>,
    /// What this message's photo tile may honestly show (real
    /// bytes, the demo fixture, or a fetch state). Decided by the
    /// app, identical for the bubble, the album grid and the
    /// viewer.
    pub(crate) photo_tile: crate::media::PhotoTile,
    /// The photo's wire thumbnail, decoded: the photo itself at
    /// preview fidelity, painted while the full bytes load.
    pub(crate) photo_thumb: Option<egui::TextureId>,
    /// Aspect ratio (width over height) of the best image this
    /// tile can show: the decoded photo when present, else its
    /// thumbnail. The tile sizes itself from it instead of a
    /// fixed card geometry. For a sticker, the sticker's own
    /// aspect once decoded.
    pub(crate) photo_aspect: Option<f32>,
    /// What this message's sticker tile may honestly show,
    /// decided by the app like `photo_tile`.
    pub(crate) sticker_tile: crate::media::PhotoTile,
    /// What this message's video tile may honestly show (its own
    /// thumbnail or the neutral tile), decided by the app.
    pub(crate) video_tile: crate::media::VideoTile,
    /// This video's decoded thumbnail texture, when its wire
    /// thumbnail bytes are here: a real frame of the video.
    pub(crate) video_thumb: Option<egui::TextureId>,
    /// Aspect ratio (width over height) of this video's
    /// thumbnail: the poster's own dimensions are the frame's,
    /// so the tile sizes itself from it exactly like a photo's
    /// (a fixed rectangle would stretch the poster into a
    /// smear for any frame that is not the card's shape).
    pub(crate) video_aspect: Option<f32>,
    /// Playback snapshot for this voice message, when a playback
    /// session is active for it (playing or paused).
    pub(crate) voice: Option<VoiceSnap>,
    /// This voice message's fetch state, when its bytes were
    /// requested but no session could start: loading, or failed
    /// (the note is honestly unavailable until retried).
    pub(crate) voice_fetch: Option<crate::state::VoiceFetchState>,
    /// The group sender's profile photo, when the sender is a demo
    /// persona with a bundled portrait.
    pub(crate) sender_photo: Option<egui::TextureId>,
    /// The sender-name color assigned for this conversation (the
    /// stream assigns palette colors without replacement per
    /// conversation, so adjacent senders never collide); falls
    /// back to the standalone per-name color when unset.
    pub(crate) sender_color: Option<Color32>,
    /// The quoted sender's color from the same per-conversation
    /// assignment as `sender_color`.
    pub(crate) quoted_color: Option<Color32>,
    /// This view-once photo was already opened (receipt state).
    pub(crate) view_once_opened: bool,
    /// This view-once message arrived on the live path, where
    /// WhatsApp does not serve view-once content to linked
    /// devices: the bubble is an unavailable placeholder (no
    /// thumbnail, no open action) instead of the openable
    /// view-once row the demo fixtures paint.
    pub(crate) view_once_unavailable: bool,
    /// A save-to-disk download of this message's media is in
    /// flight: its download chip spins instead of offering the
    /// download again.
    pub(crate) downloading: bool,
    /// This video is a GIF: it loops in the viewer and its tile
    /// wears the GIF badge.
    pub(crate) video_gif: bool,
    /// This location's decoded map snapshot, when the payload
    /// embedded one.
    pub(crate) location_thumb: Option<egui::TextureId>,
    /// This document's decoded preview image, when the payload
    /// embedded one.
    pub(crate) document_thumb: Option<egui::TextureId>,
    /// This link preview's decoded picture, when the sender's
    /// client embedded one.
    pub(crate) preview_thumb: Option<egui::TextureId>,
    /// This message is view-once, for the kinds whose kind
    /// carries no view-once flag of its own (voice notes,
    /// documents, stickers): the card says so and offers no
    /// save path.
    pub(crate) view_once: bool,
    /// This message's label tags (parity P10): painted as a
    /// strip under the bubble's content. Empty for the
    /// overwhelming majority of messages.
    pub(crate) tags: Vec<crate::labels::ChatTag>,
}

/// Playback rates the speed pill cycles through, in order.
const VOICE_SPEEDS: [f32; 3] = [1.0, 1.5, 2.0];

/// The pill step after `current` (1x to 1.5x to 2x, then back
/// to 1x). Pure: the per-message rates themselves live in the
/// app's playback state (see `App::voice_speed`), this module
/// only owns the pill's geometry and labels.
pub(crate) fn next_voice_speed(current: f32) -> f32 {
    VOICE_SPEEDS.iter().copied().find(|s| *s > current + 0.01).unwrap_or(VOICE_SPEEDS[0])
}

/// The pill step below `current` (2x to 1.5x to 1x, clamped
/// at 1x). Pure, like [`next_voice_speed`].
pub(crate) fn prev_voice_speed(current: f32) -> f32 {
    VOICE_SPEEDS.iter().copied().rev().find(|s| *s < current - 0.01).unwrap_or(VOICE_SPEEDS[0])
}

/// The speed pill's label for a rate: "1x", "1.5x" or "2x".
fn speed_label(speed: f32) -> &'static str {
    if (speed - 1.5).abs() < 0.01 {
        "1.5x"
    } else if (speed - 2.0).abs() < 0.01 {
        "2x"
    } else {
        "1x"
    }
}

/// Voice note geometry, shared by the measure, paint and hit-test
/// passes so the speed pill's click target is exactly what is drawn.
/// The kind area is 48 px tall: play disc on the left, waveform and
/// speed pill on the upper row, duration under the waveform.
const VOICE_H: f32 = 48.0;
const VOICE_PILL_W: f32 = 42.0;
const VOICE_PILL_H: f32 = 22.0;

/// The lane the hover chevron owns at the bubble's top-right
/// corner, reserved out of the voice row's right side: the
/// chevron's zone starts 30 px left of the bubble's right edge
/// and the content ends 9 px short of it, so the row's own
/// controls (the speed pill, the download chip) stop 24 px
/// short of the content's right edge, which puts their right
/// edge 3 px clear of the zone, and never sit under the
/// chevron, whose click would otherwise steal theirs.
const CHEVRON_LANE: f32 = 24.0;

/// The speed pill's rect for a voice bubble whose content origin is
/// `(x, y)` with inner width `inner_w`.
fn voice_pill_rect(x: f32, y: f32, inner_w: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + inner_w - CHEVRON_LANE - VOICE_PILL_W, y + 5.0),
        Vec2::new(VOICE_PILL_W, VOICE_PILL_H),
    )
}

/// The waveform strip's rect for a voice bubble whose content
/// origin is `(x, y)` with inner width `inner_w`: the bars start
/// right of the play disc and stop short of the speed pill while a
/// session is active, and short of the download chip while a
/// received note has no session, so the bars never run under
/// either control and read as clipped by the bubble's right edge.
/// Shared by the paint and hit-test passes so
/// seeking lands exactly on the bars the user sees. Vertically it
/// covers the bars (centred on `y + 16`) with a little slack.
fn voice_wave_rect(x: f32, y: f32, inner_w: f32, session: bool, download: bool) -> Rect {
    let reserve = if session {
        VOICE_PILL_W + 8.0 + CHEVRON_LANE
    } else if download {
        VOICE_DL + 8.0 + CHEVRON_LANE
    } else {
        0.0
    };
    let x1 = x + inner_w - reserve;
    Rect::from_min_max(Pos2::new(x + 52.0, y + 4.0), Pos2::new(x1, y + 28.0))
}

/// The seek fraction for a pointer x inside the waveform strip.
fn voice_seek_fraction(wave: Rect, px: f32) -> f32 {
    if wave.width() <= 0.0 {
        return 0.0;
    }
    ((px - wave.left()) / wave.width()).clamp(0.0, 1.0)
}

/// The download chip's rect for an incoming voice note's top-right
/// corner. Hidden while a playback session parks the speed pill
/// there; see the paint and hit-test passes.
const VOICE_DL: f32 = 26.0;

fn voice_dl_rect(x: f32, y: f32, inner_w: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + inner_w - CHEVRON_LANE - VOICE_DL - 2.0, y + 2.0),
        Vec2::splat(VOICE_DL),
    )
}

/// Document card geometry, shared by the measure, paint and
/// hit-test passes: icon disc + name/size column + optional
/// download chip.
const DOC_DISC: f32 = 38.0;
const DOC_GAP: f32 = 10.0;
const DOC_ROW_H: f32 = 46.0;
const DOC_DL: f32 = 34.0;
/// Height of a document's preview banner (its own embedded
/// image, painted above the file row).
const DOC_THUMB_H: f32 = 96.0;
/// The file card's inner padding: the file row never touches
/// the card's edges, and the card itself is inset from the
/// bubble by the bubble's own padding, so a document or audio
/// message reads as bubble plus exactly one inner card.
const DOC_CARD_PAD_X: f32 = 8.0;
const DOC_CARD_PAD_Y: f32 = 6.0;

/// The file card's height in the paint pass: the preview
/// banner when the payload embedded one, then the file row,
/// with the card's vertical padding around the row.
fn doc_card_h(has_thumb: bool) -> f32 {
    let above = if has_thumb { DOC_THUMB_H + DOC_CARD_PAD_Y } else { DOC_CARD_PAD_Y };
    above + DOC_ROW_H + DOC_CARD_PAD_Y
}

/// A document card's sub-line: the honest size, the page count
/// when the sender's client stated one, and the view-once
/// state for a sealed document.
fn doc_sub_line(size_bytes: u64, page_count: Option<u32>, view_once: bool, opened: bool) -> String {
    let mut line = if size_bytes > 0 { human_size(size_bytes) } else { "Document".to_owned() };
    if let Some(pages) = page_count {
        line.push_str(&format!(" · {pages} pages"));
    }
    if view_once {
        line.push_str(if opened { " · Opened" } else { " · View once" });
    }
    line
}

/// Paints a small state badge at a tile's bottom-left corner
/// (a GIF video's badge): a dark chip with light text, the
/// way the reference paints state over media.
fn paint_tile_badge(ui: &egui::Ui, painter: &egui::Painter, tile: Rect, label: &str, t: Tokens) {
    let g = layout_text(ui, label, FontId::proportional(10.0), rgb(t.text_primary), 80.0);
    let chip = Rect::from_min_size(
        Pos2::new(tile.left() + 6.0, tile.bottom() - 20.0),
        Vec2::new(g.size().x + 10.0, 15.0),
    );
    painter.rect_filled(chip, CornerRadius::same(4), rgb(t.bg_panel_alt));
    painter.galley(Pos2::new(chip.left() + 5.0, chip.top() + 1.5), g, rgb(t.text_primary));
}

/// Side of the view-once row's thumbnail square: the row is
/// as tall as its thumbnail, so a view-once message reads as
/// media even before it is opened.
const VIEW_ONCE_THUMB: f32 = 52.0;

/// Paints a view-once photo or video row on the paths where
/// the message can still be opened (the demo fixtures): a
/// 52 px thumbnail at the left, the looks-one glyph and the
/// label at its right, and the "View once" sub-line under the
/// label until the message is opened. The thumbnail paints
/// the message's own wire thumbnail under a wash of the
/// bubble's fill: egui has no blur pass, so the frosted wash
/// is what keeps the media unreadable while still showing it
/// is there. With no thumbnail texture at paint time the same
/// footprint paints as a plain inner-card block, so the row's
/// geometry never depends on whether the texture has landed.
/// The sealed live path never reaches this row: it paints
/// the special-message row (see `paint_view_once_special_row`).
#[allow(clippy::too_many_arguments)]
fn paint_view_once_row(
    ui: &egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    inner_w: f32,
    t: Tokens,
    mine: bool,
    tex: Option<egui::TextureId>,
    label: &str,
    opened: bool,
) {
    let thumb = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(VIEW_ONCE_THUMB));
    painter.rect_filled(thumb, CornerRadius::same(8), inner_card_fill(t, mine));
    if let Some(tex) = tex {
        painter.image(
            tex,
            thumb,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let bubble = if mine { t.bubble_out } else { t.bubble_in };
        painter.rect_filled(
            thumb,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(bubble.0, bubble.1, bubble.2, 150),
        );
    }
    let icon_color = if opened { rgb(t.text_faint) } else { rgb(t.accent) };
    let center = Pos2::new(x + VIEW_ONCE_THUMB + 18.0, y + VIEW_ONCE_THUMB / 2.0);
    crate::icons::draw(
        painter,
        crate::icons::Icon::LooksOne,
        center,
        crate::icons::SIZE_CONTROL,
        icon_color,
        icon_color,
    );
    let label_color = if opened { rgb(t.text_faint) } else { rgb(t.text_primary) };
    let text_x = x + VIEW_ONCE_THUMB + 30.0;
    let g = layout_text(ui, label, FontId::proportional(15.0), label_color, inner_w - (text_x - x));
    painter.galley(Pos2::new(text_x, y + 8.0), g, label_color);
    if !opened {
        let g = layout_text(
            ui,
            "View once",
            FontId::proportional(10.0),
            rgb(t.text_faint),
            inner_w - (text_x - x),
        );
        painter.galley(Pos2::new(text_x, y + 29.0), g, rgb(t.text_faint));
    }
}

/// The sealed view-once message's row geometry: the looks-one
/// glyph at the left and the standard sentence wrapped beside
/// it, the special-message presentation a linked device gets
/// (no thumbnail block, no open action: the content opens
/// only on the phone). Returns the row's content width and
/// height at the given wrap width, shared by the measure and
/// paint passes so they always agree.
fn view_once_special_size(ui: &egui::Ui, sentence: &str, wrap: f32) -> (f32, f32) {
    let g = layout_text(
        ui,
        sentence,
        FontId::proportional(15.0),
        Color32::WHITE,
        (wrap - 34.0).max(40.0),
    );
    (34.0 + g.size().x, g.size().y + 6.0)
}

/// Paints the sealed view-once special row (see
/// [`view_once_special_size`]): the glyph in the accent, the
/// sentence in the primary text color, wrapped to at most
/// two lines inside the bubble at bubble widths.
fn paint_view_once_special_row(
    ui: &egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    inner_w: f32,
    t: Tokens,
    sentence: &str,
) {
    let accent = rgb(t.accent);
    crate::icons::draw(
        painter,
        crate::icons::Icon::LooksOne,
        Pos2::new(x + 13.0, y + 15.0),
        crate::icons::SIZE_CONTROL,
        accent,
        accent,
    );
    let color = rgb(t.text_primary);
    let g =
        layout_text(ui, sentence, FontId::proportional(15.0), color, (inner_w - 34.0).max(40.0));
    painter.galley(Pos2::new(x + 32.0, y + 3.0), g, color);
}

/// Paints the collapsed receipt of a spent view-once message
/// whose kind carries no view-once flag of its own (a voice
/// note, a sticker): the looks-one glyph and "Opened", the
/// same receipt the view-once photo and video collapse to.
fn paint_opened_receipt(
    ui: &egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    inner_w: f32,
    t: Tokens,
) {
    let faint = rgb(t.text_faint);
    crate::icons::draw(
        painter,
        crate::icons::Icon::LooksOne,
        Pos2::new(x + 13.0, y + 15.0),
        crate::icons::SIZE_CONTROL,
        faint,
        faint,
    );
    let g = layout_text(ui, "Opened", FontId::proportional(15.0), faint, inner_w - 34.0);
    painter.galley(Pos2::new(x + 32.0, y + 3.0), g, faint);
}

/// An audio file card's sub-line: its duration and honest
/// size. A zero duration (the protocol did not say) is left
/// out rather than stated as 0:00.
fn audio_sub_line(secs: u32, size_bytes: u64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if secs > 0 {
        parts.push(format!("{}:{:02}", secs / 60, secs % 60));
    }
    if size_bytes > 0 {
        parts.push(human_size(size_bytes));
    }
    if parts.is_empty() {
        "Audio file".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// The download chip's slot width: received documents carry one,
/// sent documents do not.
fn doc_dl_w(mine: bool) -> f32 {
    if mine {
        0.0
    } else {
        DOC_DL + 4.0
    }
}

/// The download chip's rect for a document card with content
/// origin (x, y) and inner width `inner_w`.
fn doc_dl_rect(x: f32, y: f32, inner_w: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + inner_w - DOC_DL, y + (DOC_ROW_H - DOC_DL) / 2.0),
        Vec2::splat(DOC_DL),
    )
}

/// Formats a KiB count the way the reference wireframe reads:
/// whole KB under a megabyte ("470 KB"), one decimal above
/// ("1.2 MB").
/// A byte count the way file cards state it: bytes under
/// 1 KiB (a small file is never "0 KB"), KiB below 1 MiB,
/// then MiB with one decimal.
fn human_size(size_bytes: u64) -> String {
    if size_bytes < 1024 {
        format!("{size_bytes} B")
    } else if size_bytes < 1024 * 1024 {
        format!("{} KB", size_bytes / 1024)
    } else {
        format!("{:.1} MB", size_bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Where this message sits in its sender group (consecutive
/// messages from the same sender, computed by the conversation):
/// grouping is carried by the run spacing the caller applies,
/// the sender name on the first message of an incoming group
/// run, the sender avatar on its last, and the tail: the first
/// bubble of a run carries the tail at its top speaker-side
/// corner, continuation bubbles do not, the WhatsApp run
/// grammar. The radius is the same on every message.
#[derive(Clone)]
pub(crate) struct BubbleLayout {
    /// First message of its group: show the sender name (group
    /// chats, incoming messages).
    pub(crate) group_first: bool,
    /// Group chat, incoming message: reserve the sender-avatar
    /// column at the bubble's left, so every bubble of a run
    /// aligns on the same edge. The avatar disc itself paints
    /// only on the run's last bubble.
    pub(crate) avatar_column: bool,
    /// Paint the sender's avatar in the reserved column: the
    /// last message of an incoming group run.
    pub(crate) show_avatar: bool,
    /// Extra guests I am bringing to this message's event (the
    /// card's stepper value; only read for event messages).
    pub(crate) event_guests: i32,
    /// The message's resolved mention spans (full display
    /// texts, leading `@` included): the body paint longest-
    /// matches them so a multi-word display name highlights
    /// whole. Empty for messages without resolved mentions.
    pub(crate) mention_spans: Vec<String>,
}

/// Width of the group sender-avatar column reserved at the left
/// of incoming group bubbles: a 26 px disc plus the gap to the
/// bubble.
const AVATAR_SLOT: f32 = 36.0;

/// Bubble corner radius: every bubble rounds at 12 px on all
/// sides, the modest radius of the WhatsApp shape (the
/// canonical radius scale's small step; the earlier 15 px
/// rounded-modern exception is retired). The typing indicator
/// bubble in conversation.rs uses the same constant.
pub(crate) const BUBBLE_RADIUS: u8 = 12;

/// Half the diagonal of the bubble tail. The tail is a small
/// square rotated 45 degrees, centered on the bubble's top
/// corner on the sender's side, so one half overlaps the
/// rounded corner and the other half points outward, the
/// treatment rendered in the qc1637 K2 parity candidate.
/// The size has a floor from the corner radius: the diamond
/// must reach the rounded fill along the corner diagonal,
/// whose inset is BUBBLE_RADIUS * (1 - 1/sqrt(2)) per axis,
/// so the half diagonal must exceed twice that inset (about
/// 7.03 at radius 12) or a notch of background shows between
/// the tail and the bubble. WhatsApp does not publish its
/// exact tail dimensions, so beyond that floor the size is
/// UNVERIFIED against the official client.
const TAIL_HALF_DIAGONAL: f32 = 7.5;

/// The four points of the tail diamond for a bubble rect,
/// centered on the top-right corner for an outgoing bubble
/// and the top-left corner for an incoming one, ordered top,
/// right, bottom, left around the corner. Pure geometry so
/// the placement is unit-testable without a painter.
pub(crate) fn tail_points(rect: Rect, outgoing: bool) -> [Pos2; 4] {
    let cx = if outgoing { rect.right() } else { rect.left() };
    let cy = rect.top();
    let d = TAIL_HALF_DIAGONAL;
    [Pos2::new(cx, cy - d), Pos2::new(cx + d, cy), Pos2::new(cx, cy + d), Pos2::new(cx - d, cy)]
}

/// Paints the run-first tail in the bubble's own fill. The
/// tail takes no shadow: at this size the bubble's rect
/// shadow carries the depth on its own.
fn paint_bubble_tail(painter: &egui::Painter, rect: Rect, outgoing: bool, color: Color32) {
    painter.add(egui::Shape::convex_polygon(
        tail_points(rect, outgoing).to_vec(),
        color,
        egui::Stroke::NONE,
    ));
}

/// The bubble's share of the message-stream width.
const BUBBLE_SHARE: f32 = 0.72;

/// The widest a bubble may grow, however wide the stream gets.
const MAX_BUBBLE_W: f32 = 620.0;

/// Inner cards inside a bubble (the reply quote block, the link
/// embed, media placeholders) share one radius, stepped in from
/// the bubble radius by roughly the bubble's own padding.
pub(crate) const INNER_CARD_RADIUS: u8 = crate::theme::RADIUS_SMALL;

/// Inner-card text grammar: the quoted sender's name and the
/// embed's title are semibold at this size; their body text
/// (quoted text, embed description, poll options) is regular at
/// the same size, so every inner card reads as one system. The
/// size is the type scale's label step (TEXT_LABEL, 12).
pub(crate) const INNER_TITLE_SIZE: f32 = 12.0;
pub(crate) const INNER_BODY_SIZE: f32 = 12.0;

/// Body-text line height as a multiple of the font size: the
/// airier reading rhythm of the rounded-modern bubble.
const BODY_LEADING: f32 = 1.5;

/// Height of the wide link-embed image band.
const EMBED_WIDE_IMG_H: f32 = 118.0;

/// Horizontal room an inner card reserves around its text: the
/// 3 px accent bar, the gap after it, and the right padding.
const QUOTE_INSET: f32 = 18.0;
const EMBED_INSET: f32 = 18.0;

/// Width reserved for a link embed's thumbnail image while
/// the text block is first measured: the big-left thumbnail is
/// a square as tall as the text block, whose height is only
/// known after a first layout, so the measure pass reserves
/// this ceiling and then re-lays out at the exact side.
const EMBED_THUMB_RESERVE: f32 = 84.0;

/// The measured reply quote block: the ellipsized name and body
/// lines plus the block's natural width and painted height.
struct QuoteLayout {
    name: String,
    body: String,
    w: f32,
    h: f32,
}

/// The measured link embed card.
struct EmbedLayout {
    site: String,
    title: String,
    desc: String,
    text_h: f32,
    card_h: f32,
    natural_w: f32,
    thumb: bool,
    /// Side of the big-left thumbnail square (the text block's
    /// height, so the image fills the card's left edge).
    thumb_side: f32,
    wide: bool,
}

/// The inner-card fill: the bubble's own fill stepped one shade
/// by the theme's pressed step (darker on dark fills, lighter
/// on light ones), always flat. Quote blocks, link embeds and
/// poll tracks all derive from the bubble this way, never from
/// a panel token, so an inner card belongs to its bubble in
/// both colour schemes.
pub(crate) fn inner_card_fill(t: Tokens, mine: bool) -> Color32 {
    rgb(core::theme::pressed_step(if mine { t.bubble_out } else { t.bubble_in }))
}

/// The fill for an element resting on an inner card: the
/// bubble's fill stepped twice, so a disc or chip on a card
/// keeps the same one-step relation to its parent that the
/// card keeps to the bubble.
pub(crate) fn on_card_fill(t: Tokens, mine: bool) -> Color32 {
    let base = if mine { t.bubble_out } else { t.bubble_in };
    rgb(core::theme::pressed_step(core::theme::pressed_step(base)))
}

/// The site name shown on a link embed: the URL's host with any
/// "www." prefix dropped ("blog.example.com" from
/// "https://blog.example.com/guide"). Falls back to
/// the raw string when it has no host shape.
pub(crate) fn preview_site(url: &str) -> String {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme.split('/').next().unwrap_or(after_scheme);
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// Truncates `text` to at most `max_lines` wrapped lines at
/// `wrap` width, ending the last line with an ellipsis when the
/// text had to be cut. Used by the quote block and the link
/// embed, whose blocks have a fixed line budget.
fn ellipsize_lines(ui: &egui::Ui, text: &str, font: FontId, wrap: f32, max_lines: usize) -> String {
    let rows = |s: &str| {
        ui.ctx()
            .fonts_mut(|f| f.layout(s.to_owned(), font.clone(), Color32::WHITE, wrap))
            .rows
            .len()
    };
    if rows(text) <= max_lines {
        return text.to_owned();
    }
    // The search itself (longest fitting prefix, grapheme-safe
    // cut, ellipsis appended) is the widgets module's one
    // implementation; this variant only supplies the measure:
    // the wrapped row count of the prefix with the ellipsis
    // counted in.
    crate::widgets::ellipsize_fit(text, |prefix| {
        let mut candidate = prefix.to_owned();
        candidate.push('\u{2026}');
        rows(&candidate) <= max_lines
    })
}

/// Deterministic avatar seed for a group sender's name (the
/// wrapping byte fold the live community derivation also uses),
/// so a sender wears the same disc color in every group.
fn sender_seed(name: &str) -> u8 {
    name.bytes().fold(0u8, u8::wrapping_add)
}

/// The hover chevron's rect: a 24 px square fully inside the
/// bubble's top-right corner, with a 6 px margin from the right
/// edge and 4 px from the top, so the button never straddles
/// the bubble edge. Shared by the paint and hit-test passes so
/// the button is exactly where it is drawn.
fn chevron_rect(rect: Rect) -> Rect {
    Rect::from_min_size(Pos2::new(rect.right() - 30.0, rect.top() + 4.0), Vec2::splat(24.0))
}

/// How far the chevron's corner fade reaches from the bubble's
/// top-right corner: 48 px left along the top edge, 32 px down
/// the right edge. The fade is the bubble's own fill, solid at
/// the corner and clear at those reaches, so whatever the
/// bubble carries at its corner (a long first line, a quote
/// card, a photo) dissolves under the chevron instead of being
/// cut by a hard disc of panel colour, the official client's
/// treatment. It is a legibility cue in the same sanctioned
/// category as the strip edge fades, never a surface fill.
const CHEVRON_FADE_W: f32 = 48.0;
const CHEVRON_FADE_H: f32 = 32.0;

/// The corner fade's alpha at `dx` px left of the bubble's
/// right edge and `dy` px below its top: full at the corner,
/// clear at the fade's reaches, the two ramps multiplied.
fn chevron_fade_alpha(dx: f32, dy: f32) -> f32 {
    (1.0 - (dx / CHEVRON_FADE_W).clamp(0.0, 1.0)) * (1.0 - (dy / CHEVRON_FADE_H).clamp(0.0, 1.0))
}

/// Paints the chevron's corner fade over the bubble `rect`:
/// a mesh fan from an interior hub to a boundary that follows
/// the bubble's top edge, its rounded corner (arc of
/// `corner_radius` px; 0 for a square corner, as on an album
/// tile away from the card's corner) and its right edge, each
/// vertex carrying the fade alpha for its position, all scaled
/// by the hover factor `f`.
fn paint_chevron_fade(
    painter: &egui::Painter,
    rect: Rect,
    fill: Color32,
    corner_radius: f32,
    f: f32,
) {
    let right = rect.right();
    let top = rect.top();
    // The patch never reaches past the bubble's own edges: on
    // a bubble narrower or shorter than the fade's reaches the
    // patch clamps to the bubble and the ramp rescales with it.
    let fw = CHEVRON_FADE_W.min(rect.width());
    let fh = CHEVRON_FADE_H.min(rect.height());
    let color = |dx: f32, dy: f32| {
        let a = chevron_fade_alpha(dx / fw * CHEVRON_FADE_W, dy / fh * CHEVRON_FADE_H) * f;
        Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), (255.0 * a) as u8)
    };
    let mut boundary: Vec<Pos2> =
        vec![Pos2::new(right - fw, top), Pos2::new(right - corner_radius, top)];
    if corner_radius > 0.0 {
        // The arc between the top edge and the right edge,
        // centred one radius in from both.
        let c = Pos2::new(right - corner_radius, top + corner_radius);
        for step in 1..4 {
            let ang = (step as f32 / 4.0) * std::f32::consts::FRAC_PI_2;
            boundary
                .push(Pos2::new(c.x + corner_radius * ang.sin(), c.y - corner_radius * ang.cos()));
        }
        boundary.push(Pos2::new(right, top + corner_radius));
    } else {
        boundary.push(Pos2::new(right, top));
    }
    boundary.push(Pos2::new(right, top + fh));
    boundary.push(Pos2::new(right - fw, top + fh));
    let hub = Pos2::new(right - fw * 0.5, top + fh * 0.5);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(hub, color(fw * 0.5, fh * 0.5));
    for p in &boundary {
        mesh.colored_vertex(*p, color(right - p.x, p.y - top));
    }
    for i in 0..boundary.len() {
        let next = (i + 1) % boundary.len();
        mesh.indices.extend([0, (i + 1) as u32, (next + 1) as u32]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// `c` at `f` of its own alpha (the chevron's fade-in).
fn faded(c: Color32, f: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        c.r(),
        c.g(),
        c.b(),
        (f32::from(c.a()) * f.clamp(0.0, 1.0)) as u8,
    )
}

/// Paints the link embed card at (x, y) with width `inner_w`, in
/// the shared inner-card grammar: the stepped fill, a 3 px
/// accent bar over the text block, the site line, the title and
/// the description. The preview image renders when the preview
/// carries one, in the reference's two forms: a wide image is
/// the full form, a band above the text; a small or square
/// image is the big-left form, a square at the card's left with
/// the text at its right. The image is the preview's
/// own picture (embedded by the sender's client); in demo mode
/// the bundled demo photo stands in for it. Previews without
/// image data render the text card alone. Nothing is fetched
/// here.
#[allow(clippy::too_many_arguments)]
fn paint_embed(
    ui: &egui::Ui,
    painter: &egui::Painter,
    e: &EmbedLayout,
    media: MediaCtx,
    x: f32,
    y: f32,
    inner_w: f32,
    t: Tokens,
    mine: bool,
) {
    let card = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, e.card_h));
    painter.rect_filled(card, CornerRadius::same(INNER_CARD_RADIUS), inner_card_fill(t, mine));
    let mut ty = y;
    if e.wide {
        // Full form: a wide image band across the card's top,
        // the text block below it. The band's backing is the
        // card's own fill, never a panel token: one inner card,
        // one parent.
        let img = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, EMBED_WIDE_IMG_H));
        painter.rect_filled(
            img,
            CornerRadius { nw: INNER_CARD_RADIUS, ne: INNER_CARD_RADIUS, se: 0, sw: 0 },
            inner_card_fill(t, mine),
        );
        if let Some(tex) = media.preview_thumb.or(media.photo) {
            painter.image(
                tex,
                img,
                Rect::from_min_max(Pos2::new(0.0, 0.30), Pos2::new(1.0, 0.70)),
                Color32::WHITE,
            );
        }
        ty += EMBED_WIDE_IMG_H;
    }
    // Big-left form: a small or square image fills the card's
    // left edge as a square the text block's height, and the
    // text sits at its right; the accent bar would collide
    // with the image, so this form carries no bar. Text-only
    // and full forms keep the bar over the text block.
    let text_x = if e.thumb {
        let thumb = Rect::from_min_size(Pos2::new(x, ty), Vec2::new(e.thumb_side, e.text_h));
        painter.rect_filled(
            thumb,
            CornerRadius { nw: INNER_CARD_RADIUS, ne: 0, se: 0, sw: INNER_CARD_RADIUS },
            inner_card_fill(t, mine),
        );
        if let Some(tex) = media.preview_thumb.or(media.photo) {
            painter.image(
                tex,
                thumb,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        x + e.thumb_side + 10.0
    } else {
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(x, ty), Vec2::new(3.0, e.text_h)),
            CornerRadius {
                nw: if e.wide { 0 } else { INNER_CARD_RADIUS },
                ne: 0,
                se: 0,
                sw: INNER_CARD_RADIUS,
            },
            rgb(t.accent),
        );
        x + 10.0
    };
    let text_w = inner_w - EMBED_INSET - if e.thumb { e.thumb_side + 8.0 } else { 0.0 };
    let secondary = rgb(t.text_secondary);
    let site_g = layout_text(ui, &e.site, FontId::proportional(10.0), rgb(t.text_faint), text_w);
    let site_h = site_g.size().y;
    painter.galley(Pos2::new(text_x, ty + 4.0), site_g, rgb(t.text_faint));
    let title_g = layout_text(
        ui,
        &e.title,
        crate::theme::semibold(INNER_TITLE_SIZE),
        rgb(t.text_primary),
        text_w,
    );
    let title_h = title_g.size().y;
    painter.galley(Pos2::new(text_x, ty + 4.0 + site_h), title_g, rgb(t.text_primary));
    let desc_g = layout_text(ui, &e.desc, FontId::proportional(INNER_BODY_SIZE), secondary, text_w);
    painter.galley(Pos2::new(text_x, ty + 4.0 + site_h + title_h), desc_g, secondary);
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
fn order_summary_line(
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

/// Reaction strip geometry: 18 px pills hang off the bubble's
/// bottom edge, the first row straddling it, with 5 px between
/// pills and an 8 px inset from the bubble's edges.
const REACTION_PILL_H: f32 = 18.0;
const REACTION_PILL_GAP: f32 = 5.0;
const REACTION_STRIP_INSET: f32 = 8.0;
/// Wrapped rows stack below the first at this pitch (the pill
/// plus a 4 px breathing gap).
const REACTION_ROW_PITCH: f32 = 22.0;

/// Lays reaction pills out along the strip: each pill's row
/// and its x offset from the strip's left edge, in order.
/// `max_w` is the widest a row may grow (the bubble's width
/// less the strip insets). A pill wider than `max_w` keeps a
/// row of its own rather than being split.
fn reaction_strip_layout(pill_widths: &[f32], max_w: f32) -> Vec<(usize, f32)> {
    let mut out = Vec::with_capacity(pill_widths.len());
    let mut row = 0;
    let mut x = 0.0;
    for &w in pill_widths {
        if x > 0.0 && x + w > max_w {
            row += 1;
            x = 0.0;
        }
        out.push((row, x));
        x += w + REACTION_PILL_GAP;
    }
    out
}

pub(crate) fn message_bubble(
    ui: &mut egui::Ui,
    msg: &Message,
    chat: &Chat,
    t: Tokens,
    media: MediaCtx,
    layout: BubbleLayout,
) -> Option<BubbleAction> {
    if msg.kind == MessageKind::System {
        // The stream intercepts system messages before this
        // renderer, but any other caller gets the same
        // centered system pill, never a bubble-shaped frame.
        crate::conversation::system_pill(
            ui,
            t,
            &core::bidi::display(&msg.body),
            rgb(t.text_secondary),
            false,
            crate::conversation::SystemPillKind::Event,
        );
        return None;
    }

    let mine = msg.is_mine();
    let pad_x = 8.0;
    // Vertical rhythm on the shared 4 px scale: the compact
    // pass (owner, 1 Dec 2026) takes the bubble padding back
    // to 6 px top and bottom; the earlier 8 px read airy next
    // to the tightened stream gaps.
    let pad_top = 6.0;
    let pad_bottom = 6.0;
    // The group avatar column comes off the row before the
    // bubble's own width share is measured, so an indented run
    // never pushes the bubble past the usual cap.
    let avatar_slot = if layout.avatar_column && !mine { AVATAR_SLOT } else { 0.0 };
    let max_bubble = ((ui.available_width() - avatar_slot) * BUBBLE_SHARE).min(MAX_BUBBLE_W);
    let inner_max = max_bubble - pad_x * 2.0;

    let body_font = FontId::proportional(15.0);
    let small_font = FontId::proportional(10.0);
    let text_color = rgb(t.text_primary);
    let secondary = rgb(t.text_secondary);
    // Mention color is the read-tick token in both modes.
    // The token already carries the mode-appropriate
    // blue, so no hard-coded light-mode value remains here.
    let mention_color = rgb(t.tick_read);

    // Grouping: the sender name belongs to the first message of
    // a sender group only, not to every bubble in the run.
    let show_sender =
        layout.group_first && !mine && chat.kind == ChatKind::Group && msg.sender.is_some();
    let sender_w = if show_sender {
        measure_text(ui, msg.sender.as_deref().unwrap_or(""), FontId::proportional(12.0))
    } else {
        0.0
    };
    // The reply quote block, in the shared inner-card grammar:
    // the quoted sender's name on one line (ellipsized) and the
    // quoted text on at most two lines (ellipsized), so the
    // block's height follows the lines it actually shows.
    let quote = match (&msg.quoted_sender, &msg.quoted_body) {
        (Some(qs), Some(qb)) => {
            let text_w = inner_max - QUOTE_INSET;
            let name = core::bidi::display(&crate::widgets::ellipsize(
                ui,
                qs,
                crate::theme::semibold(INNER_TITLE_SIZE),
                text_w,
            ));
            let body = core::bidi::display(&ellipsize_lines(
                ui,
                qb,
                FontId::proportional(INNER_BODY_SIZE),
                text_w,
                2,
            ));
            let name_g = layout_text(
                ui,
                &name,
                crate::theme::semibold(INNER_TITLE_SIZE),
                text_color,
                text_w,
            );
            let body_g =
                layout_text(ui, &body, FontId::proportional(INNER_BODY_SIZE), secondary, text_w);
            Some(QuoteLayout {
                w: name_g.size().x.max(body_g.size().x) + QUOTE_INSET,
                h: name_g.size().y + body_g.size().y + 9.0,
                name,
                body,
            })
        }
        _ => None,
    };
    let quote_w = quote.as_ref().map_or(0.0, |q| q.w);
    let quote_h = quote.as_ref().map_or(0.0, |q| q.h + 6.0);

    // The link embed card, same grammar: a site line, the title
    // on one line, the description on at most two. A wide image
    // adds a band above the text (the full form); a small or
    // square image becomes the big-left form, a square at the
    // card's left as tall as the text block, so its side is the
    // text height: the text is laid out once at the reserve
    // width to learn that height, then again at the exact
    // width the paint pass will give it.
    let embed = msg.link_preview.as_ref().map(|p| {
        let thumb = p.image == core::model::PreviewImage::Thumb;
        let wide = p.image == core::model::PreviewImage::Wide;
        let site = preview_site(&p.url);
        let mut reserve = if thumb { EMBED_THUMB_RESERVE } else { 0.0 };
        let mut text_h = 0.0;
        let mut natural_w = 0.0;
        for _ in 0..2 {
            let text_w = inner_max - EMBED_INSET - reserve;
            let title = core::bidi::display(&crate::widgets::ellipsize(
                ui,
                &p.title,
                crate::theme::semibold(INNER_TITLE_SIZE),
                text_w,
            ));
            let desc = core::bidi::display(&ellipsize_lines(
                ui,
                &p.description,
                FontId::proportional(INNER_BODY_SIZE),
                text_w,
                2,
            ));
            let site_g = layout_text(ui, &site, FontId::proportional(10.0), secondary, text_w);
            let title_g = layout_text(
                ui,
                &title,
                crate::theme::semibold(INNER_TITLE_SIZE),
                text_color,
                text_w,
            );
            let desc_g =
                layout_text(ui, &desc, FontId::proportional(INNER_BODY_SIZE), secondary, text_w);
            text_h = site_g.size().y + title_g.size().y + desc_g.size().y + 9.0;
            natural_w = site_g.size().x.max(title_g.size().x).max(desc_g.size().x) + EMBED_INSET;
            if thumb {
                natural_w += text_h + 8.0;
                reserve = text_h + 8.0;
            }
        }
        let text_w = inner_max - EMBED_INSET - reserve;
        let title = core::bidi::display(&crate::widgets::ellipsize(
            ui,
            &p.title,
            crate::theme::semibold(INNER_TITLE_SIZE),
            text_w,
        ));
        let desc = core::bidi::display(&ellipsize_lines(
            ui,
            &p.description,
            FontId::proportional(INNER_BODY_SIZE),
            text_w,
            2,
        ));
        EmbedLayout {
            card_h: text_h + if wide { EMBED_WIDE_IMG_H } else { 0.0 },
            natural_w: natural_w.min(inner_max),
            site,
            title,
            desc,
            text_h,
            thumb,
            thumb_side: if thumb { text_h } else { 0.0 },
            wide,
        }
    });

    // Delivery status shows inline in every chat, groups included,
    // the way WhatsApp renders own-message ticks in group bubbles.
    let ticks = tick_count(msg.delivery);
    let sending = msg.delivery == Some(Delivery::Sending);
    // A revoked message renders as the standard placeholder;
    // its body is never painted.
    let body_text: &str =
        if msg.deleted && !msg.deleted_by_sender { "This message was deleted" } else { &msg.body };
    // The display form of the body (core::bidi): reshaped
    // and visual-ordered for RTL text, byte-identical for
    // everything else. Every measure and paint pass below
    // uses this one string, so the passes always agree.
    let body_display = core::bidi::display(body_text);
    let body_text: &str = &body_display;
    let failed = msg.delivery == Some(Delivery::Failed);
    let meta_text = meta_display_text(failed, msg.edited, &msg.time);
    let meta_w = measure_text(ui, &meta_text, small_font.clone())
        + if msg.starred { 15.0 } else { 0.0 }
        + meta_glyph_reserve(sending, ticks);

    let mut content_w = sender_w.max(quote_w);
    let body_galley;
    let mut kind_h;
    // Photo and video tiles paint at the bubble's final inner
    // width, which is only known after the width pass below:
    // those arms record their caption here and their height is
    // settled once `inner_w` exists (see the fix-up after the
    // match). The bool is `is_video` (the tile's aspect source).
    let mut media_caption: Option<(String, bool)> = None;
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
        MessageKind::Text | MessageKind::System => {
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
        MessageKind::Document { name, size_bytes, page_count } => {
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
                &doc_sub_line(*size_bytes, *page_count, media.view_once, media.view_once_opened),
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
        MessageKind::Audio { secs, name, size_bytes } => {
            // An audio file's card: the document card's grammar
            // with a speaker disc, the format name over duration
            // and size. It is a file, not a voice note: no
            // waveform, no playback pill.
            let col_w =
                (inner_max - 2.0 * DOC_CARD_PAD_X - DOC_DISC - DOC_GAP - doc_dl_w(mine)).max(80.0);
            let name_g = layout_text(ui, name, crate::theme::semibold(15.0), text_color, col_w);
            let sub = audio_sub_line(*secs, *size_bytes);
            let size_g = layout_text(ui, &sub, FontId::proportional(12.0), secondary, col_w);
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
            for (label, votes) in options {
                let votes_w = measure_text(ui, &format!("{votes}"), FontId::proportional(12.0));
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
            start_time,
            end_time,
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
            let when = crate::live::fmt_event_when(*start_time, *end_time);
            // The metadata rows lay out at the final inner
            // width in the paint pass; grow the card to their
            // single-line widths (plus the icon indent and
            // slack, the location card's trick) so the measure
            // pass's wrap is the paint pass's wrap.
            let row_font = FontId::proportional(INNER_BODY_SIZE);
            content_w = content_w.max(measure_text(ui, &when, row_font.clone()) + 26.0);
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
            let when_h = event_row_h(ui, &when, inner_max - 20.0, text_color);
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
        MessageKind::Location { name, latitude, longitude } => {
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
            let coords = format!("{latitude:.5}, {longitude:.5}");
            let cw = measure_text(ui, &coords, FontId::proportional(12.0));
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
        MessageKind::Order { item_count, total_amount_1000, currency, status, .. } => {
            // The order card: a receipt disc, the title, and
            // the summary line (items, total, status). The
            // width follows the summary's measure so a long
            // total never wraps.
            body_galley = layout_text(ui, "", body_font.clone(), text_color, inner_max);
            let summary = order_summary_line(*item_count, *total_amount_1000, currency, status);
            let sw = measure_text(ui, &summary, FontId::proportional(12.0));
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
        MessageKind::Buttons { footer, buttons } => {
            body_galley = layout_text(ui, body_text, body_font.clone(), text_color, inner_max);
            let widest = buttons
                .iter()
                .map(|b| measure_text(ui, &b.text, FontId::proportional(15.0)))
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
        MessageKind::ListMsg { description, button_label, footer, sections } => {
            body_galley = layout_text(ui, body_text, body_font.clone(), text_color, inner_max);
            let desc_h = if description.is_empty() {
                0.0
            } else {
                layout_text(ui, description, FontId::proportional(12.0), text_color, inner_max)
                    .size()
                    .y
                    + 4.0
            };
            let widest = sections
                .iter()
                .flat_map(|s| &s.rows)
                .map(|r| measure_text(ui, &r.title, FontId::proportional(15.0)))
                .fold(0.0, f32::max);
            content_w = content_w.max(body_galley.size().x.max((widest + 24.0).min(inner_max)));
            // The block's elements are laid out at the width
            // the paint pass will give them: this arm's final
            // content width, capped at the bubble cap.
            let wrap_w = content_w.min(inner_max);
            kind_h = body_galley.size().y
                + desc_h
                + 6.0
                + list_block_h(ui, sections, button_label, footer, wrap_w, text_color, secondary);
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

    // WhatsApp puts the time inside the bubble's last text line when the
    // last line leaves room for it; otherwise the meta gets its own row.
    let last_line_w = body_galley.rows.last().map_or(0.0, |r| r.row.size.x);
    // Text bubbles keep the meta on the last line by widening the
    // bubble to fit it (WhatsApp's rule): a one-word message stays
    // one compact line instead of growing a second meta row.
    let meta_inline =
        matches!(msg.kind, MessageKind::Text) && last_line_w + meta_w + 14.0 <= inner_max;
    if meta_inline {
        content_w = content_w.max(last_line_w + meta_w + 14.0);
    } else {
        content_w = content_w.max(meta_w + 6.0);
    }
    let bubble_w = (content_w + pad_x * 2.0).clamp(84.0, max_bubble);
    let inner_w = bubble_w - pad_x * 2.0;

    // Photo and video heights settle here, at the width the
    // paint pass actually draws the tile and caption at. The
    // measure arms used to size both at the pre-clamp cap
    // width: a caption that wrapped to more lines at the
    // tile's real width ran under the timestamp row, and a
    // tile widened by a quote outgrew its reserved height.
    if let Some((caption, is_video)) = &media_caption {
        let aspect = if *is_video { media.video_aspect } else { media.photo_aspect };
        let caption_h = if caption.is_empty() {
            0.0
        } else {
            crate::markdown::galley_leading_for(
                ui,
                msg.id,
                caption,
                crate::theme::TEXT_BODY,
                text_color,
                rgb(t.bg_panel_alt),
                mention_color,
                inner_w,
                Some(crate::theme::TEXT_BODY * BODY_LEADING),
            )
            .size()
            .y + 4.0
        };
        kind_h = photo_tile_h(aspect, inner_w) + caption_h;
    }

    let sender_h = if show_sender { 20.0 } else { 0.0 };
    let meta_h = if meta_inline { 3.0 } else { 16.0 };
    // The label strip rides under the content, above the
    // meta row: 30 px when the message carries tags (the
    // 24 px chip-height tag plus its breathing room).
    let strip_h = if media.tags.is_empty() { 0.0 } else { 30.0 };
    let bubble_h = pad_top + sender_h + quote_h + kind_h + strip_h + meta_h + pad_bottom;

    let align_layout =
        if mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
    let mut action = None;
    // Rows the reaction strip wraps into, learned by the
    // paint pass; extra rows reserve their height below.
    let mut reaction_rows = 1usize;
    ui.with_layout(align_layout, |ui| {
        // Every bubble senses clicks: primary drives voice /
        // view-once / poll voting, secondary opens the context menu.
        // The allocation covers the avatar column too; the bubble
        // itself starts after it, and every paint/hit coordinate
        // below is relative to the bubble rect.
        let (alloc, response) =
            ui.allocate_exact_size(Vec2::new(avatar_slot + bubble_w, bubble_h), Sense::click());
        let rect = Rect::from_min_size(
            Pos2::new(alloc.left() + avatar_slot, alloc.top()),
            Vec2::new(bubble_w, bubble_h),
        );
        if response.secondary_clicked() && msg.kind != MessageKind::System {
            action = Some(BubbleAction::ContextMenu(msg.id));
        } else if response.clicked() {
            // The hover chevron in the bubble's top-right corner
            // opens the context menu, like the secondary click;
            // it wins over the kind-specific click targets.
            if response.interact_pointer_pos().is_some_and(|p| chevron_rect(rect).contains(p)) {
                action = Some(BubbleAction::ContextMenu(msg.id));
            }
            if action.is_none() {
                action = match msg.kind {
                    MessageKind::Voice { .. }
                        if media.view_once
                            && media.view_once_unavailable
                            && !media.view_once_opened =>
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
                    MessageKind::Sticker
                        if media.sticker_tile == crate::media::PhotoTile::Failed =>
                    {
                        Some(BubbleAction::RetrySticker(msg.id))
                    }
                    MessageKind::Location { latitude, longitude, .. } => {
                        Some(BubbleAction::OpenLocation(latitude, longitude))
                    }
                    MessageKind::Image { view_once: true, .. }
                    | MessageKind::Video { view_once: true, .. }
                        if !media.view_once_opened && !media.view_once_unavailable =>
                    {
                        Some(BubbleAction::OpenViewOnce(msg.id))
                    }
                    MessageKind::Image { view_once: false, .. } => {
                        Some(BubbleAction::OpenPhoto(msg.id))
                    }
                    MessageKind::Order { .. } => Some(BubbleAction::OpenOrder(msg.id)),
                    MessageKind::Poll { ref options, .. } => {
                        // Rows start below the question galley;
                        // each row is as tall as its label's
                        // wrap (the measure and paint passes'
                        // shared heights), so a tap lands on
                        // the option it visually hit.
                        response.interact_pointer_pos().and_then(|pos| {
                            let mut row_top = rect.top()
                                + pad_top
                                + sender_h
                                + quote_h
                                + body_galley.size().y
                                + 8.0;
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
                            let top = rect.top()
                                + pad_top
                                + sender_h
                                + quote_h
                                + body_galley.size().y
                                + 6.0;
                            if pos.y < top {
                                return None;
                            }
                            let idx =
                                ((pos.y - top) / (INTERACTIVE_CHIP_H + INTERACTIVE_GAP)) as usize;
                            let within =
                                pos.y - top - idx as f32 * (INTERACTIVE_CHIP_H + INTERACTIVE_GAP);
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
                    MessageKind::ListMsg {
                        ref description,
                        ref button_label,
                        ref sections,
                        ..
                    } if !mine => {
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
                        start_time,
                        end_time,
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
                            let when = crate::live::fmt_event_when(start_time, end_time);
                            let when_h = event_row_h(ui, &when, inner_w - 20.0, text_color);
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
                                if pos.y >= link_top
                                    && pos.y < link_top + link_h
                                    && pos.x >= content_x
                                {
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
                                    if pos.x >= content_x + inner_w - 26.0
                                        && pos.x < content_x + inner_w
                                    {
                                        return Some(BubbleAction::EventGuests(msg.id, 1));
                                    }
                                }
                            }
                            None
                        })
                    }
                    _ => None,
                };
            }
        }
        // The painter is cloned, not borrowed: the media
        // tiles below hand the ui to a child for the shared
        // loading spinner while the painter is still in use.
        // Call sites take a reference, so the clone is
        // immediately shadowed by one.
        let painter = ui.painter().clone();
        let painter = &painter;
        let bubble_fill = if mine { t.bubble_out } else { t.bubble_in };
        let bubble_color = rgb(bubble_fill);
        // Depth is the fill step plus the theme's emboss
        // treatment (design standard section 1): the stamped
        // soft under-shadow and the hairline top edge, both
        // derived from the treatment the token set carries.
        painter.add(egui::Shape::Rect(
            crate::theme::bubble_shadow(t).as_shape(rect, CornerRadius::same(BUBBLE_RADIUS)),
        ));
        painter.rect_filled(rect, CornerRadius::same(BUBBLE_RADIUS), bubble_color);
        // The first bubble of a sender run carries the tail at
        // its top speaker-side corner, in the bubble's own
        // fill, inside the bubble's existing footprint.
        // Stickers never carry one: in the official client a
        // sticker is bare artwork with no bubble silhouette to
        // grow a tail from.
        if layout.group_first && msg.kind != MessageKind::Sticker {
            paint_bubble_tail(painter, rect, mine, bubble_color);
        }
        crate::theme::paint_raised_edge(painter, rect, BUBBLE_RADIUS, t, bubble_fill);

        // Group sender avatar: the column is reserved for every
        // incoming bubble of the run, but the disc paints only
        // under the run's last bubble, bottom-aligned with it,
        // the way WhatsApp anchors the sender's avatar.
        if layout.show_avatar && !mine {
            let center = Pos2::new(alloc.left() + 14.0, rect.bottom() - 14.0);
            match (msg.sender.as_deref(), media.sender_photo) {
                (Some(_), Some(tex)) => {
                    crate::widgets::paint_photo_avatar(painter, center, 13.0, tex)
                }
                (Some(name), None) => {
                    crate::widgets::paint_avatar(painter, center, 13.0, false, sender_seed(name))
                }
                (None, _) => crate::widgets::paint_avatar(painter, center, 13.0, false, 0),
            }
        }

        let x = rect.left() + pad_x;
        let mut y = rect.top() + pad_top;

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
            painter.rect_filled(
                block,
                CornerRadius::same(INNER_CARD_RADIUS),
                inner_card_fill(t, mine),
            );
            painter.rect_filled(
                Rect::from_min_size(block.min, Vec2::new(3.0, block.height())),
                CornerRadius { nw: INNER_CARD_RADIUS, ne: 0, se: 0, sw: INNER_CARD_RADIUS },
                qs_color,
            );
            let text_w = inner_w - QUOTE_INSET;
            let name_g = layout_text(
                ui,
                &q.name,
                crate::theme::semibold(INNER_TITLE_SIZE),
                qs_color,
                text_w,
            );
            let name_h = name_g.size().y;
            painter.galley(Pos2::new(x + 10.0, y + 4.0), name_g, qs_color);
            let body_g2 =
                layout_text(ui, &q.body, FontId::proportional(INNER_BODY_SIZE), secondary, text_w);
            painter.galley(Pos2::new(x + 10.0, y + 4.0 + name_h), body_g2, secondary);
            y += quote_h;
        }

        // The tag strip paints after the kind content; the
        // embed paint below may consume `media`, so the tags
        // are cloned out first.
        let msg_tags = media.tags.clone();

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
            MessageKind::Text | MessageKind::System => {
                // The link embed rides above the body text, the
                // way Telegram stacks it: the card is the
                // message's headline, the text its caption.
                if let Some(e) = &embed {
                    paint_embed(ui, painter, e, media, x, y, inner_w, t, mine);
                    y += e.card_h + 6.0;
                }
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
                crate::conversation::selection::register(
                    ui,
                    msg.id,
                    &g,
                    Pos2::new(x, y),
                    body_text,
                );
                painter.galley(Pos2::new(x, y), g, text_color);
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
                let tex = if media.view_once_unavailable {
                    None
                } else {
                    media.photo_thumb.or(media.photo)
                };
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
                            let mut slot =
                                ui.new_child(egui::UiBuilder::new().max_rect(disc_rect).layout(
                                    Layout::centered_and_justified(egui::Direction::TopDown),
                                ));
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
                            if playing {
                                crate::icons::Icon::Pause
                            } else {
                                crate::icons::Icon::Play
                            },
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
                        action =
                            Some(BubbleAction::SeekVoice(msg.id, voice_seek_fraction(wave, p.x)));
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
                    let g = layout_text(
                        ui,
                        label,
                        FontId::proportional(12.0),
                        text_color,
                        VOICE_PILL_W,
                    );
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
            MessageKind::Document { name, size_bytes, page_count } => {
                // The document card: one inner card inside the
                // bubble, the document's own preview banner at
                // the card's top when it embedded one, then the
                // icon disc, name over the sub-line, download
                // chip on received files, caption below the
                // card. Geometry matches the measure pass.
                let has_thumb = media.document_thumb.is_some();
                let card =
                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, doc_card_h(has_thumb)));
                painter.rect_filled(
                    card,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    inner_card_fill(t, mine),
                );
                if let Some(tex) = media.document_thumb {
                    let banner =
                        Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, DOC_THUMB_H));
                    painter.rect_filled(
                        banner,
                        CornerRadius { nw: INNER_CARD_RADIUS, ne: INNER_CARD_RADIUS, se: 0, sw: 0 },
                        inner_card_fill(t, mine),
                    );
                    painter.image(
                        tex,
                        banner,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                let row_x = x + DOC_CARD_PAD_X;
                let row_w = inner_w - 2.0 * DOC_CARD_PAD_X;
                let row_y =
                    y + if has_thumb { DOC_THUMB_H + DOC_CARD_PAD_Y } else { DOC_CARD_PAD_Y };
                let disc = Rect::from_min_size(
                    Pos2::new(row_x, row_y + (DOC_ROW_H - DOC_DISC) / 2.0),
                    Vec2::splat(DOC_DISC),
                );
                painter.rect_filled(disc, CornerRadius::same(12), on_card_fill(t, mine));
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::Document,
                    disc.center(),
                    crate::icons::SIZE_CONTROL,
                    rgb(t.accent),
                    rgb(t.bg_panel_alt),
                );
                let col_x = row_x + DOC_DISC + DOC_GAP;
                let col_w = (row_w - DOC_DISC - DOC_GAP - doc_dl_w(mine)).max(60.0);
                let name_g = layout_text(ui, name, crate::theme::semibold(15.0), text_color, col_w);
                painter.galley(Pos2::new(col_x, row_y + 5.0), name_g.clone(), text_color);
                let size_g = layout_text(
                    ui,
                    &doc_sub_line(
                        *size_bytes,
                        *page_count,
                        media.view_once,
                        media.view_once_opened,
                    ),
                    FontId::proportional(12.0),
                    secondary,
                    col_w,
                );
                painter.galley(
                    Pos2::new(col_x, row_y + 5.0 + name_g.size().y + 1.0),
                    size_g,
                    secondary,
                );
                if !mine && !media.view_once {
                    let dl = doc_dl_rect(row_x, row_y, row_w);
                    let resp = ui
                        .interact(dl, egui::Id::unique(("doc_dl", msg.id)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    // The disc's hover and pressed steps crossfade
                    // through the shared factors like every other
                    // control, instead of snapping between fills.
                    let hov = crate::anim::hover_factor(ui, ("doc_dl", msg.id), resp.hovered());
                    let press = crate::anim::press_factor(
                        ui,
                        ("doc_dl", msg.id),
                        resp.is_pointer_button_down_on(),
                    );
                    // The chip's steps derive from the card
                    // fill it rests on, never from a panel
                    // token.
                    let dl_base = core::theme::pressed_step(core::theme::pressed_step(if mine {
                        t.bubble_out
                    } else {
                        t.bubble_in
                    }));
                    let fill = rgb(core::theme::mix(
                        core::theme::mix(dl_base, core::theme::hover_step(dl_base), hov),
                        core::theme::pressed_step(dl_base),
                        press,
                    ));
                    painter.circle_filled(dl.center(), DOC_DL / 2.0, fill);
                    if media.downloading {
                        // In flight: the shared spinner, same as
                        // the voice chip.
                        let slot_rect = Rect::from_center_size(dl.center(), Vec2::splat(DOC_DL));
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
                if !msg.body.is_empty() && msg.body != *name {
                    let g = layout_text(ui, &msg.body, body_font.clone(), text_color, inner_w);
                    paint_caption_galley(
                        ui,
                        painter,
                        msg.id,
                        &g,
                        Pos2::new(x, y + doc_card_h(has_thumb) + 4.0),
                        &msg.body,
                        text_color,
                        &t,
                    );
                }
            }
            MessageKind::Audio { secs, name, size_bytes } => {
                // The audio file card: the document card's
                // grammar with a speaker disc and duration +
                // size under the format name, inside the same
                // one inner card. Geometry matches the measure
                // pass.
                let card =
                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, doc_card_h(false)));
                painter.rect_filled(
                    card,
                    CornerRadius::same(INNER_CARD_RADIUS),
                    inner_card_fill(t, mine),
                );
                let row_x = x + DOC_CARD_PAD_X;
                let row_w = inner_w - 2.0 * DOC_CARD_PAD_X;
                let row_y = y + DOC_CARD_PAD_Y;
                let disc = Rect::from_min_size(
                    Pos2::new(row_x, row_y + (DOC_ROW_H - DOC_DISC) / 2.0),
                    Vec2::splat(DOC_DISC),
                );
                painter.rect_filled(disc, CornerRadius::same(12), on_card_fill(t, mine));
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::VolumeUp,
                    disc.center(),
                    crate::icons::SIZE_CONTROL,
                    rgb(t.accent),
                    rgb(t.bg_panel_alt),
                );
                let col_x = row_x + DOC_DISC + DOC_GAP;
                let col_w = (row_w - DOC_DISC - DOC_GAP - doc_dl_w(mine)).max(60.0);
                let name_g = layout_text(ui, name, crate::theme::semibold(15.0), text_color, col_w);
                painter.galley(Pos2::new(col_x, row_y + 5.0), name_g.clone(), text_color);
                let size_g = layout_text(
                    ui,
                    &audio_sub_line(*secs, *size_bytes),
                    FontId::proportional(12.0),
                    secondary,
                    col_w,
                );
                painter.galley(
                    Pos2::new(col_x, row_y + 5.0 + name_g.size().y + 1.0),
                    size_g,
                    secondary,
                );
                if !mine && !media.view_once {
                    let dl = doc_dl_rect(row_x, row_y, row_w);
                    let resp = ui
                        .interact(dl, egui::Id::unique(("doc_dl", msg.id)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    // The disc's hover and pressed steps crossfade
                    // through the shared factors like every other
                    // control, instead of snapping between fills.
                    let hov = crate::anim::hover_factor(ui, ("doc_dl", msg.id), resp.hovered());
                    let press = crate::anim::press_factor(
                        ui,
                        ("doc_dl", msg.id),
                        resp.is_pointer_button_down_on(),
                    );
                    // The chip's steps derive from the card
                    // fill it rests on, never from a panel
                    // token.
                    let dl_base = core::theme::pressed_step(core::theme::pressed_step(if mine {
                        t.bubble_out
                    } else {
                        t.bubble_in
                    }));
                    let fill = rgb(core::theme::mix(
                        core::theme::mix(dl_base, core::theme::hover_step(dl_base), hov),
                        core::theme::pressed_step(dl_base),
                        press,
                    ));
                    painter.circle_filled(dl.center(), DOC_DL / 2.0, fill);
                    if media.downloading {
                        let slot_rect = Rect::from_center_size(dl.center(), Vec2::splat(DOC_DL));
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
            }
            MessageKind::Poll { question, options, my_votes, .. } => {
                let g = layout_text(ui, question, body_font.clone(), text_color, inner_w);
                painter.galley(Pos2::new(x, y), g, text_color);
                let mut oy = y + body_galley.size().y + 8.0;
                // u64: the backend clamps each option count
                // to u32::MAX on its own, so a plain u32 sum
                // of two wire-max options overflows.
                let total: u64 = options.iter().map(|o| u64::from(o.1)).sum::<u64>().max(1);
                for (opt_idx, (label, votes)) in options.iter().enumerate() {
                    painter.rect_stroke(
                        Rect::from_min_size(Pos2::new(x, oy + 2.0), Vec2::splat(13.0)),
                        CornerRadius::same(4),
                        Stroke::new(1.2_f32, secondary),
                        egui::StrokeKind::Inside,
                    );
                    // An option the user voted for carries the
                    // icon font's check inside its box, the same
                    // mark the rest of the app uses.
                    if my_votes.contains(&opt_idx) {
                        crate::icons::draw(
                            painter,
                            crate::icons::Icon::Check,
                            Pos2::new(x + 6.5, oy + 8.5),
                            crate::icons::SIZE_BADGE,
                            rgb(t.accent),
                            bubble_color,
                        );
                    }
                    let g = layout_text(
                        ui,
                        label,
                        FontId::proportional(INNER_BODY_SIZE),
                        text_color,
                        inner_w - 60.0,
                    );
                    let label_h = g.size().y;
                    painter.galley(Pos2::new(x + 21.0, oy), g, text_color);
                    let vt = format!("{votes}");
                    let vw = measure_text(ui, &vt, FontId::proportional(12.0));
                    let g = layout_text(ui, &vt, FontId::proportional(12.0), secondary, 40.0);
                    painter.galley(Pos2::new(x + inner_w - vw, oy + 1.0), g, secondary);
                    // The bar rides under the label's last line,
                    // however many lines the label wrapped to:
                    // the same row height the measure pass
                    // reserved (see poll_option_row_h).
                    let bar = Rect::from_min_size(
                        Pos2::new(x + 21.0, oy + label_h + 5.0),
                        Vec2::new(inner_w - 21.0, 4.0),
                    );
                    painter.rect_filled(bar, CornerRadius::same(2), inner_card_fill(t, mine));
                    let mut fill = bar;
                    fill.set_width(bar.width() * (*votes as f32 / total as f32));
                    painter.rect_filled(fill, CornerRadius::same(2), rgb(t.accent));
                    oy += poll_option_row_h(label_h);
                }
            }
            MessageKind::Event {
                name,
                description,
                start_time,
                end_time,
                location,
                join_link,
                scheduled_call,
                extra_guests,
                canceled,
                my_rsvp,
                going,
                maybe,
                not_going,
            } => {
                // Event card: name, when, where, description,
                // join link, tallies, then the RSVP row (my
                // answer is the card's primary action, like a
                // poll's options) and the guest stepper when the
                // event allows extra guests and I am going. A
                // canceled event paints its state instead of the
                // controls. All offsets follow the shared
                // layout formula in `event_card_h`.
                let g = layout_text(
                    ui,
                    &core::bidi::display(name),
                    body_font.clone(),
                    text_color,
                    inner_w,
                );
                painter.galley(Pos2::new(x, y), g, text_color);
                let mut cy = y + body_galley.size().y + 6.0;
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::CalendarMonth,
                    Pos2::new(x + 7.0, cy + 9.0),
                    crate::icons::SIZE_BADGE,
                    secondary,
                    bubble_color,
                );
                let when = crate::live::fmt_event_when(*start_time, *end_time);
                let g = layout_text(
                    ui,
                    &when,
                    FontId::proportional(INNER_BODY_SIZE),
                    secondary,
                    inner_w - 20.0,
                );
                let when_h = (g.size().y + 2.0).max(EVENT_LINE_H);
                painter.galley(Pos2::new(x + 20.0, cy + 2.0), g, secondary);
                cy += when_h;
                if !location.is_empty() {
                    let loc = location;
                    cy += 2.0;
                    crate::icons::draw(
                        painter,
                        crate::icons::Icon::LocationOn,
                        Pos2::new(x + 7.0, cy + 9.0),
                        crate::icons::SIZE_BADGE,
                        secondary,
                        bubble_color,
                    );
                    let g = layout_text(
                        ui,
                        &core::bidi::display(loc),
                        FontId::proportional(INNER_BODY_SIZE),
                        secondary,
                        inner_w - 20.0,
                    );
                    let loc_h = (g.size().y + 2.0).max(EVENT_LINE_H);
                    painter.galley(Pos2::new(x + 20.0, cy + 2.0), g, secondary);
                    cy += loc_h;
                }
                let desc_h = event_desc_h(ui, description, inner_w, text_color);
                if desc_h > 0.0 {
                    cy += 6.0;
                    let g = layout_text(
                        ui,
                        &core::bidi::display(description),
                        FontId::proportional(INNER_BODY_SIZE),
                        text_color,
                        inner_w,
                    );
                    let clip = Rect::from_min_size(Pos2::new(x, cy), Vec2::new(inner_w, desc_h));
                    painter.with_clip_rect(clip).galley(Pos2::new(x, cy), g, text_color);
                    cy += desc_h;
                }
                if !join_link.is_empty() {
                    cy += 2.0;
                    let (icon, label) = if *scheduled_call {
                        (crate::icons::Icon::Videocam, crate::i18n::t("event.join_call"))
                    } else {
                        (crate::icons::Icon::Link, join_link.clone())
                    };
                    crate::icons::draw(
                        painter,
                        icon,
                        Pos2::new(x + 7.0, cy + 9.0),
                        crate::icons::SIZE_BADGE,
                        rgb(t.accent),
                        bubble_color,
                    );
                    let g = layout_text(
                        ui,
                        &label,
                        FontId::proportional(INNER_BODY_SIZE),
                        rgb(t.accent),
                        inner_w - 20.0,
                    );
                    let link_h = (g.size().y + 2.0).max(EVENT_LINE_H);
                    painter.galley(Pos2::new(x + 20.0, cy + 2.0), g, rgb(t.accent));
                    cy += link_h;
                }
                cy += 8.0;
                if *canceled {
                    let label = crate::i18n::t("event.canceled");
                    let g = layout_text(
                        ui,
                        &label,
                        FontId::proportional(INNER_BODY_SIZE),
                        rgb(t.danger),
                        inner_w,
                    );
                    painter.galley(Pos2::new(x, cy + 2.0), g, rgb(t.danger));
                } else {
                    let line = event_tally_line(*going, *maybe, *not_going);
                    let g = layout_text(
                        ui,
                        &line,
                        FontId::proportional(INNER_BODY_SIZE),
                        secondary,
                        inner_w,
                    );
                    painter.galley(Pos2::new(x, cy + 2.0), g, secondary);
                }
                cy += EVENT_LINE_H;
                if !*canceled {
                    cy += 8.0;
                    let bw = (inner_w - 12.0) / 3.0;
                    for (i, (label, value)) in [
                        (crate::i18n::t("event.going"), core::model::EventRsvp::Going),
                        (crate::i18n::t("event.maybe"), core::model::EventRsvp::Maybe),
                        (crate::i18n::t("event.not_going"), core::model::EventRsvp::NotGoing),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let bx = x + i as f32 * (bw + 6.0);
                        let btn =
                            Rect::from_min_size(Pos2::new(bx, cy), Vec2::new(bw, EVENT_RSVP_H));
                        let selected = *my_rsvp == Some(*value);
                        let (fill, fg) = if selected {
                            (rgb(t.accent), rgb(t.bg_panel))
                        } else {
                            (inner_card_fill(t, mine), text_color)
                        };
                        painter.rect_filled(btn, CornerRadius::same(INNER_CARD_RADIUS), fill);
                        let g = layout_text(ui, label, FontId::proportional(15.0), fg, bw);
                        painter.galley(
                            Pos2::new(
                                bx + (bw - g.size().x) / 2.0,
                                cy + (EVENT_RSVP_H - g.size().y) / 2.0,
                            ),
                            g,
                            fg,
                        );
                    }
                    cy += EVENT_RSVP_H;
                    if event_show_guests(*extra_guests, *my_rsvp, *canceled) {
                        cy += 6.0;
                        // Guest stepper: minus disc at the
                        // left edge, plus disc at the right
                        // (the click zones match), label and
                        // count between them.
                        painter.circle_filled(
                            Pos2::new(x + 13.0, cy + 12.0),
                            13.0,
                            inner_card_fill(t, mine),
                        );
                        crate::icons::draw(
                            painter,
                            crate::icons::Icon::Minus,
                            Pos2::new(x + 13.0, cy + 12.0),
                            crate::icons::SIZE_ROW,
                            text_color,
                            inner_card_fill(t, mine),
                        );
                        let label = crate::i18n::t("event.guests");
                        let g = layout_text(
                            ui,
                            &label,
                            FontId::proportional(INNER_BODY_SIZE),
                            secondary,
                            90.0,
                        );
                        painter.galley(Pos2::new(x + 34.0, cy + 3.0), g, secondary);
                        let count = format!("{}", layout.event_guests);
                        let cw = measure_text(ui, &count, FontId::proportional(15.0));
                        let g =
                            layout_text(ui, &count, FontId::proportional(15.0), text_color, 30.0);
                        painter.galley(Pos2::new(x + inner_w - 34.0 - cw, cy + 3.0), g, text_color);
                        painter.circle_filled(
                            Pos2::new(x + inner_w - 13.0, cy + 12.0),
                            13.0,
                            inner_card_fill(t, mine),
                        );
                        crate::icons::draw(
                            painter,
                            crate::icons::Icon::Plus,
                            Pos2::new(x + inner_w - 13.0, cy + 12.0),
                            crate::icons::SIZE_ROW,
                            text_color,
                            inner_card_fill(t, mine),
                        );
                    }
                }
            }
            MessageKind::Location { name, latitude, longitude } => {
                // Location card: the payload's own map snapshot
                // above the pin row when it carried one, then
                // pin + name + coordinates. Clicking the card
                // opens the coordinates externally (the click
                // arm is with the other bubble actions).
                let mut row_y = y;
                if let Some(tex) = media.location_thumb {
                    let banner = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, 100.0));
                    painter.rect_filled(
                        banner,
                        CornerRadius::same(INNER_CARD_RADIUS),
                        rgb(t.bg_panel_alt),
                    );
                    painter.image(
                        tex,
                        banner,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    row_y += 106.0;
                }
                let cy = row_y + 21.0;
                // The pin disc is an inner element of this
                // bubble, so it takes the bubble's own inner
                // step like the document disc, not a panel
                // token.
                painter.circle_filled(Pos2::new(x + 15.0, cy), 13.0, inner_card_fill(t, mine));
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::LocationOn,
                    Pos2::new(x + 15.0, cy),
                    crate::icons::SIZE_MENU,
                    text_color,
                    inner_card_fill(t, mine),
                );
                let title = if name.is_empty() { "Location" } else { name.as_str() };
                let g = layout_text(ui, title, body_font.clone(), text_color, inner_w - 34.0);
                let title_h = g.size().y;
                painter.galley(Pos2::new(x + 34.0, row_y + 2.0), g, text_color);
                let coords = format!("{latitude:.5}, {longitude:.5}");
                let g =
                    layout_text(ui, &coords, FontId::proportional(12.0), secondary, inner_w - 34.0);
                painter.galley(Pos2::new(x + 34.0, row_y + 2.0 + title_h), g, secondary);
            }
            MessageKind::Contact { name, phone } => {
                // Render-only contact card: the contact's default
                // avatar + name + number.
                let cy = y + 21.0;
                crate::widgets::paint_avatar(
                    painter,
                    Pos2::new(x + 15.0, cy),
                    13.0,
                    false,
                    sender_seed(name),
                );
                let g = layout_text(ui, name, body_font.clone(), text_color, inner_w - 40.0);
                let name_h = g.size().y;
                painter.galley(Pos2::new(x + 36.0, y + 2.0), g, text_color);
                let g =
                    layout_text(ui, phone, FontId::proportional(12.0), secondary, inner_w - 40.0);
                painter.galley(Pos2::new(x + 36.0, y + 2.0 + name_h), g, secondary);
            }
            MessageKind::Order { item_count, total_amount_1000, currency, status, .. } => {
                // The order card, mirroring the contact card's
                // anatomy: a disc with the receipt glyph, the
                // title, and the summary line under it. The
                // whole bubble is the click target (the click
                // pass opens the details dialog).
                let cy = y + 21.0;
                painter.circle_filled(Pos2::new(x + 15.0, cy), 13.0, rgb(t.accent));
                crate::icons::draw(
                    painter,
                    crate::icons::Icon::Receipt,
                    Pos2::new(x + 15.0, cy),
                    14.0,
                    rgb(t.bg_panel),
                    rgb(t.accent),
                );
                let g = layout_text(
                    ui,
                    &crate::i18n::t("business.order"),
                    body_font.clone(),
                    text_color,
                    inner_w - 40.0,
                );
                painter.galley(Pos2::new(x + 36.0, y + 2.0), g, text_color);
                let summary = order_summary_line(*item_count, *total_amount_1000, currency, status);
                let g = layout_text(
                    ui,
                    &summary,
                    FontId::proportional(12.0),
                    secondary,
                    inner_w - 40.0,
                );
                painter.galley(Pos2::new(x + 36.0, y + 22.0), g, secondary);
            }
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
                    let card_rect =
                        Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(150.0, card_h));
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
                        let g = layout_text(
                            ui,
                            &card.title,
                            FontId::proportional(12.0),
                            text_color,
                            134.0,
                        );
                        title_h = g.size().y;
                        painter.galley(Pos2::new(cx + 8.0, cy + 7.0), g, text_color);
                    }
                    if !card.body.is_empty() {
                        let g = layout_text(
                            ui,
                            &card.body,
                            FontId::proportional(12.0),
                            secondary,
                            134.0,
                        );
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
                        let label =
                            ellipsize_lines(ui, button, FontId::proportional(12.0), 118.0, 1);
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
                crate::conversation::selection::register(
                    ui,
                    msg.id,
                    &g,
                    Pos2::new(x, y),
                    body_text,
                );
                painter.galley(Pos2::new(x, y), g, text_color);
                let mut cy = y + body_h + 6.0;
                for button in buttons {
                    let chip = Rect::from_min_size(
                        Pos2::new(x, cy),
                        Vec2::new(inner_w, INTERACTIVE_CHIP_H),
                    );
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
                    let g = layout_text(
                        ui,
                        footer,
                        FontId::proportional(12.0),
                        rgb(t.text_faint),
                        inner_w,
                    );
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
                crate::conversation::selection::register(
                    ui,
                    msg.id,
                    &g,
                    Pos2::new(x, y),
                    body_text,
                );
                painter.galley(Pos2::new(x, y), g, text_color);
                let mut cy = y + body_h;
                if !description.is_empty() {
                    let g = layout_text(
                        ui,
                        description,
                        FontId::proportional(12.0),
                        secondary,
                        inner_w,
                    );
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
                        painter.rect_filled(
                            row_rect,
                            CornerRadius::same(8),
                            inner_card_fill(t, mine),
                        );
                        painter.galley(Pos2::new(x + 8.0, cy + 3.0), title_g, text_color);
                        if let Some(g) = desc_g {
                            painter.galley(Pos2::new(x + 8.0, cy + 3.0 + title_h), g, secondary);
                        }
                        cy += h;
                    }
                }
                if !footer.is_empty() {
                    let g = layout_text(
                        ui,
                        footer,
                        FontId::proportional(12.0),
                        rgb(t.text_faint),
                        inner_w,
                    );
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
        }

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
            paint_clock(
                painter,
                Pos2::new(mx + clock_span() / 2.0, meta_y + 6.0),
                rgb(t.text_faint),
            );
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
    });
    // Wrapped reaction rows hang below the bubble past the
    // first row's overhang: reserve their height so what
    // follows clears the strip. The stream's reacted spacing
    // covers the first row, exactly as before.
    if reaction_rows > 1 {
        ui.add_space((reaction_rows - 1) as f32 * REACTION_ROW_PITCH);
    }
    action
}

/// Album geometry: two columns of tiles in one card, at most four
/// tiles shown, the rest behind a "+N" overlay on the last tile.
const ALBUM_TILE_W: f32 = 166.0;
const ALBUM_TILE_H: f32 = 124.0;
const ALBUM_GAP: f32 = 2.0;
const ALBUM_MAX_TILES: usize = 4;

/// The album caption's inset from the card's left and right
/// edges: the caption block is laid out this far inside the
/// card on both sides, so a wrapped line can never run into
/// the card's edge.
const ALBUM_CAPTION_INSET: f32 = 8.0;

/// The album grid's geometry in a stream of `avail_w`: the
/// tile size and the grid's total width. The grid obeys the
/// same cap as every other bubble (BUBBLE_SHARE of the stream
/// width, at most MAX_BUBBLE_W): at desktop widths the cap
/// never bites and the grid keeps its full size, and as the
/// stream narrows the tiles scale down keeping their aspect,
/// so the album shrinks with the window like a text bubble
/// instead of spanning the pane.
fn album_grid(avail_w: f32) -> (Vec2, f32) {
    let full_w = ALBUM_TILE_W * 2.0 + ALBUM_GAP;
    let grid_w = full_w.min((avail_w * BUBBLE_SHARE).min(MAX_BUBBLE_W)).max(0.0);
    let tile_w = ((grid_w - ALBUM_GAP) / 2.0).max(0.0);
    let tile_h = tile_w * ALBUM_TILE_H / ALBUM_TILE_W;
    (Vec2::new(tile_w, tile_h), grid_w)
}

/// Paints an album: consecutive photos/videos from one sender as a
/// single grid card, WhatsApp-style. Every shown tile opens its own
/// photo in the viewer; the first caption rides under the grid.
/// Reactions stay per message: the stream still draws the strips
/// for each item after the card.
pub(crate) fn message_album(
    ui: &mut egui::Ui,
    items: &[Message],
    t: Tokens,
    textures: &crate::extras::TextureCache<u64>,
    video_textures: &crate::extras::TextureCache<u64>,
    demo: Option<egui::TextureId>,
    group_first: bool,
) -> Vec<BubbleAction> {
    let mut actions = Vec::new();
    let mine = items.first().is_some_and(|m| m.is_mine());
    let shown = items.len().min(ALBUM_MAX_TILES);
    let rows = shown.div_ceil(2);
    // The grid is capped like any other bubble and hangs on
    // the sender's side of the stream: an outgoing album hugs
    // the right, an incoming one the left, the same two-sided
    // shape the bubbles keep (see message_bubble's layout).
    let (tile, grid_w) = album_grid(ui.available_width());
    let grid_h = rows as f32 * tile.y + (rows.saturating_sub(1)) as f32 * ALBUM_GAP;
    let caption = items.iter().find_map(|m| match &m.kind {
        MessageKind::Image { caption, .. } if !caption.is_empty() => Some((m.id, caption.clone())),
        _ => None,
    });
    let caption_galley = caption.as_ref().map(|(_, c)| {
        layout_text(
            ui,
            c,
            eframe::egui::FontId::proportional(15.0),
            rgb(t.text_primary),
            grid_w - ALBUM_CAPTION_INSET * 2.0,
        )
    });
    let card_h = grid_h + caption_galley.as_ref().map_or(0.0, |g| g.size().y + 8.0);
    let align_layout =
        if mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
    let mut card = Rect::NOTHING;
    ui.with_layout(align_layout, |ui| {
        let (alloc, _) = ui.allocate_exact_size(Vec2::new(grid_w, card_h), egui::Sense::hover());
        card = alloc;
    });
    let painter = ui.painter();
    let bubble_fill = if mine { t.bubble_out } else { t.bubble_in };
    let bubble_color = rgb(bubble_fill);
    // Borderless like every bubble (design standard section
    // 8): tone only, at the bubble radius. This album card kept
    // a frame stroke and a shadow call after the Phase 1 purge
    // because it paints through its own path.
    painter.rect_filled(card, eframe::egui::CornerRadius::same(BUBBLE_RADIUS), bubble_color);
    // An album card is a bubble: when it opens its sender run
    // it carries the same tail, at the same corner, as a
    // single-message bubble.
    if group_first {
        paint_bubble_tail(painter, card, mine, bubble_color);
    }
    for (i, item) in items.iter().take(shown).enumerate() {
        let row = (i / 2) as f32;
        let col = (i % 2) as f32;
        let rect = eframe::egui::Rect::from_min_size(
            Pos2::new(
                card.left() + col * (tile.x + ALBUM_GAP),
                card.top() + row * (tile.y + ALBUM_GAP),
            ),
            tile,
        );
        // A video cell paints its own thumbnail or the neutral
        // placeholder: the demo photo and the photo texture cache
        // belong to photos, and a video must never borrow them.
        // A real texture paints cover-cropped from its own
        // aspect, never stretched into the cell's shape.
        let tex = if matches!(item.kind, MessageKind::Video { .. }) {
            video_textures.get(&item.id).map(|h| (h.id(), h.size_vec2()))
        } else {
            textures
                .get(&item.id)
                .map(|h| (h.id(), h.size_vec2()))
                .or_else(|| demo.map(|id| (id, Vec2::splat(1.0))))
        };
        if let Some((tex, tex_size)) = tex {
            let uv = if tex_size.x == tex_size.y {
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0))
            } else {
                cover_uv(rect.size(), tex_size)
            };
            painter.image(tex, rect, uv, Color32::WHITE);
        } else {
            painter.rect_filled(rect, eframe::egui::CornerRadius::ZERO, rgb(t.bg_panel_alt));
        }
        // Videos wear the play disc; the "+N" overlay caps the grid.
        if let MessageKind::Video { .. } = &item.kind {
            let c = rect.center();
            painter.circle_filled(c, 14.0, rgb(t.accent));
            crate::icons::draw(
                painter,
                crate::icons::Icon::Play,
                c,
                crate::icons::SIZE_ROW,
                rgb(t.bg_panel),
                rgb(t.accent),
            );
        }
        if i == shown - 1 && items.len() > shown {
            painter.rect_filled(
                rect,
                eframe::egui::CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(10, 12, 14, 150),
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("+{}", items.len() - shown),
                eframe::egui::FontId::proportional(19.0),
                Color32::WHITE,
            );
        }
        // No hairline between tiles: resting surfaces carry no
        // frame stroke; the 2 px grid gap separates
        // the tiles on its own.
        let resp = ui
            .interact(rect, egui::Id::unique(("album_tile", item.id)), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        // The tile wears the same hover chevron as a bubble,
        // in its own top-right corner: the corner fade and
        // glyph a single photo gets, anchored on the tile (the
        // grid's top-right tile shares the card's rounded
        // corner, the rest are square). The chevron opens this
        // item's context menu, as a secondary click on the
        // tile does too; a primary click anywhere else on the
        // tile opens the photo.
        let chev = crate::anim::hover_factor(ui, ("album_chevron", item.id), resp.hovered());
        if chev > 0.01 {
            let corner = if i == 1 || shown == 1 { f32::from(BUBBLE_RADIUS) } else { 0.0 };
            paint_chevron_fade(painter, rect, bubble_color, corner, chev);
            crate::icons::draw(
                painter,
                crate::icons::Icon::ChevronDown,
                chevron_rect(rect).center(),
                crate::icons::SIZE_ROW,
                faded(rgb(t.text_primary), chev),
                bubble_color,
            );
        }
        if resp.clicked() {
            if resp.interact_pointer_pos().is_some_and(|p| chevron_rect(rect).contains(p)) {
                actions.push(BubbleAction::ContextMenu(item.id));
            } else {
                actions.push(BubbleAction::OpenPhoto(item.id));
            }
        } else if resp.secondary_clicked() {
            actions.push(BubbleAction::ContextMenu(item.id));
        }
    }
    if let (Some((caption_id, caption_text)), Some(g)) = (&caption, &caption_galley) {
        paint_caption_galley(
            ui,
            painter,
            *caption_id,
            g,
            Pos2::new(card.left() + ALBUM_CAPTION_INSET, card.top() + grid_h + 4.0),
            caption_text,
            rgb(t.text_primary),
            &t,
        );
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::{
        album_grid, carousel_block_h, chevron_fade_alpha, chevron_rect, clock_span, doc_card_h,
        doc_dl_rect, human_size, is_placeholder_time, list_row_h_for, meta_display_text,
        meta_glyph_reserve, poll_option_row_h, preview_site, reaction_strip_layout, tail_points,
        tick_span, view_once_special_size, voice_dl_rect, voice_pill_rect, voice_wave_rect,
        ALBUM_GAP, ALBUM_TILE_H, ALBUM_TILE_W, BUBBLE_RADIUS, BUBBLE_SHARE, CHEVRON_FADE_H,
        CHEVRON_FADE_W, CHEVRON_LANE, DOC_CARD_PAD_X, DOC_CARD_PAD_Y, DOC_ROW_H, DOC_THUMB_H,
        MAX_BUBBLE_W, META_GLYPH_SIZE, TAIL_HALF_DIAGONAL, VOICE_DL, VOICE_PILL_W,
    };
    use eframe::egui::{Pos2, Rect, Vec2};

    /// The sealed view-once special row wraps its sentence
    /// to two lines at the widest bubble width (never the
    /// old fixed 222 px media card, never taller), and to
    /// one line when the bubble is wide enough to hold it.
    #[test]
    fn view_once_special_row_wraps_to_two_lines_at_bubble_width() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let sentence = "View once photo. For your privacy, it opens only on your phone.";
        let mut at_cap = None;
        let mut wide = None;
        let mut out = ctx.run_ui(eframe::egui::RawInput::default(), |ui| {
            eframe::egui::CentralPanel::default().show(ui, |ui| {
                at_cap = Some(view_once_special_size(ui, sentence, 340.0));
                wide = Some(view_once_special_size(ui, sentence, 900.0));
            });
        });
        out.textures_delta.clear();
        let (cap_w, cap_h) = at_cap.expect("measured at the cap");
        assert!(cap_w <= 340.0, "the row fits the bubble cap, got {cap_w}");
        // Two lines of 15 px text plus the row's breathing
        // room: clearly more than one line, never three.
        assert!(cap_h > 30.0 && cap_h < 52.0, "two lines at the cap, got {cap_h}");
        let (wide_w, wide_h) = wide.expect("measured wide");
        assert!(wide_h < cap_h, "one line when wide ({wide_h} < {cap_h})");
        assert!(wide_w > cap_w, "the wide row is the sentence's natural width");
    }

    #[test]
    fn album_grid_keeps_its_full_size_at_desktop_widths() {
        // At any stream width where the bubble cap does not
        // bite (the two-pane chat column is never narrower
        // than 550), the grid is exactly the full-size grid:
        // the desktop framing is unchanged.
        let full_w = ALBUM_TILE_W * 2.0 + ALBUM_GAP;
        for avail in [490.0, 620.0, 900.0, 1600.0] {
            let (tile, grid_w) = album_grid(avail);
            assert_eq!(grid_w, full_w, "avail {avail}");
            assert_eq!(tile.x, ALBUM_TILE_W, "avail {avail}");
            assert!((tile.y - ALBUM_TILE_H).abs() < 0.01, "avail {avail}: tile {tile:?}");
        }
    }

    #[test]
    fn album_grid_shrinks_with_a_narrow_stream() {
        // A portrait phone-width stream (a 405-wide window
        // minus the stream's side margins): the grid takes
        // the bubble share of the stream, not its fixed full
        // width, and the tiles keep their aspect as they
        // shrink.
        let (tile, grid_w) = album_grid(385.0);
        assert_eq!(grid_w, 385.0 * BUBBLE_SHARE);
        assert!(grid_w < ALBUM_TILE_W * 2.0 + ALBUM_GAP);
        assert_eq!(tile.x, (grid_w - ALBUM_GAP) / 2.0);
        assert!((tile.y / tile.x - ALBUM_TILE_H / ALBUM_TILE_W).abs() < 0.001);
    }

    #[test]
    fn album_grid_never_spans_the_stream() {
        // Across the whole supported range, from below the
        // minimum window to very wide: the grid never exceeds
        // the bubble cap for the stream it sits in, and never
        // exceeds the stream itself.
        for avail in (120..=2000).step_by(20).map(|w| w as f32) {
            let (_, grid_w) = album_grid(avail);
            assert!(grid_w <= avail * BUBBLE_SHARE + 0.01, "avail {avail}: grid {grid_w}");
            assert!(grid_w <= MAX_BUBBLE_W, "avail {avail}: grid {grid_w}");
            assert!(grid_w <= avail, "avail {avail}: grid {grid_w}");
        }
    }

    #[test]
    fn bubble_radius_sits_on_the_small_step_of_the_radius_scale() {
        // The WhatsApp shape's modest radius: the canonical
        // scale's small step, not the retired 15 px exception.
        assert_eq!(BUBBLE_RADIUS, crate::theme::RADIUS_SMALL);
        assert_eq!(BUBBLE_RADIUS, 12);
    }

    #[test]
    fn tail_diamond_centers_on_the_speaker_side_top_corner() {
        let rect = Rect::from_min_max(Pos2::new(100.0, 50.0), Pos2::new(300.0, 110.0));
        for (outgoing, corner) in [(true, Pos2::new(300.0, 50.0)), (false, Pos2::new(100.0, 50.0))]
        {
            let pts = tail_points(rect, outgoing);
            // The diamond's centroid is the corner itself, and
            // every vertex sits exactly one half-diagonal away.
            let cx = pts.iter().map(|p| p.x).sum::<f32>() / 4.0;
            let cy = pts.iter().map(|p| p.y).sum::<f32>() / 4.0;
            assert_eq!(Pos2::new(cx, cy), corner);
            for p in pts {
                assert!((p.distance(corner) - TAIL_HALF_DIAGONAL).abs() < 0.001);
            }
            // Tip to tip the diamond spans the full diagonal on
            // both axes, and half of it overlaps the bubble: the
            // lowest vertex reaches half a diagonal below the
            // top edge, the highest the same above it.
            let top = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
            let bottom = pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
            assert_eq!(bottom - top, TAIL_HALF_DIAGONAL * 2.0);
            assert_eq!(top, rect.top() - TAIL_HALF_DIAGONAL);
            assert_eq!(bottom, rect.top() + TAIL_HALF_DIAGONAL);
        }
    }

    #[test]
    fn tail_diamond_overlaps_the_rounded_corner() {
        // The diamond must stay attached to the bubble: the
        // rounded corner's own diagonal point (where the fill
        // begins along the corner diagonal) has to lie inside
        // the diamond, or a notch of background opens between
        // the tail and the bubble along the diagonal.
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(220.0, 60.0));
        let inset = BUBBLE_RADIUS as f32 * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        for outgoing in [true, false] {
            let corner = if outgoing {
                Pos2::new(rect.right(), rect.top())
            } else {
                Pos2::new(rect.left(), rect.top())
            };
            let inward = if outgoing { -1.0 } else { 1.0 };
            let arc_point = Pos2::new(corner.x + inward * inset, corner.y + inset);
            let manhattan = (arc_point.x - corner.x).abs() + (arc_point.y - corner.y).abs();
            assert!(
                manhattan <= TAIL_HALF_DIAGONAL,
                "the corner arc point sits inside the tail diamond: {manhattan} <= {TAIL_HALF_DIAGONAL}"
            );
        }
    }

    #[test]
    fn tail_diamond_mirrors_between_directions() {
        let rect = Rect::from_min_max(Pos2::new(100.0, 50.0), Pos2::new(300.0, 110.0));
        let out = tail_points(rect, true);
        let inc = tail_points(rect, false);
        // Mirrored about the rect's vertical centerline: the
        // outgoing top vertex lands on the incoming top vertex,
        // and the side vertices swap.
        let mid_x = (rect.left() + rect.right()) / 2.0;
        let mirror = |p: Pos2| Pos2::new(2.0 * mid_x - p.x, p.y);
        assert_eq!(mirror(out[0]), inc[0]);
        assert_eq!(mirror(out[1]), inc[3]);
        assert_eq!(mirror(out[2]), inc[2]);
        assert_eq!(mirror(out[3]), inc[1]);
        // The tail never reaches past the corner's neighborhood:
        // every vertex stays within one half-diagonal of the
        // rect's horizontal span extended by that same amount.
        for p in inc.iter().chain(out.iter()) {
            assert!(p.x >= rect.left() - TAIL_HALF_DIAGONAL);
            assert!(p.x <= rect.right() + TAIL_HALF_DIAGONAL);
        }
    }

    #[test]
    fn file_card_insets_its_row_on_every_side() {
        // The plain card is the row plus the card's vertical
        // padding above and below; the preview card adds the
        // banner and one padding step under it.
        assert_eq!(doc_card_h(false), DOC_CARD_PAD_Y + DOC_ROW_H + DOC_CARD_PAD_Y);
        assert_eq!(doc_card_h(true), DOC_THUMB_H + DOC_CARD_PAD_Y + DOC_ROW_H + DOC_CARD_PAD_Y);
        // The download chip lands inside the card's padded row
        // area, never on the card's edge: with the row inset by
        // DOC_CARD_PAD_X the chip's right edge stops the same
        // distance short of the card's right edge.
        let row = doc_dl_rect(DOC_CARD_PAD_X, DOC_CARD_PAD_Y, 300.0 - 2.0 * DOC_CARD_PAD_X);
        assert_eq!(row.right(), 300.0 - DOC_CARD_PAD_X);
        assert!(row.top() >= DOC_CARD_PAD_Y && row.bottom() <= DOC_CARD_PAD_Y + DOC_ROW_H);
    }

    #[test]
    fn meta_glyphs_sit_at_the_row_size_with_matching_reserves() {
        assert_eq!(META_GLYPH_SIZE, 16.0);
        assert_eq!(tick_span(1), 18.0);
        assert_eq!(tick_span(2), 20.0);
        assert_eq!(clock_span(), 20.0);
        // The reserve is the span plus the same gap and slack
        // for every glyph state, so the painted glyph always
        // lands inside the measured meta width.
        assert_eq!(meta_glyph_reserve(true, 0), clock_span() + 7.5);
        assert_eq!(meta_glyph_reserve(false, 2), tick_span(2) + 7.5);
        assert_eq!(meta_glyph_reserve(false, 1), tick_span(1) + 7.5);
        assert_eq!(meta_glyph_reserve(false, 0), 0.0);
    }

    #[test]
    fn placeholder_time_never_reaches_the_meta_row() {
        assert!(is_placeholder_time("\u{2026}"));
        assert!(!is_placeholder_time("10:24"));
        // Sending: no text, the clock paints alone. Settled:
        // no text, the ticks paint alone.
        assert_eq!(meta_display_text(false, false, "\u{2026}"), "");
        // The prefixes survive on their own.
        assert_eq!(meta_display_text(true, false, "\u{2026}"), "Not sent");
        assert_eq!(meta_display_text(false, true, "\u{2026}"), "edited");
        // Real times pass through with their prefixes.
        assert_eq!(meta_display_text(false, false, "10:24"), "10:24");
        assert_eq!(meta_display_text(true, false, "10:24"), "Not sent  10:24");
        assert_eq!(meta_display_text(false, true, "10:24"), "edited  10:24");
    }

    #[test]
    fn poll_rows_grow_with_the_label_wrap() {
        // A one-line label keeps the historical 36 px row;
        // each wrapped line adds its full height so the vote
        // bar always clears the label's last line.
        assert_eq!(poll_option_row_h(17.0), 36.0);
        assert_eq!(poll_option_row_h(20.0), 36.0);
        assert_eq!(poll_option_row_h(34.0), 50.0);
        assert_eq!(poll_option_row_h(51.0), 67.0);
    }

    #[test]
    fn list_rows_grow_with_the_title_wrap() {
        // One-line rows keep their historical heights; a
        // wrapped title adds its full height so the
        // description always clears the title's last line.
        assert_eq!(list_row_h_for(17.0, 0.0), 26.0);
        assert_eq!(list_row_h_for(17.0, 14.0), 37.0);
        assert_eq!(list_row_h_for(34.0, 0.0), 40.0);
        assert_eq!(list_row_h_for(34.0, 14.0), 54.0);
    }

    #[test]
    fn carousel_block_heights_match_the_paint_stack() {
        assert_eq!(carousel_block_h(0), 0.0);
        assert_eq!(carousel_block_h(1), 15.0);
        assert_eq!(carousel_block_h(2), 32.0);
    }

    #[test]
    fn chevron_sits_fully_inside_the_bubble() {
        let bubble = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(220.0, 64.0));
        let chev = chevron_rect(bubble);
        assert!(chev.left() >= bubble.left());
        assert!(chev.top() >= bubble.top());
        assert!(chev.right() <= bubble.right());
        assert!(chev.bottom() <= bubble.bottom());
        // The zone also keeps its margins to the bubble's
        // right and top edges, so the glyph never crowds the
        // corner arc.
        assert!(bubble.right() - chev.right() >= 6.0);
        assert!(chev.top() - bubble.top() >= 4.0);
    }

    #[test]
    fn voice_waveform_reserves_the_download_and_speed_slots() {
        let plain = voice_wave_rect(0.0, 0.0, 264.0, false, false);
        assert_eq!(plain.right(), 264.0);
        let with_dl = voice_wave_rect(0.0, 0.0, 264.0, false, true);
        assert_eq!(with_dl.right(), 264.0 - VOICE_DL - 8.0 - CHEVRON_LANE);
        let with_pill = voice_wave_rect(0.0, 0.0, 264.0, true, false);
        assert_eq!(with_pill.right(), 264.0 - VOICE_PILL_W - 8.0 - CHEVRON_LANE);
    }

    #[test]
    fn voice_controls_clear_the_chevron_zone() {
        // A plain voice bubble: content origin 9 px in from the
        // bubble's left edge and 8 px below its top, inner width
        // the bubble's width less both side paddings. The speed
        // pill and the download chip must end at or left of the
        // chevron zone's left edge, so neither control ever sits
        // under the chevron whose click opens the menu.
        let bubble = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(282.0, 88.0));
        let inner_w = bubble.width() - 18.0;
        let zone = chevron_rect(bubble);
        let pill = voice_pill_rect(bubble.left() + 9.0, bubble.top() + 8.0, inner_w);
        assert!(pill.right() <= zone.left(), "pill {pill:?} vs zone {zone:?}");
        let chip = voice_dl_rect(bubble.left() + 9.0, bubble.top() + 8.0, inner_w);
        assert!(chip.right() <= zone.left(), "chip {chip:?} vs zone {zone:?}");
    }

    #[test]
    fn chevron_fade_is_solid_at_the_corner_and_clear_at_its_reaches() {
        assert_eq!(chevron_fade_alpha(0.0, 0.0), 1.0);
        assert_eq!(chevron_fade_alpha(CHEVRON_FADE_W, 0.0), 0.0);
        assert_eq!(chevron_fade_alpha(0.0, CHEVRON_FADE_H), 0.0);
        assert_eq!(chevron_fade_alpha(CHEVRON_FADE_W, CHEVRON_FADE_H), 0.0);
        // Halfway along both ramps the two halves multiply.
        assert!(
            (chevron_fade_alpha(CHEVRON_FADE_W / 2.0, CHEVRON_FADE_H / 2.0) - 0.25).abs() < 1e-6
        );
        // The ramp only ever falls as either distance grows.
        assert!(chevron_fade_alpha(10.0, 8.0) > chevron_fade_alpha(20.0, 8.0));
        assert!(chevron_fade_alpha(10.0, 8.0) > chevron_fade_alpha(10.0, 16.0));
    }

    #[test]
    fn preview_site_takes_the_host_and_drops_www() {
        assert_eq!(preview_site("https://blog.example.com/travel-guide"), "blog.example.com");
        assert_eq!(preview_site("https://www.example.com/a/b"), "example.com");
        assert_eq!(preview_site("example.com/page"), "example.com");
        assert_eq!(preview_site(""), "");
    }

    #[test]
    fn human_size_reads_like_the_reference() {
        assert_eq!(human_size(400), "400 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(470 * 1024), "470 KB");
        assert_eq!(human_size(1024 * 1024), "1.0 MB");
        assert_eq!(human_size(1_258_291), "1.2 MB");
    }

    #[test]
    fn reaction_strip_wraps_at_the_row_limit() {
        // The owner's case: several distinct reactions with
        // two-digit counts under a narrow bubble. The widths
        // are what the strip's 10 px font produces for an
        // emoji plus a two-digit count.
        let widths = [44.0, 44.0, 44.0];
        let layout = reaction_strip_layout(&widths, 100.0);
        assert_eq!(layout.len(), 3);
        // Every pill's painted extent stays inside the limit,
        // and rows only ever move down, never back up.
        for (i, &(row, x)) in layout.iter().enumerate() {
            assert!(x + widths[i] <= 100.0, "pill {i} overflows its row");
            if i > 0 {
                assert!(row >= layout[i - 1].0, "pill {i} moved back up");
            }
        }
        // The third pill cannot share the first row.
        assert!(layout[2].0 > layout[0].0);
    }

    #[test]
    fn reaction_strip_single_row_is_the_old_march() {
        // When everything fits, positions are exactly the old
        // marching offsets: no visual change.
        let layout = reaction_strip_layout(&[40.0, 40.0, 30.0], 400.0);
        assert_eq!(layout, vec![(0, 0.0), (0, 45.0), (0, 90.0)]);
    }

    #[test]
    fn reaction_strip_many_reactions_stack_rows() {
        let widths = [44.0; 6];
        let layout = reaction_strip_layout(&widths, 132.0);
        let rows = layout.iter().map(|(r, _)| *r).max().unwrap() + 1;
        assert_eq!(rows, 3);
        for (i, &(_, x)) in layout.iter().enumerate() {
            assert!(x + widths[i] <= 132.0, "pill {i} overflows its row");
        }
    }

    #[test]
    fn reaction_strip_wide_pill_keeps_its_own_row() {
        // A pill wider than the limit is never split; the next
        // pill starts a fresh row under it.
        let layout = reaction_strip_layout(&[150.0, 40.0], 100.0);
        assert_eq!(layout, vec![(0, 0.0), (1, 0.0)]);
    }
}
