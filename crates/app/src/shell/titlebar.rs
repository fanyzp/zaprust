use crate::state::App;
use crate::theme::rgb;
use eframe::egui::{self, Sense, Vec2};

/// The custom titlebar's height: the window
/// is frameless (`with_decorations(false)` in main.rs), so
/// the app paints this strip itself at the top of every
/// shell state, with the brand, the drag surface and the
/// window controls.
pub(crate) const TITLEBAR_H: f32 = 36.0;

/// The bundled plate mark the titlebar paints beside the
/// title, the same PNG the OS window icon uses.
const TITLEBAR_ICON_BYTES: &[u8] =
    include_bytes!("../../../../packaging/icons/whatsheaven-plate-256.png");

impl App {
    /// The custom titlebar: a strip at the top
    /// of the window carrying the app mark, the title, and the
    /// minimize / maximize / close controls, drawn in every
    /// shell state. The strip is the window's drag surface
    /// (dragging starts the platform move, a double click
    /// toggles maximization); the close control sends the
    /// ordinary close command, so the tray's close handling
    /// intercepts it exactly as it intercepts a platform
    /// frame's close. The maximized state is read from the
    /// viewport info each frame, so the middle control swaps
    /// between its maximize and restore forms on the real
    /// state, never on a remembered one.
    pub(super) fn draw_titlebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = self.tokens();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        // The cached icon handle reads out first and the
        // decode runs outside any context lock: in this egui
        // version every context accessor takes the same write
        // lock, so decoding (which loads a texture) inside a
        // data_mut closure deadlocks the first frame.
        let icon_id = egui::Id::unique("titlebar_icon");
        let icon_tex: Option<egui::TextureHandle> =
            ctx.data(|d| d.get_temp::<egui::TextureHandle>(icon_id)).or_else(|| {
                let tex = crate::media::decode_photo(&ctx, TITLEBAR_ICON_BYTES);
                if let Some(tex) = &tex {
                    ctx.data_mut(|d| d.insert_temp(icon_id, tex.clone()));
                }
                tex
            });
        let mut command: Option<egui::ViewportCommand> = None;
        egui::Panel::top("titlebar")
            .exact_size(TITLEBAR_H)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)))
            .show(ui, |ui| {
                let strip = ui.available_rect_before_wrap();
                let button_w = 46.0;
                let buttons_left = strip.right() - button_w * 3.0;
                // The drag surface: everything left of the
                // window controls.
                let drag_rect =
                    egui::Rect::from_min_max(strip.min, egui::pos2(buttons_left, strip.bottom()));
                let drag = ui.interact(
                    drag_rect,
                    egui::Id::unique("titlebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    command = Some(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    command = Some(egui::ViewportCommand::Maximized(!maximized));
                }
                let painter = ui.painter();
                if let Some(tex) = &icon_tex {
                    let icon_rect = egui::Rect::from_min_size(
                        egui::pos2(strip.left() + 10.0, strip.center().y - 10.0),
                        Vec2::splat(20.0),
                    );
                    painter.image(
                        tex.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                painter.text(
                    egui::pos2(strip.left() + 38.0, strip.center().y),
                    egui::Align2::LEFT_CENTER,
                    "WhatsHeaven",
                    crate::theme::medium(12.0),
                    rgb(t.text_secondary),
                );
                // The window controls, right to left in
                // platform order: minimize, maximize or
                // restore, close.
                let controls: [(bool, &str); 3] =
                    [(false, "minimize"), (maximized, "maximize"), (false, "close")];
                for (index, (is_restore, name)) in controls.iter().enumerate() {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(buttons_left + button_w * index as f32, strip.top()),
                        Vec2::new(button_w, strip.height()),
                    );
                    let resp = ui.interact(
                        rect,
                        egui::Id::unique(("titlebar_control", name)),
                        Sense::click(),
                    );
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        let wash =
                            if *name == "close" { rgb(t.danger) } else { rgb(t.bg_panel_alt) };
                        painter.rect_filled(rect, egui::CornerRadius::ZERO, wash);
                    }
                    let glyph_color = if *name == "close" && resp.hovered() {
                        egui::Color32::WHITE
                    } else {
                        rgb(t.text_secondary)
                    };
                    let center = rect.center();
                    match *name {
                        "minimize" => {
                            painter.line_segment(
                                [
                                    egui::pos2(center.x - 5.0, center.y),
                                    egui::pos2(center.x + 5.0, center.y),
                                ],
                                egui::Stroke::new(1.0, glyph_color),
                            );
                        }
                        "close" => {
                            crate::icons::draw(
                                painter,
                                crate::icons::Icon::X,
                                center,
                                crate::icons::SIZE_ROW,
                                glyph_color,
                                rgb(t.bg_panel),
                            );
                        }
                        _ => {
                            // Maximize and restore are drawn as
                            // window rectangles: the icon font
                            // subset carries no square glyph.
                            let stroke = egui::Stroke::new(1.0, glyph_color);
                            if *is_restore {
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(
                                        egui::pos2(center.x + 2.0, center.y - 2.0),
                                        Vec2::splat(7.0),
                                    ),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(
                                        egui::pos2(center.x - 2.0, center.y + 2.0),
                                        Vec2::splat(7.0),
                                    ),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                            } else {
                                painter.rect_stroke(
                                    egui::Rect::from_center_size(center, Vec2::splat(9.0)),
                                    egui::CornerRadius::ZERO,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    if resp.clicked() {
                        command = Some(match *name {
                            "minimize" => egui::ViewportCommand::Minimized(true),
                            "close" => egui::ViewportCommand::Close,
                            _ => egui::ViewportCommand::Maximized(!maximized),
                        });
                    }
                }
            });
        if let Some(command) = command {
            ctx.send_viewport_cmd(command);
        }
    }
}
