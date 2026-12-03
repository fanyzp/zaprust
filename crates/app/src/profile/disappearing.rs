//! The disappearing-messages panel: the native per-chat
//! surface reached from the conversation header menu's
//! Disappearing messages row. It takes the profile dock's
//! body over, like the gallery: a back row with the title,
//! the clock-and-bubbles illustration, the explanation, one
//! radio per duration the protocol supports, and the footer
//! that leads to the account default timer in Settings.
//!
//! The durations are exactly [`core::model::EPHEMERAL_OPTIONS`]
//! (Off, 24 hours, 7 days, 90 days): those are the values the
//! vendored backend's `SetDisappearingTimer` carries. The
//! native "After reading" option has no counterpart in that
//! API, so it is not shown here rather than shown as a row
//! that could never take effect (UNVERIFIED).

use crate::icons::Icon;
use crate::theme::{rgb, SP_2, SP_3, SP_4};
use core::theme::Tokens;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Vec2};

/// Clicks gathered while the panel renders, applied by the
/// dock after the draw.
#[derive(Default)]
pub(super) struct DisappearingActions {
    /// Back to the profile body.
    pub back: bool,
    /// A duration was picked: seconds, `0` for off.
    pub pick: Option<u32>,
    /// The footer's default-timer link was clicked.
    pub open_settings: bool,
}

/// The native clock-and-bubbles artwork, as a raster asset.
/// Pictorial artwork ships as a raster derived from the
/// native reference (owner ruling, 1 Dec 2026): this PNG was
/// extracted from the native disappearing-messages panel
/// screenshot, its panel background removed by edge flood
/// fill with the edge pixels decontaminated, tightly trimmed,
/// and stored at twice the size it is displayed at below.
/// Hand-drawn shape reconstructions of the artwork are not
/// an acceptable substitute. The native light treatment of
/// this artwork is not evidenced anywhere, so the same asset
/// is shown on light tokens too (UNVERIFIED).
const ILLUSTRATION_BYTES: &[u8] = include_bytes!("../../assets/disappearing-messages.png");

/// The size the illustration is displayed at, in points: the
/// stored asset is exactly twice this in each dimension.
const ILLUSTRATION_SIZE: Vec2 = Vec2::new(208.0, 90.0);

/// The illustration texture, decoded once and kept for the
/// life of the app, through the same include-bytes plus
/// load-texture path as the brand mark. A decode failure
/// yields no artwork rather than an improvised substitute.
fn illustration_texture(ctx: &egui::Context) -> Option<egui::TextureId> {
    thread_local! {
        static ILLUSTRATION: std::cell::RefCell<Option<Option<egui::TextureHandle>>> =
            const { std::cell::RefCell::new(None) };
    }
    ILLUSTRATION.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(image::load_from_memory(ILLUSTRATION_BYTES).ok().map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture("disappearing-messages", color, egui::TextureOptions::LINEAR)
            }));
        }
        slot.as_ref().and_then(|inner| inner.as_ref().map(|h| h.id()))
    })
}

/// The clock-and-bubbles illustration, centred in the same
/// slot the panel has always given it.
fn illustration(ui: &mut egui::Ui, _t: Tokens) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 108.0), Sense::hover());
    if let Some(tex) = illustration_texture(ui.ctx()) {
        let art = Rect::from_center_size(rect.center(), ILLUSTRATION_SIZE);
        ui.painter().image(
            tex,
            art,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// The panel body: back row and title, illustration,
/// heading, explanation, the duration radios, and the
/// Settings footer.
pub(super) fn disappearing_panel_body(
    ui: &mut egui::Ui,
    t: Tokens,
    current: u32,
    actions: &mut DisappearingActions,
) {
    ui.horizontal(|ui| {
        if crate::widgets::icon_button(
            ui,
            t,
            Icon::ArrowBack,
            28.0,
            &crate::i18n::t("common.back"),
            None,
        )
        .clicked()
        {
            actions.back = true;
        }
        ui.label(
            RichText::new(crate::i18n::t("profile.disappearing"))
                .font(crate::theme::semibold(15.0))
                .color(rgb(t.text_primary)),
        );
    });
    ui.add_space(SP_3);
    illustration(ui, t);
    ui.add_space(SP_3);
    ui.label(
        RichText::new(crate::i18n::t("profile.disappearing_heading"))
            .font(crate::theme::semibold(15.0))
            .color(rgb(t.text_primary)),
    );
    ui.add_space(SP_2);
    // The body paragraph ends with the green Learn more link,
    // as in native: it opens the Help Center's disappearing
    // messages article through the system opener, the same
    // external-link path the gallery's link rows use.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(
            RichText::new(crate::i18n::t("profile.disappearing_body"))
                .size(13.0)
                .color(rgb(t.text_secondary)),
        );
        ui.label(RichText::new(" ").size(13.0));
        let link = ui
            .add(
                egui::Label::new(
                    RichText::new(crate::i18n::t("profile.disappearing_learn_more"))
                        .size(13.0)
                        .color(rgb(t.accent)),
                )
                .sense(Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if link.clicked() {
            let _ = open::that("https://faq.whatsapp.com/673193694148537");
        }
    });
    ui.add_space(SP_2);
    for secs in core::model::EPHEMERAL_OPTIONS {
        let label = crate::extras::ephemeral_duration_label(secs);
        if crate::widgets::radio_row(ui, t, current == secs, None, &label, "") {
            actions.pick = Some(secs);
        }
    }
    ui.add_space(SP_4);
    // Footer: one sentence whose middle segment is the real
    // link to the default-timer row in Settings > Privacy.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(
            RichText::new(crate::i18n::t("profile.disappearing_footer_before"))
                .size(13.0)
                .color(rgb(t.text_secondary)),
        );
        let link = ui
            .add(
                egui::Label::new(
                    RichText::new(crate::i18n::t("profile.disappearing_footer_link"))
                        .size(13.0)
                        .color(rgb(t.accent)),
                )
                .sense(Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if link.clicked() {
            actions.open_settings = true;
        }
        ui.label(
            RichText::new(crate::i18n::t("profile.disappearing_footer_after"))
                .size(13.0)
                .color(rgb(t.text_secondary)),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::{ILLUSTRATION_BYTES, ILLUSTRATION_SIZE};

    /// The shipped asset is the extracted native artwork: it
    /// decodes, it is stored at exactly twice its display
    /// size, and its corners are fully transparent, which is
    /// what proves the panel background was removed rather
    /// than baked in as a dark rectangle.
    #[test]
    fn illustration_asset_is_a_trimmed_transparent_raster_at_twice_display_size() {
        let img = image::load_from_memory(ILLUSTRATION_BYTES)
            .expect("the illustration asset decodes")
            .to_rgba8();
        assert_eq!(
            (img.width(), img.height()),
            ((ILLUSTRATION_SIZE.x * 2.0) as u32, (ILLUSTRATION_SIZE.y * 2.0) as u32),
            "the asset is stored at twice its display size"
        );
        for (x, y) in [
            (0, 0),
            (img.width() - 1, 0),
            (0, img.height() - 1),
            (img.width() - 1, img.height() - 1),
        ] {
            assert_eq!(img.get_pixel(x, y).0[3], 0, "corner ({x}, {y}) is transparent");
        }
        assert!(img.pixels().any(|p| p.0[3] == 255), "the artwork itself is opaque somewhere");
    }
}
