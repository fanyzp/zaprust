//! Calls panel: the call history as a LEFT panel (the WhatsApp
//! / Telegram pattern for secondary lists), while the
//! conversation stays on the right. One row paradigm serves
//! the panel and portrait alike: a header with the shared
//! panel title, its kebab and the full green circle for a new
//! call; the All /
//! Missed chip strip; the panel's search; a "Favorites"
//! section over the favorite chats (see `calls_favorites`)
//! when the roster carries any; a "Recent" section label;
//! and rows with the contact's avatar and name, a direction
//! glyph with the day, time and duration in the subtitle
//! line (a missed call's subtitle is the red Missed label,
//! with the date at the title line's right), and a call-back
//! action at the trailing edge whose glyph matches the
//! entry's kind. A row carries no permanent info button:
//! opening the row's chat puts the contact's info one tap away
//! in the conversation header, the surface that owns it.
//!
//! Portrait mode draws its own slice of the same data, cut to
//! the owner's phone reference (the native dialer's log): big
//! title and search icon, the same chips and rows, a bold
//! "Recent" header, and the new call action on the tab's FAB
//! (see `draw_calls_panel_portrait`).
//!
//! Clicks are wired honestly: WhatsHeaven's call flow is
//! backend-driven and exists only in live mode (the offline
//! demo has no call path at all), so a row click or a picker
//! choice opens the chat in demo mode, and in live mode opens
//! the chat and starts the call through the same header path
//! the conversation uses. The history itself comes from
//! [`call_log_source`]: the archive's persisted records in
//! live mode (loaded when the session starts and extended as
//! calls complete), the scripted demo log in demo mode. The
//! two never mix.

use crate::state::App;
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_2_5, SP_3, SP_3_5, SP_SECTION};
use core::model::{CallDirection, CallEntry, CallKind, Chat, ChatKind};
use eframe::egui::{self, CornerRadius, FontId, Margin, Pos2, RichText, Sense, Vec2};

#[path = "calls_favorites.rs"]
mod calls_favorites;
use calls_favorites::{
    draw_favorites_section, favorite_chats, favorites_all_open, set_favorites_all_open,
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
/// the timestamp falls on those days, the weekday name after
/// that, all in the active locale. The relative days are
/// decided on the local day grid itself, never by matching
/// the day formatter's words (those follow the locale, so an
/// English-literal match sent today's calls to the weekday
/// branch in every other language).
fn relative_day(timestamp: i64) -> String {
    let day = crate::live::local_day(timestamp);
    let today = crate::live::local_day(crate::state::now_unix() as i64);
    match day - today {
        0 => crate::i18n::t("time.today"),
        -1 => crate::i18n::t("time.yesterday"),
        // Day 0 of the unix epoch was a Thursday; the weekday
        // names are indexed from Sunday.
        _ => crate::i18n::weekday_name(((day + 4).rem_euclid(7)) as u32),
    }
}

/// The missed row's right-aligned date, in the native
/// panel's dd/mm/yyyy form (the S10 reference writes
/// "24/10/2026"), computed on the same local day grid the
/// row's other labels use.
fn missed_date_label(timestamp: i64) -> String {
    let (y, m, d) = crate::live::civil_from_days(crate::live::local_day(timestamp));
    format!("{d:02}/{m:02}/{y}")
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

/// A connected row's second line, in the reference phone
/// log's shape: the day and the clock time ("Yesterday,
/// 18:47"), with the talk time appended for connected calls
/// that recorded one. A missed row's second line is the red
/// Missed label instead (see `draw_call_row`), so this line
/// is only ever built for connected calls.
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
/// different paradigms: avatar, name (the grouped count
/// after it), the direction glyph with the day, time and
/// duration in the subtitle line (a missed call instead
/// carries the red Missed label as its subtitle and its
/// date at the title line's right), and the call-back
/// action at the trailing edge. Returns true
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
            crate::widgets::paint_avatar_unnamed(
                painter,
                avatar_center,
                crate::chat_list::AVATAR_R,
                false,
                (entry.chat_id % 251) as u8,
            );
        }
    }
    let text_left = rect.left() + crate::chat_list::TEXT_X;
    let name = chat.map_or("", |c| c.title.as_str());
    // The native row keeps the name in the primary color
    // even for a missed call: the red lives in the Missed
    // label under it, not in the name.
    let name_color = rgb(t.text_primary);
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
    // A missed row's date sits at the title line's right,
    // before the call-back zone; its measured width comes
    // out of the name budget the same way the count's does.
    let date_text = if entry.missed { missed_date_label(entry.timestamp) } else { String::new() };
    let date_w = if date_text.is_empty() {
        0.0
    } else {
        ui.ctx().fonts_mut(|f| {
            f.layout_no_wrap(date_text.clone(), FontId::proportional(12.0), rgb(t.text_secondary))
                .size()
                .x
        }) + 8.0
    };
    let name_budget = (rect.right() - 52.0 - count_w - date_w - text_left).max(0.0);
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
    if !date_text.is_empty() {
        painter.text(
            Pos2::new(rect.right() - 52.0, name_pos.y),
            egui::Align2::RIGHT_CENTER,
            date_text,
            FontId::proportional(12.0),
            rgb(t.text_secondary),
        );
    }
    // Subtitle: the direction glyph (danger for missed, the
    // accent for connected), then the day, time and duration
    // for a connected call, or the red Missed label the
    // native panel writes for a missed one.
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
    if entry.missed {
        painter.text(
            Pos2::new(text_left + 18.0, status_y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t("calls.missed"),
            FontId::proportional(12.0),
            rgb(t.danger),
        );
    } else {
        painter.text(
            Pos2::new(text_left + 18.0, status_y),
            egui::Align2::LEFT_CENTER,
            day_time_line(entry),
            FontId::proportional(12.0),
            rgb(t.text_secondary),
        );
    }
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

impl App {
    /// The call log's display rows under the panel's current
    /// filters (Missed, search),
    /// grouped the reference way. Shared by the panel and its
    /// portrait slice so both modes list exactly the same rows.
    fn visible_call_rows<'a>(&self, source: &'a [CallEntry]) -> Vec<CallRow<'a>> {
        let query = self.calls.search.trim().to_lowercase();
        let visible: Vec<&CallEntry> = core::filter::filter_calls(source, self.calls.missed_only)
            .into_iter()
            .filter(|e| {
                query.is_empty()
                    || self
                        .chatlist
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
        if self.session.live_mode {
            // A group chat's call is a group call: the call
            // belongs to the group, not to one member.
            let group = self
                .chatlist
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
    /// painted as initials discs there. Resolution goes through
    /// the funnel's by-identity entry, once per distinct chat:
    /// the funnel reads nothing beyond id, kind and title, so
    /// no chat (or its message history) is ever cloned here.
    pub(crate) fn call_photos(
        &mut self,
        ctx: &egui::Context,
        chat_ids: &[u64],
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let mut seen = std::collections::HashSet::new();
        let mut identities: Vec<(u64, core::model::ChatKind, String)> = Vec::new();
        for id in chat_ids {
            if !seen.insert(*id) {
                continue;
            }
            if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == *id) {
                identities.push((chat.id, chat.kind, chat.title.clone()));
            }
        }
        let mut out = std::collections::HashMap::new();
        for (id, kind, title) in &identities {
            if let Some(tex) = self.chat_avatar_photo_for(ctx, *id, *kind, title) {
                out.insert(*id, tex);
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
    /// The Calls panel header row: the destination title,
    /// the green new-call circle and the kebab menu (the new
    /// call door again, plus the call link actions in live
    /// mode). Reports (new call, create link, join link).
    fn calls_panel_header_row(
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        live_mode: bool,
    ) -> (bool, bool, bool) {
        let mut new_call = false;
        let mut kebab_new_call = false;
        let mut kebab_create_link = false;
        let mut kebab_join_link = false;
        ui.horizontal(|ui| {
            crate::widgets::panel_title(ui, t, &crate::i18n::t("nav.calls"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::green_circle_button(
                    ui,
                    t,
                    "calls_header_new",
                    crate::icons::Icon::AddCall,
                    &crate::i18n::t("calls.new_call"),
                ) {
                    new_call = true;
                }
                ui.add_space(SP_1);
                let kebab = crate::widgets::panel_kebab(
                    ui,
                    t,
                    &crate::i18n::t("conversation.more_options"),
                );
                egui::Popup::menu(&kebab)
                    .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
                    .width(220.0)
                    .show(|ui| {
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Phone),
                            &crate::i18n::t("calls.new_call"),
                            None,
                        )
                        .clicked()
                        {
                            kebab_new_call = true;
                            ui.close();
                        }
                        if live_mode {
                            if crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Link),
                                &crate::i18n::t("call.create_link"),
                                None,
                            )
                            .clicked()
                            {
                                kebab_create_link = true;
                                ui.close();
                            }
                            if crate::widgets::menu_item_icon(
                                ui,
                                t,
                                Some(crate::icons::Icon::Link),
                                &crate::i18n::t("call.join_link"),
                                None,
                            )
                            .clicked()
                            {
                                kebab_join_link = true;
                                ui.close();
                            }
                        }
                    });
                crate::anim::stock_popup_enter(
                    ui.ctx(),
                    egui::Popup::default_response_id(&kebab),
                    kebab.rect.center(),
                );
            });
        });
        (new_call || kebab_new_call, kebab_create_link, kebab_join_link)
    }

    /// [`App::draw_calls_panel_portrait`]).
    pub(crate) fn draw_calls_panel(&mut self, root: &mut egui::Ui) {
        if self.shell.portrait {
            self.draw_calls_panel_portrait(root);
            return;
        }
        if favorites_all_open(root.ctx()) {
            self.draw_calls_favorites_page(root);
            return;
        }
        let t = self.tokens();
        // The Favorites section's chats, cloned like the
        // picker's targets because the photo pass below
        // borrows the app mutably. The Missed filter hides
        // the section: it filters the call log, and the
        // section is not part of the log.
        let query = self.calls.search.trim().to_lowercase();
        let favorites: Vec<Chat> = if self.calls.missed_only {
            Vec::new()
        } else {
            favorite_chats(&self.chatlist.chats, &query).into_iter().cloned().collect()
        };
        let mut photo_ids: Vec<u64> =
            call_log_source(self.session.live_mode, &self.calls.live_entries, &self.calls.entries)
                .iter()
                .map(|e| e.chat_id)
                .collect();
        photo_ids.extend(favorites.iter().map(|c| c.id));
        let photos = self.call_photos(root.ctx(), &photo_ids);
        let source: &[CallEntry] =
            call_log_source(self.session.live_mode, &self.calls.live_entries, &self.calls.entries);
        let rows = self.visible_call_rows(source);
        let nav_inset = self.nav_scroll_inset();
        let source_empty = source.is_empty();
        let mut open: Option<(u64, CallKind)> = None;
        let mut fav_actions = calls_favorites::FavoriteActions::default();
        let mut new_call = false;
        // The panel footer's placement (gap 9): under the
        // content when it fits, bottom-pinned as the fallback.
        let mut content_bottom: Option<f32> = None;
        let mut footer_under_content = false;
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                // Header: the shared panel treatment, the
                // destination title at semibold 22, the kebab,
                // and the full green circle for a new call, the
                // reference panel's construction. The kebab
                // carries the new call door again plus the call
                // link actions in live mode. Navigation between
                // destinations is the rail's job, so no back
                // chevron rides here.
                let (hdr_new, hdr_create, hdr_join) =
                    Self::calls_panel_header_row(ui, t, self.session.live_mode);
                if hdr_new {
                    new_call = true;
                }
                if hdr_create {
                    self.calls.link_create_open = true;
                    self.calls.link_created = None;
                }
                if hdr_join {
                    self.calls.link_join_open = true;
                    self.calls.link_preview = None;
                }
                ui.add_space(SP_2);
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
                ui.add_space(SP_2);
                if self.session.live_mode {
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
                    ui.add_space(SP_2);
                }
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
                            crate::empty_states::calls_empty_state(ui, t);
                            content_bottom = Some(ui.cursor().bottom());
                        } else if rows.is_empty() {
                            crate::widgets::empty_state(ui, t, &crate::i18n::t("calls.no_match"));
                            content_bottom = Some(ui.cursor().bottom());
                        } else {
                            if !favorites.is_empty() {
                                let section = draw_favorites_section(ui, t, &favorites, &photos);
                                fav_actions.absorb(section);
                                ui.add_space(SP_3_5);
                            }
                            ui.label(
                                RichText::new(crate::i18n::t("calls.recent"))
                                    .font(crate::theme::semibold(15.0))
                                    .color(rgb(t.text_primary)),
                            );
                            ui.add_space(SP_1);
                            let scroll_out = crate::widgets::show_scroll_area_at_panel_edge(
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
                                        let chat: Option<&Chat> = self
                                            .chatlist
                                            .chats
                                            .iter()
                                            .find(|c| c.id == entry.chat_id);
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
                            content_bottom =
                                Some(scroll_out.inner_rect.top() + scroll_out.content_size.y);
                        }
                    },
                );
                if !self.shell.single_pane {
                    footer_under_content =
                        crate::empty_states::paint_panel_e2ee_footer_under_content(
                            ui,
                            content_bottom,
                            t,
                            &crate::i18n::t("e2ee.calls_prefix"),
                        );
                }
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        // The encryption note at the foot of the Calls panel,
        // in its calls variant (NUI-9).
        if !self.shell.single_pane && !footer_under_content {
            crate::empty_states::paint_panel_e2ee_footer(
                root,
                panel.response.rect,
                t,
                &crate::i18n::t("e2ee.calls_prefix"),
            );
        }
        if new_call {
            self.calls.picker_search.clear();
            self.calls.picker_open = true;
        }
        if let Some((id, kind)) = open {
            self.call_chat(id, kind);
        }
        if fav_actions.see_all {
            set_favorites_all_open(root.ctx(), true);
        }
        if let Some(id) = fav_actions.open {
            self.open_call_target(id);
        }
        if let Some((id, video)) = fav_actions.call {
            self.call_chat_kind(id, video);
        }
        let ctx = root.ctx().clone();
        self.draw_call_picker(&ctx, panel.response.rect);
        self.draw_call_dial(&ctx, panel.response.rect);
    }

    /// The Calls panel's full favorites list, the Favorites
    /// section's "See all" destination: a back button and
    /// the section title over every favorite row, in the
    /// same panel shell and with the same encryption footer
    /// as the panel itself. Row actions are the section's:
    /// the video and phone actions start real calls, the row
    /// opens the chat (and leaves the list, like the Recent
    /// rows leave the log's context by opening theirs).
    fn draw_calls_favorites_page(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let query = self.calls.search.trim().to_lowercase();
        let favorites: Vec<Chat> =
            favorite_chats(&self.chatlist.chats, &query).into_iter().cloned().collect();
        let ids: Vec<u64> = favorites.iter().map(|c| c.id).collect();
        let photos = self.call_photos(root.ctx(), &ids);
        let nav_inset = self.nav_scroll_inset();
        let mut actions = calls_favorites::FavoriteActions::default();
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    if crate::widgets::icon_button(
                        ui,
                        t,
                        crate::icons::Icon::ArrowBack,
                        32.0,
                        &crate::i18n::t("calls.favorites"),
                        None,
                    )
                    .clicked()
                    {
                        actions.back = true;
                    }
                    crate::widgets::panel_title(ui, t, &crate::i18n::t("calls.favorites"));
                });
                ui.add_space(SP_2);
                crate::widgets::show_scroll_area_at_panel_edge(
                    ui,
                    "calls_favorites_page",
                    egui::ScrollArea::vertical().auto_shrink([false, false]).content_margin(
                        egui::Margin { bottom: nav_inset as i8, ..Default::default() },
                    ),
                    |ui| {
                        for chat in &favorites {
                            actions.absorb(calls_favorites::draw_favorite_row(
                                ui,
                                t,
                                chat,
                                photos.get(&chat.id).copied(),
                            ));
                        }
                    },
                );
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        if !self.shell.single_pane {
            crate::empty_states::paint_panel_e2ee_footer(
                root,
                panel.response.rect,
                t,
                &crate::i18n::t("e2ee.calls_prefix"),
            );
        }
        if actions.back {
            set_favorites_all_open(root.ctx(), false);
        }
        if let Some(id) = actions.open {
            set_favorites_all_open(root.ctx(), false);
            self.open_call_target(id);
        }
        if let Some((id, video)) = actions.call {
            self.call_chat_kind(id, video);
        }
    }

    /// The portrait Calls screen, sliced from the owner's
    /// phone reference (the native dialer's call log): a big
    /// title with a search icon at the right; the All / Missed
    /// filter as a subordinate chip row; a bold "Recent"
    /// section header; and rows with the avatar, the name
    /// (the grouped count after it), a direction glyph with
    /// the day and time under it (a red Missed label for a
    /// missed call),
    /// and a call-back icon at the right edge. The new call
    /// action rides the tab's FAB (portrait.rs), the way the
    /// reference carries it, so the header holds no new call
    /// button. The reference's circles row mixes schedule and
    /// keypad actions with the favorites: the schedule and
    /// keypad actions have no counterpart here (the app has
    /// no call scheduling and no dialpad, and a recents row
    /// in their place was an invention), so the screen
    /// carries no circles row; the favorites themselves ride
    /// the shared Favorites section above Recent, the wide
    /// panel's construction, instead of the circles.
    fn draw_calls_panel_portrait(&mut self, root: &mut egui::Ui) {
        if favorites_all_open(root.ctx()) {
            self.draw_calls_favorites_page(root);
            return;
        }
        let t = self.tokens();
        // The Favorites section's chats, the wide panel's
        // construction: the Missed filter hides the section
        // (it filters the call log, and the section is not
        // part of the log), and the panel search narrows it
        // like it narrows the log.
        let query = self.calls.search.trim().to_lowercase();
        let favorites: Vec<Chat> = if self.calls.missed_only {
            Vec::new()
        } else {
            favorite_chats(&self.chatlist.chats, &query).into_iter().cloned().collect()
        };
        let mut photo_ids: Vec<u64> =
            call_log_source(self.session.live_mode, &self.calls.live_entries, &self.calls.entries)
                .iter()
                .map(|e| e.chat_id)
                .collect();
        photo_ids.extend(favorites.iter().map(|c| c.id));
        let photos = self.call_photos(root.ctx(), &photo_ids);
        let source: &[CallEntry] =
            call_log_source(self.session.live_mode, &self.calls.live_entries, &self.calls.entries);
        let rows = self.visible_call_rows(source);
        let nav_inset = self.nav_scroll_inset();
        let source_empty = source.is_empty();
        let mut open: Option<(u64, CallKind)> = None;
        let mut fav_actions = calls_favorites::FavoriteActions::default();
        let mut new_call = false;
        let panel = self
            .list_panel(root)
            .frame(egui::Frame::new().fill(rgb(t.bg_panel)).inner_margin(Margin::symmetric(16, 10)))
            .show(root, |ui| {
                // Header: the big title, and at the right edge
                // the New call primary button and a search icon
                // (the reference pattern). The search field
                // unfolds under the header while open; the panel's
                // other modes keep their always-open pill. The New
                // call button is the picker's only portrait trigger.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("nav.calls"))
                            .font(crate::theme::semibold(19.0))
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
                ui.add_space(SP_3_5);
                // The Favorites section above Recent, the
                // same shared section the wide panel draws:
                // the portrait reference carries the
                // favorites at the top of the page, and the
                // section is built from the roster, never
                // from the log, so it rides above Recent's
                // empty states instead of inside them: an
                // empty log, or a search that matches no log
                // row, hides Recent, never the favorites.
                if !favorites.is_empty() {
                    let section = draw_favorites_section(ui, t, &favorites, &photos);
                    fav_actions.absorb(section);
                    ui.add_space(SP_3_5);
                }
                if source_empty {
                    crate::empty_states::calls_empty_state(ui, t);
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
                    crate::widgets::show_scroll_area_at_panel_edge(
                        ui,
                        "calls_recent_page",
                        egui::ScrollArea::vertical().auto_shrink([false, false]).content_margin(
                            egui::Margin { bottom: nav_inset as i8, ..Default::default() },
                        ),
                        |ui| {
                            for row in &rows {
                                let entry = row.entry;
                                let chat: Option<&Chat> =
                                    self.chatlist.chats.iter().find(|c| c.id == entry.chat_id);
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
        if let Some((id, kind)) = open {
            self.call_chat(id, kind);
        }
        if fav_actions.see_all {
            set_favorites_all_open(root.ctx(), true);
        }
        if let Some(id) = fav_actions.open {
            self.open_call_target(id);
        }
        if let Some((id, video)) = fav_actions.call {
            self.call_chat_kind(id, video);
        }
        let ctx = root.ctx().clone();
        self.draw_call_picker(&ctx, panel.response.rect);
        self.draw_call_dial(&ctx, panel.response.rect);
    }

    /// Resolves a looked-up person to the roster chat that
    /// stands for them: the chat the roster already holds
    /// under either of the person's address forms when there
    /// is one (its known title stands; the lookup never
    /// renames a chat the session already knows), otherwise
    /// the resolved chat entered through the normal upsert
    /// path. Returns the chat's id. Shared by the new-chat
    /// dialog's resolution and the dial sheet's.
    pub(crate) fn resolve_contact_chat(
        &mut self,
        chat: &backend::LiveChat,
        alt_jid: Option<&str>,
    ) -> u64 {
        let known = |jid: &str| {
            let id = crate::live::jid_id(jid);
            self.session.live.as_ref().is_some_and(|s| s.jids.contains_key(&id)).then_some(id)
        };
        let existing = known(&chat.jid).or_else(|| alt_jid.and_then(known));
        match existing {
            Some(id) => id,
            None => {
                let id = crate::live::jid_id(&chat.jid);
                self.apply_chat_upsert(chat);
                id
            }
        }
    }

    /// The dial sheet's lookup answered that the number is
    /// not on WhatsApp: the sheet shows the answer inline.
    pub(crate) fn apply_call_dial_not_found(&mut self, phone: String) {
        self.calls.dial.checking = None;
        self.calls.dial.not_found = Some(phone);
        self.calls.dial.error = None;
    }

    /// The dial sheet's lookup failed: the sheet shows the
    /// reason inline, never as a not-on-WhatsApp answer.
    pub(crate) fn apply_call_dial_failed(&mut self, message: String) {
        self.calls.dial.checking = None;
        self.calls.dial.error = Some(message);
    }

    /// Starts the dial sheet's lookup for the number as
    /// typed: the same LookupContact check the new-chat
    /// dialpad runs (design standard section 23). The sheet
    /// tracks the in-flight input so a late outcome for a
    /// replaced input is ignored by the event handlers.
    pub(crate) fn start_call_dial_lookup(&mut self) {
        let phone = self.calls.dial.number.trim().to_owned();
        if !crate::live::dialpad_can_submit(&phone) || self.calls.dial.checking.is_some() {
            return;
        }
        self.calls.dial.not_found = None;
        self.calls.dial.error = None;
        if self
            .send_backend_outcome(backend::BackendCommand::LookupContact { phone: phone.clone() })
        {
            self.calls.dial.checking = Some(phone);
        }
    }

    /// The dial sheet's lookup resolved to a person: the
    /// sheet closes and a voice call starts against the
    /// resolved chat through the picker's shared start path
    /// (which opens the chat first, like a picker choice).
    pub(crate) fn apply_call_dial_resolved(
        &mut self,
        chat: backend::LiveChat,
        alt_jid: Option<String>,
    ) {
        self.calls.dial.checking = None;
        self.calls.dial.not_found = None;
        self.calls.dial.error = None;
        let target = self.resolve_contact_chat(&chat, alt_jid.as_deref());
        self.calls.dial.open = false;
        self.call_chat_kind(target, false);
    }

    /// Closes the dial sheet and abandons its lookup claim:
    /// the outcome events key off the tracked input, which
    /// this clears, so a late answer changes nothing.
    fn close_call_dial(&mut self) {
        self.calls.dial.open = false;
        self.calls.dial.checking = None;
        self.calls.dial.not_found = None;
        self.calls.dial.error = None;
    }

    /// The call-a-number sheet: the dial tile's own surface,
    /// a sheet anchored to the Calls panel's top edge like
    /// the picker beside it (a left-panel surface, never a
    /// full screen). Its body is `call_dial_body`.
    fn draw_call_dial(&mut self, ctx: &egui::Context, panel_rect: egui::Rect) {
        let t = self.shell.tokens;
        let Some(p) =
            crate::anim::popup_phase(ctx, "call_dial", self.calls.dial.open, self.settings.motion)
        else {
            return;
        };
        let exiting = !self.calls.dial.open;
        let mut close = false;
        let mut start = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        // Enter confirms, on its own: the sheet has no other
        // Enter consumer, the same rule the new-chat dialpad's
        // input follows.
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            start = true;
        }
        let sheet_pos = Pos2::new(panel_rect.left() + 10.0, panel_rect.top() + 10.0);
        let sheet_w = (panel_rect.width() - 20.0).clamp(260.0, 340.0);
        egui::Area::new(egui::Id::unique("call_dial"))
            .fixed_pos(sheet_pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                let frame = crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL)
                    .fill(crate::theme::popup_fill(t))
                    .inner_margin(Margin::symmetric(12, 10));
                let _inner = frame.show(ui, |ui| {
                    ui.set_width(sheet_w - 24.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        self.call_dial_body(ui, t, sheet_w, &mut start, &mut close);
                    });
                });
            });
        crate::anim::popup_transform(ctx, egui::Id::unique("call_dial"), sheet_pos, p);
        if start {
            self.start_call_dial_lookup();
        }
        if close {
            self.close_call_dial();
        }
    }

    /// The dial sheet's body: the title, the number field,
    /// the lookup's inline state (checking, not on WhatsApp,
    /// or the failure's reason), and the Call and Cancel
    /// actions, reported through `start` and `close`.
    fn call_dial_body(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        sheet_w: f32,
        start: &mut bool,
        close: &mut bool,
    ) {
        ui.label(RichText::new(crate::i18n::t("empty.calls_dial")).size(12.0).strong());
        ui.add_space(SP_1_5);
        crate::widgets::text_field(
            ui,
            t,
            &mut self.calls.dial.number,
            &crate::i18n::t("chats.phone_number"),
            sheet_w - 48.0,
        );
        if self.calls.dial.checking.is_some() {
            ui.add_space(SP_1_5);
            crate::widgets::loading_row(
                ui,
                &crate::i18n::t("chats.checking_number"),
                14.0,
                t.text_secondary,
            );
        }
        if let Some(phone) = &self.calls.dial.not_found {
            ui.add_space(SP_1_5);
            ui.label(
                RichText::new(crate::i18n::tf("chats.not_on_whatsapp", "phone", phone))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some(error) = &self.calls.dial.error {
            ui.add_space(SP_1_5);
            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
        }
        ui.add_space(SP_2);
        ui.horizontal(|ui| {
            let can_call = crate::live::dialpad_can_submit(&self.calls.dial.number)
                && self.calls.dial.checking.is_none();
            if crate::widgets::button_enabled(
                ui,
                t,
                &crate::i18n::t("calls.dial_call"),
                crate::widgets::Btn::Primary,
                can_call,
            )
            .clicked()
            {
                *start = true;
            }
            if crate::widgets::button(
                ui,
                t,
                &crate::i18n::t("common.cancel"),
                crate::widgets::Btn::Secondary,
            )
            .clicked()
            {
                *close = true;
            }
        });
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
        let t = self.shell.tokens;
        let Some(p) = crate::anim::popup_phase(
            ctx,
            "call_picker",
            self.calls.picker_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.calls.picker_open;
        let query = self.calls.picker_search.trim().to_lowercase();
        // The chats themselves, not just titles: the rows
        // paint the same avatars the call list paints.
        let targets: Vec<Chat> = self
            .chatlist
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
                // opaque popup fill the confirm modal uses:
                // the glass fill let the conversation's text
                // ghost through behind the picker's rows.
                let frame = crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL)
                    .fill(crate::theme::popup_fill(t))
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
                                        let actions = picker_call_actions(self.session.live_mode);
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
        if id == self.chatlist.selected_chat {
            // Already selected is not already presented: in
            // single-pane the conversation pane appears only when
            // a selection path opens it.
            self.shell.conversation_open = true;
            return;
        }
        if !self.session.live_mode {
            let previous = self.chatlist.selected_chat;
            self.write_back_conversation(previous);
        }
        self.panels.open_community = None;
        self.panels.community_home_from_overview = false;
        self.panels.community_origin = None;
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
        let t = self.shell.tokens;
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
        let t = self.shell.tokens;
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
                        .chatlist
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
#[path = "calls_tests.rs"]
mod tests;
