//! Per-kind paint for the card bubbles of message_bubble:
//! documents, audio files, polls, events, locations,
//! contacts and orders, split out of the entry at step
//! 8b. The arms are verbatim; the shared locals arrive
//! through the frame and the parameter list.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_cards(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &BubbleFrame,
    media: &MediaCtx,
    body_galley: &std::sync::Arc<egui::Galley>,
    x: f32,
    y: f32,
    inner_w: f32,
    bubble_color: Color32,
) -> Option<BubbleAction> {
    let msg = frame.msg;
    let t = frame.t;
    let mine = frame.mine;
    let body_font = frame.body_font.clone();
    let text_color = frame.text_color;
    let secondary = frame.secondary;
    let layout = frame.layout;
    let mut chip_action: Option<BubbleAction> = None;
    match &msg.kind {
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
                let banner = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, DOC_THUMB_H));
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
            let row_y = y + if has_thumb { DOC_THUMB_H + DOC_CARD_PAD_Y } else { DOC_CARD_PAD_Y };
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
                &doc_sub_line(*size_bytes, *page_count, media.view_once, media.view_once_opened),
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
                // The chip's own interact consumes the click,
                // so the bubble-level click pass never sees it:
                // the download is dispatched from this response
                // itself, or the chip is a dead control.
                if resp.clicked() {
                    chip_action = Some(BubbleAction::Download(msg.id));
                }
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
            let card = Rect::from_min_size(Pos2::new(x, y), Vec2::new(inner_w, doc_card_h(false)));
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
                // The chip's own interact consumes the click,
                // so the bubble-level click pass never sees it:
                // the download is dispatched from this response
                // itself, or the chip is a dead control.
                if resp.clicked() {
                    chip_action = Some(BubbleAction::Download(msg.id));
                }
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
            let g =
                layout_text(ui, &core::bidi::display(name), body_font.clone(), text_color, inner_w);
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
                    let btn = Rect::from_min_size(Pos2::new(bx, cy), Vec2::new(bw, EVENT_RSVP_H));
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
                    let g = layout_text(ui, &count, FontId::proportional(15.0), text_color, 30.0);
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
            let g = layout_text(ui, &coords, FontId::proportional(12.0), secondary, inner_w - 34.0);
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
            let g = layout_text(ui, phone, FontId::proportional(12.0), secondary, inner_w - 40.0);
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
            let g =
                layout_text(ui, &summary, FontId::proportional(12.0), secondary, inner_w - 40.0);
            painter.galley(Pos2::new(x + 36.0, y + 22.0), g, secondary);
        }
        _ => {}
    }
    chip_action
}
