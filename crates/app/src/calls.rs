//! Calls panel: the call history as a LEFT panel (the WhatsApp
//! / Telegram pattern for secondary lists), while the
//! conversation stays on the right. One row paradigm serves
//! the panel and portrait alike: a header with a back chevron,
//! the title and a labelled New call primary button; the All /
//! Missed chip strip; the panel's search; the shortcut circles
//! row (recent contacts and the favorites filter); a "Recent"
//! section label; and rows with the contact's avatar and name
//! (missed calls in the danger color), a direction glyph with
//! the day, time and duration in the subtitle line, and a
//! call-back action at the trailing edge whose glyph matches
//! the entry's kind. A row carries no permanent info button:
//! opening the row's chat puts the contact's info one tap away
//! in the conversation header, the surface that owns it.
//!
//! Portrait mode draws its own slice of the same data, cut to
//! the owner's phone reference (the native dialer's log): big
//! title and search icon, the same chips, shortcut row and
//! rows, a bold "Recent" header, and the new call action on
//! the tab's FAB (see `draw_calls_panel_portrait`).
//!
//! Clicks are wired honestly: ZapRust's call flow is
//! backend-driven and exists only in live mode (the offline
//! demo has no call path at all), so a row click or a picker
//! choice opens the chat in demo mode, and in live mode opens
//! the chat and starts the call through the same header path
//! the conversation uses. The history itself comes from
//! [`call_log_source`]: the archive's persisted records in
//! live mode (loaded when the session starts and extended as
//! calls complete), the scripted demo log in demo mode. The
//! two never mix.

use crate::state::{App, Screen};
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_2_5, SP_3, SP_3_5, SP_SECTION};
use core::filter::ChatFilter;
use core::model::{CallDirection, CallEntry, CallKind, Chat, ChatKind};
use eframe::egui::{
    self, Align2, CornerRadius, FontId, Margin, Pos2, RichText, Sense, Stroke, Vec2,
};

/// The demo call history, seeded from the demo contacts and
/// spread across the past week relative to `now` (unix
/// seconds): a mix of voice and video, incoming and outgoing
/// and missed, with and without recorded durations. Entries 1
/// and 10 are a consecutive pair from the same contact so the
/// grouped count shows in the demo list.
pub(crate) fn demo_call_log(now: i64) -> Vec<CallEntry> {
    const H: i64 = 3_600;
    const D: i64 = 86_400;
    let entry = |id: u64,
                 chat_id: u64,
                 kind: CallKind,
                 direction: CallDirection,
                 missed: bool,
                 duration_secs: u32,
                 timestamp: i64| CallEntry {
        id,
        chat_id,
        kind,
        direction,
        missed,
        duration_secs,
        timestamp,
    };
    vec![
        entry(1, 4, CallKind::Voice, CallDirection::Incoming, false, 131, now - 2 * H),
        entry(10, 4, CallKind::Voice, CallDirection::Incoming, false, 89, now - 3 * H),
        entry(2, 2, CallKind::Video, CallDirection::Outgoing, false, 45, now - 5 * H),
        entry(3, 7, CallKind::Voice, CallDirection::Incoming, true, 0, now - 26 * H),
        entry(4, 4, CallKind::Voice, CallDirection::Outgoing, false, 25, now - 30 * H),
        entry(5, 11, CallKind::Voice, CallDirection::Incoming, true, 0, now - 2 * D - H),
        entry(6, 2, CallKind::Voice, CallDirection::Incoming, false, 367, now - 3 * D),
        entry(7, 7, CallKind::Video, CallDirection::Incoming, true, 0, now - 4 * D - 2 * H),
        entry(8, 4, CallKind::Video, CallDirection::Outgoing, false, 754, now - 5 * D),
        entry(9, 11, CallKind::Voice, CallDirection::Outgoing, false, 61, now - 6 * D - H / 2),
    ]
}

/// Talk time the way the reference status lines write it:
/// "2 min 11 s", "45 s", "2 min", "1 h 5 min".
fn format_duration_label(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        if s > 0 {
            format!("{m} min {s} s")
        } else {
            format!("{m} min")
        }
    } else {
        format!("{s} s")
    }
}

/// The row's right-aligned day: "Today" or "Yesterday" while
/// the day formatter says so, the weekday name after that (the
/// formatter's full-date labels resolve back to their weekday
/// through the same UTC day grid).
fn relative_day(timestamp: i64) -> String {
    let label = crate::live::fmt_day(timestamp);
    if label == "Today" || label == "Yesterday" {
        return label;
    }
    const WEEKDAYS: [&str; 7] =
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    // Day 0 of the unix epoch was a Thursday.
    WEEKDAYS[((timestamp.div_euclid(86_400) + 4).rem_euclid(7)) as usize].to_owned()
}

/// The direction glyph a row shows: the missed glyph for a
/// missed call whatever its direction, the made / received
/// glyphs for connected calls.
fn direction_icon(entry: &CallEntry) -> crate::icons::Icon {
    if entry.missed {
        crate::icons::Icon::CallMissed
    } else if entry.direction == CallDirection::Outgoing {
        crate::icons::Icon::CallMade
    } else {
        crate::icons::Icon::CallReceived
    }
}

/// One display row: the newest entry of a run of consecutive
/// entries for the same chat, direction and outcome, plus how
/// many entries the run holds. The reference writes the count
/// after the name ("Name (2)"); the row's status line and date
/// are the newest entry's, the same thing the reference shows.
struct CallRow<'a> {
    entry: &'a CallEntry,
    count: usize,
}

/// The portrait row's second line, in the reference phone
/// log's shape: the day and the clock time ("Yesterday,
/// 18:47"), with the talk time appended for connected calls
/// that recorded one. Missed calls carry no duration, the
/// same rule the panel's status line follows.
fn day_time_line(entry: &CallEntry) -> String {
    let mut line =
        format!("{}, {}", relative_day(entry.timestamp), crate::live::fmt_time(entry.timestamp));
    if !entry.missed && entry.duration_secs > 0 {
        line.push_str(&format!(" · {}", format_duration_label(entry.duration_secs)));
    }
    line
}

/// The glyph a row's call-back action carries: the camera for
/// a video entry, the handset for a voice one, so the action
/// restarts the kind of call the entry records.
fn call_back_icon(entry: &CallEntry) -> crate::icons::Icon {
    if entry.kind == CallKind::Video {
        crate::icons::Icon::Video
    } else {
        crate::icons::Icon::Phone
    }
}

/// One trailing action on a new call picker row: the call kind
/// it starts, the glyph it draws and the locale key that names
/// it. The picker renders exactly this list per row, so a row
/// can never offer one kind without the other.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PickerAction {
    video: bool,
    icon: crate::icons::Icon,
    label_key: &'static str,
}

/// The call actions a picker row carries, voice first. Both
/// kinds start real calls in every mode that can call at all:
/// video calling is built (the call card carries the stage
/// and the camera toggle), so the video action is a real
/// offer everywhere it is listed. Windows has no camera
/// capture (the camera crate is a no-op there), so the video
/// action is not offered on Windows: offering it would
/// promise a camera that can never open.
fn picker_call_actions(_live_mode: bool) -> Vec<PickerAction> {
    let mut actions = vec![PickerAction {
        video: false,
        icon: crate::icons::Icon::Phone,
        label_key: "calls.voice",
    }];
    if !cfg!(target_os = "windows") {
        actions.push(PickerAction {
            video: true,
            icon: crate::icons::Icon::Video,
            label_key: "calls.video",
        });
    }
    actions
}

/// The one call log row, shared by the desktop panel and the
/// portrait screen so the two layouts can never drift into
/// different paradigms: avatar, name (missed in the danger
/// color, the grouped count after it), the direction glyph
/// with the day, time and duration in the subtitle line, and
/// the call-back action at the trailing edge. Returns true
/// when the row or its call-back action was clicked; both
/// perform the same call-back. There is deliberately no info
/// action here: the chat the click opens carries the contact
/// info affordance in its header.
fn draw_call_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    entry: &CallEntry,
    count: usize,
    chat: Option<&Chat>,
    photo: Option<egui::TextureId>,
) -> bool {
    // A call row is a shared list row: same slots and the
    // one opaque step wash as every other panel row.
    let row = crate::widgets::list_row_std(ui, t, ("call_row", entry.id), false, Sense::click());
    let rect = row.rect;
    let painter = ui.painter();
    let avatar_center = row.avatar_center();
    match chat {
        Some(chat) => {
            crate::widgets::paint_chat_avatar_photo(
                painter,
                avatar_center,
                crate::chat_list::AVATAR_R,
                chat,
                photo,
            );
        }
        None => {
            let disc = crate::widgets::avatar_color((entry.chat_id % 251) as u8);
            painter.circle_filled(avatar_center, crate::chat_list::AVATAR_R, disc);
            crate::icons::draw(
                painter,
                crate::icons::Icon::Person,
                avatar_center,
                crate::chat_list::AVATAR_R * 1.15,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 235),
                disc,
            );
        }
    }
    let text_left = rect.left() + crate::chat_list::TEXT_X;
    let name = chat.map_or("", |c| c.title.as_str());
    let name_color = if entry.missed { rgb(t.danger) } else { rgb(t.text_primary) };
    // The grouped count rides after the name in the secondary
    // color, and its width comes out of the name budget, which
    // ends at the call-back button's zone at the right edge.
    let count_text = if count > 1 { format!(" ({count})") } else { String::new() };
    let count_font = crate::theme::medium(15.0);
    let count_w = if count_text.is_empty() {
        0.0
    } else {
        ui.ctx().fonts_mut(|f| {
            f.layout_no_wrap(count_text.clone(), count_font.clone(), rgb(t.text_secondary)).size().x
        })
    };
    let name_budget = (rect.right() - 52.0 - count_w - text_left).max(0.0);
    let name_text = crate::widgets::ellipsize(ui, name, crate::theme::medium(15.0), name_budget);
    let name_pos = Pos2::new(text_left, rect.top() + crate::chat_list::TITLE_DY);
    let name_w = ui.ctx().fonts_mut(|f| {
        f.layout_no_wrap(name_text.clone(), crate::theme::medium(15.0), name_color).size().x
    });
    painter.text(
        name_pos,
        egui::Align2::LEFT_CENTER,
        name_text,
        crate::theme::medium(15.0),
        name_color,
    );
    if !count_text.is_empty() {
        painter.text(
            Pos2::new(name_pos.x + name_w, name_pos.y),
            egui::Align2::LEFT_CENTER,
            count_text,
            count_font,
            rgb(t.text_secondary),
        );
    }
    // Subtitle: the direction glyph (danger for missed, the
    // accent for connected), then the day, time and duration.
    let status_y = rect.top() + crate::chat_list::SNIPPET_DY;
    let glyph_color = if entry.missed { rgb(t.danger) } else { rgb(t.accent) };
    crate::icons::draw(
        painter,
        direction_icon(entry),
        Pos2::new(text_left + 7.0, status_y),
        crate::icons::SIZE_ROW,
        glyph_color,
        rgb(t.bg_panel),
    );
    painter.text(
        Pos2::new(text_left + 18.0, status_y),
        egui::Align2::LEFT_CENTER,
        day_time_line(entry),
        FontId::proportional(12.0),
        rgb(t.text_secondary),
    );
    // Call-back button at the right edge, centered on the row.
    // Its own click zone sits over the row's, and both clicks
    // land on the same action below.
    let back_rect = egui::Rect::from_center_size(
        Pos2::new(rect.right() - 22.0, rect.center().y),
        Vec2::splat(34.0),
    );
    let back_resp =
        ui.interact(back_rect, egui::Id::unique(("call_back", entry.id)), Sense::click());
    if back_resp.hovered() {
        painter.circle_filled(back_rect.center(), 17.0, rgb(t.bg_panel_alt));
    }
    crate::icons::draw(
        painter,
        call_back_icon(entry),
        back_rect.center(),
        crate::icons::SIZE_MENU,
        rgb(t.text_secondary),
        rgb(t.bg_panel),
    );
    let back_resp = back_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::i18n::t("calls.call_back"));
    let row_clicked = row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    back_resp.clicked() || row_clicked
}

/// The shortcut row's contact circles: the distinct chats of
/// the log, newest first (the log's own order after
/// [`core::filter::filter_calls`]), capped at `limit`. These
/// are the reference row's photo circles: the people the log
/// is actually about, in the order it mentions them.
fn recent_call_contacts(entries: &[CallEntry], limit: usize) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for entry in core::filter::filter_calls(entries, false) {
        if !out.contains(&entry.chat_id) {
            out.push(entry.chat_id);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// What a portrait Calls shortcut circle shows: an action
/// glyph on the reference's dark filled circle, or a contact's
/// photo filling the circle.
enum ShortcutFace<'a> {
    Icon(crate::icons::Icon),
    Photo { chat: &'a Chat, photo: Option<egui::TextureId> },
}

/// One shortcut circle of the portrait Calls screen, in the
/// reference's shape: a 56 pt filled circle, its label under
/// it in small muted text, the whole unit one click target.
/// `active` marks a toggled-on filter circle (the favorites
/// one) with an accent-tinted disc and glyph. Returns true on
/// click.
fn shortcut_circle(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    face: ShortcutFace<'_>,
    label: &str,
    active: bool,
) -> bool {
    const D: f32 = 56.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(64.0, 78.0), Sense::click());
    let center = Pos2::new(rect.center().x, rect.top() + D / 2.0);
    match face {
        ShortcutFace::Icon(icon) => {
            let disc = if active {
                rgb(core::theme::mix(t.accent, t.bg_panel_alt, 0.55))
            } else {
                rgb(t.bg_panel_alt)
            };
            ui.painter().circle_filled(center, D / 2.0, disc);
            let glyph = if active { rgb(t.accent) } else { rgb(t.text_primary) };
            crate::icons::draw(ui.painter(), icon, center, crate::icons::SIZE_TAB, glyph, disc);
        }
        ShortcutFace::Photo { chat, photo } => {
            crate::widgets::paint_chat_avatar_photo(ui.painter(), center, D / 2.0, chat, photo);
        }
    }
    if response.hovered() {
        ui.painter().circle_stroke(center, D / 2.0, Stroke::new(1.0_f32, rgb(t.border)));
    }
    let shown = crate::widgets::ellipsize(ui, label, FontId::proportional(10.0), 64.0);
    ui.painter().text(
        Pos2::new(rect.center().x, rect.top() + D + 6.0),
        egui::Align2::CENTER_TOP,
        shown,
        FontId::proportional(10.0),
        rgb(t.text_secondary),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label).clicked()
}

/// Folds a newest-first entry list into display rows, merging
/// consecutive entries that share chat, direction and outcome.
/// Entries for the same chat separated by another chat's entry
/// stay separate rows, exactly like the reference log.
fn group_calls<'a>(entries: &[&'a CallEntry]) -> Vec<CallRow<'a>> {
    let mut rows: Vec<CallRow<'a>> = Vec::with_capacity(entries.len());
    for entry in entries {
        match rows.last_mut() {
            Some(last)
                if last.entry.chat_id == entry.chat_id
                    && last.entry.direction == entry.direction
                    && last.entry.missed == entry.missed =>
            {
                last.count += 1;
            }
            _ => rows.push(CallRow { entry, count: 1 }),
        }
    }
    rows
}

/// The entry list both Calls surfaces render: the persisted
/// live history in live mode, the scripted demo log in demo
/// mode. The gate is the same one the rest of the demo fixtures
/// use, and this is the only place the choice is made, so the
/// two sources cannot mix. (A free function over the two lists
/// rather than a method: the panels hold the chosen list across
/// a closure that mutates the neighboring filter state.)
fn call_log_source<'a>(
    live_mode: bool,
    live: &'a [CallEntry],
    demo: &'a [CallEntry],
) -> &'a [CallEntry] {
    if live_mode {
        live
    } else {
        demo
    }
}

/// The composed empty state for a call history with no calls
/// at all: a soft disc with the phone glyph, a title and a
/// supporting line, centred in the space the panel hands it.
/// The search and filter no-match case keeps the plain
/// `widgets::empty_state` label; this one is only for a truly
/// empty history, so it can afford to be a small illustration.
fn calls_empty_state(ui: &mut egui::Ui, t: core::theme::Tokens) {
    let width = ui.available_width();
    let height = ui.available_height().max(220.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    let title = crate::i18n::t("calls.empty");
    let hint = crate::i18n::t("calls.empty_hint");
    // The supporting line is wrapped to a comfortable measure
    // first, because its height decides where the block starts.
    let hint_galley =
        painter.layout(hint, FontId::proportional(12.0), rgb(t.text_secondary), 280.0);
    const DISC_D: f32 = 72.0;
    let total_h = DISC_D + 16.0 + 22.0 + 6.0 + hint_galley.size().y;
    let mut y = rect.top() + ((height - total_h) / 2.0).max(0.0);
    let cx = rect.center().x;
    let disc_center = Pos2::new(cx, y + DISC_D / 2.0);
    painter.circle_filled(disc_center, DISC_D / 2.0, rgb(t.bg_panel_alt));
    crate::icons::draw(
        painter,
        crate::icons::Icon::Phone,
        disc_center,
        crate::icons::SIZE_DISPLAY,
        rgb(t.accent),
        rgb(t.bg_panel_alt),
    );
    y += DISC_D + 16.0;
    painter.text(
        Pos2::new(cx, y + 11.0),
        Align2::CENTER_CENTER,
        title,
        crate::theme::semibold(15.0),
        rgb(t.text_primary),
    );
    y += 22.0 + 6.0;
    let hint_rect = egui::Rect::from_min_size(
        Pos2::new(cx - hint_galley.size().x / 2.0, y),
        hint_galley.size(),
    );
    painter.galley(hint_rect.min, hint_galley, rgb(t.text_secondary));
}

impl App {
    /// The call log's display rows under the panel's current
    /// filters (Missed, the portrait favorites filter, search),
    /// grouped the reference way. Shared by the panel and its
    /// portrait slice so both modes list exactly the same rows.
    fn visible_call_rows<'a>(&self, source: &'a [CallEntry]) -> Vec<CallRow<'a>> {
        let query = self.calls.search.trim().to_lowercase();
        let visible: Vec<&CallEntry> = core::filter::filter_calls(source, self.calls.missed_only)
            .into_iter()
            .filter(|e| {
                !self.calls.favorites_only
                    || self.chats.iter().find(|c| c.id == e.chat_id).is_some_and(|c| c.favorite)
            })
            .filter(|e| {
                query.is_empty()
                    || self
                        .chats
                        .iter()
                        .find(|c| c.id == e.chat_id)
                        .is_some_and(|c| c.title.to_lowercase().contains(&query))
            })
            .collect();
        group_calls(&visible)
    }
}

/// The All / Missed filter as a chip row, shared by the
/// panel and portrait: the reference has no segmented track,
/// so the filter takes the app's chip shape and rides the
/// shared chip row, like every chip row. A free function
/// over the filter flag: the panels call it inside closures
/// that already hold other pieces of the app state.
fn calls_filter_chips(ui: &mut egui::Ui, t: core::theme::Tokens, missed_only: &mut bool) {
    crate::widgets::chip_flow_row(ui, |ui| {
        let all = crate::widgets::chip(ui, &crate::i18n::t("calls.all"), !*missed_only, t);
        if all.clicked() {
            *missed_only = false;
        }
        let missed = crate::widgets::chip(ui, &crate::i18n::t("calls.missed"), *missed_only, t);
        if missed.clicked() {
            *missed_only = true;
        }
    });
}

/// The shortcut circles row, shared by the panel and
/// portrait: the phone circle opens the new call contact
/// picker, the photo circles are the log's own recent
/// contacts and call that contact, and the favorites circle
/// toggles the favorites filter over the log. Returns the
/// contact a photo circle picked, and whether the phone
/// circle asked for the picker. The reference's schedule and
/// keypad circles have no counterpart in the app (no call
/// scheduling and no dialpad exist), so they are omitted
/// rather than drawn as decoration that does nothing.
fn calls_shortcut_strip(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    chats: &[Chat],
    photos: &std::collections::HashMap<u64, egui::TextureId>,
    favorites_only: &mut bool,
    source: &[CallEntry],
) -> (Option<u64>, bool) {
    let contacts = recent_call_contacts(source, 6);
    let mut open: Option<u64> = None;
    let mut new_call = false;
    let shortcuts = egui::ScrollArea::horizontal()
        .id_salt("calls_shortcuts")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if shortcut_circle(
                    ui,
                    t,
                    ShortcutFace::Icon(crate::icons::Icon::Phone),
                    &crate::i18n::t("calls.shortcut_phone"),
                    false,
                ) {
                    new_call = true;
                }
                for chat_id in &contacts {
                    let Some(chat) = chats.iter().find(|c| c.id == *chat_id) else {
                        continue;
                    };
                    let first = chat.title.split_whitespace().next().unwrap_or(&chat.title);
                    if shortcut_circle(
                        ui,
                        t,
                        ShortcutFace::Photo { chat, photo: photos.get(&chat.id).copied() },
                        first,
                        false,
                    ) {
                        open = Some(*chat_id);
                    }
                }
                if shortcut_circle(
                    ui,
                    t,
                    ShortcutFace::Icon(crate::icons::Icon::Star),
                    &crate::i18n::t("calls.shortcut_favorites"),
                    *favorites_only,
                ) {
                    *favorites_only = !*favorites_only;
                }
            });
        });
    let offset = shortcuts.state.clamped_offset().x;
    let max_offset = (shortcuts.content_size.x - shortcuts.inner_rect.width()).max(0.0);
    crate::widgets::strip_edge_fades(
        ui.painter(),
        shortcuts.inner_rect,
        t.bg_panel,
        offset > 0.5,
        offset < max_offset - 0.5,
    );
    (open, new_call)
}

impl App {
    /// Calls a chat back in the kind the picked entry or
    /// action carries: the chat opens, and in live mode the
    /// call starts through the shared start path (the demo has
    /// no call path, so opening the chat is the whole action
    /// there, never a fake call).
    pub(crate) fn call_chat(&mut self, chat_id: u64, kind: CallKind) {
        self.call_chat_kind(chat_id, kind == CallKind::Video);
    }

    /// [`App::call_chat`] with the kind as the backend's video
    /// flag: the new call picker's voice and video actions land
    /// here directly.
    pub(crate) fn call_chat_kind(&mut self, chat_id: u64, video: bool) {
        self.open_call_target(chat_id);
        if self.live_mode {
            // A group chat's call is a group call: the call
            // belongs to the group, not to one member.
            let group = self
                .chats
                .iter()
                .find(|c| c.id == chat_id)
                .is_some_and(|c| c.kind == core::model::ChatKind::Group);
            if group {
                self.start_group_call_kind(video);
            } else {
                self.start_call_kind(video);
            }
        }
    }

    /// Profile photos for the chats the Calls surfaces are
    /// about to paint, keyed by chat id and resolved through
    /// the shared funnel ([`App::chat_avatar_photo`]): in a
    /// live session the chat JID's real picture through the
    /// avatar pipeline, in demo mode the bundled portrait for
    /// a DM persona. Resolved up front because the rows paint
    /// inside closures that cannot borrow the app. A chat with
    /// no picture anywhere (or no chat in the roster) is absent
    /// from the map and keeps the painted fallback, exactly as
    /// before. This replaces the demo-only map the panel used
    /// to take its photos from, which is empty in a real live
    /// session by construction, so callers with a real picture
    /// painted as initials discs there.
    pub(crate) fn call_photos(
        &mut self,
        ctx: &egui::Context,
        chat_ids: &[u64],
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let chats: Vec<core::model::Chat> = chat_ids
            .iter()
            .filter_map(|id| self.chats.iter().find(|c| c.id == *id).cloned())
            .collect();
        let mut out = std::collections::HashMap::new();
        for chat in &chats {
            if let Some(tex) = self.chat_avatar_photo(ctx, chat) {
                out.insert(chat.id, tex);
            }
        }
        out
    }

    /// Draws the Calls panel in place of the chat list and
    /// applies row and header clicks. Entering the panel never
    /// touches the open conversation; a row click calls the
    /// entry's chat back in the entry's kind (opens it, and
    /// starts the call in live mode). The contact's info dock
    /// stays reachable from the opened chat's header, the
    /// surface that owns it, so the row needs no info button.
    /// Portrait mode draws the phone slice instead (see
    /// [`App::draw_calls_panel_portrait`]).
    pub(crate) fn draw_calls_panel(&mut self, root: &mut egui::Ui) {
        if self.portrait {
            self.draw_calls_panel_portrait(root);
            return;
        }
        let t = self.tokens();
        let photo_ids: Vec<u64> =
            call_log_source(self.live_mode, &self.calls.live_entries, &self.calls.entries)
                .iter()
                .map(|e| e.chat_id)
                .collect();
        let photos = self.call_photos(root.ctx(), &photo_ids);
        let source: &[CallEntry] =
            call_log_source(self.live_mode, &self.calls.live_entries, &self.calls.entries);
        let rows = self.visible_call_rows(source);
        let nav_inset = self.nav_scroll_inset();
        let source_empty = source.is_empty();
        let mut open: Option<(u64, CallKind)> = None;
        let mut shortcut_open: Option<u64> = None;
        let mut back = false;
        let mut new_call = false;
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                // Header: back to the chat list, the title, and
                // the New call primary button at the right edge:
                // the screen's primary action takes the house
                // primary button language with its label showing,
                // not a bare glyph. In portrait mode the back
                // chevron goes away: the bottom navigation bar
                // is the way between tabs.
                ui.horizontal(|ui| {
                    if !self.portrait
                        && crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::ChevronLeft,
                            28.0,
                            &crate::i18n::t("common.back"),
                            None,
                        )
                        .clicked()
                    {
                        back = true;
                    }
                    ui.label(
                        RichText::new(crate::i18n::t("nav.calls"))
                            .font(crate::theme::medium(15.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("calls.new_call"),
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            new_call = true;
                        }
                    });
                });
                ui.add_space(SP_2_5);
                // The All / Missed filter as a chip row, the
                // same strip portrait uses.
                calls_filter_chips(ui, t, &mut self.calls.missed_only);
                ui.add_space(SP_2);
                // Search pill, the shared list-panel component.
                crate::widgets::search_pill(
                    ui,
                    t,
                    egui::Id::unique("calls_search"),
                    &crate::i18n::t("calls.search_hint"),
                    &mut self.calls.search,
                );
                ui.add_space(SP_2_5);
                if self.live_mode {
                    // Call links: create one to share, or join
                    // with one. Two secondary actions under a
                    // quiet caption; the panel's one primary
                    // stays New call above.
                    ui.label(
                        RichText::new(crate::i18n::t("call.links_title"))
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                    );
                    ui.add_space(SP_2);
                    ui.horizontal(|ui| {
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("call.create_link"),
                            crate::widgets::Btn::Secondary,
                        )
                        .clicked()
                        {
                            self.calls.link_create_open = true;
                            self.calls.link_created = None;
                        }
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("call.join_link"),
                            crate::widgets::Btn::Secondary,
                        )
                        .clicked()
                        {
                            self.calls.link_join_open = true;
                            self.calls.link_preview = None;
                        }
                    });
                    ui.add_space(SP_2_5);
                }
                // Shortcut circles at panel width, the same row
                // portrait carries: recent contacts and the
                // favorites filter over the log.
                let (picked, picker) = calls_shortcut_strip(
                    ui,
                    t,
                    &self.chats,
                    &photos,
                    &mut self.calls.favorites_only,
                    source,
                );
                shortcut_open = picked;
                if picker {
                    new_call = true;
                }
                ui.add_space(SP_2_5);
                // The content region takes the rest of the
                // panel; there is no footer text under it (the
                // new call button explains itself).
                let width = ui.available_width();
                let content_h = ui.available_height();
                ui.allocate_ui_with_layout(
                    Vec2::new(width, content_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if source_empty {
                            calls_empty_state(ui, t);
                        } else if rows.is_empty() {
                            crate::widgets::empty_state(ui, t, &crate::i18n::t("calls.no_match"));
                        } else {
                            ui.label(
                                RichText::new(crate::i18n::t("calls.recent"))
                                    .font(crate::theme::semibold(12.0))
                                    .color(rgb(t.text_faint)),
                            );
                            ui.add_space(SP_1);
                            crate::widgets::show_scroll_area(
                                ui,
                                "calls_recent_panel",
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .content_margin(egui::Margin {
                                        bottom: nav_inset as i8,
                                        ..Default::default()
                                    }),
                                |ui| {
                                    for row in &rows {
                                        let entry = row.entry;
                                        let chat: Option<&Chat> =
                                            self.chats.iter().find(|c| c.id == entry.chat_id);
                                        if draw_call_row(
                                            ui,
                                            t,
                                            entry,
                                            row.count,
                                            chat,
                                            chat.and_then(|c| photos.get(&c.id).copied()),
                                        ) {
                                            open = Some((entry.chat_id, entry.kind));
                                        }
                                    }
                                },
                            );
                        }
                    },
                );
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        if back {
            self.screen = Screen::Chats;
            self.filter = ChatFilter::All;
        }
        if new_call {
            self.calls.picker_search.clear();
            self.calls.picker_open = true;
        }
        if let Some(id) = shortcut_open {
            // A shortcut circle calls its contact with a voice
            // call, the circle's own meaning.
            self.call_chat(id, CallKind::Voice);
        }
        if let Some((id, kind)) = open {
            self.call_chat(id, kind);
        }
        let ctx = root.ctx().clone();
        self.draw_call_picker(&ctx, panel.response.rect);
    }

    /// The portrait Calls screen, sliced from the owner's
    /// phone reference (the native dialer's call log): a big
    /// title with a search icon at the right; the All / Missed
    /// filter as a subordinate chip row; a horizontally
    /// scrolling row of circular shortcuts; a bold "Recent"
    /// section header; and rows with the avatar, the name
    /// (missed in the danger color, the grouped count after
    /// it), a direction glyph with the day and time under it,
    /// and a call-back icon at the right edge. The new call
    /// action rides the tab's FAB (portrait.rs), the way the
    /// reference carries it, so the header holds no new call
    /// button.
    ///
    /// The shortcuts are wired only to actions the app really
    /// has: the phone circle opens the new call contact picker
    /// (the header button's flow in the other modes); the photo
    /// circles are the log's own recent contacts and call that
    /// contact, the row click's action; the favorites circle
    /// toggles the favorites filter over the log. The
    /// reference's Jadwal (schedule) and Keypad circles have no
    /// counterpart in the app (no call scheduling and no
    /// dialpad exist), so they are omitted rather than drawn as
    /// decoration that does nothing.
    fn draw_calls_panel_portrait(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let photo_ids: Vec<u64> =
            call_log_source(self.live_mode, &self.calls.live_entries, &self.calls.entries)
                .iter()
                .map(|e| e.chat_id)
                .collect();
        let photos = self.call_photos(root.ctx(), &photo_ids);
        let source: &[CallEntry] =
            call_log_source(self.live_mode, &self.calls.live_entries, &self.calls.entries);
        let rows = self.visible_call_rows(source);
        let nav_inset = self.nav_scroll_inset();
        let source_empty = source.is_empty();
        let mut open: Option<(u64, CallKind)> = None;
        let mut shortcut_open: Option<u64> = None;
        let mut new_call = false;
        let panel = self
            .list_panel(root)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)).inner_margin(Margin::symmetric(16, 10)))
            .show(root, |ui| {
                // Header: the big title, and at the right edge
                // a search icon (the reference pattern). The
                // search field unfolds under the header while
                // open; the panel's other modes keep their
                // always-open pill.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("nav.calls"))
                            .font(crate::theme::semibold(19.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::Search,
                            32.0,
                            &crate::i18n::t("calls.search_hint"),
                            None,
                        )
                        .clicked()
                        {
                            self.calls.search_open = !self.calls.search_open;
                        }
                    });
                });
                if self.calls.search_open {
                    ui.add_space(SP_2);
                    crate::widgets::search_pill(
                        ui,
                        t,
                        egui::Id::unique("calls_search"),
                        &crate::i18n::t("calls.search_hint"),
                        &mut self.calls.search,
                    );
                }
                ui.add_space(SP_2_5);
                // The All / Missed filter as a chip row, the
                // same strip the desktop panel uses.
                calls_filter_chips(ui, t, &mut self.calls.missed_only);
                ui.add_space(SP_3);
                // Shortcut circles, the same row the desktop
                // panel carries at panel width.
                let (picked, picker) = calls_shortcut_strip(
                    ui,
                    t,
                    &self.chats,
                    &photos,
                    &mut self.calls.favorites_only,
                    source,
                );
                shortcut_open = picked;
                if picker {
                    new_call = true;
                }
                ui.add_space(SP_3_5);
                if source_empty {
                    calls_empty_state(ui, t);
                } else if rows.is_empty() {
                    crate::widgets::empty_state(ui, t, &crate::i18n::t("calls.no_match"));
                } else {
                    // The section header, bold like the
                    // reference's "Terbaru".
                    ui.label(
                        RichText::new(crate::i18n::t("calls.recent"))
                            .font(crate::theme::semibold(15.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.add_space(SP_1);
                    crate::widgets::show_scroll_area(
                        ui,
                        "calls_recent_page",
                        egui::ScrollArea::vertical().auto_shrink([false, false]).content_margin(
                            egui::Margin { bottom: nav_inset as i8, ..Default::default() },
                        ),
                        |ui| {
                            for row in &rows {
                                let entry = row.entry;
                                let chat: Option<&Chat> =
                                    self.chats.iter().find(|c| c.id == entry.chat_id);
                                if draw_call_row(
                                    ui,
                                    t,
                                    entry,
                                    row.count,
                                    chat,
                                    chat.and_then(|c| photos.get(&c.id).copied()),
                                ) {
                                    open = Some((entry.chat_id, entry.kind));
                                }
                            }
                        },
                    );
                }
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        if new_call {
            self.calls.picker_search.clear();
            self.calls.picker_open = true;
        }
        if let Some(id) = shortcut_open {
            // A shortcut circle calls its contact with a voice
            // call, the circle's own meaning.
            self.call_chat(id, CallKind::Voice);
        }
        if let Some((id, kind)) = open {
            self.call_chat(id, kind);
        }
        let ctx = root.ctx().clone();
        self.draw_call_picker(&ctx, panel.response.rect);
    }

    /// The new call contact picker: a sheet anchored to the
    /// Calls panel's top edge, listing the DM chats with a
    /// search field. Every row carries trailing voice and
    /// video actions that start that kind of call through the
    /// shared start path; the row body itself starts a voice
    /// call, the picker's original choice. No row is
    /// pre-highlighted: a row paints a fill only while the
    /// pointer is over it, never at rest. Works in both modes
    /// because it lists chats, not call history.
    fn draw_call_picker(&mut self, ctx: &egui::Context, panel_rect: egui::Rect) {
        let t = self.tokens;
        let Some(p) =
            crate::anim::popup_phase(ctx, "call_picker", self.calls.picker_open, self.motion)
        else {
            return;
        };
        let exiting = !self.calls.picker_open;
        let query = self.calls.picker_search.trim().to_lowercase();
        // The chats themselves, not just titles: the rows
        // paint the same avatars the call list paints.
        let targets: Vec<Chat> = self
            .chats
            .iter()
            .filter(|c| c.kind == ChatKind::Dm)
            .filter(|c| query.is_empty() || c.title.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let no_targets = targets.is_empty();
        let target_ids: Vec<u64> = targets.iter().map(|c| c.id).collect();
        let photos = self.call_photos(ctx, &target_ids);
        let mut chosen: Option<(u64, bool)> = None;
        let mut close = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        // The sheet hangs from the panel's top edge, inset by
        // the panel's own margin, at the panel's width up to a
        // comfortable measure: it belongs to the Calls panel
        // and its New call trigger, not to the conversation
        // pane behind it.
        let sheet_pos = Pos2::new(panel_rect.left() + 10.0, panel_rect.top() + 10.0);
        let sheet_w = (panel_rect.width() - 20.0).clamp(260.0, 340.0);
        egui::Area::new(egui::Id::unique("call_picker"))
            .fixed_pos(sheet_pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                // The popup frame the conversation popups use,
                // rebuilt from the same theme helper (theirs is
                // private to the rich UI module), with the
                // opaque elevated fill the confirm modal uses:
                // the glass fill let the conversation's text
                // ghost through behind the picker's rows.
                let frame = crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL)
                    .fill(rgb(core::theme::elevated_step(t.bg_panel)))
                    .inner_margin(Margin::symmetric(12, 10));
                let _inner = frame.show(ui, |ui| {
                    ui.set_width(sheet_w - 24.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("calls.new_call")).size(12.0).strong(),
                        );
                        ui.add_space(SP_1_5);
                        crate::widgets::text_field(
                            ui,
                            t,
                            &mut self.calls.picker_search,
                            &crate::i18n::t("calls.search_hint"),
                            sheet_w - 48.0,
                        );
                        ui.add_space(SP_1_5);
                        if no_targets {
                            ui.label(
                                RichText::new(crate::i18n::t("calls.picker_empty"))
                                    .size(12.0)
                                    .color(rgb(t.text_secondary)),
                            );
                        } else {
                            crate::widgets::show_scroll_area(
                                ui,
                                "calls_picker",
                                egui::ScrollArea::vertical()
                                    .max_height(320.0)
                                    .auto_shrink([false, true]),
                                |ui| {
                                    for chat in &targets {
                                        // One row per contact: avatar,
                                        // name, and the trailing voice
                                        // and video actions from
                                        // `picker_call_actions`. The
                                        // fill is hover-only, so no
                                        // row reads as selected at
                                        // rest.
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), 44.0),
                                            Sense::click(),
                                        );
                                        let painter = ui.painter();
                                        if resp.hovered() {
                                            painter.rect_filled(
                                                rect,
                                                CornerRadius::same(8),
                                                rgb(t.bg_panel_alt),
                                            );
                                        }
                                        let avatar_center =
                                            Pos2::new(rect.left() + 20.0, rect.center().y);
                                        crate::widgets::paint_chat_avatar_photo(
                                            painter,
                                            avatar_center,
                                            13.0,
                                            chat,
                                            photos.get(&chat.id).copied(),
                                        );
                                        let name_budget =
                                            (rect.right() - 76.0 - (rect.left() + 44.0)).max(0.0);
                                        let name_text = crate::widgets::ellipsize(
                                            ui,
                                            &chat.title,
                                            crate::theme::medium(12.0),
                                            name_budget,
                                        );
                                        painter.text(
                                            Pos2::new(rect.left() + 44.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            name_text,
                                            crate::theme::medium(12.0),
                                            rgb(t.text_primary),
                                        );
                                        // The trailing actions, in
                                        // the list's own order (voice,
                                        // then video). Their click
                                        // zones sit over the row's and
                                        // are checked first, like the
                                        // row paradigm's call-back.
                                        let mut action_chosen: Option<bool> = None;
                                        // The actions right-align: the
                                        // trailing button always sits
                                        // 22 px from the row's edge,
                                        // so a one-action row (voice
                                        // only on Windows) leaves no
                                        // hole where video would sit.
                                        let actions = picker_call_actions(self.live_mode);
                                        for (i, action) in actions.iter().enumerate() {
                                            let btn_rect = egui::Rect::from_center_size(
                                                Pos2::new(
                                                    rect.right()
                                                        - 22.0
                                                        - 34.0 * (actions.len() - 1 - i) as f32,
                                                    rect.center().y,
                                                ),
                                                Vec2::splat(32.0),
                                            );
                                            let btn_resp = ui.interact(
                                                btn_rect,
                                                egui::Id::unique((
                                                    "picker_call",
                                                    chat.id,
                                                    action.video,
                                                )),
                                                Sense::click(),
                                            );
                                            if btn_resp.hovered() {
                                                painter.circle_filled(
                                                    btn_rect.center(),
                                                    16.0,
                                                    rgb(t.bg_panel),
                                                );
                                            }
                                            crate::icons::draw(
                                                painter,
                                                action.icon,
                                                btn_rect.center(),
                                                crate::icons::SIZE_MENU,
                                                rgb(t.text_secondary),
                                                rgb(t.bg_panel_alt),
                                            );
                                            if btn_resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(crate::i18n::t(action.label_key))
                                                .clicked()
                                            {
                                                action_chosen = Some(action.video);
                                            }
                                        }
                                        if let Some(video) = action_chosen {
                                            chosen = Some((chat.id, video));
                                        } else if resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            chosen = Some((chat.id, false));
                                        }
                                    }
                                },
                            );
                        }
                        crate::widgets::soft_separator(ui, t);
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::X),
                            &crate::i18n::t("common.cancel"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        crate::anim::popup_transform(ctx, egui::Id::unique("call_picker"), sheet_pos, p);
        if let Some((id, video)) = chosen {
            self.call_chat_kind(id, video);
            close = true;
        }
        if close {
            self.calls.picker_open = false;
        }
    }

    /// Opens a call entry's chat in the right pane, with the
    /// same care a chat-list click takes in demo mode (working
    /// copy written back before the switch). The Calls panel
    /// itself stays.
    fn open_call_target(&mut self, id: u64) {
        if id == self.selected_chat {
            // Already selected is not already presented: in
            // single-pane the conversation pane appears only when
            // a selection path opens it.
            self.conversation_open = true;
            return;
        }
        if !self.live_mode {
            let previous = self.selected_chat;
            self.write_back_conversation(previous);
        }
        self.open_community = None;
        self.community_home_from_overview = false;
        self.community_origin = None;
        self.select_chat_now(id);
    }
}

impl App {
    /// The call-link dialogs: create (pick a kind, get the
    /// URL, copy it or join the call it names) and join (paste
    /// a link, preview its facts, join). Both talk to the
    /// backend through the link commands; a failure lands as
    /// the typed CallLinkFailed notice.
    pub(crate) fn draw_link_dialogs(&mut self, ctx: &egui::Context) {
        if self.calls.link_create_open {
            self.draw_link_create_dialog(ctx);
        }
        if self.calls.link_join_open {
            self.draw_link_join_dialog(ctx);
        }
    }

    /// Sends the call-link creation command. The busy flag
    /// arms only when the command actually left: it clears
    /// solely in the CallLinkCreated and CallLinkFailed
    /// event arms, which a command that never left cannot
    /// produce.
    pub(crate) fn start_call_link_create(&mut self) {
        let video = self.calls.link_create_video;
        if self.send_backend_outcome(backend::BackendCommand::CreateCallLink { video }) {
            self.calls.link_busy = true;
        }
    }

    /// Sends the call-link preview command, under the same
    /// arm-on-dispatch rule as the creation.
    pub(crate) fn start_call_link_preview(&mut self) {
        self.calls.link_preview = None;
        let link = self.calls.link_input.trim().to_owned();
        if self.send_backend_outcome(backend::BackendCommand::PreviewCallLink { link }) {
            self.calls.link_busy = true;
        }
    }

    fn draw_link_create_dialog(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        let mut close = false;
        let mut create = false;
        let mut copy: Option<String> = None;
        let mut join: Option<(String, bool)> = None;
        egui::Window::new(crate::i18n::t("call.create_link"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(340.0, 300.0))
            .frame(crate::theme::popup_frame(t))
            .show(ctx, |ui| {
                // Title row in the converged modal anatomy, as
                // in the join dialog beside it: title at the
                // body step, shared icon close at the right
                // edge, replacing the old text Close button.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("call.create_link"))
                            .font(crate::theme::semibold(15.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::X,
                            28.0,
                            &crate::i18n::t("common.close"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(SP_2);
                match self.calls.link_created.clone() {
                    Some((url, video)) => {
                        ui.label(
                            RichText::new(crate::i18n::t(if video {
                                "call.link_kind_video"
                            } else {
                                "call.link_kind_audio"
                            }))
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                        );
                        ui.add_space(SP_2);
                        ui.label(RichText::new(&url).size(15.0).color(rgb(t.text_primary)));
                        ui.add_space(SP_2);
                        ui.label(
                            RichText::new(crate::i18n::t("call.link_created_note"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        ui.add_space(SP_SECTION);
                        ui.horizontal(|ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("call.copy_link"),
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                copy = Some(url.clone());
                            }
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("call.join_this_call"),
                                crate::widgets::Btn::Primary,
                            )
                            .clicked()
                            {
                                join = Some((url.clone(), video));
                            }
                        });
                    }
                    None => {
                        // The link kind is the shared radio row,
                        // the same control the settings pages use,
                        // not the stock egui radio: one feedback
                        // family for one kind of choice.
                        if crate::widgets::radio_row(
                            ui,
                            t,
                            self.calls.link_create_video,
                            None,
                            &crate::i18n::t("call.link_kind_video"),
                            "",
                        ) {
                            self.calls.link_create_video = true;
                        }
                        if crate::widgets::radio_row(
                            ui,
                            t,
                            !self.calls.link_create_video,
                            None,
                            &crate::i18n::t("call.link_kind_audio"),
                            "",
                        ) {
                            self.calls.link_create_video = false;
                        }
                        ui.add_space(SP_SECTION);
                        if crate::widgets::button(
                            ui,
                            t,
                            &crate::i18n::t("call.create_link"),
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                            && !self.calls.link_busy
                        {
                            create = true;
                        }
                    }
                }
            });
        if create {
            self.start_call_link_create();
        }
        if let Some(url) = copy {
            ctx.copy_text(url);
        }
        if let Some((url, video)) = join {
            self.calls.link_create_open = false;
            self.calls.link_created = None;
            self.join_call_link(&url, video);
        }
        if close {
            self.calls.link_create_open = false;
            self.calls.link_created = None;
        }
    }

    fn draw_link_join_dialog(&mut self, ctx: &egui::Context) {
        let t = self.tokens;
        let mut close = false;
        let mut preview = false;
        let mut join: Option<(String, bool)> = None;
        let preview_state = self.calls.link_preview.clone();
        egui::Window::new(crate::i18n::t("call.join_link"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(340.0, 320.0))
            .frame(crate::theme::popup_frame(t))
            .show(ctx, |ui| {
                // Title row in the converged modal anatomy: the
                // title at the body step and the shared icon
                // close at the right edge, replacing the old
                // text Close button at the dialog's foot.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("call.join_link"))
                            .font(crate::theme::semibold(15.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::X,
                            28.0,
                            &crate::i18n::t("common.close"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(SP_2);
                ui.add(
                    egui::TextEdit::singleline(&mut self.calls.link_input)
                        .hint_text(crate::i18n::t("call.link_paste_hint"))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(SP_3);
                if crate::widgets::button(
                    ui,
                    t,
                    &crate::i18n::t("call.link_preview"),
                    crate::widgets::Btn::Secondary,
                )
                .clicked()
                    && !self.calls.link_busy
                {
                    preview = true;
                }
                if let Some(facts) = &preview_state {
                    ui.add_space(SP_SECTION);
                    ui.label(
                        RichText::new(crate::i18n::t(if facts.video {
                            "call.link_kind_video"
                        } else {
                            "call.link_kind_audio"
                        }))
                        .size(15.0)
                        .color(rgb(t.text_primary)),
                    );
                    let creator = self
                        .chats
                        .iter()
                        .find(|c| {
                            self.live_jid(c.id).as_deref() == Some(facts.creator_jid.as_str())
                        })
                        .map_or_else(
                            || facts.creator_jid.split('@').next().unwrap_or_default().to_owned(),
                            |c| c.title.clone(),
                        );
                    ui.add_space(SP_2);
                    ui.label(
                        RichText::new(format!("{} {}", crate::i18n::t("call.link_by"), creator))
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                    );
                    if facts.waiting_room {
                        ui.add_space(SP_2);
                        ui.label(
                            RichText::new(crate::i18n::t("call.link_waiting_note"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                    }
                    ui.add_space(SP_SECTION);
                    if crate::widgets::button(
                        ui,
                        t,
                        &crate::i18n::t("call.join_call"),
                        crate::widgets::Btn::Primary,
                    )
                    .clicked()
                    {
                        join = Some((facts.url.clone(), facts.video));
                    }
                }
            });
        if preview {
            self.start_call_link_preview();
        }
        if let Some((url, video)) = join {
            self.calls.link_join_open = false;
            self.calls.link_preview = None;
            self.join_call_link(&url, video);
        }
        if close {
            self.calls.link_join_open = false;
            self.calls.link_preview = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        call_back_icon, call_log_source, day_time_line, format_duration_label, group_calls,
        picker_call_actions, recent_call_contacts, relative_day,
    };
    use crate::state::{App, Args};
    use core::model::{CallDirection, CallEntry, CallKind};

    fn entry(
        id: u64,
        chat_id: u64,
        direction: CallDirection,
        missed: bool,
        timestamp: i64,
    ) -> CallEntry {
        CallEntry {
            id,
            chat_id,
            kind: CallKind::Voice,
            direction,
            missed,
            duration_secs: 0,
            timestamp,
        }
    }

    #[test]
    fn durations_read_like_the_reference() {
        assert_eq!(format_duration_label(131), "2 min 11 s");
        assert_eq!(format_duration_label(45), "45 s");
        assert_eq!(format_duration_label(367), "6 min 7 s");
        assert_eq!(format_duration_label(120), "2 min");
        assert_eq!(format_duration_label(3900), "1 h 5 min");
        assert_eq!(format_duration_label(0), "0 s");
    }

    #[test]
    fn epoch_day_was_a_thursday() {
        // 1970-01-01: the day formatter gives its full date, so
        // the row shows the weekday, and that day was a Thursday.
        assert_eq!(relative_day(0), "Thursday");
    }

    #[test]
    fn day_time_line_reads_like_the_reference_log() {
        // The epoch was a Thursday at 00:00 UTC: a connected
        // call appends its talk time, a missed call never does.
        let mut connected = entry(1, 4, CallDirection::Incoming, false, 0);
        connected.duration_secs = 131;
        assert_eq!(day_time_line(&connected), "Thursday, 00:00 · 2 min 11 s");
        let missed = entry(2, 4, CallDirection::Incoming, true, 0);
        assert_eq!(day_time_line(&missed), "Thursday, 00:00");
        // A connected call without a recorded duration shows
        // no suffix either.
        let unrecorded = entry(3, 4, CallDirection::Outgoing, false, 3_600);
        assert_eq!(day_time_line(&unrecorded), "Thursday, 01:00");
    }

    #[test]
    fn recent_contacts_are_distinct_and_newest_first() {
        // Deliberately unordered input: the helper sorts by
        // the log's own order (newest first) before folding.
        let entries = [
            entry(1, 7, CallDirection::Incoming, true, 100),
            entry(2, 4, CallDirection::Incoming, false, 300),
            entry(3, 4, CallDirection::Outgoing, false, 200),
            entry(4, 2, CallDirection::Incoming, false, 250),
            entry(5, 7, CallDirection::Outgoing, false, 50),
        ];
        assert_eq!(recent_call_contacts(&entries, 6), vec![4, 2, 7]);
        assert_eq!(recent_call_contacts(&entries, 2), vec![4, 2]);
        assert!(recent_call_contacts(&[], 6).is_empty());
    }

    /// The Calls surfaces render exactly one source
    /// per mode: the persisted live history in live mode, the
    /// scripted demo log in demo mode, never a mixture.
    #[test]
    fn call_log_source_never_mixes_live_and_demo() {
        let live = vec![entry(101, 4, CallDirection::Incoming, true, 300)];
        let demo = vec![entry(1, 4, CallDirection::Incoming, false, 300)];
        let chosen = call_log_source(true, &live, &demo);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].id, 101, "live mode renders the live history");
        let chosen = call_log_source(false, &live, &demo);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].id, 1, "demo mode renders the demo log");
    }

    /// The Missed filter and the portrait shortcut row
    /// run over the persisted live entries the same way they run
    /// over the demo log: filtering keeps only the missed rows,
    /// and the shortcuts are the history's own contacts.
    #[test]
    fn missed_filter_and_shortcuts_run_over_live_entries() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here.
        app.live = None;
        app.live_mode = true;
        app.calls.live_entries = vec![
            entry(11, 4, CallDirection::Incoming, true, 300),
            entry(12, 2, CallDirection::Outgoing, false, 200),
            entry(13, 4, CallDirection::Incoming, false, 100),
        ];
        let source = call_log_source(app.live_mode, &app.calls.live_entries, &app.calls.entries);
        assert_eq!(recent_call_contacts(source, 6), vec![4, 2]);
        app.calls.missed_only = true;
        let source = call_log_source(app.live_mode, &app.calls.live_entries, &app.calls.entries);
        let rows = app.visible_call_rows(source);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].entry.id, 11, "only the missed entry survives the filter");
        assert!(rows[0].entry.missed);
    }

    /// The portrait favorites filter runs over the
    /// chats' real favorite flags: with the filter on, only
    /// entries whose chat is flagged favorite survive.
    #[test]
    fn favorites_filter_keeps_only_favorite_chats_entries() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        // As in the test above, the test owns the state from
        // here; the flags are set explicitly so the fixture
        // defaults cannot leak into the assertion.
        app.live = None;
        app.live_mode = true;
        let mut chats = core::model::demo_chats();
        for c in &mut chats {
            c.favorite = c.id == 4;
        }
        app.chats = chats;
        app.calls.live_entries = vec![
            entry(11, 4, CallDirection::Incoming, false, 300),
            entry(12, 2, CallDirection::Outgoing, false, 200),
        ];
        app.calls.favorites_only = true;
        let source = call_log_source(app.live_mode, &app.calls.live_entries, &app.calls.entries);
        let rows = app.visible_call_rows(source);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].entry.id, 11, "only the favorite chat's entry survives the filter");
    }

    #[test]
    fn consecutive_same_chat_entries_group_with_a_count() {
        let entries = [
            entry(1, 4, CallDirection::Incoming, false, 300),
            entry(2, 4, CallDirection::Incoming, false, 200),
            entry(3, 4, CallDirection::Outgoing, false, 150),
            entry(4, 7, CallDirection::Incoming, true, 100),
            entry(5, 4, CallDirection::Incoming, false, 50),
        ];
        let refs: Vec<&CallEntry> = entries.iter().collect();
        let rows = group_calls(&refs);
        // The first pair groups (newest entry kept, count 2);
        // the outgoing entry breaks the run, and the later
        // incoming entry for chat 4 starts a new row because
        // another chat intervened.
        assert_eq!(rows.len(), 4);
        assert_eq!((rows[0].entry.id, rows[0].count), (1, 2));
        assert_eq!((rows[1].entry.id, rows[1].count), (3, 1));
        assert_eq!((rows[2].entry.id, rows[2].count), (4, 1));
        assert_eq!((rows[3].entry.id, rows[3].count), (5, 1));
    }

    /// Batch 6: the row's trailing call-back action carries the
    /// entry's own kind, so calling back a video entry starts a
    /// video call and a voice entry a voice call.
    #[test]
    fn call_back_icon_matches_the_entry_kind() {
        let mut video = entry(1, 4, CallDirection::Incoming, false, 0);
        video.kind = CallKind::Video;
        assert_eq!(call_back_icon(&video), crate::icons::Icon::Video);
        let voice = entry(2, 4, CallDirection::Outgoing, false, 0);
        assert_eq!(call_back_icon(&voice), crate::icons::Icon::Phone);
    }

    /// A picker row carries both call actions, voice and
    /// video, each with its own glyph and locale label, in
    /// demo and live rows alike: video calling is built, so
    /// both modes offer both kinds. Windows is the one
    /// exception: it has no camera capture, so the video
    /// action is not offered there at all.
    #[test]
    fn picker_rows_carry_voice_and_video_actions() {
        for live_mode in [false, true] {
            let actions = picker_call_actions(live_mode);
            assert!(!actions[0].video);
            assert_eq!(actions[0].icon, crate::icons::Icon::Phone);
            assert_eq!(actions[0].label_key, "calls.voice");
            if cfg!(target_os = "windows") {
                assert_eq!(actions.len(), 1);
            } else {
                assert_eq!(actions.len(), 2);
                assert!(actions[1].video);
                assert_eq!(actions[1].icon, crate::icons::Icon::Video);
                assert_eq!(actions[1].label_key, "calls.video");
            }
        }
    }

    /// Batch 6: the unified row has no per-row info button left
    /// in either layout: the info dock is reached from the
    /// opened chat's header instead. This reads the module's
    /// own source because the button was a hand-painted click
    /// zone, not a widget a frame test can query.
    #[test]
    fn no_per_row_info_button_remains() {
        let source = include_str!("calls.rs");
        // The searched spellings are assembled in pieces so
        // this test's own text cannot satisfy them.
        let zone = concat!("call", "_info");
        let glyph = concat!("Icon::", "Info");
        assert!(!source.contains(zone), "the info click zone is gone");
        assert!(!source.contains(glyph), "the info glyph is gone");
    }

    /// An app in live mode over a hand-fed fake session: the
    /// command receiver stands in for the fake backend, so a
    /// call the UI starts is observed as the exact backend
    /// command it sends.
    fn fake_call_app(
        ctx: &eframe::egui::Context,
    ) -> (App, std::sync::mpsc::Receiver<backend::BackendCommand>) {
        crate::theme::install_fonts(ctx);
        let mut app = App::new(Args::parse(), ctx);
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<backend::BackendCommand>();
        let (_evt_tx, evt_rx) = std::sync::mpsc::channel::<backend::BackendEvent>();
        let mut jids = std::collections::HashMap::new();
        jids.insert(4, "6281234567890@s.whatsapp.net".to_owned());
        app.live = Some(crate::live::LiveSession {
            saved_contacts: std::collections::HashMap::new(),
            saved_contact_forms: std::collections::HashMap::new(),
            retired_contact_forms: std::collections::HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            sync_finishing: false,
            chat_positions: std::collections::HashMap::new(),
            roster_generation: 0,
            archive_starred_generation: 0,
            pending_archive: None,
            channels: backend::BackendChannels { commands: cmd_tx, events: evt_rx },
            status: crate::live::LinkStatus::Linked,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            account: "Test account".to_owned(),
            connected_at: None,
            syncing: false,
            sync_last_activity: None,
            synced_once: false,
            sync_percent: None,
            sync_completed_at: None,
            seeded_unread: std::collections::HashSet::new(),
            msg_index: std::collections::HashMap::new(),
            msg_index_complete: std::collections::HashSet::new(),
            ephemeral_index: std::collections::BTreeMap::new(),
            store: None,
            jids,
            messages: std::collections::HashMap::new(),
            times: std::collections::HashMap::new(),
            fake: true,
            logout_requested: false,
            flags: std::collections::HashMap::new(),
            engaged_chats: std::collections::HashSet::new(),
            photo_refs: std::collections::HashMap::new(),
            voice_refs: std::collections::HashMap::new(),
            video_refs: std::collections::HashMap::new(),
            video_thumbs: std::collections::HashMap::new(),
            poster_refs: std::collections::HashMap::new(),
            video_dims: std::collections::HashMap::new(),
            document_refs: std::collections::HashMap::new(),
            gif_videos: std::collections::HashSet::new(),
            sticker_anim: std::collections::HashMap::new(),
            sticker_thumbs: std::collections::HashMap::new(),
            document_thumbs: std::collections::HashMap::new(),
            location_thumbs: std::collections::HashMap::new(),
            preview_thumbs: std::collections::HashMap::new(),
            view_once_ids: std::collections::HashSet::new(),
            verified_names: std::collections::HashMap::new(),
            verified_levels: std::collections::HashMap::new(),
            verified_checked: std::collections::HashSet::new(),
            sticker_refs: std::collections::HashMap::new(),
            photo_thumbs: std::collections::HashMap::new(),
            message_mentions: std::collections::HashMap::new(),
            names: std::collections::HashMap::new(),
            avatar_bytes: std::collections::HashMap::new(),
            media_thumb_budget: crate::live::ByteBudget::default(),
            avatar_byte_budget: crate::live::ByteBudget::default(),
            avatar_missing: std::collections::HashMap::new(),
            avatar_requested: std::collections::HashSet::new(),
            history: std::collections::HashMap::new(),
            channel_meta: std::collections::HashMap::new(),
            channel_infos: std::collections::HashMap::new(),
            server_ids: std::collections::HashMap::new(),
            channel_history: std::collections::HashMap::new(),
            pending_channel_votes: std::collections::HashMap::new(),
            channels_list_requested: false,
            channel_info_requested: std::collections::HashSet::new(),
            history_armed: std::collections::HashSet::new(),
            paged_chats: std::collections::HashSet::new(),
            paged_to_start: std::collections::HashSet::new(),
            poll_ballots: std::collections::HashMap::new(),
            event_ballots: std::collections::HashMap::new(),
        });
        app.live_mode = true;
        app.chats = core::model::demo_chats();
        (app, cmd_rx)
    }

    /// A video entry's call-back opens the chat but
    /// starts nothing: video calling is not built, so the
    /// action answers with the honest error notice and no
    /// StartCall reaches the backend (a simulated video call
    /// in the fake overstated the live gap). A voice entry's
    /// call-back still starts its call through the same path.
    #[test]
    fn call_back_starts_the_entry_kind_through_the_fake_session() {
        let ctx = eframe::egui::Context::default();
        let (mut app, cmd_rx) = fake_call_app(&ctx);
        // Opening a chat warms its send cache, so the
        // StartCall is preceded by that warm command; drain to
        // the call command, skipping warms.
        let next_start_call = || loop {
            match cmd_rx.try_recv() {
                Ok(backend::BackendCommand::WarmChatCache { .. }) => continue,
                Ok(backend::BackendCommand::StartCall { chat_jid, video }) => {
                    break (chat_jid, video);
                }
                other => panic!("expected one StartCall command, got {other:?}"),
            }
        };
        app.call_chat(4, CallKind::Video);
        assert_eq!(app.selected_chat, 4, "the call-back opens the entry's chat");
        let (chat_jid, video) = next_start_call();
        assert_eq!(chat_jid, "6281234567890@s.whatsapp.net");
        assert!(video, "a video entry calls back as a video call");
        app.call_chat(4, CallKind::Voice);
        let (chat_jid, video) = next_start_call();
        assert_eq!(chat_jid, "6281234567890@s.whatsapp.net");
        assert!(!video, "a voice entry calls back as a voice call");
    }

    /// Batch 6: in demo mode a call-back opens the chat and
    /// nothing else: the demo has no call path, so no call is
    /// faked and no notice claims one.
    #[test]
    fn call_back_in_demo_opens_the_chat_without_a_call() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        app.live = None;
        app.live_mode = false;
        app.chats = core::model::demo_chats();
        app.selected_chat = 2;
        app.notice = None;
        app.call_chat(4, CallKind::Voice);
        assert_eq!(app.selected_chat, 4);
        assert!(app.calls.active.is_none(), "no call is simulated in demo mode");
        assert!(app.notice.is_none(), "no notice claims a call happened");
    }

    /// Whether any painted shape in the frame is a mesh
    /// textured with `tex` (the way a profile photo paints:
    /// a textured disc fan, see `paint_photo_avatar`).
    fn frame_carries_texture(
        shapes: &[eframe::egui::epaint::ClippedShape],
        tex: eframe::egui::TextureId,
    ) -> bool {
        shapes.iter().any(|clipped| match &clipped.shape {
            eframe::egui::Shape::Mesh(mesh) => mesh.texture_id == tex,
            _ => false,
        })
    }

    /// Drives the desktop Calls panel for a few frames and
    /// returns the last frame's shapes.
    fn drive_calls_panel(
        app: &mut App,
        ctx: &eframe::egui::Context,
    ) -> Vec<eframe::egui::epaint::ClippedShape> {
        let mut time = 0.0f64;
        let mut shapes = Vec::new();
        for _ in 0..3 {
            time += 0.05;
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(1180.0, 760.0),
                )),
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ctx| {
                let mut root = eframe::egui::Ui::new(
                    ctx.clone(),
                    eframe::egui::Id::unique("calls_avatar_test_root"),
                    eframe::egui::UiBuilder::new().max_rect(eframe::egui::Rect::from_min_size(
                        eframe::egui::Pos2::ZERO,
                        eframe::egui::Vec2::new(1180.0, 760.0),
                    )),
                );
                app.draw_calls_panel(&mut root);
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        shapes
    }

    /// A small valid PNG: the staged picture's bytes.
    fn staged_png() -> Vec<u8> {
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([200, 30, 30, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        png
    }

    /// The defect this fix closes: in a real live session the
    /// Calls panel took its photos from the demo map, which is
    /// empty there by construction, so a caller whose real
    /// picture the avatar pipeline already held still painted
    /// as an initials disc. The funnel resolves the staged
    /// picture (asserted first, so the photo is known to
    /// exist); the painted panel frame must carry it.
    #[test]
    fn calls_panel_paints_the_callers_live_photo() {
        let ctx = eframe::egui::Context::default();
        let (mut app, _cmd_rx) = fake_call_app(&ctx);
        // A real live session, not the fake backend's test
        // mode: demo fixtures may not stand in as content.
        app.live.as_mut().unwrap().fake = false;
        app.portrait = false;
        app.live
            .as_mut()
            .unwrap()
            .put_avatar_bytes("6281234567890@s.whatsapp.net".to_owned(), staged_png());
        app.calls.live_entries = vec![entry(11, 4, CallDirection::Incoming, false, 300)];
        let chat = app.chats.iter().find(|c| c.id == 4).unwrap().clone();
        let photo = app
            .chat_avatar_photo(&ctx, &chat)
            .expect("the funnel resolves the caller's staged picture");
        let shapes = drive_calls_panel(&mut app, &ctx);
        assert!(
            frame_carries_texture(&shapes, photo),
            "the panel paints the caller's live photo, not the initials disc"
        );
    }

    /// The demo regression guard: in demo mode the panel
    /// paints the bundled portraits exactly as before (the
    /// caller's bundled portrait texture is in the frame).
    #[test]
    fn calls_panel_demo_frame_keeps_the_bundled_portraits() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        app.live = None;
        app.live_mode = false;
        app.portrait = false;
        app.chats = core::model::demo_chats();
        app.calls.entries = super::demo_call_log(1_700_000_000);
        let photo =
            app.demo_avatar(&ctx, "Mike Johnson").expect("the demo fixture resolves in demo mode");
        let shapes = drive_calls_panel(&mut app, &ctx);
        assert!(
            frame_carries_texture(&shapes, photo),
            "the demo panel still paints the bundled portrait"
        );
    }

    /// The resolver the panel paints from: a DM caller and a
    /// group with staged pictures resolve through the funnel;
    /// a chat with no JID in the session and a chat whose JID
    /// has no picture anywhere stay absent from the map, so
    /// their rows keep the painted fallback.
    #[test]
    fn call_photos_resolves_only_chats_with_a_picture() {
        let ctx = eframe::egui::Context::default();
        let (mut app, _cmd_rx) = fake_call_app(&ctx);
        app.live.as_mut().unwrap().fake = false;
        {
            let session = app.live.as_mut().unwrap();
            session.put_avatar_bytes("6281234567890@s.whatsapp.net".to_owned(), staged_png());
            // The Lake House group (chat 1) gets a JID and a
            // picture of its own; chat 7 gets a JID but no
            // picture anywhere.
            session.jids.insert(1, "120207035588901@g.us".to_owned());
            session.put_avatar_bytes("120207035588901@g.us".to_owned(), staged_png());
            session.jids.insert(7, "6281234567891@s.whatsapp.net".to_owned());
        }
        let photos = app.call_photos(&ctx, &[4, 1, 7, 2, 999]);
        assert!(photos.contains_key(&4), "the DM caller's picture resolves");
        assert!(photos.contains_key(&1), "the group's own picture resolves");
        assert!(!photos.contains_key(&7), "a JID with no picture stays absent");
        assert!(!photos.contains_key(&2), "a chat with no JID in the session stays absent");
        assert!(!photos.contains_key(&999), "an unknown chat id stays absent");
    }

    /// Demo identity at the map level: over the demo log's
    /// chats, the funnel map agrees with the demo map wherever
    /// the demo map resolves, and resolves nothing the demo
    /// map does not, so demo frames cannot change.
    #[test]
    fn call_photos_in_demo_mode_matches_the_demo_map() {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        app.live = None;
        app.live_mode = false;
        app.chats = core::model::demo_chats();
        let ids: Vec<u64> = super::demo_call_log(1_700_000_000).iter().map(|e| e.chat_id).collect();
        let via_funnel = app.call_photos(&ctx, &ids);
        let via_demo = app.demo_photos(&ctx);
        let mut checked = 0;
        for id in ids {
            match via_demo.get(&id) {
                Some(tex) => {
                    assert_eq!(via_funnel.get(&id), Some(tex), "chat {id} keeps its portrait");
                    checked += 1;
                }
                None => assert!(!via_funnel.contains_key(&id), "chat {id} gains no picture"),
            }
        }
        assert!(checked > 0, "the demo log names chats with portraits");
    }
}
