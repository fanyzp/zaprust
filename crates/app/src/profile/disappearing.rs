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
use eframe::egui::{self, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};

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

/// The clock-and-bubbles illustration: a green clock disc
/// with two hands, pale bubbles drifting off its left, and a
/// pale speech bubble on its right, painted flat like the
/// native artwork.
fn illustration(ui: &mut egui::Ui, t: Tokens) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 108.0), Sense::hover());
    let painter = ui.painter();
    let accent = rgb(t.accent);
    let pale = rgb(core::theme::mix(t.accent, core::theme::Rgb(0xFF, 0xFF, 0xFF), 0.78));
    let cx = rect.center().x;
    let cy = rect.center().y;
    // Speech bubble behind the clock's right side.
    let bubble =
        Rect::from_min_max(Pos2::new(cx + 18.0, cy - 26.0), Pos2::new(cx + 88.0, cy + 18.0));
    painter.rect_filled(bubble, CornerRadius::same(10), pale);
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(cx + 18.0, cy + 8.0), Pos2::new(cx + 34.0, cy + 30.0)),
        CornerRadius::same(3),
        pale,
    );
    // Bubbles drifting off the left.
    painter.circle_filled(Pos2::new(cx - 78.0, cy - 18.0), 5.0, pale);
    painter.circle_filled(Pos2::new(cx - 64.0, cy - 30.0), 8.0, pale);
    painter.circle_filled(Pos2::new(cx - 52.0, cy + 16.0), 13.0, pale);
    painter.circle_filled(Pos2::new(cx - 34.0, cy + 28.0), 9.0, pale);
    // The clock disc.
    let clock = Pos2::new(cx, cy);
    painter.circle_filled(clock, 34.0, accent);
    // Hour dots at the quarter points.
    for (dx, dy) in [(0.0, -26.0), (26.0, 0.0), (0.0, 26.0), (-26.0, 0.0)] {
        painter.circle_filled(Pos2::new(clock.x + dx, clock.y + dy), 2.2, rgb(t.bg_panel));
    }
    // Hands: up and to the right, in the panel colour.
    let hand = Stroke::new(3.5_f32, rgb(t.bg_panel));
    painter.line_segment([clock, Pos2::new(clock.x, clock.y - 19.0)], hand);
    painter.line_segment([clock, Pos2::new(clock.x + 13.0, clock.y + 9.0)], hand);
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
