//! The in-chat search panel (section 25): the Cari Pesan
//! surface. It occupies the conversation's dock slot (the
//! same slot the profile dock uses; opening search takes the
//! slot over, the way the dock's own Cari action already
//! handed the slot to search), with the native anatomy: a
//! back arrow and title header, a toolbar with the calendar
//! date-jump icon at the left of a rounded query field with
//! an inline clear button, and the matches listed newest
//! first under day headers, the matched term in accent bold.
//! A result click lands the stream on that message with the
//! fading locate highlight and closes the panel, the
//! landing every other locate surface in the app uses.
//! When the results reach the oldest stored message, the
//! list ends with the centered boundary notice (WhatsApp
//! searches older history on the phone, which holds it).
//!
//! The search itself runs over the open chat's stored
//! messages only, live as the query changes, through the
//! one matcher (`core::filter::message_text_matches`).

use crate::state::{App, SearchHit};
use crate::theme::{self, rgb, SP_1, SP_2, SP_2_5, SP_3, SP_HALF};
use core::model::ChatKind;
use core::theme::Tokens;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, RichText, Sense, Stroke, Vec2,
};

impl App {
    /// Opens the in-chat search panel: the session arms its
    /// field focus and takes the dock slot (the profile dock
    /// yields it). Every open path (header icon, header menu,
    /// info dock Cari action, shortcut, QA hook) lands here.
    pub(crate) fn open_chat_search(&mut self) {
        self.conversation.chat_search.open = true;
        self.conversation.chat_search.in_dock = true;
        self.conversation.chat_search.focus_armed = true;
        self.panels.profile_open = false;
    }

    /// Closes the in-chat search panel (the dock slot glides
    /// shut on the width the conversation draw animates; the
    /// content keeps rendering from `in_dock` until it lands).
    pub(crate) fn close_chat_search(&mut self) {
        self.conversation.chat_search.open = false;
        self.conversation.chat_search.cal_open = false;
    }

    /// The dock slot's content: the search panel while a
    /// search session holds the slot (open, or gliding shut
    /// on its latch while the profile dock is not taking
    /// over), the profile dock otherwise.
    pub(crate) fn draw_dock_content(&mut self, ui: &mut egui::Ui, exiting: bool) {
        if self.panels.profile_open && self.conversation.chat_search.open {
            // Chat Info was asked for while the search holds
            // the slot (the header avatar and menu set
            // profile_open directly): the search yields, the
            // same handover open_chat_search performs in the
            // other direction, so the info dock shows now
            // instead of only after the search is closed by
            // hand (and the conversation restored instead).
            self.close_chat_search();
        }
        let cs = &self.conversation.chat_search;
        if cs.open || (cs.in_dock && !self.panels.profile_open) {
            self.draw_chat_search_dock(ui, exiting);
        } else {
            self.draw_profile_dock(ui, exiting);
        }
    }

    /// Draws the in-chat search panel into the dock slot.
    /// `exiting` renders the content without acting on it
    /// (the slot is gliding shut or being taken over): the
    /// session refresh is skipped on those frames, since it
    /// pages the archive and resets the session on a chat
    /// switch, work that belongs to the live panel, not to
    /// the closing one rendering out its last frames.
    pub(crate) fn draw_chat_search_dock(&mut self, ui: &mut egui::Ui, exiting: bool) {
        let t = self.tokens();
        let today = crate::live::local_day(crate::state::now_unix() as i64);
        if !exiting {
            self.refresh_search_session(today);
        }
        self.draw_search_header(ui, t, exiting);
        ui.add_space(SP_2);
        let cal_anchor = self.draw_search_toolbar(ui, t, exiting);
        ui.add_space(SP_2);
        if self.conversation.chat_search.cal_open && !exiting {
            if let Some(anchor) = cal_anchor {
                self.draw_search_calendar(ui, t, anchor, today);
            }
        }
        self.draw_search_results(ui, t, exiting, today);
        if !exiting && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.conversation.chat_search.cal_open {
                self.conversation.chat_search.cal_open = false;
            } else {
                self.close_chat_search();
            }
        }
    }

    /// The session bookkeeping the panel draw runs first: a
    /// chat switch resets the session (a search never carries
    /// across chats), live mode pages the whole archive in
    /// (the search covers every stored message, not the
    /// loaded window), a changed cache key recomputes the
    /// match list, and a changed key or day rebuilds the
    /// day groups the results list paints (the grouping is
    /// cached, not redone per frame).
    fn refresh_search_session(&mut self, today: i64) {
        if self.conversation.chat_search.chat_id != self.chatlist.selected_chat {
            let cs = &mut self.conversation.chat_search;
            cs.chat_id = self.chatlist.selected_chat;
            cs.query.clear();
            cs.matches.clear();
            cs.cache_key = (String::new(), 0, 0, 0, 0);
            cs.groups.clear();
            cs.groups_key = ((String::new(), 0, 0, 0, 0), 0);
            cs.cal_open = false;
            cs.cal_month = 0;
        }
        if self.session.live_mode {
            self.page_chat_fully(self.chatlist.selected_chat);
        }
        let query = self.conversation.chat_search.query.clone();
        let msgs = &self.conversation.conversation;
        let key = (
            query.clone(),
            msgs.len(),
            msgs.first().map_or(0, |m| m.id),
            msgs.last().map_or(0, |m| m.id),
            super::chat_search_fold(msgs),
        );
        if key != self.conversation.chat_search.cache_key {
            self.conversation.chat_search.matches = msgs
                .iter()
                .filter(|m| core::filter::message_text_matches(m, &query))
                .map(|m| m.id)
                .collect();
            self.conversation.chat_search.cache_key = key;
        }
        let groups_key = (self.conversation.chat_search.cache_key.clone(), today);
        if groups_key != self.conversation.chat_search.groups_key {
            let groups = self.search_groups(today);
            let cs = &mut self.conversation.chat_search;
            cs.groups = groups;
            cs.groups_key = groups_key;
        }
    }


    /// The header row: back arrow (closes the panel) and the
    /// Cari Pesan title.
    fn draw_search_header(&mut self, ui: &mut egui::Ui, t: Tokens, exiting: bool) {
        ui.horizontal(|ui| {
            if crate::widgets::icon_button(
                ui,
                t,
                crate::icons::Icon::ArrowBack,
                32.0,
                &crate::i18n::t("common.back"),
                None,
            )
            .clicked()
                && !exiting
            {
                self.close_chat_search();
            }
            ui.add_space(SP_1);
            ui.label(
                RichText::new(crate::i18n::t("search.panel_title"))
                    .font(theme::medium(16.0))
                    .color(rgb(t.text_primary)),
            );
        });
    }

    /// The toolbar row: the calendar-search button at the
    /// left (toggles the date picker), then the query field.
    /// Returns the calendar button's rect (the picker's
    /// anchor) while the picker is open.
    fn draw_search_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        exiting: bool,
    ) -> Option<egui::Rect> {
        let mut anchor = None;
        ui.horizontal(|ui| {
            let (cal_rect, cal_resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
            if cal_resp.hovered() {
                ui.painter().rect_filled(
                    cal_rect,
                    CornerRadius::same(17),
                    hover_fill(t),
                );
            }
            crate::icons::draw(
                ui.painter(),
                crate::icons::Icon::CalendarSearch,
                cal_rect.center(),
                22.0,
                rgb(t.text_primary),
                rgb(t.bg_panel),
            );
            cal_resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    crate::i18n::t("search.jump_to_date"),
                )
            });
            if cal_resp.clicked() && !exiting {
                self.toggle_search_calendar();
            }
            if self.conversation.chat_search.cal_open {
                anchor = Some(cal_rect);
            }
            ui.add_space(SP_1);
            self.draw_search_field(ui, t, exiting);
        });
        anchor
    }

    /// Toggles the calendar picker, seeding the displayed
    /// month on first open and clamping it into the range the
    /// chat's history covers.
    fn toggle_search_calendar(&mut self) {
        let opening = !self.conversation.chat_search.cal_open;
        self.conversation.chat_search.cal_open = opening;
        if !opening {
            return;
        }
        let today = crate::live::local_day(crate::state::now_unix() as i64);
        let (ty, tm, _) = crate::live::civil_from_days(today);
        let cs = &mut self.conversation.chat_search;
        if cs.cal_month == 0 {
            cs.cal_year = ty;
            cs.cal_month = tm;
        }
        let oldest = self
            .conversation
            .conversation
            .first()
            .and_then(|m| core::filter::message_day_ordinal(m, today));
        if let Some(oldest) = oldest {
            let (oy, om, _) = crate::live::civil_from_days(oldest);
            if (cs.cal_year, cs.cal_month) < (oy, om) {
                cs.cal_year = oy;
                cs.cal_month = om;
            }
        }
        if (cs.cal_year, cs.cal_month) > (ty, tm) {
            cs.cal_year = ty;
            cs.cal_month = tm;
        }
    }

    /// The rounded query field: the search pill recipe (the
    /// chat list's field) with the magnifier inside at the
    /// left and, while the query is non-empty, the clear
    /// button inside at the right. The accent ring shows
    /// while the editor holds focus. The editor fills the
    /// field's height, so its galley is centered vertically
    /// (egui top-aligns it by default, which left the query
    /// riding high against the centered glyph and clear
    /// button).
    fn draw_search_field(&mut self, ui: &mut egui::Ui, t: Tokens, exiting: bool) {
        let hint = crate::i18n::t("search.in_chat_hint");
        let has_query = !self.conversation.chat_search.query.is_empty();
        let frame = egui::Frame::new()
            .fill(theme::glass_tint(t, t.bg_search))
            .corner_radius(20.0)
            .inner_margin(egui::Margin::symmetric(12, 0));
        let out = frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(40.0);
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::new(22.0, ui.available_height()), Sense::hover());
                crate::icons::draw(
                    ui.painter(),
                    crate::icons::Icon::Search,
                    icon_rect.center(),
                    19.0,
                    rgb(t.text_faint),
                    theme::glass_tint(t, t.bg_search),
                );
                let clear_w = if has_query { 26.0 } else { 0.0 };
                let editor_w = (ui.available_width() - clear_w).max(40.0);
                let resp = ui.add_sized(
                    [editor_w, ui.available_height()],
                    egui::TextEdit::singleline(&mut self.conversation.chat_search.query)
                        .id(egui::Id::unique("in_chat_search_field"))
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .font(FontId::proportional(15.0))
                        .text_color(rgb(t.text_primary))
                        .hint_text(
                            RichText::new(hint)
                                .font(FontId::proportional(15.0))
                                .color(rgb(t.text_faint)),
                        ),
                );
                if has_query {
                    let (x_rect, x_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, ui.available_height()), Sense::click());
                    if x_resp.hovered() {
                        ui.painter().circle_filled(
                            x_rect.center(),
                            11.0,
                            hover_fill(t),
                        );
                    }
                    crate::icons::draw(
                        ui.painter(),
                        crate::icons::Icon::X,
                        x_rect.center(),
                        16.0,
                        rgb(t.text_secondary),
                        theme::glass_tint(t, t.bg_search),
                    );
                    if x_resp.clicked() && !exiting {
                        self.conversation.chat_search.query.clear();
                        self.conversation.chat_search.focus_armed = true;
                    }
                }
                resp
            })
            .inner
        });
        if out.inner.has_focus() {
            ui.painter().rect_stroke(
                out.response.rect,
                CornerRadius::same(20),
                Stroke::new(1.5, rgb(t.accent)),
                egui::StrokeKind::Inside,
            );
        }
        if self.conversation.chat_search.focus_armed && !exiting {
            self.conversation.chat_search.focus_armed = false;
            out.inner.request_focus();
        }
    }
}

/// What the calendar popup asks the panel to do after it
/// renders (the popup borrows the session while drawing).
enum CalAction {
    None,
    PrevMonth,
    NextMonth,
    Pick(i64),
}

impl App {
    /// The results region: the day-grouped match list, or
    /// the no-results line. An empty query renders nothing
    /// (the native panel sits blank under the toolbar until
    /// a search is typed).
    fn draw_search_results(&mut self, ui: &mut egui::Ui, t: Tokens, exiting: bool, today: i64) {
        if self.conversation.chat_search.query.trim().is_empty() {
            return;
        }
        let groups = &self.conversation.chat_search.groups;
        let group_chat = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == self.chatlist.selected_chat)
            .is_some_and(|c| c.kind == ChatKind::Group);
        let needle = self.conversation.chat_search.query.trim().to_lowercase();
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("chat_search_results")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if groups.is_empty() {
                    ui.add_space(SP_3);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("search.no_results"))
                                .font(FontId::proportional(14.0))
                                .color(rgb(t.text_secondary)),
                        );
                    });
                    return;
                }
                for (ordinal, hits) in groups {
                    ui.add_space(SP_2);
                    ui.label(
                        RichText::new(day_header(*ordinal))
                            .font(FontId::proportional(13.0))
                            .color(rgb(t.text_secondary)),
                    );
                    ui.add_space(SP_HALF);
                    for hit in hits {
                        if self.draw_result_row(ui, t, hit, group_chat, &needle) {
                            clicked = Some(hit.id);
                        }
                    }
                }
                self.draw_boundary_notice(ui, t, today);
            });
        if let Some(id) = clicked {
            if !exiting {
                self.jump_to_search_result(id);
            }
        }
    }

    /// Builds the day groups the session caches (see
    /// `ChatSearch::groups`): the matches grouped by day,
    /// newest first: the day ordinal of each match (from
    /// its canonical day label) heads its group, and hits
    /// inside a group run newest first, the native list
    /// order.
    fn search_groups(&self, today: i64) -> Vec<(i64, Vec<SearchHit>)> {
        let matched: std::collections::HashSet<u64> =
            self.conversation.chat_search.matches.iter().copied().collect();
        let mut flat: Vec<(i64, SearchHit)> = Vec::new();
        for m in &self.conversation.conversation {
            if !matched.contains(&m.id) {
                continue;
            }
            let ordinal = core::filter::message_day_ordinal(m, today).unwrap_or(today);
            flat.push((
                ordinal,
                SearchHit {
                    id: m.id,
                    sender: m.sender.clone(),
                    text: core::filter::visible_text(m).to_string(),
                    delivery: m.delivery,
                },
            ));
        }
        flat.reverse();
        let mut groups: Vec<(i64, Vec<SearchHit>)> = Vec::new();
        for (ordinal, hit) in flat {
            match groups.last_mut() {
                Some((day, hits)) if *day == ordinal => hits.push(hit),
                _ => groups.push((ordinal, vec![hit])),
            }
        }
        groups
    }

    /// One result row: the sender name line in a group, then
    /// the snippet with the matched terms in accent bold (my
    /// own messages lead with their delivery ticks, as in the
    /// reference). Returns true on click.
    fn draw_result_row(
        &self,
        ui: &mut egui::Ui,
        t: Tokens,
        hit: &SearchHit,
        group_chat: bool,
        needle: &str,
    ) -> bool {
        let show_sender = group_chat && hit.sender.is_some();
        let height = if show_sender { 46.0 } else { 30.0 };
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), hover_fill(t));
        }
        let left = rect.left() + SP_1;
        let mut y = rect.top() + 5.0;
        if show_sender {
            ui.painter().text(
                Pos2::new(left, y),
                Align2::LEFT_TOP,
                hit.sender.as_deref().unwrap_or_default(),
                theme::medium(13.0),
                rgb(t.text_primary),
            );
            y += 16.0;
        }
        let mut x = left;
        if hit.sender.is_none() {
            let ticks = crate::bubble::tick_count(hit.delivery);
            if ticks > 0 {
                let color = if hit.delivery == Some(core::model::Delivery::Read) {
                    rgb(t.tick_read)
                } else {
                    rgb(t.text_faint)
                };
                crate::bubble::paint_ticks(ui.painter(), x, y + 10.0, ticks, color);
                x += crate::bubble::tick_span(ticks) + SP_1;
            }
        }
        let job = snippet_job(&hit.text, needle, (rect.right() - SP_1 - x).max(40.0), t);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(Pos2::new(x, y), galley, rgb(t.text_primary));
        resp.clicked()
    }

    /// The centered boundary notice at the end of the
    /// results: the search has reached the oldest stored
    /// message, and older history lives on the phone. The
    /// date is that oldest message's day. The claim is
    /// only made once the session knows the archive start
    /// was reached: in live mode the chat must stand paged
    /// to its start, otherwise the oldest LOADED message
    /// is not necessarily the oldest stored one and the
    /// notice would send the user to their phone for
    /// history the archive actually holds. In demo mode
    /// the mirror is the whole store by construction.
    fn draw_boundary_notice(&self, ui: &mut egui::Ui, t: Tokens, today: i64) {
        let reached_start = !self.session.live_mode
            || self
                .session
                .live
                .as_ref()
                .is_some_and(|s| s.paged_to_start.contains(&self.chatlist.selected_chat));
        if !reached_start {
            return;
        }
        let Some(oldest) = self
            .conversation
            .conversation
            .first()
            .and_then(|m| core::filter::message_day_ordinal(m, today))
        else {
            return;
        };
        ui.add_space(SP_2_5);
        let text = crate::i18n::tf("search.phone_boundary", "date", &day_header(oldest));
        let mut job = egui::text::LayoutJob::single_section(
            text,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: rgb(t.text_secondary),
                ..Default::default()
            },
        );
        job.wrap.max_width = (ui.available_width() - SP_3 * 2.0).max(80.0);
        job.halign = Align::Center;
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.label(job);
        });
        ui.add_space(SP_2);
    }

    /// Lands the stream on a search result with the fading
    /// locate highlight and closes the panel: the landing
    /// the starred view and the global search already use.
    fn jump_to_search_result(&mut self, id: u64) {
        self.conversation.scroll_to_message = Some(id);
        self.conversation.highlight_message = Some(id);
        self.conversation.highlight_started = None;
        self.close_chat_search();
    }

    /// The calendar date picker: a month grid over the days
    /// the chat's stored history covers. Picking a day lands
    /// the stream on the first message of the first day at
    /// or after it (the jump-to-date landing) and closes
    /// the panel.
    fn draw_search_calendar(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        anchor: egui::Rect,
        today: i64,
    ) {
        let (year, month) = (
            self.conversation.chat_search.cal_year,
            self.conversation.chat_search.cal_month,
        );
        let month_start = core::filter::civil_day_ordinal(year, month, 1);
        let lead = weekday_of(month_start);
        let dim = days_in_month(year, month);
        let oldest = self
            .conversation
            .conversation
            .first()
            .and_then(|m| core::filter::message_day_ordinal(m, today));
        let (ty, tm, _) = crate::live::civil_from_days(today);
        let can_prev = oldest.is_some_and(|o| {
            let (oy, om, _) = crate::live::civil_from_days(o);
            (year, month) > (oy, om)
        });
        let can_next = (year, month) < (ty, tm);
        let mut action = CalAction::None;
        let area = egui::Area::new(egui::Id::unique("chat_search_calendar"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(anchor.left(), anchor.bottom() + 6.0))
            .show(ui.ctx(), |ui| {
                theme::popup_frame(t).show(ui, |ui| {
                    ui.set_width(254.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                crate::i18n::month_name(month),
                                year
                            ))
                            .font(theme::semibold(14.0))
                            .color(rgb(t.text_primary)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if month_nav_button(ui, t, crate::icons::Icon::ChevronRight, can_next) {
                                action = CalAction::NextMonth;
                            }
                            if month_nav_button(ui, t, crate::icons::Icon::ChevronLeft, can_prev) {
                                action = CalAction::PrevMonth;
                            }
                        });
                    });
                    ui.add_space(SP_1);
                    if let Some(ordinal) =
                        self.draw_search_calendar_grid(ui, t, month_start, lead, dim, oldest, today)
                    {
                        action = CalAction::Pick(ordinal);
                    }
                });
            });
        if ui
            .ctx()
            .input(|i| i.pointer.any_click())
            && !area.response.rect.contains(
                ui.ctx()
                    .input(|i| i.pointer.interact_pos())
                    .unwrap_or(Pos2::ZERO),
            )
            && !anchor.contains(
                ui.ctx()
                    .input(|i| i.pointer.interact_pos())
                    .unwrap_or(Pos2::ZERO),
            )
        {
            self.conversation.chat_search.cal_open = false;
        }
        match action {
            CalAction::None => {}
            CalAction::PrevMonth => self.shift_search_month(-1),
            CalAction::NextMonth => self.shift_search_month(1),
            CalAction::Pick(ordinal) => self.jump_to_day(ordinal),
        }
    }

    /// The calendar's day grid: the weekday letters over
    /// the day cells of the displayed month, split from
    /// the picker shell so each half stays inside the
    /// module fence's function limit. Returns the picked
    /// day's ordinal, if a day was clicked.
    fn draw_search_calendar_grid(
        &self,
        ui: &mut egui::Ui,
        t: Tokens,
        month_start: i64,
        lead: usize,
        dim: u32,
        oldest: Option<i64>,
        today: i64,
    ) -> Option<i64> {
        let mut picked = None;
        egui::Grid::new("chat_search_calendar_grid")
            .num_columns(7)
            .spacing([2.0, 2.0])
            .show(ui, |ui| {
                for n in 0..7 {
                    let letter = crate::i18n::t(&format!("time.weekday_{n}"))
                        .chars()
                        .next()
                        .unwrap_or(' ')
                        .to_string();
                    let (cell, _) =
                        ui.allocate_exact_size(Vec2::new(34.0, 22.0), Sense::hover());
                    ui.painter().text(
                        cell.center(),
                        Align2::CENTER_CENTER,
                        letter,
                        FontId::proportional(11.0),
                        rgb(t.text_faint),
                    );
                }
                ui.end_row();
                let cells = lead + dim as usize;
                for slot in 0..cells.div_ceil(7) * 7 {
                    if slot >= lead && slot - lead < dim as usize {
                        let day = (slot - lead + 1) as u32;
                        let ordinal = month_start + i64::from(day - 1);
                        let enabled = oldest.is_some_and(|o| ordinal >= o) && ordinal <= today;
                        if calendar_day(ui, t, day, ordinal, today, enabled) {
                            picked = Some(ordinal);
                        }
                    } else {
                        ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::hover());
                    }
                    if slot % 7 == 6 {
                        ui.end_row();
                    }
                }
            });
        picked
    }

    /// Moves the calendar's displayed month by `delta`.
    fn shift_search_month(&mut self, delta: i64) {
        let cs = &mut self.conversation.chat_search;
        let total = cs.cal_year * 12 + i64::from(cs.cal_month - 1) + delta;
        cs.cal_year = total.div_euclid(12);
        cs.cal_month = (total.rem_euclid(12) + 1) as u32;
    }

    /// Jumps the stream to the first message of the first
    /// day at or after `target` and closes the panel.
    fn jump_to_day(&mut self, target: i64) {
        let today = crate::live::local_day(crate::state::now_unix() as i64);
        if let Some(idx) =
            core::filter::jump_to_date_index(&self.conversation.conversation, target, today)
        {
            let id = self.conversation.conversation[idx].id;
            self.conversation.scroll_to_message = Some(id);
            self.conversation.highlight_message = Some(id);
            self.conversation.highlight_started = None;
        }
        self.close_chat_search();
    }
}

/// The house hover fill over the panel surface (the
/// tokens carry no hover step of their own; core's
/// derivation supplies it).
fn hover_fill(t: Tokens) -> Color32 {
    rgb(core::theme::hover_step(t.bg_panel))
}

/// One month-navigation chevron in the calendar header;
/// dimmed and inert outside the covered range.
fn month_nav_button(ui: &mut egui::Ui, t: Tokens, icon: crate::icons::Icon, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(14), hover_fill(t));
    }
    let color = if enabled {
        rgb(t.text_primary)
    } else {
        rgb(t.text_faint)
    };
    crate::icons::draw(ui.painter(), icon, rect.center(), 18.0, color, rgb(t.bg_panel));
    enabled && resp.clicked()
}

/// One day cell of the calendar grid. Today wears the
/// accent; days outside the stored range are dimmed and
/// inert. Returns true on click.
fn calendar_day(
    ui: &mut egui::Ui,
    t: Tokens,
    day: u32,
    ordinal: i64,
    today: i64,
    enabled: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(34.0, 30.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), hover_fill(t));
    }
    let is_today = ordinal == today;
    if is_today {
        ui.painter().circle_stroke(
            rect.center(),
            13.0,
            Stroke::new(1.5, rgb(t.accent)),
        );
    }
    let (font, color) = if !enabled {
        (FontId::proportional(13.0), rgb(t.text_faint))
    } else if is_today {
        (theme::semibold(13.0), rgb(t.accent))
    } else {
        (FontId::proportional(13.0), rgb(t.text_primary))
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        day.to_string(),
        font,
        color,
    );
    enabled && resp.clicked()
}

/// The day header format the reference shows: d/m/yyyy
/// with no zero padding ("11/11/2026", "2/9/2026").
fn day_header(ordinal: i64) -> String {
    let (y, m, d) = crate::live::civil_from_days(ordinal);
    format!("{d}/{m}/{y}")
}

/// The weekday of a day ordinal, 0 = Sunday (day 0 of the
/// epoch, 1970-01-01, was a Thursday).
fn weekday_of(ordinal: i64) -> usize {
    (ordinal + 4).rem_euclid(7) as usize
}

/// The number of days in a month, from the distance to
/// the next month's first day.
fn days_in_month(y: i64, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (core::filter::civil_day_ordinal(ny, nm, 1) - core::filter::civil_day_ordinal(y, m, 1))
        as u32
}

/// Byte ranges of the (already lowercased) needle inside
/// `text`, under the same case fold the matcher applies:
/// the text is folded char by char with a byte map back
/// into the original, so a range always addresses the
/// original string. A match that ends inside one char's
/// fold expansion (İ folds to two chars) still covers
/// that whole char: the end maps to the end of the
/// original char the folded match ends in, not to that
/// char's start.
fn match_ranges(text: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut folded = String::with_capacity(text.len());
    let mut map: Vec<usize> = Vec::with_capacity(text.len() + 1);
    let mut ends: Vec<usize> = Vec::with_capacity(text.len());
    for (orig, ch) in text.char_indices() {
        let char_end = orig + ch.len_utf8();
        for low in ch.to_lowercase() {
            folded.push(low);
            for _ in 0..low.len_utf8() {
                map.push(orig);
                ends.push(char_end);
            }
        }
    }
    map.push(text.len());
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = folded[from..].find(needle) {
        let start = from + pos;
        let end = start + needle.len();
        out.push((map[start], ends[end - 1]));
        from = end;
    }
    out
}

/// Windows a long text around its first match for the
/// one-line result snippet: at most 120 chars, an ellipsis
/// marking each cut side, and the match ranges shifted
/// (and clipped) into the window's byte space.
fn window_snippet(text: &str, ranges: &[(usize, usize)]) -> (String, Vec<(usize, usize)>) {
    const MAX_CHARS: usize = 120;
    let chars: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    if chars.len() <= MAX_CHARS {
        return (text.to_string(), ranges.to_vec());
    }
    let first_byte = ranges.first().map_or(0, |r| r.0);
    let first_char = chars.partition_point(|b| *b < first_byte);
    let mut start = first_char.saturating_sub(30);
    let end = (start + MAX_CHARS).min(chars.len());
    if end == chars.len() {
        start = end.saturating_sub(MAX_CHARS);
    }
    let start_byte = chars[start];
    let end_byte = if end == chars.len() {
        text.len()
    } else {
        chars[end]
    };
    let mut out = String::new();
    if start > 0 {
        out.push('\u{2026}');
    }
    out.push_str(&text[start_byte..end_byte]);
    if end < chars.len() {
        out.push('\u{2026}');
    }
    let lo = if start > 0 { 3 } else { 0 };
    let hi = out.len() - if end < chars.len() { 3 } else { 0 };
    let shift = lo as isize - start_byte as isize;
    let clipped = ranges
        .iter()
        .filter_map(|(s, e)| {
            let ns = *s as isize + shift;
            let ne = *e as isize + shift;
            if ne <= lo as isize || ns >= hi as isize {
                None
            } else {
                Some((ns.max(lo as isize) as usize, ne.min(hi as isize) as usize))
            }
        })
        .collect();
    (out, clipped)
}

/// The one-line result snippet as a layout job: the
/// message text in the primary color, each matched term
/// in accent semibold, truncated to `width`.
fn snippet_job(text: &str, needle: &str, width: f32, t: Tokens) -> egui::text::LayoutJob {
    let ranges = match_ranges(text, needle);
    let (window, ranges) = window_snippet(text, &ranges);
    let plain = egui::TextFormat {
        font_id: FontId::proportional(14.0),
        color: rgb(t.text_primary),
        ..Default::default()
    };
    let hit = egui::TextFormat {
        font_id: theme::semibold(14.0),
        color: rgb(t.accent),
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    let mut cursor = 0;
    for (s, e) in ranges {
        if s > cursor {
            job.append(&window[cursor..s], 0.0, plain.clone());
        }
        job.append(&window[s..e], 0.0, hit.clone());
        cursor = e;
    }
    if cursor < window.len() {
        job.append(&window[cursor..], 0.0, plain);
    }
    job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
        egui::TextWrapMode::Truncate,
        width,
    );
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_header_has_no_zero_padding() {
        assert_eq!(day_header(core::filter::civil_day_ordinal(2026, 9, 2)), "2/9/2026");
        assert_eq!(day_header(core::filter::civil_day_ordinal(2026, 11, 11)), "11/11/2026");
    }

    #[test]
    fn civil_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2024, 2, 29), (2026, 11, 11), (1999, 12, 31)] {
            let ordinal = core::filter::civil_day_ordinal(y, m, d);
            assert_eq!(crate::live::civil_from_days(ordinal), (y, m, d));
        }
        assert_eq!(core::filter::civil_day_ordinal(1970, 1, 1), 0);
        assert_eq!(weekday_of(0), 4, "the epoch day was a Thursday");
    }

    #[test]
    fn month_lengths() {
        assert_eq!(days_in_month(2026, 11), 30);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2025, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn ranges_fold_case() {
        assert_eq!(
            match_ranges("A Gift and a gift", "gift"),
            vec![(2, 6), (13, 17)]
        );
        assert!(match_ranges("nothing here", "gift").is_empty());
        assert!(match_ranges("gift", "").is_empty());
    }

    #[test]
    fn ranges_cover_the_whole_char_on_fold_expansion() {
        // İ (U+0130, two bytes) folds to two chars (i plus
        // a combining dot): a match on the folded "i" must
        // highlight the whole original char, not collapse
        // to an empty range at its start.
        assert_eq!(match_ranges("\u{130}x", "i"), vec![(0, 2)]);
        assert_eq!(match_ranges("\u{130}", "i\u{307}"), vec![(0, 2)]);
    }

    #[test]
    fn window_keeps_short_text_whole() {
        let (out, ranges) = window_snippet("a gift here", &[(2, 6)]);
        assert_eq!(out, "a gift here");
        assert_eq!(ranges, vec![(2, 6)]);
    }

    #[test]
    fn window_centres_the_first_match() {
        let text = format!("{}gift{}", "x".repeat(200), "y".repeat(200));
        let ranges = match_ranges(&text, "gift");
        let (out, shifted) = window_snippet(&text, &ranges);
        assert!(out.starts_with('\u{2026}'));
        assert!(out.ends_with('\u{2026}'));
        let (s, e) = shifted[0];
        assert_eq!(&out[s..e], "gift");
    }
}
