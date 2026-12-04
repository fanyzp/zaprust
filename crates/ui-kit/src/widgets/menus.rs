//! Popup menu rows: the one row style for context menus and popup menus.

use crate::theme::rgb;
use core::theme::{Rgb, Tokens};
use egui::{self, FontId};

/// The sense a menu row allocates with: click normally, hover
/// only inside a disabled scope, so a menu playing its exit
/// animation (drawn disabled) can never be clicked through.
fn menu_sense(ui: &egui::Ui) -> egui::Sense {
    if ui.is_enabled() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    }
}

/// Paints one menu row's hover and pressed wash through the
/// shared animation factors, so menu rows crossfade on the
/// motion system's HOVER and PRESS durations (and snap
/// instantly under Motion Off) like every other row and button,
/// instead of snapping between hard fills.
fn menu_wash(ui: &mut egui::Ui, t: Tokens, rect: egui::Rect, resp: &egui::Response, key: &str) {
    let hov = crate::anim::hover_factor(ui, ("menu_row", key), resp.hovered());
    let press = crate::anim::press_factor(ui, ("menu_row", key), resp.is_pointer_button_down_on());
    if press > 0.001 {
        let pressed = core::theme::pressed_step(t.bg_panel_alt);
        let fill = core::theme::mix(t.bg_panel_alt, pressed, press);
        ui.painter().rect_filled(rect, egui::CornerRadius::same(8), rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(t.bg_panel, t.bg_panel_alt, hov);
        ui.painter().rect_filled(rect, egui::CornerRadius::same(8), rgb(fill));
    }
}

/// A popup menu row with the standard icon gutter: an 18 px icon
/// slot at a fixed inset on every row, so labels align down the
/// whole menu, plus an optional right-aligned shortcut hint.
/// Hints are only ever passed for shortcuts that really exist;
/// most actions have none and pass `None`.
pub fn menu_item_icon(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Option<crate::icons::Icon>,
    label: &str,
    hint: Option<&str>,
) -> egui::Response {
    menu_item_row(ui, t, icon.map(|i| (i, t.text_secondary)), label, hint, false)
}

/// Like [`menu_item_icon`], with the icon drawn in a caller
/// colour (the star on an already-starred message, in the
/// accent, say).
pub fn menu_item_icon_tinted(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: crate::icons::Icon,
    color: Rgb,
    label: &str,
) -> egui::Response {
    menu_item_row(ui, t, Some((icon, color)), label, None, false)
}

/// A destructive popup menu row: icon and label in the danger
/// colour, same gutter anatomy as [`menu_item_icon`].
pub fn menu_item_danger(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: crate::icons::Icon,
    label: &str,
) -> egui::Response {
    menu_item_row(ui, t, Some((icon, t.danger)), label, None, true)
}

/// A popup row with a title and a description line under
/// it (a list message's pickable rows in the selection
/// sheet): no icon gutter, the sheet's rows name options,
/// not actions. Without a description the row keeps the
/// single-line height. The wash is the menu rows' own, so
/// the sheet's rows hover and press like every other popup
/// row.
pub fn menu_item_stacked(
    ui: &mut egui::Ui,
    t: Tokens,
    title: &str,
    description: &str,
) -> egui::Response {
    let width = ui.available_width().max(120.0);
    // Title and description wrap at the row's text width:
    // both are sender-controlled (a list message's row text),
    // and an unbounded single line would paint past the
    // sheet's edge. The row's height comes from the laid-out
    // galleys, keeping the rhythm the fixed heights encoded
    // (38 title-only, 54 with a one-line description).
    let text_w = (width - 32.0).max(0.0);
    let wrap_job = |text: &str, font: FontId, color: Rgb| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat { font_id: font, color: rgb(color), ..Default::default() },
        );
        job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
            egui::TextWrapMode::Wrap,
            text_w,
        );
        job
    };
    let title_galley =
        ui.painter().layout_job(wrap_job(title, crate::theme::medium(13.0), t.text_primary));
    let desc_galley = if description.is_empty() {
        None
    } else {
        Some(ui.painter().layout_job(wrap_job(
            description,
            FontId::proportional(12.0),
            t.text_faint,
        )))
    };
    let height = match &desc_galley {
        None => 38.0f32.max(title_galley.size().y + 22.0),
        Some(galley) => title_galley.size().y + galley.size().y + 23.0,
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), menu_sense(ui));
    menu_wash(ui, t, rect, &resp, title);
    let x = rect.left() + 16.0;
    match &desc_galley {
        None => {
            let y = rect.center().y - title_galley.size().y / 2.0;
            ui.painter().galley(egui::pos2(x, y), title_galley, rgb(t.text_primary));
        }
        Some(galley) => {
            let desc_y = rect.top() + 13.0 + title_galley.size().y;
            ui.painter().galley(egui::pos2(x, rect.top() + 10.0), title_galley, rgb(t.text_primary));
            ui.painter().galley(egui::pos2(x, desc_y), galley.clone(), rgb(t.text_faint));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn menu_item_row(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Option<(crate::icons::Icon, Rgb)>,
    label: &str,
    hint: Option<&str>,
    danger: bool,
) -> egui::Response {
    let width = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 32.0), menu_sense(ui));
    menu_wash(ui, t, rect, &resp, label);
    if let Some((icon, color)) = icon {
        crate::icons::draw(
            ui.painter(),
            icon,
            egui::pos2(rect.left() + 19.0, rect.center().y),
            crate::icons::SIZE_MENU,
            rgb(color),
            rgb(t.bg_panel),
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crate::theme::medium(12.0),
        if danger { rgb(t.danger) } else { rgb(t.text_primary) },
    );
    if let Some(hint) = hint {
        ui.painter().text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            hint,
            FontId::proportional(12.0),
            rgb(t.text_faint),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
