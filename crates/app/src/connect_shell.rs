//! The connect screen's native shell: the WA Web link page's
//! anatomy (cream wash, one white card, the footer lines under
//! it) as free painters, per the module fences (no `impl App`
//! here; `connect.rs` owns the flow and calls these).
//!
//! The palette is the link page's own, not the app theme's:
//! WA Web serves this light shell before any account exists,
//! so the screen renders it in both app themes. Values are
//! sourced, not eyeballed: the wash is WhatsApp's published
//! cream token (#FCF5EB, the Project Emerald `pe-cream`), the
//! card is white, the ink is the WA Web charcoal (#1C1E21),
//! the primary button green (#22A861) and the QR module ink
//! (#193234) are measured from the owner's native WA Web
//! screenshots of this exact page, and the link underline is
//! the family badge green (#25D366).

use crate::icons::{draw as draw_icon, Icon};
use crate::theme::rgb;
use core::theme::{Rgb, Tokens};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

/// The page wash: WhatsApp's published cream.
pub(crate) const WASH: Rgb = Rgb(0xFC, 0xF5, 0xEB);
/// The card surface.
pub(crate) const CARD: Rgb = Rgb(0xFF, 0xFF, 0xFF);
/// Primary ink on the shell (WA Web charcoal).
pub(crate) const INK: Rgb = Rgb(0x1C, 0x1E, 0x21);
/// Secondary ink (captions, the footer lock line).
pub(crate) const INK_SECONDARY: Rgb = Rgb(0x54, 0x65, 0x6F);
/// Faint ink (the terms line, the lock glyph).
pub(crate) const INK_FAINT: Rgb = Rgb(0x86, 0x96, 0xA0);
/// Hairlines on the shell: field borders, step discs, the
/// step connector.
pub(crate) const HAIRLINE: Rgb = Rgb(0xD1, 0xD7, 0xDB);
/// The primary button's green, measured from the native
/// page's Next button.
pub(crate) const BUTTON_GREEN: Rgb = Rgb(0x22, 0xA8, 0x61);
/// The link underline green (the family badge green).
pub(crate) const LINK_GREEN: Rgb = Rgb(0x25, 0xD3, 0x66);
/// The QR modules' ink, measured from the native page's code
/// (a deep teal-charcoal, not pure black).
pub(crate) const QR_INK: Rgb = Rgb(0x19, 0x32, 0x34);

/// The card never grows past this, however wide the window:
/// the native page's card is a fixed-max sheet centred on the
/// wash.
pub(crate) const CARD_MAX_W: f32 = 1060.0;
/// The card's corner radius on the native page.
pub(crate) const CARD_RADIUS: u8 = 24;
/// Card padding: the native page's generous inset.
pub(crate) const CARD_PAD_X: f32 = 52.0;
/// Card vertical padding.
pub(crate) const CARD_PAD_Y: f32 = 44.0;
/// The form's width in phone mode: the country pill, the
/// number pill and the picker all span exactly it (the native
/// page's centred form column).
pub(crate) const FORM_W: f32 = 400.0;

/// The card's width for a window: the max sheet, or the
/// window minus a page margin on each side when narrower.
pub(crate) fn card_width(area_w: f32) -> f32 {
    CARD_MAX_W.min((area_w - 48.0).max(0.0))
}

/// Whether a card of this width lays the QR flow out in two
/// columns (steps left, code right) like the native page, or
/// stacks it in one column.
pub(crate) fn two_column(card_w: f32) -> bool {
    card_w >= 880.0
}

/// The page's top-left brand: the app's own mark (the shared
/// brand texture, never improvised) beside the wordmark. The
/// native page carries the WhatsApp logo here; the adaptation
/// is the app's brand in the same seat, in ink.
pub(crate) fn brand_row(ui: &mut egui::Ui) {
    if let Some(tex) = crate::widgets::brand_texture(ui.ctx(), Tokens::native_light()) {
        let size = Vec2::splat(30.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().image(
            tex,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    ui.add_space(8.0);
    ui.label(RichText::new("WhatsHeaven").font(crate::theme::semibold(19.0)).color(rgb(INK)));
}

/// One underlined link in the native page's voice: ink text,
/// a green underline, and an optional trailing glyph (the
/// diagonal arrow on help-style links, the chevron on the
/// mode-switch links). Hand-painted so the underline can wear
/// the green while the text stays ink. Returns the response;
/// the caller decides what a click does (an unwired link is
/// never painted by this function: see [`link_text`]).
pub(crate) fn link(ui: &mut egui::Ui, text: &str, glyph: Option<Icon>) -> egui::Response {
    link_impl(ui, text, 15.0, glyph, true)
}

/// The link's look without the link: styled text for the two
/// footer links whose native destinations this build cannot
/// open (see the connect screen's gap list). Painted with
/// Sense::hover so nothing about it invites a click.
pub(crate) fn link_text(ui: &mut egui::Ui, text: &str) {
    link_impl(ui, text, 15.0, None, false);
}

fn link_impl(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    glyph: Option<Icon>,
    interactive: bool,
) -> egui::Response {
    let font = FontId::proportional(size);
    let text_w = ui
        .ctx()
        .fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x);
    let glyph_w = if glyph.is_some() { 20.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(text_w + glyph_w, size + 8.0),
        if interactive { Sense::click() } else { Sense::hover() },
    );
    let painter = ui.painter();
    let ink = if interactive && resp.hovered() { Color32::BLACK } else { rgb(INK) };
    painter.text(Pos2::new(rect.left(), rect.center().y), Align2::LEFT_CENTER, text, font, ink);
    // The underline: 4pt under the text's baseline area, in
    // the family green, spanning the words only.
    let y = rect.bottom() - 2.0;
    painter.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.left() + text_w, y)],
        Stroke::new(2.0_f32, rgb(LINK_GREEN)),
    );
    if let Some(icon) = glyph {
        let center = Pos2::new(rect.left() + text_w + 10.0, rect.center().y);
        let bg = rgb(WASH);
        draw_icon(painter, icon, center, 15.0, ink, bg);
    }
    if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// The native page's primary button: a green pill, white
/// medium label, sized to its text. Hand-painted (like the
/// shared app button) so its fill is the measured green and
/// its label the page's 15pt, not the app button's 12pt.
pub(crate) fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let font = crate::theme::medium(15.0);
    let text_w = ui
        .ctx()
        .fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 56.0, 40.0), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("connect_primary", label), resp.hovered());
    let press =
        crate::anim::press_factor(ui, ("connect_primary", label), resp.is_pointer_button_down_on());
    let hovered = core::theme::hover_step(BUTTON_GREEN);
    let active = core::theme::pressed_step(BUTTON_GREEN);
    let cur = core::theme::mix(core::theme::mix(BUTTON_GREEN, hovered, hov), active, press);
    let radius = CornerRadius::same((rect.height() / 2.0).round() as u8);
    ui.painter().rect_filled(rect, radius, rgb(cur));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        Color32::WHITE,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What one step's disc shows: its number, or a check once
/// the flow has actually passed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepMark {
    Number,
    Check,
}

/// The marks for the connect steps. The steps are actions on
/// the user's phone, which this screen cannot observe one by
/// one, so while pairing is in progress every step is numbered
/// and none is checked: a check would claim progress the flow
/// has not seen. Only a linked session, which proves the
/// whole sequence happened, turns all three into checks.
fn step_marks(complete: bool) -> [StepMark; 3] {
    if complete {
        [StepMark::Check; 3]
    } else {
        [StepMark::Number; 3]
    }
}

/// The native step list: a white disc with a hairline ring
/// and its number (a green check once the flow has linked),
/// one row per step, a hairline connector running down the
/// discs' axis. Row heights come from the laid-out labels, so
/// a wrapped step grows its row instead of clipping.
pub(crate) fn steps(ui: &mut egui::Ui, items: &[String], complete: bool) {
    let marks = step_marks(complete);
    let width = ui.available_width();
    let text_x = 44.0;
    let font = FontId::proportional(16.5);
    let galleys: Vec<_> = items
        .iter()
        .map(|text| {
            ui.ctx().fonts_mut(|f| f.layout(text.clone(), font.clone(), rgb(INK), width - text_x))
        })
        .collect();
    let heights: Vec<f32> =
        galleys.iter().map(|g| (g.size().y + 22.0).max(54.0)).collect();
    let total: f32 = heights.iter().sum();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, total), Sense::hover());
    let painter = ui.painter();
    let cx = rect.left() + 14.0;
    let mut y = rect.top();
    let mut centers = Vec::with_capacity(items.len());
    for (i, h) in heights.iter().enumerate() {
        centers.push(Pos2::new(cx, y + h / 2.0));
        if i > 0 {
            let from = Pos2::new(cx, centers[i - 1].y + 15.0);
            let to = Pos2::new(cx, centers[i].y - 15.0);
            painter.line_segment([from, to], Stroke::new(1.0_f32, rgb(HAIRLINE)));
        }
        y += h;
    }
    for (i, (center, galley)) in centers.iter().zip(galleys.iter()).enumerate() {
        if marks[i] == StepMark::Check {
            painter.circle_filled(*center, 14.0, rgb(BUTTON_GREEN));
            draw_icon(
                painter,
                Icon::Check,
                *center,
                15.0,
                Color32::WHITE,
                rgb(BUTTON_GREEN),
            );
        } else {
            painter.circle_filled(*center, 14.0, Color32::WHITE);
            painter.circle_stroke(*center, 14.0, Stroke::new(1.0_f32, rgb(HAIRLINE)));
            painter.text(
                *center,
                Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::proportional(14.5),
                rgb(INK),
            );
        }
        painter.galley(
            Pos2::new(rect.left() + text_x, center.y - galley.size().y / 2.0),
            galley.clone(),
            rgb(INK),
        );
    }
}

/// The footer block under the card, centred: the sign-up
/// line, the encryption line with its lock, the terms line,
/// and the app's own unofficial-client disclaimer last in
/// the faintest voice. The sign-up and terms links are
/// styled text, not click targets: their native
/// destinations are not destinations this build can open
/// (the gap is recorded with the connect screen's work).
pub(crate) fn footer(ui: &mut egui::Ui) {
    // Each line is centred as a unit on the page axis: the
    // row is allocated at its measured content width (the
    // column's centre alignment then centres the row), and
    // the parts are laid out inside it.
    let no_account = crate::i18n::t("connect.no_account");
    let get_started = format!("{} \u{2197}", crate::i18n::t("connect.get_started"));
    let w1 = text_width(ui, &no_account, 15.0) + 6.0 + text_width(ui, &get_started, 15.0);
    let (row1, _) = ui.allocate_exact_size(Vec2::new(w1, 23.0), Sense::hover());
    let mut line1 = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row1)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    line1.label(RichText::new(no_account).size(15.0).color(rgb(INK)));
    line1.add_space(6.0);
    link_text(&mut line1, &get_started);
    ui.add_space(16.0);
    let encrypted = crate::i18n::t("connect.footer_encrypted");
    let w2 = 16.0 + 6.0 + text_width(ui, &encrypted, 14.0);
    let (row2, _) = ui.allocate_exact_size(Vec2::new(w2, 16.0), Sense::hover());
    let mut line2 = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row2)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let (icon_rect, _) = line2.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    draw_icon(
        line2.painter(),
        Icon::Lock,
        icon_rect.center(),
        15.0,
        rgb(INK_SECONDARY),
        rgb(WASH),
    );
    line2.add_space(6.0);
    line2.label(RichText::new(encrypted).size(14.0).color(rgb(INK_SECONDARY)));
    ui.add_space(12.0);
    ui.label(RichText::new(crate::i18n::t("connect.terms_privacy")).size(12.5).color(rgb(INK_FAINT)));
    ui.add_space(8.0);
    ui.label(
        RichText::new(crate::i18n::t("connect.disclaimer"))
            .size(11.5)
            .color(rgb(Tokens::native_light().text_faint)),
    );
}

/// The laid-out width of one line of text in the given
/// proportional size, for the footer's centred rows.
fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.ctx()
        .fonts_mut(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE))
        .size()
        .x
}

/// The WA glyph at the native QR's centre: the real WhatsApp
/// logo from WA Web's own asset set (`wa-logo` in the
/// vendored WDS extraction), rasterised unmodified except
/// for its ink, which is the measured QR ink. Never drawn by
/// hand and never substituted: a decode failure paints no
/// glyph rather than an imitation.
const WA_LOGO_PNG: &[u8] = include_bytes!("../assets/wa-logo.png");

/// The decoded WA glyph texture, decoded once and kept for
/// the life of the app (the brand texture's caching pattern).
pub(crate) fn wa_logo_texture(ctx: &egui::Context) -> Option<egui::TextureId> {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<Option<egui::TextureHandle>>> =
            const { std::cell::RefCell::new(None) };
    }
    CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(image::load_from_memory(WA_LOGO_PNG).ok().map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture("connect-wa-logo", color, egui::TextureOptions::LINEAR)
            }));
        }
        slot.as_ref().unwrap().as_ref().map(egui::TextureHandle::id)
    })
}

/// Paints the QR's centre the native way: a white disc
/// clearing the modules, the WA glyph inside it. The disc
/// and glyph scale with the code (the native proportions:
/// disc about 27% of the code's width, glyph about 21%).
pub(crate) fn paint_qr_center(painter: &egui::Painter, rect: Rect) {
    let center = rect.center();
    painter.circle_filled(center, rect.width() * 0.135, Color32::WHITE);
    if let Some(tex) = wa_logo_texture(painter.ctx()) {
        let w = rect.width() * 0.21;
        let glyph = Rect::from_center_size(center, Vec2::new(w, w * (372.0 / 384.0)));
        painter.image(
            tex,
            glyph,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{card_width, step_marks, two_column, StepMark, CARD_MAX_W};

    #[test]
    fn steps_are_numbered_until_the_flow_actually_links() {
        // In progress, no step may wear a check: the steps
        // happen on the phone, where this screen cannot see
        // them.
        assert_eq!(step_marks(false), [StepMark::Number; 3]);
        // A linked session proves the whole sequence happened.
        assert_eq!(step_marks(true), [StepMark::Check; 3]);
    }

    #[test]
    fn card_caps_at_the_native_max_and_respects_the_margins() {
        assert_eq!(card_width(1920.0), CARD_MAX_W);
        assert_eq!(card_width(1280.0), CARD_MAX_W);
        assert_eq!(card_width(800.0), 752.0);
        assert_eq!(card_width(390.0), 342.0);
    }

    #[test]
    fn two_columns_only_when_the_card_can_hold_them() {
        assert!(two_column(CARD_MAX_W));
        assert!(two_column(880.0));
        assert!(!two_column(879.0));
        assert!(!two_column(342.0));
    }
}
