//! Chat list panel: search, filter chips, rows, and the row
//! context menu (archiving lives here, on the left).

use crate::state::App;
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_2_5, SP_HALF};
use crate::widgets::chip;
use core::filter::ChatFilter;
use core::model::ChatKind;
use core::theme::Tokens;
use eframe::egui::{self, FontId, Margin, Pos2, RichText, Sense, Vec2};

/// Shared chat-row metrics: owned by the shared list-row
/// component (`crate::widgets::list_row`), re-exported here so
/// existing callers keep their `chat_list::ROW_H` style paths.
/// The component owns the values; this module must not restate
/// them, or the copies would drift apart again.
pub(crate) use crate::widgets::{
    AVATAR_CX, AVATAR_R, PARENT_LINE_DY, PARENT_ROW_H, PARENT_SNIPPET_DY, PARENT_TITLE_DY, ROW_H,
    SNIPPET_DY, TEXT_X, TITLE_DY,
};

mod filters;
mod header;
mod kebab;
mod rows;

use filters::{filter_label_key, VerifiedBadgeMemo};
pub(crate) use filters::{roster_counts, FilterMemo};
#[cfg(test)]
use rows::preview_adds_beyond_label;
#[allow(unused_imports)] // chat_preview_display is called from test code only
pub(crate) use rows::{
    chat_has_parent_line, chat_preview_display, chat_preview_line, chat_row, is_self_chat,
    preview_sender_for_label, self_chat_title, strip_device_part, window_visible,
};
use rows::{RowPick, ROW_MENU_MIN_W};

impl App {
    pub(crate) fn draw_chat_list(&mut self, root: &mut egui::Ui) {
        // The lists create page (the filter dropdown's
        // new-list door) replaces the list while its draft
        // is open, the channel create page's pattern.
        if self.panels.business.lists_create.is_some() {
            self.draw_lists_create_page(root);
            return;
        }
        // The lists intro dialog overlays this panel (it
        // can only be opened from here); its Areas sit on
        // the foreground layer, above the list painted
        // below.
        if self.panels.business.lists_intro_open {
            self.draw_lists_intro(root.ctx());
        }
        // Channels, Groups and Archived are modes of this list,
        // not separate screens: the header swaps to the filtered
        // construction (back chevron plus the destination's own
        // title, no chip row, no list actions) while the rows
        // below are the same list narrowed by the destination's
        // filter. Entering a filtered view never touches the
        // selection (an earlier version force-opened the first
        // matching chat and that sync was removed on purpose, do
        // not re-add it); when the selected chat is not a member
        // of the filter, the shell shows the empty conversation
        // placeholder beside this list instead of the foreign
        // chat (see shell.rs draw_content). Clicking a row below
        // opens that chat through the normal row-click path.
        let filtered = self.shell.screen.is_filtered_list();
        let t = self.tokens();
        let panel = self
            .list_panel(root)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                // Header row: the product name as the big
                // title, then the header actions on the right
                // (kebab, new chat), the reference client's
                // construction. The kebab carries the native
                // chat-list menu (New group, Starred messages,
                // Select chats, Mark all as read, App lock,
                // Log out); Select chats is the one member not
                // drawn, because this client has no chat-list
                // multi-select mode for it to enter. No profile
                // avatar here: the rail's bottom avatar is the
                // single profile entry (owner's ruling: a second
                // one above the search was redundant).
                // Single-pane mode swaps the whole row for the
                // phone header (app name + kebab, or the archived
                // page's back header); see the helper below.
                if self.shell.single_pane {
                    self.draw_chat_list_header_portrait(ui, t);
                } else if filtered {
                    // The filtered construction: a back chevron
                    // returning to the plain Chats list and the
                    // destination's own title, in the same header
                    // frame the Chats title occupies. No actions
                    // ride along: the list actions (new group,
                    // collapse) belong to the Chats list itself,
                    // not to a narrowed view of it.
                    let mut back = false;
                    ui.horizontal(|ui| {
                        if crate::widgets::icon_button(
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
                            RichText::new(crate::i18n::t(self.shell.screen.filtered_title_key()))
                                .font(crate::theme::medium(15.0))
                                .color(rgb(t.text_primary)),
                        );
                    });
                    if back {
                        self.shell.screen = crate::state::Screen::Chats;
                        self.chatlist.filter = ChatFilter::All;
                    }
                } else {
                    let mut pick = kebab::KebabPick::None;
                    // The App lock row exists only while a
                    // lock code is set: with no code there is
                    // nothing to lock behind, and the row
                    // would be dead.
                    let has_lock_code = self.session.lock_code.is_some();
                    // The business variant of the list menu
                    // keys off the account's own business
                    // profile; ask for it here so the answer
                    // is on hand when the menu opens (the
                    // ask latches: one fetch per session,
                    // live sessions only).
                    self.ensure_own_business_profile();
                    let is_business = matches!(self.panels.business.own_profile, Some(Some(_)));
                    ui.horizontal(|ui| {
                        // The brand is the title, not a localized
                        // string: the reference client's panel
                        // leads with the product name, in the
                        // shared panel-title treatment.
                        crate::widgets::panel_title(ui, t, "WhatsHeaven");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // The new-chat action: the shared
                            // full green circle, the FAB's fill
                            // language at header size, flat on
                            // the panel.
                            if crate::widgets::green_circle_button(
                                ui,
                                t,
                                "header_new_chat",
                                crate::icons::Icon::ChatPlus,
                                &crate::i18n::t("chats.new_chat"),
                            ) {
                                self.panels.new_chat.open = true;
                            }
                            ui.add_space(SP_1);
                            pick = kebab::list_kebab(ui, t, has_lock_code, is_business);
                        });
                    });
                    match pick {
                        kebab::KebabPick::None => {}
                        kebab::KebabPick::NewGroup => {
                            // The same flag the New Chat
                            // picker's New group row sets: one
                            // entry point, one flow behind it.
                            self.panels.groups.create_open = true;
                        }
                        kebab::KebabPick::Starred => {
                            self.shell.screen = crate::state::Screen::Starred;
                            if self.shell.screen.is_list_screen() {
                                self.chatlist.filter = self.shell.screen.filter();
                            }
                        }
                        kebab::KebabPick::Labels => {
                            // The labels entry row's own
                            // destination: the labels panel.
                            self.shell.screen = crate::state::Screen::Labels;
                        }
                        kebab::KebabPick::MarkAllRead => {
                            crate::live::readmarks::mark_all_chats_read(self);
                        }
                        kebab::KebabPick::LockApp => {
                            if self.session.lock_code.is_some() {
                                // The Lock app shortcut's own
                                // move: engage the lock and
                                // clear the code entry state
                                // behind it.
                                self.session.app_locked_now = true;
                                self.session.code_entry.clear();
                                self.session.code_error = None;
                            }
                        }
                        kebab::KebabPick::LogOut => {
                            self.shell.ui_confirm = Some(crate::state::UiConfirm::LogOut);
                        }
                    }
                }
                ui.add_space(SP_2);
                // Search owns its own row below the title: the
                // field sizes from the full row width now that the
                // title row no longer shares it. The pill itself
                // is the shared list-panel search component.
                crate::widgets::search_pill(
                    ui,
                    t,
                    egui::Id::unique("chat_search"),
                    &crate::i18n::t("chats.search_hint"),
                    &mut self.chatlist.search,
                );
                ui.add_space(SP_1_5);
                // Session state row: while linked, the list says what
                // the session is doing, so an empty or stale list
                // never reads as silently broken. Sync progress
                // rides the shared loading row; a lost connection
                // is a plain label in the same slot.
                if let Some(session) = &self.session.live {
                    if matches!(session.status, crate::live::LinkStatus::Crashed(_)) {
                        // Terminal states win over the transient
                        // ones below: a crashed or banned session
                        // is not coming back on its own, and the
                        // row says so in the danger voice instead
                        // of leaving the list silently stale.
                        ui.label(
                            RichText::new(crate::i18n::t("chats.connection_stopped"))
                                .size(12.0)
                                .color(rgb(t.danger)),
                        );
                        ui.add_space(SP_2);
                    } else if matches!(session.status, crate::live::LinkStatus::Banned(_)) {
                        ui.label(
                            RichText::new(crate::i18n::t("chats.account_banned"))
                                .size(12.0)
                                .color(rgb(t.danger)),
                        );
                        ui.add_space(SP_2);
                    } else if matches!(session.status, crate::live::LinkStatus::Lost(_)) {
                        ui.label(
                            RichText::new(crate::i18n::t("chats.connection_lost"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        ui.add_space(SP_2);
                    } else if session.syncing {
                        // The percentage is honest or absent: it
                        // shows only a number the library actually
                        // reported for this episode (max-clamped in
                        // the session, never extrapolated), and
                        // phases that report no number stay
                        // indeterminate. The repaint tick keeps the
                        // quiet-window fallback in poll_backend
                        // timely while the row is up. While the
                        // window is not visible the tick stops:
                        // nobody can see the row,
                        // and an occluded window must not keep
                        // waking the frame loop for it.
                        if window_visible(ui.ctx()) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                        }
                        let label = if session.sync_finishing {
                            // The finishing phase reports no
                            // number of its own: the last history
                            // percent would sit frozen on the row
                            // and read as a stall, so the row
                            // names the phase instead.
                            crate::i18n::t("sync.finishing")
                        } else {
                            match session.sync_percent {
                                Some(percent) => crate::i18n::tf(
                                    "chats.syncing_history",
                                    "percent",
                                    &percent.to_string(),
                                ),
                                None => crate::i18n::t("chats.syncing"),
                            }
                        };
                        crate::widgets::loading_row(ui, &label, 14.0, t.text_secondary);
                        ui.add_space(SP_2);
                    } else if session
                        .sync_completed_at
                        .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1500))
                    {
                        // A real completion just landed: the row
                        // holds its completed state (the only place
                        // 100 ever shows) briefly, then clears. The
                        // repaint tick drives the clear, under the
                        // same visibility gate as the syncing tick
                        // above: hidden, the row simply clears on
                        // the next visible frame instead.
                        if window_visible(ui.ctx()) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                        }
                        ui.label(
                            RichText::new(crate::i18n::tf("chats.sync_complete", "percent", "100"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                        ui.add_space(SP_2);
                    }
                }
                // One pass over the roster for every count
                // the header, the entry rows and the chips
                // below paint (see `roster_counts`).
                let counts = roster_counts(&self.chatlist.chats);
                // The filter chips live on ONE row that scrolls
                // horizontally when the panel is too narrow for
                // them (the owner's ruling: the row must never
                // wrap; the v1.6.24 wrapping flow row and the
                // clipped strip before it are both superseded).
                // A chip resting half-visible at the row's edge
                // is the scroll affordance; every chip is
                // reachable by scrolling. Only chat-intrinsic
                // filters are chips: Groups and Channels are
                // separate destinations now (their rail views
                // preset the same filter), so they no longer
                // appear here. Filtered destinations show no
                // chip row at all: the destination itself is
                // the filter, and its header above already
                // says which one.
                if !filtered {
                    // A selection pointing at a filter with no
                    // chip of its own (a Channels preset left in
                    // memory, or the retired Personal chip's
                    // Private filter) falls back to All instead
                    // of stranding the list on a filter no chip
                    // shows as selected. Groups keeps its chip
                    // here, so a Groups preset stays selected.
                    if matches!(self.chatlist.filter, ChatFilter::Channels | ChatFilter::Private) {
                        self.chatlist.filter = ChatFilter::All;
                    }
                    // Drag scrolling is hand-driven: egui's own
                    // drag-to-scroll never engages here because
                    // a press on a chip is claimed by the chip,
                    // so the row tracks the gesture itself. A
                    // press that starts on the row and travels
                    // more than 6 px sideways scrolls instead of
                    // selecting, and the release that ends it
                    // does not fire the chip under it. The offset
                    // round-trips through the area's state so
                    // the wheel path below keeps working on the
                    // same value.
                    let drag_id = ui.scope_id().with("chat_filter_chips_drag");
                    let (mut offset_x, mut drag_moved, mut drag_origin) = ui.ctx().data_mut(|d| {
                        (
                            d.get_temp::<f32>(drag_id).unwrap_or(0.0),
                            d.get_temp::<bool>(drag_id.with("moved")).unwrap_or(false),
                            d.get_temp::<Option<egui::Pos2>>(drag_id.with("origin"))
                                .unwrap_or(None),
                        )
                    });
                    // The strip's width: the row's full
                    // width minus the labels button and its
                    // gap; the button is a sibling of the
                    // strip, so it never scrolls away.
                    let strip_w = (ui.available_width() - 36.0).max(0.0);
                    let row_rect =
                        egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::new(strip_w, 28.0));
                    let (primary_down, pointer_delta, pointer_pos) = ui.ctx().input(|i| {
                        (i.pointer.primary_down(), i.pointer.delta(), i.pointer.latest_pos())
                    });
                    // The gesture's origin is tracked here, not
                    // read from the pointer state: on some
                    // backends the recorded press origin is the
                    // window corner, which silently killed the
                    // first version of this tracking.
                    if primary_down {
                        if drag_origin.is_none() {
                            drag_origin = pointer_pos;
                        }
                        if let (Some(origin), Some(pos)) = (drag_origin, pointer_pos) {
                            if row_rect.contains(origin) {
                                if (pos.x - origin.x).abs() > 6.0 {
                                    drag_moved = true;
                                }
                                if drag_moved {
                                    offset_x = (offset_x - pointer_delta.x).max(0.0);
                                }
                            }
                        }
                    } else {
                        drag_origin = None;
                    }
                    let suppress_click = drag_moved;
                    let mut label_pick = filters::FilterLabelPick::None;
                    let output = ui
                        .horizontal(|ui| {
                            let strip = ui.allocate_ui_with_layout(
                                Vec2::new(strip_w, 28.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    egui::ScrollArea::horizontal()
                                        .id_salt("chat_filter_chips")
                                        .scroll_source(egui::scroll_area::ScrollSource {
                                            drag: egui::scroll_area::DragScroll::Never,
                                            ..Default::default()
                                        })
                                        .scroll_bar_visibility(
                                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                        )
                                        .max_height(28.0)
                                        .scroll_offset(egui::Vec2::new(offset_x, 0.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                // The native chip set:
                                                // All, Unread, Favorites,
                                                // Groups (no Personal or
                                                // Archived chip: Archived
                                                // is the entry row below).
                                                for f in [
                                                    ChatFilter::All,
                                                    ChatFilter::Unread,
                                                    ChatFilter::Favorites,
                                                    ChatFilter::Groups,
                                                ] {
                                                    let selected = self.chatlist.filter == f;
                                                    // Unread, Favorites
                                                    // and Groups carry
                                                    // counts (Unread 12,
                                                    // Favorites 1, Groups
                                                    // 4 in the owner's WA
                                                    // Web reference); All
                                                    // is a plain label.
                                                    // The counted filters
                                                    // exclude archived
                                                    // and locked chats
                                                    // like the lists they
                                                    // label do (that rule
                                                    // lives in
                                                    // `roster_counts`).
                                                    let count = match f {
                                                        ChatFilter::Unread => counts.unread,
                                                        ChatFilter::Favorites => counts.favorites,
                                                        ChatFilter::Groups => counts.groups,
                                                        _ => 0,
                                                    };
                                                    let name = crate::i18n::t(filter_label_key(f));
                                                    let label = if count > 0 {
                                                        format!(
                                                            "{name} {}",
                                                            core::filter::format_count(
                                                                count as u64
                                                            )
                                                        )
                                                    } else {
                                                        name
                                                    };
                                                    let resp = chip(ui, &label, selected, t);
                                                    if resp.clicked() && !suppress_click {
                                                        self.chatlist.filter = f;
                                                    }
                                                }
                                            });
                                        })
                                },
                            );
                            ui.add_space(SP_2);
                            // The labels button at the row's
                            // fixed right end (filters module);
                            // its pick is applied below.
                            label_pick =
                                filters::filter_labels_button(ui, t, &self.panels.business);
                            strip.inner
                        })
                        .inner;
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(drag_id, output.state.clamped_offset().x);
                        d.insert_temp(drag_id.with("origin"), drag_origin);
                        if !primary_down {
                            d.insert_temp(drag_id.with("moved"), false);
                        } else {
                            d.insert_temp(drag_id.with("moved"), drag_moved);
                        }
                    });
                    // The labels button's pick: a label
                    // pick filters the list by that label
                    // over the All base (the Labels panel's
                    // row-click contract); the create door
                    // opens the lists create flow.
                    match label_pick {
                        filters::FilterLabelPick::Filter(id) => {
                            self.panels.business.label_filter = Some(id);
                            self.chatlist.filter = ChatFilter::All;
                        }
                        filters::FilterLabelPick::Create => {
                            self.open_lists_create();
                        }
                        filters::FilterLabelPick::None => {}
                    }
                }
                // The active label filter, as a chip under
                // the filter row: the label's name on a
                // selected chip; clicking it clears the
                // filter. Shown whenever a filter is set, so
                // it can always be undone from here.
                if let Some(label_id) = self.panels.business.label_filter.clone() {
                    if let Some(label) =
                        self.panels.business.labels.iter().find(|l| l.id == label_id).cloned()
                    {
                        ui.add_space(SP_1);
                        ui.horizontal(|ui| {
                            let resp = chip(ui, &label.name, true, t);
                            if resp.clicked() {
                                self.panels.business.label_filter = None;
                            }
                            ui.label(
                                RichText::new(crate::i18n::t("labels.clear_filter"))
                                    .size(12.0)
                                    .color(rgb(t.text_faint)),
                            );
                        });
                    }
                }
                // The archived entry row, pinned at the top
                // of the list in every layout (the native
                // pattern: the row is the one door into the
                // Archived panel, in desktop and single-pane
                // alike; there is no archived filter chip and
                // no rail destination for it). Shown on the
                // unfiltered, unsearched list while archived
                // chats exist, and it carries the archived
                // count at its right edge.
                if self.shell.screen != crate::state::Screen::Archived
                    && self.chatlist.filter == ChatFilter::All
                    && self.chatlist.search.trim().is_empty()
                {
                    let archived_count = counts.archived;
                    if archived_count > 0 {
                        ui.add_space(SP_1);
                        let resp = crate::widgets::entry_row(
                            ui,
                            t,
                            "archived_entry_row",
                            crate::icons::Icon::Archive,
                            &crate::i18n::t("nav.archived"),
                            &archived_count.to_string(),
                        );
                        if resp.clicked() {
                            self.shell.screen = crate::state::Screen::Archived;
                            self.chatlist.filter = ChatFilter::Archived;
                        }
                    }
                }
                // The Archived panel's explainer: the native
                // panel opens with the official note on what
                // archiving does, above its rows. It belongs
                // to the filtered Archived view only, under
                // its back header.
                if self.shell.screen == crate::state::Screen::Archived {
                    ui.add_space(SP_1);
                    ui.label(
                        RichText::new(crate::i18n::t("chats.archived_explainer"))
                            .size(13.0)
                            .color(rgb(t.text_secondary)),
                    );
                    ui.add_space(SP_1);
                    // Keep chats archived lives here, in the
                    // panel it describes: the native Chat
                    // settings panel does not carry the switch,
                    // and this is the one surface about
                    // archived chats. The persisted key and
                    // the unarchive-on-message behavior are
                    // the ones the switch has always driven.
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(crate::i18n::t("chats_page.keep_archived"))
                                    .size(14.0)
                                    .color(rgb(t.text_primary)),
                            );
                            ui.label(
                                RichText::new(crate::i18n::t("chats_page.keep_archived_caption"))
                                    .size(12.0)
                                    .color(rgb(t.text_secondary)),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut v = self.chatlist.keep_archived;
                            crate::widgets::switch(ui, &mut v, t);
                            if v != self.chatlist.keep_archived {
                                self.chatlist.keep_archived = v;
                                self.persist_settings();
                            }
                        });
                    });
                    ui.add_space(SP_1);
                }
                // The locked-chats entry row, in every layout:
                // shown on the unfiltered, unsearched list
                // while locked chats exist or a lock code is
                // set. It carries the locked count and never a
                // preview: what is inside stays behind the code
                // prompt its click raises. No rail entry exists
                // for the folder; this row is the way in.
                if self.shell.screen != crate::state::Screen::Locked
                    && self.chatlist.filter == ChatFilter::All
                    && self.chatlist.search.trim().is_empty()
                {
                    let locked_count = counts.locked;
                    if locked_count > 0 || self.session.lock_code.is_some() {
                        ui.add_space(SP_1);
                        let resp = crate::widgets::entry_row(
                            ui,
                            t,
                            "locked_entry_row",
                            crate::icons::Icon::Lock,
                            &crate::i18n::t("nav.locked"),
                            &locked_count.to_string(),
                        );
                        if resp.clicked() {
                            self.request_locked_folder();
                        }
                    }
                }
                // The labels entry row, beside the locked
                // folder's: shown on the unfiltered, unsearched
                // list while the account has labels. It carries
                // the label count; the panel it opens is the
                // way to manage them and to filter by one.
                if self.chatlist.filter == ChatFilter::All
                    && self.chatlist.search.trim().is_empty()
                    && !self.panels.business.labels.is_empty()
                {
                    ui.add_space(SP_1);
                    let resp = crate::widgets::entry_row(
                        ui,
                        t,
                        "labels_entry_row",
                        crate::icons::Icon::Label,
                        &crate::i18n::t("nav.labels"),
                        &self.panels.business.labels.len().to_string(),
                    );
                    if resp.clicked() {
                        self.shell.screen = crate::state::Screen::Labels;
                    }
                }
                // Demo portraits are computed only where demo
                // fixtures may stand in as content: in
                // a real live session the map is empty by
                // construction, and building it cloned every DM
                // title on every frame for nothing. Live rows
                // wear their real profile pictures instead,
                // ensured per painted row in the row closure
                // below, where the landed textures overlay this
                // map.
                let mut photos = if self.demo_fixtures_allowed() {
                    self.demo_photos(ui.ctx())
                } else {
                    std::collections::HashMap::new()
                };
                // Global message search (section 25): while a
                // query is typed, the panel also carries the
                // message matches across every chat, in a
                // Messages section below the chat rows. The
                // results refresh once per query change, and
                // the chat rows' scroll area shrinks to make
                // room: matched sets are bounded (the roster,
                // and the 100-result cap), so the section split
                // stays stable while searching. The unsearched
                // list keeps its full-height area untouched.
                // The refresh runs before the row filter: the
                // filter borrows the roster for its result list.
                let searching = !self.chatlist.search.trim().is_empty();
                if searching {
                    self.refresh_global_search();
                }
                // Verified badges: settle the flags from the
                // session's book, and ask (once per identity)
                // for the DM roster's verified names. The work
                // is generation-driven: while the
                // session's roster generation stands, the memo
                // above is still the answer and both the JID
                // rebuild and the badge scan are skipped.
                let badge_id = ui.scope_id().with("verified_badge_memo");
                let badge_key = self.session.live.as_ref().map(|s| {
                    (s.roster_generation, s.verified_names.len(), s.verified_levels_fold())
                });
                let mut memo = ui
                    .ctx()
                    .data_mut(|d| d.get_temp::<VerifiedBadgeMemo>(badge_id).unwrap_or_default());
                if memo.key != badge_key {
                    memo.key = badge_key;
                    memo.applied.clear();
                    memo.dm_jids = if self.session.live.is_some() {
                        self.chatlist
                            .chats
                            .iter()
                            .filter(|c| c.kind == ChatKind::Dm)
                            .filter_map(|c| {
                                self.session.live.as_ref().and_then(|s| s.jids.get(&c.id)).cloned()
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    self.apply_verified_badges_into(&mut memo.applied);
                    for jid in &memo.dm_jids {
                        self.ensure_verified_name(jid);
                    }
                }
                ui.ctx().data_mut(|d| d.insert_temp(badge_id, memo));
                // The locked folder's gate: until the code
                // passes, the panel shows the gate state and
                // none of the folder's rows (their titles and
                // previews are exactly what the code protects).
                if self.shell.screen == crate::state::Screen::Locked
                    && !self.session.folder_unlocked
                {
                    self.draw_locked_gate(ui, t);
                    return;
                }
                let visible = self.visible_chats();
                // Per-row heights: a row carrying a community
                // parent line stands taller than the standard
                // row (PARENT_ROW_H), so the scroll code below
                // works from this table instead of one shared
                // height. The row painter and this table read
                // the same condition (`chat_has_parent_line`),
                // so they cannot disagree about a row's height.
                let row_heights: Vec<f32> = visible
                    .iter()
                    .map(|&i| {
                        if self.chatlist.chats.get(i).is_some_and(chat_has_parent_line) {
                            PARENT_ROW_H
                        } else {
                            ROW_H
                        }
                    })
                    .collect();
                let mut clicked: Option<u64> = None;
                // A row context-menu pick (chat id, what it asks
                // for), applied after the list renders. Archiving
                // lives on the left, on the rows themselves (the
                // WhatsApp Web pattern): the conversation header
                // menu carries no archive item, and the Archived
                // entry row above the rows is the way back into
                // the archived list.
                let row_action = std::cell::Cell::new(None::<(u64, RowPick)>);
                let mut scroll = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .content_margin(egui::Margin {
                        bottom: self.nav_scroll_inset() as i8,
                        ..Default::default()
                    });
                if searching {
                    // Shrink to the matched rows (bounded by the
                    // space the Messages section needs), so both
                    // sections share the panel while searching.
                    let rows_h = row_heights.iter().sum::<f32>() + 8.0;
                    let cap = (ui.available_height() - 190.0).max(70.0);
                    scroll = scroll.auto_shrink([false, true]).max_height(rows_h.min(cap));
                } else if visible.is_empty() {
                    // No rows: collapse the area to nothing, so
                    // the empty label drawn after it lands at the
                    // top of the panel. At full height the label
                    // was pushed under the empty area and only
                    // its top sliver stayed visible at the
                    // window's bottom edge (archived and filtered
                    // lists with no matches).
                    scroll = scroll.auto_shrink([false, true]).max_height(0.0);
                }
                let no_visible = visible.is_empty();
                // Row indices into the roster, copied out
                // before the row closure so the closure can
                // hold the app mutably (its avatar pass ensures
                // pictures) while it paints: the memo's own
                // indices, cloned once, instead of a vector of
                // chat references that would keep the roster
                // borrowed for the whole call.
                let visible_idx: Vec<usize> = visible.iter().copied().collect();
                drop(visible);
                // The community avatar inputs for parent-line
                // rows, resolved once per frame from the
                // community entities themselves: each
                // community's own seed, and its photo through
                // the same funnel the community home resolves
                // its picture through (the announcement chat's
                // avatar). Keyed by community name, the tag the
                // group chats carry. A row whose community is
                // not in this map (it cannot happen for a
                // listed group: `communities()` derives from
                // the same tags) falls back to its plain avatar.
                let community_avatars: std::collections::HashMap<
                    String,
                    (u8, Option<egui::TextureId>),
                > = if visible_idx
                    .iter()
                    .any(|&i| self.chatlist.chats.get(i).is_some_and(chat_has_parent_line))
                {
                    self.communities()
                        .into_iter()
                        .map(|c| {
                            let photo = self.chat_avatar_photo_for(
                                ui.ctx(),
                                c.announcement_chat_id,
                                ChatKind::Group,
                                &c.name,
                            );
                            (c.name, (c.avatar_seed, photo))
                        })
                        .collect()
                } else {
                    std::collections::HashMap::new()
                };
                crate::widgets::show_scroll_rows_variable_at_panel_edge(
                    ui,
                    "chat_rows",
                    scroll,
                    &row_heights,
                    |ui, range| {
                        // The avatar pass runs for exactly the
                        // rows about to be painted:
                        // ensuring the whole roster decoded
                        // pictures for chats far off screen on
                        // every frame, and a texture miss
                        // decodes on this thread. Painted rows
                        // still resolve their picture before
                        // they draw, so a row scrolled into view
                        // wears its avatar on the same frame as
                        // before; the pipeline dedups and caches,
                        // so a row already resolved costs a map
                        // lookup.
                        if self.session.live.is_some() {
                            for &row in &visible_idx[range.clone()] {
                                let Some(chat) = self.chatlist.chats.get(row) else { continue };
                                let chat_id = chat.id;
                                let jid = self
                                    .session
                                    .live
                                    .as_ref()
                                    .and_then(|s| s.jids.get(&chat_id))
                                    .cloned();
                                if let Some(jid) = jid {
                                    self.ensure_avatar(ui.ctx(), &jid);
                                    if let Some(tex) = self.live_avatar(&jid) {
                                        photos.insert(chat_id, tex.id());
                                    }
                                }
                            }
                        }
                        for idx in range {
                            let Some(chat) = self.chatlist.chats.get(visible_idx[idx]) else {
                                continue;
                            };
                            let state = self.row_state_for(chat);
                            let tags = self.chat_tags(chat.id);
                            let row_title = self.display_chat_title(chat);
                            let resp = chat_row(
                                ui,
                                chat,
                                &row_title,
                                chat.id == self.chatlist.selected_chat,
                                t,
                                state,
                                None,
                                photos.get(&chat.id).copied(),
                                self.is_own_chat(chat),
                                &tags,
                                true,
                                chat.community
                                    .as_ref()
                                    .and_then(|name| community_avatars.get(name).copied()),
                            );
                            if resp.clicked() {
                                clicked = Some(chat.id);
                            }
                            resp.context_menu(|ui| {
                                ui.set_min_width(ROW_MENU_MIN_W);
                                // Pin leads the menu, where the
                                // reference client places it: the row
                                // state existed (the pin indicator,
                                // the pinned-first ordering) but this
                                // menu, the row's own action surface,
                                // could not change it.
                                let pin_label = if chat.pinned {
                                    crate::i18n::t("conversation.unpin")
                                } else {
                                    crate::i18n::t("conversation.pin")
                                };
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Pin),
                                    &pin_label,
                                    None,
                                )
                                .clicked()
                                {
                                    row_action
                                        .set(Some((chat.id, RowPick::SetPinned(!chat.pinned))));
                                    ui.close();
                                }
                                let label = if chat.archived {
                                    crate::i18n::t("conversation.unarchive")
                                } else {
                                    crate::i18n::t("conversation.archive")
                                };
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Archive),
                                    &label,
                                    None,
                                )
                                .clicked()
                                {
                                    row_action
                                        .set(Some((chat.id, RowPick::SetArchived(!chat.archived))));
                                    ui.close();
                                }
                                // Mute sits with the menu's state
                                // group, right after Archive: like
                                // pin, the muted state was visible on
                                // the row (the bell, the grey badge)
                                // but unreachable from its own menu.
                                // The toggle is the indefinite form;
                                // timed durations stay in the header
                                // menu, where they are chosen.
                                let mute_label = if chat.muted {
                                    crate::i18n::t("conversation.unmute_notifications")
                                } else {
                                    crate::i18n::t("conversation.mute_notifications")
                                };
                                let mute_icon = if chat.muted {
                                    crate::icons::Icon::Bell
                                } else {
                                    crate::icons::Icon::BellOff
                                };
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(mute_icon),
                                    &mute_label,
                                    None,
                                )
                                .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::SetMuted(!chat.muted))));
                                    ui.close();
                                }
                                let lock_label = if chat.locked {
                                    crate::i18n::t("conversation.unlock_chat")
                                } else {
                                    crate::i18n::t("conversation.lock_chat")
                                };
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Lock),
                                    &lock_label,
                                    None,
                                )
                                .clicked()
                                {
                                    row_action
                                        .set(Some((chat.id, RowPick::SetLocked(!chat.locked))));
                                    ui.close();
                                }
                                let fav_label = if chat.favorite {
                                    crate::i18n::t("conversation.remove_favorite")
                                } else {
                                    crate::i18n::t("conversation.add_favorite")
                                };
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Star),
                                    &fav_label,
                                    None,
                                )
                                .clicked()
                                {
                                    row_action
                                        .set(Some((chat.id, RowPick::SetFavorite(!chat.favorite))));
                                    ui.close();
                                }
                                if crate::widgets::menu_item_icon(
                                    ui,
                                    t,
                                    Some(crate::icons::Icon::Label),
                                    &crate::i18n::t("labels.menu"),
                                    None,
                                )
                                .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::LabelPicker)));
                                    ui.close();
                                }
                                if chat.unread == 0
                                    && crate::widgets::menu_item_icon(
                                        ui,
                                        t,
                                        Some(crate::icons::Icon::Chat),
                                        &crate::i18n::t("conversation.mark_unread"),
                                        None,
                                    )
                                    .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::MarkUnread)));
                                    ui.close();
                                }
                                if chat.unread > 0
                                    && crate::widgets::menu_item_icon(
                                        ui,
                                        t,
                                        Some(crate::icons::Icon::DoneAll),
                                        &crate::i18n::t("conversation.mark_read"),
                                        None,
                                    )
                                    .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::MarkRead)));
                                    ui.close();
                                }
                                if crate::widgets::menu_item_danger(
                                    ui,
                                    t,
                                    crate::icons::Icon::Delete,
                                    &crate::i18n::t("chat.clear_title"),
                                )
                                .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::ClearChat)));
                                    ui.close();
                                }
                                if crate::widgets::menu_item_danger(
                                    ui,
                                    t,
                                    crate::icons::Icon::Delete,
                                    &crate::i18n::t("chat.delete_title"),
                                )
                                .clicked()
                                {
                                    row_action.set(Some((chat.id, RowPick::DeleteChat)));
                                    ui.close();
                                }
                            });
                        }
                    },
                );
                if let Some(id) = clicked {
                    // Picking a chat leaves the community home: the
                    // conversation takes the content area back, and
                    // the chat was not entered through a community,
                    // so the header's way back to one goes away.
                    self.panels.open_community = None;
                    self.panels.community_home_from_overview = false;
                    self.panels.community_origin = None;
                    // In single-pane mode the click must present
                    // the conversation: this
                    // application keeps its own switch sequence
                    // instead of routing through select_chat_now
                    // because two of its effects differ from that
                    // path (the demo branch below clears the
                    // listed chat's unread badge, which
                    // select_chat_now's demo branch does not, and
                    // its unread-at-open capture predates the
                    // detached-slot fallback), so the pane flag is
                    // set here directly.
                    self.shell.conversation_open = true;
                    let previous = self.chatlist.selected_chat;
                    if id != previous {
                        // Per-chat composer state: park
                        // everything the composer holds for the
                        // chat being left (draft, staged files,
                        // quote and edit targets), restore the
                        // target chat's. The same helper runs on
                        // every switch path (see state.rs).
                        self.switch_composer_chat(previous, id);
                    }
                    // The unread count at open time, captured
                    // before the demo branch below clears the
                    // badge: the divider snapshot is taken from
                    // it once the conversation is loaded.
                    let unread_at_open =
                        self.chatlist.chats.iter().find(|c| c.id == id).map_or(0, |c| c.unread);
                    self.chatlist.selected_chat = id;
                    if self.session.live_mode {
                        self.sync_conversation();
                        // Read-by-action: merely opening a chat no
                        // longer marks anything read. Receipts and
                        // the badge wait for a real action inside
                        // the conversation (scroll to the newest
                        // messages, use the composer, send a reply);
                        // see live.rs `note_read_engagement`.
                    } else {
                        // Demo mode: ONE state machine, the
                        // rendered conversation is a working copy.
                        // Write it back into the chat being left,
                        // then load the newly selected chat.
                        if previous != id {
                            // The detached case is the announcement
                            // view: its working copy goes back to
                            // the detached slot, never to the list.
                            self.write_back_conversation(previous);
                        }
                        // Opening a chat clears its unread badge;
                        // receipt semantics live in the demo
                        // data itself.
                        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == id) {
                            chat.unread = 0;
                        }
                        self.conversation.conversation = self
                            .chatlist
                            .chats
                            .iter()
                            .find(|c| c.id == id)
                            .map(|c| c.messages.clone())
                            .unwrap_or_default();
                    }
                    self.conversation.unread_divider = crate::state::unread_divider_for(
                        unread_at_open,
                        &self.conversation.conversation,
                    );
                }
                if let Some((id, pick)) = row_action.get() {
                    match pick {
                        RowPick::SetArchived(target_archived) => {
                            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                                let (pinned, muted) = (c.pinned, c.muted);
                                self.apply_chat_action(id, target_archived, pinned, muted);
                            }
                        }
                        RowPick::SetLocked(target_locked) => {
                            self.request_lock_chat(id, target_locked);
                        }
                        RowPick::SetFavorite(target) => {
                            self.apply_favorite(id, target);
                        }
                        RowPick::SetPinned(target_pinned) => {
                            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                                let (archived, muted) = (c.archived, c.muted);
                                self.apply_chat_action(id, archived, target_pinned, muted);
                            }
                        }
                        RowPick::SetMuted(target_muted) => {
                            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                                let (archived, pinned) = (c.archived, c.pinned);
                                self.apply_chat_action(id, archived, pinned, target_muted);
                            }
                        }
                        RowPick::MarkUnread => {
                            self.mark_chat_unread(id);
                        }
                        RowPick::MarkRead => {
                            crate::live::readmarks::mark_chat_read(self, id);
                        }
                        RowPick::ClearChat => {
                            self.shell.clear_keep_starred = true;
                            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                                self.shell.ui_confirm = Some(crate::state::UiConfirm::ClearChat {
                                    chat_id: id,
                                    name: c.title.clone(),
                                });
                            }
                        }
                        RowPick::LabelPicker => {
                            self.panels.business.label_picker =
                                Some(crate::state::LabelPickerTarget::Chat(id));
                        }
                        RowPick::DeleteChat => {
                            if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                                self.shell.ui_confirm = Some(crate::state::UiConfirm::DeleteChat {
                                    chat_id: id,
                                    name: c.title.clone(),
                                });
                            }
                        }
                    }
                }
                if no_visible {
                    // A fresh account with zero chats and no
                    // filter or search active gets its own
                    // honest state: nothing was matched
                    // against anything, so "no match" would lie.
                    let roster_empty = self.chatlist.chats.is_empty() && !searching;
                    ui.label(
                        RichText::new(crate::i18n::t(if roster_empty {
                            "chats.none_yet"
                        } else {
                            "chats.no_match"
                        }))
                        .color(rgb(t.text_secondary)),
                    );
                }
                if searching {
                    self.draw_global_search_results(ui, t);
                }
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        // The encryption note at the foot of the list panel,
        // the native panel's own footer (NUI-9). Two-pane only:
        // in single-pane the bottom navigation bar owns the
        // panel's foot.
        if !self.shell.single_pane {
            crate::empty_states::paint_panel_e2ee_footer(
                root,
                panel.response.rect,
                t,
                &crate::i18n::t("e2ee.messages_prefix"),
            );
        }
    }
}

impl App {
    /// The locked folder's gate body: shown in place of the
    /// folder's rows until the code prompt passes. It names
    /// what the folder holds in count only and offers the one
    /// action that opens it.
    fn draw_locked_gate(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let has_code = self.session.lock_code.is_some();
        ui.vertical_centered(|ui| {
            ui.add_space(72.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
            crate::icons::draw(
                ui.painter(),
                crate::icons::Icon::Lock,
                rect.center(),
                40.0,
                rgb(t.text_secondary),
                rgb(t.bg_panel),
            );
            ui.add_space(16.0);
            ui.label(
                RichText::new(crate::i18n::t("nav.locked"))
                    .font(crate::theme::semibold(19.0))
                    .color(rgb(t.text_primary)),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(crate::i18n::t(if has_code {
                    "locked.gate_body"
                } else {
                    "locked.gate_create_body"
                }))
                .color(rgb(t.text_secondary)),
            );
            ui.add_space(16.0);
            if crate::widgets::button(
                ui,
                t,
                &crate::i18n::t(if has_code { "locked.enter_code" } else { "locked.create_code" }),
                crate::widgets::Btn::Primary,
            )
            .clicked()
            {
                self.open_code_prompt(if has_code {
                    crate::state::CodePrompt::OpenFolder
                } else {
                    crate::state::CodePrompt::CreateThenFolder
                });
            }
        });
    }
}

/// The snippet a global search result shows: the matched text
/// windowed around the first match (about 24 characters of
/// lead-in and 56 of follow-through), ellipsized at the cuts,
/// on one line. Without a match (a caller error), the head of
/// the text stands in.
pub(crate) fn search_snippet(body: &str, query: &str) -> String {
    let flat: String = body.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
    let needle = query.trim().to_lowercase();
    let lower = flat.to_lowercase();
    let Some(byte_pos) = lower.find(&needle) else {
        return crate::widgets::truncate_chars(&flat, 90);
    };
    let chars: Vec<char> = flat.chars().collect();
    let match_at = lower[..byte_pos].chars().count();
    let match_len = needle.chars().count();
    let start = match_at.saturating_sub(24);
    let end = (match_at + match_len + 56).min(chars.len());
    // The window edges are char counts; turn them into byte
    // offsets and snap them outward to grapheme boundaries, so
    // the snippet never opens on a combining mark or the tail
    // of an emoji sequence, and never closes mid-cluster.
    let byte_at =
        |char_idx: usize| flat.char_indices().nth(char_idx).map(|(b, _)| b).unwrap_or(flat.len());
    let mut start_byte = crate::widgets::ceil_grapheme_boundary(&flat, byte_at(start));
    // The same guard at the opening edge: when the match's
    // own cluster starts before the window (the lead-in cut
    // lands inside one long ZWJ chain that also holds the
    // match), snapping the start forward lands past the
    // match and the snippet would show only the ellipsis.
    // Pull the start back to the match cluster's first byte.
    let match_start_byte = byte_at(match_at);
    let cluster_start = crate::widgets::floor_grapheme_boundary(&flat, match_start_byte);
    if start_byte > cluster_start {
        start_byte = cluster_start;
    }
    let mut end_byte = crate::widgets::floor_grapheme_boundary(&flat, byte_at(end));
    // The window must never floor the match itself away: when
    // the match's own cluster runs past the window's end (one
    // long ZWJ chain, say), the floored end can land before
    // the match and the snippet would show only the ellipsis.
    // Extend the end to the match cluster's end in that case.
    let match_end_byte = byte_at(match_at + match_len);
    if end_byte < match_end_byte {
        end_byte = crate::widgets::ceil_grapheme_boundary(&flat, match_end_byte - 1);
    }
    let mut out = String::new();
    if start > 0 {
        out.push('\u{2026}');
    }
    if end_byte > start_byte {
        out.push_str(&flat[start_byte..end_byte]);
    }
    if end < chars.len() {
        out.push('\u{2026}');
    }
    out
}

/// A global search hit's date line, in the chat list's date
/// language (the Starred panel's compact form): today's hits
/// show their clock, yesterday's its word, older ones a short
/// calendar date.
fn hit_date(timestamp: i64) -> String {
    // The relative days are decided on the day grid itself,
    // never by matching fmt_day's words: those follow the
    // active locale, so an English-literal match silently
    // dropped today's clock (and yesterday's word) for every
    // other language.
    let day = crate::live::local_day(timestamp);
    let today = crate::live::local_day(crate::state::now_unix() as i64);
    match day - today {
        0 => crate::live::fmt_time(timestamp),
        -1 => crate::i18n::t("time.yesterday"),
        _ => {
            let label = crate::live::fmt_day(timestamp);
            let mut parts = label.split_whitespace();
            match (parts.next(), parts.next(), parts.next()) {
                (Some(d), Some(m), Some(y)) => {
                    let month: String = m.chars().take(3).collect();
                    format!("{d} {month} {y}")
                }
                _ => label,
            }
        }
    }
}

impl App {
    /// Recomputes the global message search when the chat
    /// list's query or any input it reads changed since the
    /// last computation (section 25). Live mode asks the archive store (the one
    /// honest query path over every chat); demo mode scans the
    /// in-memory chats with the same visible-text matcher, the
    /// open chat read from its working copy.
    /// The stamp of everything `refresh_global_search`
    /// reads besides the query: per chat, the
    /// lock flag and title the hit rows consult; in live
    /// mode the archive's content revision; in demo mode
    /// each chat's message fold (the in-chat find's fold:
    /// id, visible text, deleted per message). Keying the
    /// cache on the query alone served stale hits under an
    /// unchanged query: arrivals never appeared, edits and
    /// revokes kept their old snippets, and locking a chat
    /// left its hits painted outside the lock gate.
    fn global_search_stamp(&self) -> u64 {
        let mut fold: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for b in bytes {
                fold ^= u64::from(*b);
                fold = fold.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for chat in &self.chatlist.chats {
            mix(&chat.id.to_le_bytes());
            mix(&[u8::from(chat.locked)]);
            mix(chat.title.as_bytes());
            mix(&[0xff]);
        }
        if self.session.live_mode {
            if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
                mix(&store.revision().to_le_bytes());
            }
        } else {
            for chat in &self.chatlist.chats {
                let messages: &[core::model::Message] = if chat.id == self.chatlist.selected_chat {
                    &self.conversation.conversation
                } else {
                    &chat.messages
                };
                mix(&crate::conversation::chat_search_fold(messages).to_le_bytes());
            }
        }
        fold
    }
}

impl App {
    pub(crate) fn refresh_global_search(&mut self) {
        let query = self.chatlist.search.trim().to_owned();
        let stamp = self.global_search_stamp();
        if self.panels.global_search.query == query && self.panels.global_search.stamp == stamp {
            return;
        }
        self.panels.global_search.query = query.clone();
        self.panels.global_search.stamp = stamp;
        self.panels.global_search.hits.clear();
        self.panels.global_search.capped = false;
        if query.is_empty() {
            return;
        }
        const CAP: usize = 100;
        if self.session.live_mode {
            let Some(session) = &self.session.live else { return };
            let Some(store) = &session.store else { return };
            // The store page is newest first across every
            // chat, but hits are dropped below for locked
            // chats and chats missing from the roster, so a
            // single page of CAP + 1 can be all drops while
            // older matches exist. Fetch widening pages until
            // CAP hits survive the filter or the store runs
            // out; each wider page repeats the previous one
            // as a prefix, so only the new tail is filtered.
            // The widest fetch is bounded, so a query that
            // matches only dropped chats cannot walk the
            // whole archive on every refresh.
            const MAX_FETCH: usize = 100_001;
            let mut hits: Vec<crate::state::GlobalHit> = Vec::new();
            let mut seen = 0usize;
            let mut want = CAP + 1;
            loop {
                let Ok(found) = store.search_messages(&query, want) else { return };
                let total = found.len();
                for hit in found.into_iter().skip(seen) {
                    let chat_id = crate::live::jid_id(&hit.chat_jid);
                    let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == chat_id) else {
                        continue;
                    };
                    // Locked chats are invisible to global search:
                    // their content sits behind the lock code, and
                    // a hit here would quote it outside the gate.
                    if chat.locked {
                        continue;
                    }
                    let chat_title = self.display_chat_title(chat);
                    hits.push(crate::state::GlobalHit {
                        chat_id,
                        msg_id: crate::live::message_id(&hit.chat_jid, &hit.message_id),
                        chat_title,
                        sender: if hit.from_me { None } else { Some(hit.sender.clone()) },
                        snippet: search_snippet(&hit.body, &query),
                        when: hit_date(hit.timestamp),
                    });
                    if hits.len() > CAP {
                        break;
                    }
                }
                seen = total;
                if hits.len() > CAP || total < want || want >= MAX_FETCH {
                    self.panels.global_search.capped = hits.len() > CAP;
                    hits.truncate(CAP);
                    self.panels.global_search.hits = hits;
                    break;
                }
                want = (want * 10).min(MAX_FETCH);
            }
            return;
        }
        let mut hits: Vec<crate::state::GlobalHit> = Vec::new();
        for chat in &self.chatlist.chats {
            // Locked chats are skipped here too (demo path):
            // the same gate as the live search above.
            if chat.locked {
                continue;
            }
            let messages: &[core::model::Message] = if chat.id == self.chatlist.selected_chat {
                &self.conversation.conversation
            } else {
                &chat.messages
            };
            for msg in messages.iter().rev() {
                if core::filter::message_text_matches(msg, &query) {
                    hits.push(crate::state::GlobalHit {
                        chat_id: chat.id,
                        msg_id: msg.id,
                        chat_title: self.display_chat_title(chat),
                        sender: msg.sender.clone(),
                        snippet: search_snippet(core::filter::visible_text(msg), &query),
                        when: crate::starred::compact_date(msg),
                    });
                    if hits.len() > CAP {
                        break;
                    }
                }
            }
            if hits.len() > CAP {
                break;
            }
        }
        self.panels.global_search.capped = hits.len() > CAP;
        hits.truncate(CAP);
        self.panels.global_search.hits = hits;
    }
}

impl App {
    /// Profile photos for the chats the current global search
    /// hits belong to, resolved through the shared avatar
    /// funnel ([`App::chat_avatar_photo_for`]): the same
    /// resolution the chat list rows and the conversation
    /// header use, so a result row wears its chat's picture
    /// instead of always falling back to the painted form.
    /// Keyed by chat id, one resolution per distinct hit chat.
    /// Only the identity the funnel reads (id, kind, title) is
    /// collected per chat, never the chat with its history.
    pub(crate) fn search_photos(
        &mut self,
        ctx: &egui::Context,
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let mut inputs: Vec<(u64, core::model::ChatKind, String)> = Vec::new();
        for hit in &self.panels.global_search.hits {
            if inputs.iter().any(|(id, _, _)| *id == hit.chat_id) {
                continue;
            }
            if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == hit.chat_id) {
                inputs.push((chat.id, chat.kind, chat.title.clone()));
            }
        }
        let mut out = std::collections::HashMap::new();
        for (id, kind, title) in &inputs {
            if let Some(tex) = self.chat_avatar_photo_for(ctx, *id, *kind, title) {
                out.insert(*id, tex);
            }
        }
        out
    }
}

impl App {
    /// The Messages section under the chat rows while the list
    /// search carries a query (section 25): one row per match
    /// on the shared chat-row geometry (the Starred panel's
    /// anatomy), opening the hit's chat at the hit's message
    /// through the one stream locate path.
    pub(crate) fn draw_global_search_results(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.add_space(SP_2_5);
        ui.label(
            RichText::new(crate::i18n::t("search.messages"))
                .font(crate::theme::semibold(12.0))
                .color(rgb(t.text_secondary)),
        );
        ui.add_space(SP_1);
        if self.panels.global_search.hits.is_empty() {
            ui.label(
                RichText::new(crate::i18n::t("search.no_messages")).color(rgb(t.text_secondary)),
            );
            return;
        }
        let photos = self.search_photos(ui.ctx());
        let hits = std::mem::take(&mut self.panels.global_search.hits);
        let mut open: Option<(u64, u64)> = None;
        crate::widgets::show_scroll_area_at_panel_edge(
            ui,
            "global_search_results",
            egui::ScrollArea::vertical().auto_shrink([false, false]),
            |ui| {
                for hit in &hits {
                    // A search hit is a shared list row like
                    // every other panel row: same slots, same
                    // opaque step wash.
                    let row = crate::widgets::list_row_std(
                        ui,
                        t,
                        ("search_hit", hit.msg_id),
                        false,
                        Sense::click(),
                    );
                    let rect = row.rect;
                    let painter = ui.painter();
                    if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == hit.chat_id) {
                        crate::widgets::paint_chat_avatar_photo(
                            painter,
                            row.avatar_center(),
                            AVATAR_R,
                            chat,
                            photos.get(&chat.id).copied(),
                        );
                    }
                    let text_left = row.text_left();
                    let date_font = FontId::proportional(12.0);
                    let date_w = ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(hit.when.clone(), date_font.clone(), rgb(t.text_faint))
                            .size()
                            .x
                    });
                    painter.text(
                        Pos2::new(rect.right() - 6.0, rect.top() + TITLE_DY),
                        egui::Align2::RIGHT_CENTER,
                        &hit.when,
                        date_font,
                        rgb(t.text_faint),
                    );
                    let title_budget = (rect.right() - 14.0 - date_w - text_left).max(0.0);
                    crate::widgets::paint_row_title(
                        ui,
                        &row,
                        &hit.chat_title,
                        crate::theme::medium(17.0),
                        rgb(t.text_primary),
                        title_budget,
                    );
                    let line = match &hit.sender {
                        Some(sender) => format!("{sender}: {}", hit.snippet),
                        None => hit.snippet.clone(),
                    };
                    crate::widgets::paint_row_snippet(
                        ui,
                        &row,
                        &line,
                        FontId::proportional(14.0),
                        rgb(t.text_secondary),
                        rect.right() - 14.0,
                    );
                    if row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        open = Some((hit.chat_id, hit.msg_id));
                    }
                }
            },
        );
        self.panels.global_search.hits = hits;
        if let Some((chat_id, msg_id)) = open {
            // Opening a result follows the Starred panel's path:
            // switch chats when needed (the demo working copy
            // goes back first), then locate the message in the
            // stream with the scroll and the highlight wash.
            if chat_id != self.chatlist.selected_chat {
                if !self.session.live_mode {
                    let previous = self.chatlist.selected_chat;
                    self.write_back_conversation(previous);
                }
                self.panels.open_community = None;
                self.panels.community_home_from_overview = false;
                self.panels.community_origin = None;
                self.select_chat_now(chat_id);
            } else {
                // Already the open chat: selecting its result
                // still presents the conversation in
                // single-pane mode.
                self.shell.conversation_open = true;
            }
            self.conversation.scroll_to_message = Some(msg_id);
            self.conversation.highlight_message = Some(msg_id);
            self.conversation.highlight_started = None;
        }
    }
}

#[cfg(test)]
mod search_tests {
    use super::{chat_preview_display, preview_adds_beyond_label, search_snippet, App};
    use crate::state::Args;
    use core::model::{Chat, ChatKind, PreviewMedia};

    fn chat(preview: &str, sender: Option<&str>, media: Option<PreviewMedia>) -> Chat {
        let mut chat = core::model::demo_announcement_chat();
        chat.preview = preview.to_owned();
        chat.preview_sender = sender.map(ToOwned::to_owned);
        chat.preview_media = media;
        chat
    }

    /// The owner's live capture: an uncaptioned photo preview
    /// read "Photo Photo" because the body already was the
    /// media word and the row painted the label beside it. The
    /// composed line carries the word exactly once, in every
    /// shape: bare, group-prefixed, captioned, and voiced.
    #[test]
    fn preview_line_names_media_once() {
        let dm_photo = chat("Photo", None, Some(PreviewMedia::Photo));
        assert_eq!(chat_preview_display(&dm_photo), "Photo");
        let group_photo = chat("Photo", Some("Ana"), Some(PreviewMedia::Photo));
        assert_eq!(chat_preview_display(&group_photo), "Ana: Photo");
        let captioned = chat("sunset at the lake", Some("Ana"), Some(PreviewMedia::Photo));
        assert_eq!(chat_preview_display(&captioned), "Photo Ana: sunset at the lake");
        let voice = chat("Voice message", None, Some(PreviewMedia::Voice(9)));
        assert_eq!(chat_preview_display(&voice), "Voice message · 0:09");
        let text = chat("see you at 7", Some("Ana"), None);
        assert_eq!(chat_preview_display(&text), "Ana: see you at 7");
        assert!(!preview_adds_beyond_label("Photo", "Photo"));
        assert!(!preview_adds_beyond_label("Voice message", "Voice message · 0:09"));
        assert!(preview_adds_beyond_label("a caption", "Photo"));
    }

    #[test]
    fn snippet_windows_around_the_match() {
        let body = "the quick brown fox jumps over the lazy dog near the river bank at dawn";
        let out = search_snippet(body, "lazy");
        assert!(out.contains("lazy dog"), "{out}");
        assert!(out.starts_with('\u{2026}'), "long lead-in is ellipsized: {out}");
        // A short body passes through whole.
        assert_eq!(search_snippet("lazy day", "lazy"), "lazy day");
        // Newlines flatten: a snippet is one line.
        assert_eq!(search_snippet("one\nlazy\ntwo", "lazy"), "one lazy two");
        // No match: the head stands in.
        assert_eq!(search_snippet("nothing here", "zzz"), "nothing here");
    }

    fn app() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::for_test(), &ctx);
        app.chatlist.chats = core::model::demo_chats();
        for chat in &mut app.chatlist.chats {
            chat.messages = core::model::demo_messages_for(chat.id);
        }
        (app, ctx)
    }

    /// A search hit row resolves the same portrait the chat
    /// list paints for its chat: the identical texture, through
    /// the shared funnel, not a second resolution that could
    /// drift from the list's.
    #[test]
    fn search_rows_resolve_the_chat_list_photo() {
        let (mut app, ctx) = app();
        app.chatlist.search = "handover".to_owned();
        app.refresh_global_search();
        let sarah = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Sarah Miller")
            .expect("the demo set has Sarah Miller")
            .id;
        assert!(
            app.panels.global_search.hits.iter().any(|h| h.chat_id == sarah),
            "the demo query lands a hit in Sarah Miller's chat"
        );
        let list_photo = app.demo_photos(&ctx).get(&sarah).copied();
        assert!(list_photo.is_some(), "the chat list paints Sarah's portrait");
        let search_photos = app.search_photos(&ctx);
        assert_eq!(
            search_photos.get(&sarah).copied(),
            list_photo,
            "a search row resolves the identical texture the chat list paints"
        );
    }

    /// A chat the list shows without a photo (a demo group)
    /// resolves to nothing for its search rows too: the
    /// resolver never invents a picture the list lacks.
    #[test]
    fn search_photos_invent_nothing_the_list_lacks() {
        let (mut app, ctx) = app();
        let group = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.kind == ChatKind::Group)
            .expect("the demo set has a group")
            .clone();
        app.panels.global_search.hits.push(crate::state::GlobalHit {
            chat_id: group.id,
            msg_id: 1,
            chat_title: group.title.clone(),
            sender: None,
            snippet: "x".to_owned(),
            when: "Today".to_owned(),
        });
        assert!(
            !app.demo_photos(&ctx).contains_key(&group.id),
            "the chat list shows this group without a photo"
        );
        let photos = app.search_photos(&ctx);
        assert!(
            !photos.contains_key(&group.id),
            "a chat the list shows without a photo resolves to nothing"
        );
    }

    #[test]
    fn snippet_window_keeps_a_match_spanning_the_window_end() {
        // The match is one long ZWJ chain that runs far past
        // the window's trailing context: flooring the window
        // end used to land before the match, so the snippet
        // showed only the ellipsis and hid the very text the
        // user searched for.
        let body = format!("👨{} tail", "\u{200d}👩".repeat(40));
        let out = search_snippet(&body, "👨");
        assert!(out.contains("👨\u{200d}👩"), "the matched grapheme survives: {out}");
        assert_ne!(out, "…");
    }

    #[test]
    fn snippet_window_never_ceils_the_match_away() {
        // The match is the last member of one long ZWJ chain
        // and the lead-in cut lands inside the same chain:
        // snapping the window start forward used to land at
        // the chain's end, past the match, so the snippet
        // showed only the ellipsis.
        let body = format!("{}👩", "👨\u{200d}".repeat(30));
        let out = search_snippet(&body, "👩");
        assert!(out.contains('👩'), "the matched grapheme survives: {out}");
        assert_ne!(out, "…");
    }

    #[test]
    fn snippet_head_never_splits_a_cluster() {
        // The no-match head cut used to be a raw char take: a
        // ZWJ sequence straddling it left the snippet ending on
        // a dangling joiner.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let body = format!("{}{family}{}", "a".repeat(86), "z".repeat(50));
        let out = search_snippet(&body, "qqq");
        assert_eq!(out, "a".repeat(86));
    }

    #[test]
    fn snippet_window_never_opens_mid_cluster() {
        // The lead-in cut lands inside the family emoji: the
        // window must open on the next whole char, never on a
        // combining mark or the tail of the sequence.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let body = format!("{}{family}{}needle{}", "x".repeat(10), "y".repeat(20), "z".repeat(80));
        let out = search_snippet(&body, "needle");
        assert!(out.starts_with("\u{2026}y"), "window opens on a whole char: {out:?}");
        assert!(!out.contains('\u{200d}'), "no joiner survives the cut: {out:?}");
    }
}

#[cfg(test)]
mod counts_tests {
    use super::roster_counts;
    use core::model::{Chat, ChatKind};

    fn chat(kind: ChatKind) -> Chat {
        let mut chat = core::model::demo_announcement_chat();
        chat.kind = kind;
        chat.unread = 0;
        chat.archived = false;
        chat.locked = false;
        chat.favorite = false;
        chat
    }

    #[test]
    fn roster_counts_fold_every_count_in_one_pass() {
        // The counted chip filters exclude archived and locked
        // chats; the archived and locked counts cover every
        // chat in their state, including one that is both.
        let mut dm_unread = chat(ChatKind::Dm);
        dm_unread.unread = 2;
        let mut dm_archived = chat(ChatKind::Dm);
        dm_archived.archived = true;
        dm_archived.unread = 3;
        let mut dm_locked = chat(ChatKind::Dm);
        dm_locked.locked = true;
        dm_locked.unread = 1;
        dm_locked.favorite = true;
        let mut group_favorite = chat(ChatKind::Group);
        group_favorite.favorite = true;
        let mut group_both = chat(ChatKind::Group);
        group_both.archived = true;
        group_both.locked = true;
        let chats = vec![dm_unread, dm_archived, dm_locked, group_favorite, group_both];
        let counts = roster_counts(&chats);
        assert_eq!(counts.unread, 1, "only the plain DM counts as unread");
        assert_eq!(counts.groups, 1, "only the plain group counts as a group");
        assert_eq!(counts.favorites, 1, "the locked favorite does not count");
        assert_eq!(counts.archived, 2);
        assert_eq!(counts.locked, 2);
        let empty = roster_counts(&[]);
        assert_eq!(
            empty.unread + empty.groups + empty.favorites + empty.archived + empty.locked,
            0
        );
    }
}

#[cfg(test)]
mod self_chat_tests {
    use super::{is_self_chat, self_chat_title};
    use core::model::{Chat, ChatKind};

    fn chat(kind: ChatKind, title: &str) -> Chat {
        let mut chat = core::model::demo_announcement_chat();
        chat.kind = kind;
        chat.title = title.to_owned();
        chat
    }

    #[test]
    fn self_chat_matches_by_jid_when_the_session_knows_it() {
        let mine = chat(ChatKind::Dm, "+10000000000");
        assert!(is_self_chat(
            &mine,
            &["10000000000@s.whatsapp.net"],
            Some("10000000000@s.whatsapp.net"),
            "",
        ));
        // A different direct chat is not the self chat, even
        // when its title happens to be the own name: with a
        // JID known, the JID alone decides.
        let other = chat(ChatKind::Dm, "Rifan");
        assert!(!is_self_chat(
            &other,
            &["10000000000@s.whatsapp.net"],
            Some("10000000007@s.whatsapp.net"),
            "Rifan",
        ));
    }

    #[test]
    fn self_chat_jid_match_wins_over_a_same_name_contact() {
        // The false positive the name fallback could not rule
        // out: two direct chats, one addressed to the account
        // itself under a title that is not the own name, and
        // one addressed to a contact saved under the exact own
        // name. With the own JID known, only the first is the
        // self chat.
        let own = &["10000000000@s.whatsapp.net"];
        let mine = chat(ChatKind::Dm, "+10000000000");
        assert!(is_self_chat(&mine, own, Some("10000000000@s.whatsapp.net"), "Rifan"));
        let namesake = chat(ChatKind::Dm, "Rifan");
        assert!(!is_self_chat(&namesake, own, Some("10000000007@s.whatsapp.net"), "Rifan"));
    }

    #[test]
    fn self_chat_matches_under_the_own_lid() {
        // A self chat addressed under the account's LID
        // instead of its phone-number JID is still the self
        // chat when the backend reported the LID.
        let own = &["10000000000@s.whatsapp.net", "10000000000@lid"];
        let mine = chat(ChatKind::Dm, "+10000000000");
        assert!(is_self_chat(&mine, own, Some("10000000000@lid"), "Rifan"));
        // Another person's LID-addressed chat is not.
        let other = chat(ChatKind::Dm, "Rifan");
        assert!(!is_self_chat(&other, own, Some("10000000007@lid"), "Rifan"));
    }

    #[test]
    fn self_chat_matches_a_device_suffixed_jid() {
        // The own profile reports the LID without a device
        // part, while the roster can key the self chat with
        // one: the account address is the same, so it matches.
        let lid_own = &["10000000000@lid"];
        let mine = chat(ChatKind::Dm, "+10000000000");
        assert!(is_self_chat(&mine, lid_own, Some("10000000000:2@lid"), "Rifan"));
        // The device-suffixed phone-number form matches too.
        let pn_own = &["10000000000@s.whatsapp.net"];
        assert!(is_self_chat(&mine, pn_own, Some("10000000000:2@s.whatsapp.net"), "Rifan"));
        // A device part on the reported own address is
        // tolerated the same way.
        let device_own = &["10000000000:2@lid"];
        assert!(is_self_chat(&mine, device_own, Some("10000000000@lid"), "Rifan"));
        // A different account stays different once the device
        // part is stripped: its user part never equals the own
        // one, suffixed or not.
        let other = chat(ChatKind::Dm, "Rifan");
        assert!(!is_self_chat(&other, lid_own, Some("10000000007:2@lid"), "Rifan"));
        assert!(!is_self_chat(&other, pn_own, Some("10000000007:2@s.whatsapp.net"), "Rifan"));
    }

    #[test]
    fn self_chat_matches_by_own_name_without_a_known_jid() {
        let mine = chat(ChatKind::Dm, "Rifan");
        assert!(is_self_chat(&mine, &[], Some("10000000000@s.whatsapp.net"), "Rifan"));
        // No own name known: the rule never fires.
        assert!(!is_self_chat(&mine, &[], None, ""));
        assert!(!is_self_chat(&mine, &[], None, "  "));
        // Another contact's chat never matches.
        let other = chat(ChatKind::Dm, "Sarah Miller");
        assert!(!is_self_chat(&other, &[], None, "Rifan"));
        // Groups and channels are never the self chat, even
        // under the own name or the own JID.
        let group = chat(ChatKind::Group, "Rifan");
        assert!(!is_self_chat(&group, &[], None, "Rifan"));
        assert!(!is_self_chat(
            &group,
            &["10000000000@s.whatsapp.net"],
            Some("10000000000@s.whatsapp.net"),
            "Rifan",
        ));
    }

    #[test]
    fn self_chat_title_prefers_the_own_name_and_falls_back_to_the_title() {
        assert_eq!(self_chat_title("+6281234567890", "Rifan", "(You)"), "Rifan (You)");
        // No own name: the current title (the own number)
        // carries the suffix instead of a raw identifier
        // standing alone.
        assert_eq!(self_chat_title("+6281234567890", "", "(You)"), "+6281234567890 (You)");
        assert_eq!(self_chat_title("+6281234567890", "  ", "(Anda)"), "+6281234567890 (Anda)");
    }
}

#[cfg(test)]
mod fingerprint_tests {
    use crate::state::{App, Args};

    /// The demo roster fingerprint must move on
    /// every field `ChatFilter::matches` reads. The lock state
    /// was the one omission: a demo chat whose lock flipped
    /// with nothing else changing left the filter memo serving
    /// the old ordering, even though the Locked preset and the
    /// guard that hides locked chats elsewhere both read it.
    #[test]
    fn roster_fingerprint_moves_when_a_chat_locks() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        // Args parses as live by default and its fields are
        // private outside state.rs, so the demo roster is
        // seeded directly: the fingerprint reads the roster
        // and the filter state, nothing else.
        let mut app = App::new(Args::parse(), &ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.chatlist.chats = core::model::demo_chats();
        assert!(!app.chatlist.chats.is_empty(), "the demo roster is seeded");
        let before = app.roster_fingerprint();
        app.chatlist.chats[0].locked = !app.chatlist.chats[0].locked;
        assert_ne!(
            app.roster_fingerprint(),
            before,
            "flipping one chat's lock state moves the fingerprint"
        );
    }

    /// Global search results follow in-place
    /// changes under an unchanged query: a message deleted
    /// after the compute leaves the hit list on the next
    /// refresh.
    #[test]
    fn global_search_refresh_follows_in_place_changes() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.chatlist.chats = core::model::demo_chats();
        app.chatlist.selected_chat = u64::MAX;
        let chat_idx = 0;
        let msg_id = 999_001u64;
        app.chatlist.chats[chat_idx].messages.push(core::model::Message::theirs(
            msg_id,
            "Ana",
            "zebra crossing at dawn",
            "10:00",
        ));
        app.chatlist.search = "zebra".to_owned();
        app.refresh_global_search();
        assert!(
            app.panels.global_search.hits.iter().any(|h| h.msg_id == msg_id),
            "control: the new message is found"
        );
        let chat = &mut app.chatlist.chats[chat_idx];
        for m in chat.messages.iter_mut() {
            if m.id == msg_id {
                m.deleted = true;
            }
        }
        app.refresh_global_search();
        assert!(
            app.panels.global_search.hits.iter().all(|h| h.msg_id != msg_id),
            "a message deleted under an unchanged query leaves the hit list"
        );
    }
}

#[cfg(test)]
mod hit_date_tests {
    use super::hit_date;

    #[test]
    fn hit_dates_show_clock_today_and_yesterday_word() {
        // hit_date decides by the day distance: a hit from
        // today shows its clock, one from yesterday the word.
        let now = crate::state::now_unix() as i64;
        let today = hit_date(now);
        let yesterday = hit_date(now - 86_400);
        assert_eq!(today, crate::live::fmt_time(now), "today's hit shows its clock");
        assert_eq!(yesterday, "Yesterday");
    }
}
