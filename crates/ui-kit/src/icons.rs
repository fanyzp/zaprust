//! Google Material icons, drawn as text from the bundled subset
//! icon fonts (families `whatsheaven-material` and
//! `whatsheaven-material-filled`, registered in theme.rs).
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
//! Eight glyphs are not Material at all: Status, Channel,
//! Communities, ChatPlus, ChatLines, MetaAi, Verified and
//! CalendarSearch are
//! WhatsApp's own WDS icons, compiled into the `whatsheaven-wds` and
//! `whatsheaven-wds-filled` fonts (registered in theme.rs) from
//! the verbatim WDS SVG files in `packaging/wds/` by
//! `packaging/wds-icons.py`. Their codepoints are private use
//! values local to those two fonts; [`wds_glyph`] carries the
//! table. No icon in the app is hand drawn: every glyph comes
//! from the Material subset above or from the WDS fonts.
//!
//! The codepoints are private use area values taken from the source
//! font's own codepoints file; only this font can render them, and
//! the build script verifies every one survives subsetting.

use egui::{self, Align2, Color32, FontFamily, FontId, Pos2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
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
    Key,
    AccountCircle,
    Help,
    Info,
    Check,
    Block,
    CheckCircle,
    ChevronLeft,
    ChevronRight,
    Sparkles,
    Group,
    Play,
    Pause,
    ChevronDown,
    ChevronUp,
    CalendarMonth,
    CalendarSearch,
    Reply,
    OpenInNew,
    ListBulleted,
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
    GridView,
    FilterList,
    Dialpad,
    VideoCall,
    Mail,
    PersonAdd,
    Heart,
    Share,
    Cancel,
    RemoveCircleOutline,
    Timer,
    ArrowBack,
    AtSign,
    AddPhoto,
    MetaAi,
    Verified,
}

/// The icon size grid (design standard, icon discipline):
/// every glyph drawn in the app takes one of these sizes, so
/// the family reads at one scale language everywhere. Values
/// are pre-optical; [`draw`] applies the per-glyph correction.
/// Sizes derived from a control's hit box (icon buttons) or an
/// avatar's radius are documented derived scales, not grid
/// values, and say so at their call sites.
pub const SIZE_BADGE: f32 = 12.0;
/// Row and menu-item glyphs.
pub const SIZE_ROW: f32 = 16.0;
/// Menu and list-control glyphs.
pub const SIZE_MENU: f32 = 20.0;
/// Composer and bubble controls.
pub const SIZE_CONTROL: f32 = 20.0;
/// Rail, tab bar and floating action buttons.
pub const SIZE_TAB: f32 = 20.0;
/// Large placeholders on media.
pub const SIZE_LARGE: f32 = 32.0;
/// Empty-state and placeholder display glyphs.
pub const SIZE_DISPLAY: f32 = 40.0;

/// Snaps an arbitrary size to the nearest grid value. Icon
/// buttons derive their glyph size from the hit box; snapping
/// the result keeps those glyphs on the same grid as every
/// directly drawn one.
pub fn snap_size(v: f32) -> f32 {
    const GRID: [f32; 7] =
        [SIZE_BADGE, SIZE_ROW, SIZE_MENU, SIZE_CONTROL, SIZE_TAB, SIZE_LARGE, SIZE_DISPLAY];
    GRID.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(SIZE_ROW)
}

/// The Material Symbols codepoint for `icon` in the bundled font.
pub fn glyph(icon: Icon) -> char {
    match icon {
        Icon::Chat => '\u{e0cb}',      // chat_bubble
        Icon::ChatLines => '\u{e0c9}', // chat
        // ChatLines, ChatPlus, Channel and Communities never
        // reach this font: draw() routes them to the WDS fonts
        // (see wds_glyph below). These arms only keep the table
        // total.
        Icon::ChatPlus => '\u{e0c9}',            // chat (WDS in draw)
        Icon::Megaphone => '\u{ef49}',           // campaign
        Icon::Channel => '\u{ef49}',             // campaign (WDS in draw)
        Icon::Communities => '\u{f233}',         // groups (WDS in draw)
        Icon::Blocks => '\u{e87b}',              // extension
        Icon::Settings => '\u{e8b8}',            // settings
        Icon::Attach => '\u{e226}',              // attach_file
        Icon::Search => '\u{ef7a}',              // search
        Icon::Plus => '\u{e145}',                // add
        Icon::Minus => '\u{e15b}',               // remove
        Icon::Videocam => '\u{e04b}',            // videocam
        Icon::Link => '\u{e250}',                // link
        Icon::Smile => '\u{e813}',               // sentiment_satisfied
        Icon::Mic => '\u{e31d}',                 // mic
        Icon::MicOff => '\u{e02b}',              // mic_off
        Icon::Phone => '\u{f0d4}',               // call
        Icon::Video => '\u{e04b}',               // videocam
        Icon::X => '\u{e5cd}',                   // close
        Icon::Bell => '\u{e7f5}',                // notifications
        Icon::Shield => '\u{e9e0}',              // shield
        Icon::Key => '\u{e73c}',                 // key
        Icon::AccountCircle => '\u{f20b}',       // account_circle
        Icon::Help => '\u{e8fd}',                // help
        Icon::Info => '\u{e88e}',                // info
        Icon::Check => '\u{e668}',               // check
        Icon::Block => '\u{f08c}',               // block
        Icon::CheckCircle => '\u{f0be}',         // check_circle
        Icon::ChevronLeft => '\u{e5cb}',         // chevron_left
        Icon::ChevronRight => '\u{e5cc}',        // chevron_right
        Icon::Sparkles => '\u{e65f}',            // auto_awesome
        Icon::Group => '\u{f233}',               // groups
        Icon::Play => '\u{e037}',                // play_arrow
        Icon::Pause => '\u{e034}',               // pause
        Icon::ChevronDown => '\u{e5cf}',         // expand_more
        Icon::ChevronUp => '\u{e5ce}',           // expand_less
        Icon::CalendarMonth | Icon::CalendarSearch => '\u{ebcc}', // calendar_month (CalendarSearch is WDS in draw)
        Icon::Reply => '\u{e15e}',               // reply
        Icon::OpenInNew => '\u{e89e}',           // open_in_new
        Icon::ListBulleted => '\u{e241}',        // format_list_bulleted
        Icon::Copy => '\u{e14d}',                // content_copy
        Icon::Edit => '\u{f097}',                // edit
        Icon::Delete => '\u{e92e}',              // delete
        Icon::Forward => '\u{f57a}',             // forward
        Icon::Star => '\u{f09a}',                // star
        Icon::Pin => '\u{f10d}',                 // push_pin
        Icon::Bookmark => '\u{e8e7}',            // bookmark
        Icon::Download => '\u{f090}',            // download
        Icon::Poll => '\u{f0cc}',                // poll
        Icon::React => '\u{e1d3}',               // add_reaction
        Icon::Person => '\u{f0d3}',              // person
        Icon::Archive => '\u{e149}',             // archive
        Icon::MoreVert => '\u{e5d4}',            // more_vert
        Icon::Image => '\u{e3f4}',               // image
        Icon::PhotoCamera => '\u{e412}',         // photo_camera
        Icon::Document => '\u{e873}',            // description
        Icon::LocationOn => '\u{f1db}',          // location_on
        Icon::Stop => '\u{e047}',                // stop
        Icon::LooksOne => '\u{e400}',            // looks_one
        Icon::BellOff => '\u{e7f6}',             // notifications_off
        Icon::Status => '\u{e917}',              // donut_large
        Icon::AddCall => '\u{f0b7}',             // add_call
        Icon::CallMade => '\u{e0b2}',            // call_made
        Icon::CallReceived => '\u{e0b5}',        // call_received
        Icon::CallMissed => '\u{e0b4}',          // call_missed
        Icon::CallEnd => '\u{f0bc}',             // call_end
        Icon::VolumeUp => '\u{e050}',            // volume_up
        Icon::LogOut => '\u{e9ba}',              // logout
        Icon::Schedule => '\u{efd6}',            // schedule
        Icon::Send => '\u{e163}',                // send
        Icon::ArrowUp => '\u{e5d8}',             // arrow_upward
        Icon::Lock => '\u{e899}',                // lock
        Icon::Keyboard => '\u{e312}',            // keyboard
        Icon::Done => '\u{e876}',                // done
        Icon::DoneAll => '\u{e877}',             // done_all
        Icon::Label => '\u{e893}',               // label
        Icon::Storefront => '\u{ea12}',          // storefront
        Icon::Bolt => '\u{ea0b}',                // bolt
        Icon::Receipt => '\u{ef6e}',             // receipt_long
        Icon::VideocamOff => '\u{e04c}',         // videocam_off
        Icon::BackHand => '\u{e764}',            // back_hand
        Icon::ScreenShare => '\u{e0e2}',         // screen_share
        Icon::GroupAdd => '\u{e7f0}',            // group_add
        Icon::Eye => '\u{e8f4}',                 // visibility
        Icon::GridView => '\u{e9b0}',            // grid_view
        Icon::FilterList => '\u{e152}',          // filter_list
        Icon::Dialpad => '\u{e0bc}',             // dialpad
        Icon::VideoCall => '\u{e070}',           // video_call
        Icon::Mail => '\u{e159}',                // mail
        Icon::PersonAdd => '\u{ea4d}',           // person_add
        Icon::Heart => '\u{e87e}',               // favorite_border
        Icon::Share => '\u{e80d}',               // share
        Icon::Cancel => '\u{e888}',              // cancel
        Icon::RemoveCircleOutline => '\u{f08f}', // remove_circle_outline
        Icon::Timer => '\u{e425}',               // timer
        Icon::ArrowBack => '\u{e5c4}',           // arrow_back
        Icon::AtSign => '\u{e0e6}',              // alternate_email
        Icon::AddPhoto => '\u{e439}',            // add_a_photo
        // MetaAi and Verified never reach this font either:
        // draw() routes them to the WDS fonts (see wds_glyph).
        Icon::MetaAi => '\u{e65f}',              // auto_awesome (WDS in draw)
        Icon::Verified => '\u{ef76}',            // verified (WDS in draw)
    }
}

/// The WDS codepoint for `icon` in the bundled WDS fonts, or
/// None when the icon is a Material glyph. The WDS fonts carry
/// only the seven WhatsApp-native glyphs; their codepoints are
/// private use values local to those fonts (see
/// packaging/wds-icons.py, which carries the same table).
pub fn wds_glyph(icon: Icon) -> Option<char> {
    match icon {
        Icon::Status => Some('\u{e001}'),      // wds-ic-status
        Icon::Channel => Some('\u{e002}'),     // wds-ic-channels
        Icon::Communities => Some('\u{e003}'), // wds-ic-communities
        Icon::ChatPlus => Some('\u{e004}'),    // wds-ic-new-chat
        Icon::ChatLines => Some('\u{e005}'),   // wds-ic-chat
        Icon::MetaAi => Some('\u{e006}'),      // wds-ic-logo-meta-ai
        Icon::Verified => Some('\u{e007}'),    // wds-ic-verified
        Icon::CalendarSearch => Some('\u{e008}'), // wds-ic-calendar-search
        _ => None,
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

/// Paints one WDS glyph from the named bundled WDS family.
fn text_glyph_wds(
    painter: &egui::Painter,
    ch: char,
    center: Pos2,
    size: f32,
    color: Color32,
    family: &str,
) {
    painter.text(
        center,
        Align2::CENTER_CENTER,
        ch,
        FontId::new(size, FontFamily::Name(family.into())),
        color,
    );
}

/// Draws `icon` centred in a `size` by `size` box at `center` by
/// painting its glyph from the bundled icon font. `_bg` is kept so
/// call sites written for the old stroke renderer (which knocked
/// hollow details out against the background) compile unchanged;
/// font glyphs are solid shapes and need no knockout.
pub fn draw(
    painter: &egui::Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    color: Color32,
    _bg: Color32,
) {
    // The WDS glyphs (see the module note) come from the
    // resting WDS font; everything else from the Material
    // subset's FILL 0 instance.
    if let Some(ch) = wds_glyph(icon) {
        return text_glyph_wds(painter, ch, center, size, color, "whatsheaven-wds");
    }
    text_glyph(painter, icon, center, size, color, "whatsheaven-material");
}

/// The hovered or selected state of [`draw`]: Material glyphs
/// come from the FILL 1 instance of the same font, WDS glyphs
/// from the filled WDS font.
pub fn draw_filled(
    painter: &egui::Painter,
    icon: Icon,
    center: Pos2,
    size: f32,
    color: Color32,
    _bg: Color32,
) {
    if let Some(ch) = wds_glyph(icon) {
        return text_glyph_wds(painter, ch, center, size, color, "whatsheaven-wds-filled");
    }
    text_glyph(painter, icon, center, size, color, "whatsheaven-material-filled");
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
        Icon::Chat | Icon::MoreVert => 1.10,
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
