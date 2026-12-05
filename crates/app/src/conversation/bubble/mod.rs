//! Message bubble rendering, painted manually so bubbles hug their
//! content the way WhatsApp's do (see the function docs).
//!
//! The per-kind helpers live in the submodules (text, media,
//! poll, voice, system); this module holds the single entry
//! point, message_bubble, the shared layout types and the
//! bubble-frame geometry. The crate reaches the module as
//! crate::bubble (see main.rs), so test and call-site paths
//! keep their pre-split shape.

use crate::theme::rgb;
use crate::widgets::sender_color;
use core::model::{Chat, ChatKind, Delivery, Message, MessageKind};
use core::theme::Tokens;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2,
};

mod avatar;
#[cfg(test)]
mod clamp_tests;
mod click;

pub(crate) use click::open_external_target;
mod head;
mod measure;
mod media;
mod paint_cards;
mod paint_interactive;
mod paint_media;
mod poll;
mod system;
mod tail;
mod text;
mod voice;

use media::{
    carousel_block_h, carousel_card_h, doc_card_h, doc_dl_rect, doc_dl_w, paint_opened_receipt,
    paint_tile_badge, paint_view_once_row, paint_view_once_special_row, photo_tile_h, sticker_dims,
    view_once_special_size, CAROUSEL_CARDS_PER_ROW, CAROUSEL_MAX_BUTTONS_PER_CARD,
    CAROUSEL_MAX_CARDS, DOC_CARD_PAD_X, DOC_CARD_PAD_Y, DOC_DISC, DOC_DL, DOC_GAP, DOC_ROW_H,
    DOC_THUMB_H, VIEW_ONCE_THUMB,
};
use poll::{paint_poll_option_mark, poll_option_row_h, quiz_reveal};
use system::{
    buttons_block_h, event_card_h, event_desc_h, event_row_h, event_show_guests, event_tally_line,
    interactive_line_h, list_block_h, order_summary_line, BUTTON_ROW_PITCH, EVENT_GUESTS_H,
    EVENT_LINE_H, EVENT_RSVP_H,
};
use text::{
    clock_span, layout_text, measure_text, meta_display_text, meta_glyph_reserve,
    paint_caption_galley,
};
use voice::{
    speed_label, voice_dl_rect, voice_pill_rect, voice_seek_fraction, voice_wave_rect, VOICE_DL,
    VOICE_H, VOICE_PILL_W,
};

#[cfg(test)]
use media::{album_grid, human_size, ALBUM_GAP, ALBUM_TILE_H, ALBUM_TILE_W};
pub(crate) use media::{message_album, MediaCtx};
#[cfg(test)]
use text::{is_placeholder_time, META_GLYPH_SIZE};
pub(crate) use text::{paint_clock, paint_ticks, tick_count, tick_span};
pub(crate) use voice::{next_voice_speed, prev_voice_speed, VoiceSnap};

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
    /// Open the selection sheet of the list message `u64`
    /// (its opener row was tapped): the sheet names the
    /// message's sections and rows, and a pick answers
    /// through [`BubbleAction::InteractiveChoice`].
    OpenListSheet(u64),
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

/// The shared locals of one message_bubble call, computed
/// once in the entry and passed by reference to the split
/// passes (measure in measure.rs, click dispatch in
/// click.rs, paint in head.rs, paint_media.rs,
/// paint_cards.rs, paint_interactive.rs and tail.rs).
/// Every value is exactly the local the entry used to
/// hold; the passes read them, they never recompute them.
pub(super) struct BubbleFrame<'a> {
    msg: &'a Message,
    layout: &'a BubbleLayout,
    t: Tokens,
    mine: bool,
    show_sender: bool,
    pad_x: f32,
    pad_top: f32,
    pad_bottom: f32,
    inner_max: f32,
    body_font: FontId,
    small_font: FontId,
    text_color: Color32,
    secondary: Color32,
    mention_color: Color32,
    body_text: &'a str,
    derived: media::DerivedLabels,
    quote: Option<QuoteLayout>,
    embed: Option<EmbedLayout>,
    sender_h: f32,
    quote_h: f32,
    /// Whether the chat is the Meta AI chat: its bodies route
    /// through the math layout (see `crate::latex`) when they
    /// carry formulas.
    meta_ai: bool,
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
/// embed, media placeholders) share one radius equal to the
/// bubble radius itself (both 12, RADIUS_SMALL): no step-in.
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

/// The label on a list message's opener row: the sender's
/// button text, or the localized fallback when the wire
/// message carried none. `buttonText` is optional on the
/// wire; without the fallback the bubble would paint no
/// opener (and the hit test would match none), leaving the
/// list's sections unreachable. Paint, measure, and the hit
/// test all go through here so they agree.
pub(crate) fn list_opener_label(button_label: &str) -> String {
    if button_label.is_empty() {
        crate::i18n::t("conversation.list_open")
    } else {
        button_label.to_owned()
    }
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

/// Wrapped rows stack below the first at this pitch (the pill
/// plus a 4 px breathing gap).
/// Reaction strip geometry: 18 px pills hang off the bubble's
/// bottom edge, the first row straddling it, with 5 px between
/// pills and an 8 px inset from the bubble's edges.
const REACTION_PILL_H: f32 = 18.0;
const REACTION_PILL_GAP: f32 = 5.0;
const REACTION_STRIP_INSET: f32 = 8.0;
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
    if let MessageKind::Notice(notice_kind) = msg.kind {
        // The same interception for official notices: any
        // caller gets the notice's native rendering, never a
        // participant-bubble frame. The stub notices are the
        // centered cards; the passcode notice keeps its own
        // bubble silhouette.
        if notice_kind == core::model::NoticeKind::OneTimeCode {
            crate::conversation::otp_notice_bubble(ui, t, msg);
        } else {
            crate::conversation::notice_card(ui, t, notice_kind, &msg.body);
        }
        return None;
    }

    let mine = msg.is_mine();
    let pad_x = 8.0;
    // Vertical rhythm: the compact pass (owner, 1 Dec 2026)
    // takes the bubble padding to 6 px top and bottom (the
    // earlier 8 px read airy); sides stay 8 px. Provisional:
    // no spec token covers bubble padding.
    let pad_top = 6.0;
    let pad_bottom = 6.0;
    // The group avatar column comes off the row before the
    // bubble's own width share is measured, so an indented run
    // never pushes the bubble past the usual cap.
    let avatar_slot = if layout.avatar_column && !mine { AVATAR_SLOT } else { 0.0 };
    // The cap is clamped at zero like the album grid's: a
    // pane narrower than the avatar column would otherwise
    // hand the width clamp a negative cap.
    let max_bubble = ((ui.available_width() - avatar_slot) * BUBBLE_SHARE).clamp(0.0, MAX_BUBBLE_W);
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
    let derived = media::derived_labels(ui, msg, &media, &meta_text, small_font.clone());
    let meta_w = derived.meta_text_w
        + if msg.starred { 15.0 } else { 0.0 }
        + meta_glyph_reserve(sending, ticks);

    let sender_h = if show_sender { 20.0 } else { 0.0 };
    let frame = BubbleFrame {
        msg,
        layout: &layout,
        t,
        mine,
        show_sender,
        pad_x,
        pad_top,
        pad_bottom,
        inner_max,
        body_font: body_font.clone(),
        small_font: small_font.clone(),
        text_color,
        secondary,
        mention_color,
        body_text,
        derived,
        quote,
        embed,
        sender_h,
        quote_h,
        meta_ai: chat.meta_ai,
    };
    let measured = measure::measure_kind(ui, &frame, &media, sender_w.max(quote_w));
    let body_galley = measured.body_galley;
    let mut content_w = measured.content_w;
    let mut kind_h = measured.kind_h;
    let media_caption = measured.media_caption;

    // WhatsApp puts the time inside the bubble's last text line when the
    // last line leaves room for it; otherwise the meta gets its own row.
    // A math body was measured in rows, not a galley: its last
    // row's width comes from the measure pass instead.
    let last_line_w = measured
        .body_last_line_w
        .unwrap_or_else(|| body_galley.rows.last().map_or(0.0, |r| r.row.size.x));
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
    // The 84 px floor yields to the cap: demanding the floor
    // in a narrower pane made clamp panic on min > max.
    let bubble_w = (content_w + pad_x * 2.0).clamp(84.0_f32.min(max_bubble), max_bubble);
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
                action =
                    click::click_action(ui, &frame, &media, &response, &body_galley, rect, inner_w);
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
            avatar::paint_sender_avatar(painter, center, msg.sender.as_deref(), media.sender_photo);
        }

        let x = rect.left() + pad_x;
        let mut y = rect.top() + pad_top;

        y = head::paint_head(ui, painter, &frame, &media, x, y, inner_w);

        // The tag strip paints after the kind content; the
        // embed paint below may consume `media`, so the tags
        // are cloned out first.
        let msg_tags = media.tags.clone();

        if let Some(chip) = paint_cards::paint_cards(
            ui,
            painter,
            &frame,
            &media,
            &body_galley,
            x,
            y,
            inner_w,
            bubble_color,
        ) {
            action = Some(chip);
        }
        paint_interactive::paint_interactive(ui, painter, &frame, x, y, inner_w);
        if let Some(seek) = paint_media::paint_media(ui, painter, &frame, media, x, y, inner_w) {
            action = Some(seek);
        }

        reaction_rows = tail::paint_tail(
            ui,
            painter,
            &frame,
            &response,
            rect,
            bubble_color,
            msg_tags,
            &meta_text,
            meta_w,
            ticks,
            sending,
            failed,
            kind_h,
        );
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

#[cfg(test)]
mod tests {
    use super::{
        album_grid, carousel_block_h, chevron_fade_alpha, chevron_rect, clock_span, doc_card_h,
        doc_dl_rect, human_size, is_placeholder_time, meta_display_text, meta_glyph_reserve,
        poll_option_row_h, preview_site, reaction_strip_layout, tail_points, tick_span,
        view_once_special_size, voice_dl_rect, voice_pill_rect, ALBUM_GAP, ALBUM_TILE_H,
        ALBUM_TILE_W, BUBBLE_RADIUS, BUBBLE_SHARE, CHEVRON_FADE_H, CHEVRON_FADE_W, DOC_CARD_PAD_X,
        DOC_CARD_PAD_Y, DOC_ROW_H, DOC_THUMB_H, MAX_BUBBLE_W, META_GLYPH_SIZE, TAIL_HALF_DIAGONAL,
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
