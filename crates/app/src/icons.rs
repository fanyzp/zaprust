//! Google Material icons, drawn as text from the bundled subset
//! icon fonts (families `whatshaven-material` and
//! `whatshaven-material-filled`, registered in theme.rs).
//! The fonts are built by `packaging/material-icons.py` from
//! Material Symbols Rounded, pinned to two instances that differ
//! only on the FILL axis (0 for [`draw`], 1 for [`draw_filled`];
//! GRAD 0, opsz 24, wght 500 both) and subset to the glyphs
//! below. One consistent, friendly icon set everywhere instead
//! of hand drawn strokes. Stateful surfaces (the rail, the
//! portrait tab bar) draw the resting glyph with [`draw`] and
//! the hovered or selected glyph with [`draw_filled`], the
//! reference client's two-style language.
//!
//! Three glyphs are the exception: Status, ChatPlus and
//! ChatLines are drawn as vectors, because the reference
//! client's constructions (a concentric status ring of three
//! arcs around a hollow centre ring, a filled bubble with a
//! knocked-out plus, a speech bubble with two lines, outlined
//! at rest and filled when active) have no counterpart in the
//! font at any codepoint. Status paints a filled variant of
//! its own trace when active. Channels and Communities used
//! to be traces too; the owner found them muddy at rail size
//! (QC 1 Dec 2026) and they are now the stock font glyphs
//! whose constructions match the reference: sensors (a centre
//! dot flanked by broadcast arcs, the reference glyph's
//! interior) for Channels and groups (three figures) for
//! Communities, each with real FILL 0 and FILL 1 instances.
//!
//! The codepoints are private use area values taken from the source
//! font's own codepoints file; only this font can render them, and
//! the build script verifies every one survives subsetting.

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Chat,
    ChatLines,
    ChatPlus,
    Megaphone,
    Channel,
    Communities,
    Blocks,
    Settings,
    Attach,
    Search,
    Plus,
    Minus,
    Videocam,
    Link,
    Smile,
    Mic,
    MicOff,
    Phone,
    Video,
    X,
    Bell,
    Shield,
    Info,
    Check,
    ChevronLeft,
    ChevronRight,
    Sparkles,
    Group,
    Play,
    Pause,
    ChevronDown,
    ChevronUp,
    CalendarMonth,
    Reply,
    Copy,
    Edit,
    Delete,
    Forward,
    Star,
    Pin,
    Bookmark,
    Download,
    Poll,
    React,
    Person,
    Archive,
    MoreVert,
    Image,
    PhotoCamera,
    Document,
    LocationOn,
    Stop,
    LooksOne,
    BellOff,
    Status,
    AddCall,
    CallMade,
    CallReceived,
    CallMissed,
    CallEnd,
    VolumeUp,
    LogOut,
    Schedule,
    Send,
    ArrowUp,
    Lock,
    Keyboard,
    Done,
    DoneAll,
    Label,
    Storefront,
    Bolt,
    Receipt,
    VideocamOff,
    BackHand,
    ScreenShare,
    GroupAdd,
    Eye,
}

/// The icon size grid (design standard, icon discipline):
/// every glyph drawn in the app takes one of these sizes, so
/// the family reads at one scale language everywhere. Values
/// are pre-optical; [`draw`] applies the per-glyph correction.
/// Sizes derived from a control's hit box (icon buttons) or an
/// avatar's radius are documented derived scales, not grid
/// values, and say so at their call sites.
pub(crate) const SIZE_BADGE: f32 = 12.0;
/// Row and menu-item glyphs.
pub(crate) const SIZE_ROW: f32 = 16.0;
/// Menu and list-control glyphs.
pub(crate) const SIZE_MENU: f32 = 20.0;
/// Composer and bubble controls.
pub(crate) const SIZE_CONTROL: f32 = 20.0;
/// Rail, tab bar and floating action buttons.
pub(crate) const SIZE_TAB: f32 = 20.0;
/// Large placeholders on media.
pub(crate) const SIZE_LARGE: f32 = 32.0;
/// Empty-state and placeholder display glyphs.
pub(crate) const SIZE_DISPLAY: f32 = 40.0;

/// Snaps an arbitrary size to the nearest grid value. Icon
/// buttons derive their glyph size from the hit box; snapping
/// the result keeps those glyphs on the same grid as every
/// directly drawn one.
pub(crate) fn snap_size(v: f32) -> f32 {
    const GRID: [f32; 7] =
        [SIZE_BADGE, SIZE_ROW, SIZE_MENU, SIZE_CONTROL, SIZE_TAB, SIZE_LARGE, SIZE_DISPLAY];
    GRID.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(SIZE_ROW)
}

/// The Material Symbols codepoint for `icon` in the bundled font.
pub(crate) fn glyph(icon: Icon) -> char {
    match icon {
        Icon::Chat => '\u{e0cb}',      // chat_bubble
        Icon::ChatLines => '\u{e0c9}', // chat
        // ChatPlus never reaches the font: draw() intercepts
        // it with a vector construction (see below). This arm
        // only keeps the table total.
        Icon::ChatPlus => '\u{e0c9}',      // chat (vector in draw)
        Icon::Megaphone => '\u{ef49}',     // campaign
        Icon::Channel => '\u{e51e}',       // sensors
        Icon::Communities => '\u{f233}',   // groups
        Icon::Blocks => '\u{e87b}',        // extension
        Icon::Settings => '\u{e8b8}',      // settings
        Icon::Attach => '\u{e226}',        // attach_file
        Icon::Search => '\u{ef7a}',        // search
        Icon::Plus => '\u{e145}',          // add
        Icon::Minus => '\u{e15b}',         // remove
        Icon::Videocam => '\u{e04b}',      // videocam
        Icon::Link => '\u{e250}',          // link
        Icon::Smile => '\u{e813}',         // sentiment_satisfied
        Icon::Mic => '\u{e31d}',           // mic
        Icon::MicOff => '\u{e02b}',        // mic_off
        Icon::Phone => '\u{f0d4}',         // call
        Icon::Video => '\u{e04b}',         // videocam
        Icon::X => '\u{e5cd}',             // close
        Icon::Bell => '\u{e7f5}',          // notifications
        Icon::Shield => '\u{e9e0}',        // shield
        Icon::Info => '\u{e88e}',          // info
        Icon::Check => '\u{e668}',         // check
        Icon::ChevronLeft => '\u{e5cb}',   // chevron_left
        Icon::ChevronRight => '\u{e5cc}',  // chevron_right
        Icon::Sparkles => '\u{e65f}',      // auto_awesome
        Icon::Group => '\u{f233}',         // groups
        Icon::Play => '\u{e037}',          // play_arrow
        Icon::Pause => '\u{e034}',         // pause
        Icon::ChevronDown => '\u{e5cf}',   // expand_more
        Icon::ChevronUp => '\u{e5ce}',     // expand_less
        Icon::CalendarMonth => '\u{ebcc}', // calendar_month
        Icon::Reply => '\u{e15e}',         // reply
        Icon::Copy => '\u{e14d}',          // content_copy
        Icon::Edit => '\u{f097}',          // edit
        Icon::Delete => '\u{e92e}',        // delete
        Icon::Forward => '\u{f57a}',       // forward
        Icon::Star => '\u{f09a}',          // star
        Icon::Pin => '\u{f10d}',           // push_pin
        Icon::Bookmark => '\u{e8e7}',      // bookmark
        Icon::Download => '\u{f090}',      // download
        Icon::Poll => '\u{f0cc}',          // poll
        Icon::React => '\u{e1d3}',         // add_reaction
        Icon::Person => '\u{f0d3}',        // person
        Icon::Archive => '\u{e149}',       // archive
        Icon::MoreVert => '\u{e5d4}',      // more_vert
        Icon::Image => '\u{e3f4}',         // image
        Icon::PhotoCamera => '\u{e412}',   // photo_camera
        Icon::Document => '\u{e873}',      // description
        Icon::LocationOn => '\u{f1db}',    // location_on
        Icon::Stop => '\u{e047}',          // stop
        Icon::LooksOne => '\u{e400}',      // looks_one
        Icon::BellOff => '\u{e7f6}',       // notifications_off
        Icon::Status => '\u{e917}',        // donut_large
        Icon::AddCall => '\u{f0b7}',       // add_call
        Icon::CallMade => '\u{e0b2}',      // call_made
        Icon::CallReceived => '\u{e0b5}',  // call_received
        Icon::CallMissed => '\u{e0b4}',    // call_missed
        Icon::CallEnd => '\u{f0bc}',       // call_end
        Icon::VolumeUp => '\u{e050}',      // volume_up
        Icon::LogOut => '\u{e9ba}',        // logout
        Icon::Schedule => '\u{efd6}',      // schedule
        Icon::Send => '\u{e163}',          // send
        Icon::ArrowUp => '\u{e5d8}',       // arrow_upward
        Icon::Lock => '\u{e899}',          // lock
        Icon::Keyboard => '\u{e312}',      // keyboard
        Icon::Done => '\u{e876}',          // done
        Icon::DoneAll => '\u{e877}',       // done_all
        Icon::Label => '\u{e893}',         // label
        Icon::Storefront => '\u{ea12}',    // storefront
        Icon::Bolt => '\u{ea0b}',          // bolt
        Icon::Receipt => '\u{ef6e}',       // receipt_long
        Icon::VideocamOff => '\u{e04c}',   // videocam_off
        Icon::BackHand => '\u{e764}',      // back_hand
        Icon::ScreenShare => '\u{e0e2}',   // screen_share
        Icon::GroupAdd => '\u{e7f0}',      // group_add
        Icon::Eye => '\u{e8f4}',           // visibility
    }
}

/// Paints one font glyph from the named bundled family.
fn text_glyph(
    painter: &egui::Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    color: Color32,
    family: &str,
) {
    painter.text(
        center,
        Align2::CENTER_CENTER,
        glyph(icon),
        FontId::new(size * optical(icon), FontFamily::Name(family.into())),
        color,
    );
}

/// Draws `icon` centred in a `size` by `size` box at `center` by
/// painting its glyph from the bundled icon font. `_bg` is kept so
/// call sites written for the old stroke renderer (which knocked
/// hollow details out against the background) compile unchanged;
/// font glyphs are solid shapes and need no knockout.
pub(crate) fn draw(
    painter: &egui::Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    color: Color32,
    bg: Color32,
) {
    // The vector-drawn glyphs (see the module note): their
    // constructions are painted from primitives, with `bg`
    // knocking out the details that sit inside a filled shape.
    match icon {
        Icon::Status => return draw_status(painter, center, size, color),
        Icon::ChatPlus => return draw_chat_plus(painter, center, size, color, bg),
        Icon::ChatLines => return draw_chat_lines_outline(painter, center, size, color),
        _ => {}
    }
    text_glyph(painter, icon, center, size, color, "whatshaven-material");
}

/// The hovered or selected state of [`draw`]: font glyphs come
/// from the FILL 1 instance of the same font, ChatLines takes
/// its filled construction (the knocked-out lines), and Status
/// paints the filled variant of its trace. Every rail and tab
/// bar destination is therefore outlined at rest and filled
/// when active, the owner's two-state rule with no exceptions.
pub(crate) fn draw_filled(
    painter: &egui::Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    color: Color32,
    bg: Color32,
) {
    match icon {
        Icon::Status => return draw_status_filled(painter, center, size, color),
        Icon::ChatPlus => return draw_chat_plus(painter, center, size, color, bg),
        Icon::ChatLines => return draw_chat_lines(painter, center, size, color, bg),
        _ => {}
    }
    text_glyph(painter, icon, center, size, color, "whatshaven-material-filled");
}

/// Points along a circular arc, angles in degrees in screen
/// space (0 = east, 90 = south, 180 = west, 270 = north).
fn arc_points(center: Pos2, radius: f32, from_deg: f32, to_deg: f32) -> Vec<Pos2> {
    let steps = (((to_deg - from_deg).abs() / 6.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let a = (from_deg + (to_deg - from_deg) * (i as f32 / steps as f32)).to_radians();
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect()
}

/// Strokes one arc with round caps (small discs on the ends:
/// egui's polyline stroke caps are square).
fn stroke_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    from_deg: f32,
    to_deg: f32,
    width: f32,
    color: Color32,
) {
    let pts = arc_points(center, radius, from_deg, to_deg);
    if let (Some(first), Some(last)) = (pts.first(), pts.last()) {
        painter.circle_filled(*first, width / 2.0, color);
        painter.circle_filled(*last, width / 2.0, color);
    }
    painter.add(egui::Shape::line(pts, egui::Stroke::new(width, color)));
}

/// The status glyph: an outer ring of three arcs around a
/// hollow centre ring, the reference client's concentric
/// construction. Measured from the reference rail crop: the
/// outer ring (24 px across, 3 px stroke) breaks at about
/// 25, 145 and 265 degrees, giving arcs of 158-252 (west and
/// north-west), 278-352 (north-east) and 38-132 (bottom); the
/// centre ring is a full circle, centreline radius about
/// 5.3 px and stroke about 2.5 px on the same 24 px glyph.
fn draw_status(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let ring = size * 0.335;
    let width = size * 0.10;
    stroke_arc(painter, center, ring, 158.0, 252.0, width, color);
    stroke_arc(painter, center, ring, 278.0, 352.0, width, color);
    stroke_arc(painter, center, ring, 38.0, 132.0, width, color);
    painter.circle_stroke(center, size * 0.17, egui::Stroke::new(size * 0.08, color));
}

/// The active status glyph: the resting trace filled in, the
/// three arcs painted as solid annulus sectors and the centre
/// ring as a solid disc, so the selected state reads filled
/// like every other rail destination (owner's two-state rule,
/// QC 1 Dec 2026). No stock glyph matches the concentric
/// construction, so the filled state is a variant of the
/// trace itself rather than a font swap.
fn draw_status_filled(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let ring = size * 0.335;
    let half = size * 0.075;
    for (from, to) in [(158.0_f32, 252.0_f32), (278.0, 352.0), (38.0, 132.0)] {
        let mut pts = arc_points(center, ring + half, from, to);
        pts.extend(arc_points(center, ring - half, to, from));
        painter.add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
    }
    painter.circle_filled(center, size * 0.17, color);
}

/// A filled rounded speech bubble with a flat bottom edge
/// and no tail: the reference chats bubble has zero glyph
/// pixels below its body's last row (threshold scan of the
/// reference rail crop: the last white row is flat across
/// the body's width). Only the chats glyph uses this; the
/// new-chat glyph draws its own rect in `draw_chat_plus`.
fn filled_bubble(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    w: f32,
    h: f32,
    color: Color32,
) -> egui::Rect {
    let rect = egui::Rect::from_center_size(center, egui::Vec2::new(w, h));
    painter.rect_filled(rect, egui::CornerRadius::same((size * 0.12) as u8), color);
    rect
}

/// The chats glyph: a filled speech bubble with a flat
/// rounded bottom edge and two horizontal lines knocked out
/// of its centre (painted in `bg`, the true background behind
/// the glyph), the reference client's construction. Measured
/// from the reference rail crop (threshold scan): the body
/// spans 23 px wide and about 14 px tall under a top-left
/// step (rows start 3 px left of the body for the top rows;
/// the step's exact shape is on the UNVERIFIED list, so the
/// corner here stays rounded and no tail is drawn anywhere).
/// The two lines are 2 px thick, centred 5 px apart,
/// left-aligned 5 px in from the body's left edge (0.22 of
/// the body width); the upper line is 13 px long and the
/// lower 10 px, about 0.54 and 0.40 of the body width. (An
/// earlier comment here claimed 16 px and 12 px; the
/// critique pass 3 scan and this scan both contradict it.)
/// The drawn lengths below are shorter than those ratios:
/// the bars' rounded caps and anti-aliasing widen the
/// visible dark gap by about a px at rail size, and the
/// zoom self-check of the first render (gap 0.63 of the
/// body) set the final values.
fn draw_chat_lines(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, bg: Color32) {
    filled_bubble(painter, center, size, size * 0.84, size * 0.62, color);
    let bar = size * 0.07;
    for (dy, len) in [(-0.08_f32, 0.41_f32), (0.08, 0.32)] {
        let left = center.x - size * 0.235;
        painter.rect_filled(
            egui::Rect::from_min_size(
                Pos2::new(left, center.y + size * dy - bar / 2.0),
                egui::Vec2::new(size * len, bar),
            ),
            egui::CornerRadius::same((bar / 2.0) as u8),
            bg,
        );
    }
}

/// The resting chats glyph: the same bubble as
/// [`draw_chat_lines`] in outline form, a stroked rounded
/// bubble with its tail and the two lines drawn in the glyph
/// colour, the reference client's resting construction next to
/// the filled active one.
fn draw_chat_lines_outline(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let w = size * 0.84;
    let h = size * 0.62;
    let rect = egui::Rect::from_center_size(center, egui::Vec2::new(w, h));
    let width = size * 0.075;
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same((size * 0.12) as u8),
        egui::Stroke::new(width, color),
        egui::StrokeKind::Middle,
    );
    // The tail: a small open wedge off the bottom-left, drawn
    // as two strokes meeting at the tip.
    let tip = Pos2::new(rect.left() + size * 0.04, rect.bottom() + size * 0.13);
    painter.add(egui::Shape::line(
        vec![Pos2::new(rect.left() + size * 0.06, rect.bottom() - size * 0.02), tip],
        egui::Stroke::new(width, color),
    ));
    painter.add(egui::Shape::line(
        vec![tip, Pos2::new(rect.left() + size * 0.24, rect.bottom() - size * 0.02)],
        egui::Stroke::new(width, color),
    ));
    let bar = size * 0.07;
    for (dy, len) in [(-0.08_f32, 0.52_f32), (0.08, 0.39)] {
        let left = center.x - size * 0.21;
        painter.rect_filled(
            egui::Rect::from_min_size(
                Pos2::new(left, center.y + size * dy - bar / 2.0),
                egui::Vec2::new(size * len, bar),
            ),
            egui::CornerRadius::same((bar / 2.0) as u8),
            color,
        );
    }
}

/// The new-chat glyph: a filled speech bubble with no tail
/// protruding past its body (a full-disc scan of the reference
/// button found no protrusion at button size) and a plus
/// knocked out of its centre (painted in `bg`, the button's
/// own fill), the reference client's construction. The body
/// runs about 0.96 of the draw size wide and 0.78 tall, so at
/// the header button's 22 px draw size it spans the same
/// share of the 40 px button as the reference glyph.
fn draw_chat_plus(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, bg: Color32) {
    let w = size * 0.96;
    let h = size * 0.78;
    let rect = egui::Rect::from_center_size(center, egui::Vec2::new(w, h));
    painter.rect_filled(rect, egui::CornerRadius::same((size * 0.20) as u8), color);
    let bar = size * 0.085;
    painter.rect_filled(
        egui::Rect::from_center_size(center, egui::Vec2::new(size * 0.36, bar)),
        egui::CornerRadius::same((bar / 2.0) as u8),
        bg,
    );
    painter.rect_filled(
        egui::Rect::from_center_size(center, egui::Vec2::new(bar, size * 0.36)),
        egui::CornerRadius::same((bar / 2.0) as u8),
        bg,
    );
}

/// Optical size corrections, applied in [`draw`] rather than at
/// every call site: Material glyphs differ in apparent weight at
/// one pixel size (an outlined speech bubble reads smaller than
/// the smiley next to it, three dots read smaller than a filled
/// disc), so the glyphs that run light get a small bump here.
/// Measured against side-by-side pills in the composer and the
/// menus; values stay within 10 percent so stroke weights match.
fn optical(icon: Icon) -> f32 {
    match icon {
        Icon::Chat | Icon::ChatLines | Icon::MoreVert => 1.10,
        Icon::Search
        | Icon::Mic
        | Icon::Download
        | Icon::BellOff
        | Icon::Done
        | Icon::DoneAll
        | Icon::Schedule => 1.06,
        Icon::Phone | Icon::Document | Icon::Edit => 1.04,
        _ => 1.0,
    }
}
