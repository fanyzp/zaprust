//! The info dock's narrow-window overlay placement (owner
//! ruling, 1 Dec 2026): when the zone beside the chat list
//! cannot hold the conversation at its minimum plus the dock
//! at full width, the dock stops taking layout space and
//! docks over the conversation area at the zone's right edge
//! instead. Split out of `super::mod`'s conversation draw so
//! that file keeps its legacy size.

use crate::state::App;
use crate::theme::rgb;
use core::theme::Tokens;
use eframe::egui::{self, Stroke};

/// The dock's placement decision for one frame: whether the
/// dock overlays the conversation zone, and the width its
/// glide scalar targets. The dock takes the whole zone width
/// in single-pane (it is the only thing on screen) and in the
/// overlay band (it covers the conversation area); the wide
/// band keeps the inline panel capped at the dock's full
/// width and at just over half the zone beside the chat list,
/// so the conversation column keeps a usable share instead of
/// being squeezed to a sliver.
pub(super) fn dock_layout(zone_width: f32, single_pane: bool, profile_open: bool) -> (bool, f32) {
    let overlay = !single_pane && crate::state::dock_overlays(zone_width);
    let target = if profile_open {
        if single_pane || overlay {
            zone_width
        } else {
            (zone_width * 0.55).min(crate::state::DOCK_WIDTH)
        }
    } else {
        0.0
    };
    (overlay, target)
}

/// Paints the overlay dock: an area docked to the
/// conversation zone's right edge, over the central panel the
/// conversation just rendered into, so the conversation stays
/// laid out underneath and reappears untouched when the dock
/// closes. Its width glides with the caller's scalar: the
/// panel slides in from the right edge as it grows.
pub(super) fn paint_overlay_dock(
    app: &mut App,
    root: &mut egui::Ui,
    t: Tokens,
    zone_rect: egui::Rect,
    dock_w: f32,
    exiting: bool,
) {
    let dock_rect = egui::Rect::from_min_max(
        egui::pos2(zone_rect.right() - dock_w, zone_rect.top()),
        zone_rect.right_bottom(),
    );
    let seam = rgb(t.border);
    root.painter().rect_filled(dock_rect, egui::CornerRadius::ZERO, rgb(t.bg_panel));
    root.painter().vline(
        dock_rect.left() + 0.5,
        dock_rect.y_range(),
        Stroke::new(
            1.0_f32,
            egui::Color32::from_rgba_unmultiplied(seam.r(), seam.g(), seam.b(), 100),
        ),
    );
    let mut dock_ui = root.new_child(
        egui::UiBuilder::new()
            .max_rect(dock_rect.shrink2(egui::vec2(16.0, 12.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    app.draw_profile_dock(&mut dock_ui, exiting);
}
