//! Scroll-activity scrollbar boost.
//!
//! The global scroll style (`theme::apply_visuals`) rests
//! every bar at a whisper: a 3 px sliver at dormant opacity,
//! firming up only when the pointer hovers the area or the
//! bar. That leaves scrolling itself as the one input that
//! does not raise the bar: wheel, touchpad, drag and keyboard
//! scrolling with the pointer parked elsewhere leaves it
//! dormant. This wrapper closes that gap. It watches each
//! area's own reported state (offset and velocity from
//! `ScrollAreaOutput.state`) and, while the area is scrolling
//! or just was (the linger token in `motion::dur`), scopes a
//! style override around that area's `show` that raises its
//! bars to the interact presence the global style already
//! defines. The override is per area and is restored the
//! moment `show` returns, so one area's activity never boosts
//! another area's bars, and at rest every bar returns to the
//! shared dormant state. The tracker only ever observes the
//! output state; it never consumes or alters scrolling.

use egui;

/// One area's scroll activity, kept in egui's persisted
/// memory under the area's own id: the last offset the area
/// reported and the frame time it last moved. Comparing the
/// reported offset frame over frame is what makes every
/// scroll input count: wheel, touchpad kinetic, scrollbar
/// drag, keyboard and programmatic scrolls all move it.
#[derive(Clone, Copy)]
struct ScrollActivity {
    last_offset: egui::Vec2,
    last_active: f64,
}

fn activity_id(id: egui::Id) -> egui::Id {
    id.with("scroll_activity")
}

/// Shows `area` in `ui` with the scroll-activity boost scoped
/// to it. `salt` names the area: it becomes the area's egui
/// id salt, so callers pass the salt the area already had, or
/// a fresh stable one. The closure is the area's contents,
/// exactly as with `ScrollArea::show`.
pub fn show_scroll_area<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let id = ui.make_persistent_id(salt);
    show_boosted(ui, id, area.id_salt(salt), |area, ui| area.show(ui, contents))
}

/// The variable-height counterpart of [`show_scroll_rows`]:
/// for lists whose rows do not all share one height (the chat
/// list's parent-line rows stand taller than the standard
/// rows), where `show_rows`' single row height cannot express
/// the layout. Prefix sums over `row_heights` give the
/// content height and the visible range for the viewport,
/// the same construction `show_rows` performs for the
/// uniform case; the closure receives that range, exactly
/// as with `show_rows`.
pub fn show_scroll_rows_variable<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    row_heights: &[f32],
    contents: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let id = ui.make_persistent_id(salt);
    show_boosted(ui, id, area.id_salt(salt), |area, ui| {
        area.show_viewport(ui, |ui, viewport| {
            let spacing_y = ui.spacing().item_spacing.y;
            let total = row_heights.len();
            let mut tops: Vec<f32> = Vec::with_capacity(total + 1);
            let mut bottoms: Vec<f32> = Vec::with_capacity(total);
            tops.push(0.0);
            for h in row_heights {
                let top = *tops.last().unwrap_or(&0.0);
                bottoms.push(top + h);
                tops.push(top + h + spacing_y);
            }
            ui.set_height((tops[total] - spacing_y).max(0.0));
            let mut min_row = bottoms.partition_point(|&b| b <= viewport.min.y);
            let mut max_row = tops[..total].partition_point(|&t| t < viewport.max.y) + 1;
            if max_row > total {
                let diff = max_row.saturating_sub(min_row);
                max_row = total;
                min_row = total.saturating_sub(diff);
            }
            let y_min = ui.max_rect().top() + tops[min_row];
            let y_max = ui.max_rect().top() + tops[max_row];
            let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), y_min..=y_max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.skip_ahead_auto_ids(min_row);
                contents(ui, min_row..max_row)
            })
            .inner
        })
    })
}

/// The `show_rows` counterpart of [`show_scroll_area`].
pub fn show_scroll_rows<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    row_height: f32,
    total_rows: usize,
    contents: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let id = ui.make_persistent_id(salt);
    show_boosted(ui, id, area.id_salt(salt), |area, ui| {
        area.show_rows(ui, row_height, total_rows, contents)
    })
}

/// The panel-edge counterpart of [`show_scroll_area`], for
/// the left list panels. A panel frame insets its content
/// by [`crate::theme::LIST_PANEL_INSET_X`] on both sides,
/// and a floating scroll bar anchors to its scroll area's
/// outer rect, so inside the inset frame the bar floats
/// one inset short of the panel's right edge: a bright
/// full-height strip hanging in the panel's margin, which
/// reads as a drag grip on the seam. This variant widens
/// the area's ui by the inset on the right, so the bar
/// lands flush on the panel edge like the native client's,
/// and hands the inset back to the contents as a right
/// margin, so the rows keep exactly the geometry the plain
/// variant gives them. Only the bar moves.
pub fn show_scroll_area_at_panel_edge<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    show_at_panel_edge(ui, |ui| show_scroll_area(ui, salt, area, |ui| inset_right(ui, contents)))
}

/// The panel-edge counterpart of [`show_scroll_rows`];
/// see [`show_scroll_area_at_panel_edge`].
pub fn show_scroll_rows_at_panel_edge<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    row_height: f32,
    total_rows: usize,
    contents: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    show_at_panel_edge(ui, |ui| {
        show_scroll_rows(ui, salt, area, row_height, total_rows, |ui, range| {
            inset_right(ui, |ui| contents(ui, range))
        })
    })
}

/// The panel-edge counterpart of
/// [`show_scroll_rows_variable`]; see
/// [`show_scroll_area_at_panel_edge`].
pub fn show_scroll_rows_variable_at_panel_edge<R>(
    ui: &mut egui::Ui,
    salt: &str,
    area: egui::ScrollArea,
    row_heights: &[f32],
    contents: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    show_at_panel_edge(ui, |ui| {
        show_scroll_rows_variable(ui, salt, area, row_heights, |ui, range| {
            inset_right(ui, |ui| contents(ui, range))
        })
    })
}

/// Runs `show` in a child ui widened on the right by the
/// list inset, so a scroll area shown inside reaches the
/// hosting panel's right edge; the child's height is handed
/// back to the parent's layout as usual. The hand-back
/// advances the parent's cursor after a rect with the
/// child's height but the ORIGINAL right edge: advancing
/// after the widened rect (what a scope does) hands the
/// widened edge to every sibling that follows, so a second
/// panel-edge area in the same panel would inset from the
/// panel edge itself and its rows would run one inset too
/// wide. The widening is this area's alone.
fn show_at_panel_edge<R>(
    ui: &mut egui::Ui,
    show: impl FnOnce(&mut egui::Ui) -> egui::scroll_area::ScrollAreaOutput<R>,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let avail = ui.available_rect_before_wrap();
    let mut wide = avail;
    wide.max.x += f32::from(crate::theme::LIST_PANEL_INSET_X);
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(wide).layout(*ui.layout()));
    let out = show(&mut child);
    let mut placed = child.min_rect();
    placed.max.x = avail.max.x;
    ui.advance_cursor_after_rect(placed);
    out
}

/// The contents-side half of the panel-edge widening: the
/// list inset as a right margin, so content shown in the
/// widened area keeps its inset from the panel edge.
fn inset_right<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            right: crate::theme::LIST_PANEL_INSET_X,
            ..Default::default()
        })
        .show(ui, contents)
        .inner
}

fn show_boosted<R>(
    ui: &mut egui::Ui,
    id: egui::Id,
    area: egui::ScrollArea,
    show: impl FnOnce(egui::ScrollArea, &mut egui::Ui) -> egui::scroll_area::ScrollAreaOutput<R>,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let linger = crate::motion::dur::SCROLL_BOOST_LINGER / 1000.0;
    let previous = ctx.data_mut(|d| d.get_persisted::<ScrollActivity>(activity_id(id)));
    let boosted = previous.is_some_and(|a| now - a.last_active < linger);
    // The boost reuses the global style's own interact
    // presence: an active area's resting bar paints at the
    // opacity and width a dragged bar gets, so the boosted
    // and dragged states can never drift into two dialects.
    let resting = ui.style().spacing.scroll;
    if boosted {
        let scroll = &mut ui.style_mut().spacing.scroll;
        scroll.dormant_handle_opacity = resting.interact_handle_opacity;
        scroll.active_handle_opacity = resting.interact_handle_opacity;
        scroll.floating_width = resting.bar_width;
    }
    let out = show(area, ui);
    if boosted {
        ui.style_mut().spacing.scroll = resting;
    }
    // Record this frame's movement for the next: an offset
    // that moved, or a velocity still carrying the area, is
    // activity. An area's first sight only seeds the record:
    // a restored offset is not a scroll.
    let offset = out.state.clamped_offset();
    let moving = previous.is_some()
        && (offset != previous.map_or(offset, |a| a.last_offset)
            || out.state.velocity().length() > 1.0);
    let last_active =
        if moving { now } else { previous.map_or(f64::NEG_INFINITY, |a| a.last_active) };
    ctx.data_mut(|d| {
        d.insert_persisted(activity_id(id), ScrollActivity { last_offset: offset, last_active });
    });
    if moving || boosted {
        // One wake at the linger's end, so the bars can fall
        // back even if nothing else repaints: the wake lands,
        // finds the linger expired, and asks for nothing more.
        let remaining = (linger - (now - last_active)).max(0.0);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
    }
    out
}
