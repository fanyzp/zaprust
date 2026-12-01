//! Settings: the native client's left panel (this file's
//! shell) plus one module per destination page. The panel
//! replaces the chat list while Settings is open: the
//! account name as its title, a search field under it, the
//! own avatar large and centred with its thought bubble,
//! and the native menu rows (Profile, Account, Privacy,
//! Chats, Notifications, Keyboard shortcuts, Help and
//! feedback) over a red Log out row at the bottom. Picking
//! a row shows that destination's existing page in the
//! content area on the right; until a row is picked the
//! content area keeps the empty conversation placeholder,
//! the native landing state. In single-pane mode the panel
//! takes the whole width and a picked page replaces it,
//! with the header chevron stepping back to the panel.
//!
//! The panel search filters the panel rows, and below the
//! filtered rows it offers the registry index below: the
//! registry is defined next to the form definitions it
//! points at, activating a result switches to the result's
//! category and briefly highlights the row. The search
//! never renders a second copy of a control.
//!
//! Everything here is built into the app; there is no plugin
//! system. The page modules are appearance, chats,
//! notifications, privacy, storage and about.

mod about;
mod appearance;
mod blocked;
mod business;
mod chats;
mod notifications;
mod privacy;
mod shortcuts;
mod storage;

use crate::state::{App, Notice};
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_2_5, SP_3, SP_3_5, SP_4, SP_SECTION};
use crate::widgets::radio_row;
use core::theme::ThemeId;
use eframe::egui::{self, CornerRadius, FontId, Margin, Pos2, RichText, Sense, Vec2};

/// A settings row a search activation just jumped to: the
/// shell has switched to its category, and the row highlights
/// (accent left border plus a faint wash) for about 1.2 s of
/// motion time, scrolling itself into view once.
pub(crate) struct SettingHighlight {
    pub(crate) id: &'static str,
    pub(crate) started: f64,
    pub(crate) scroll: bool,
}

/// One searchable settings row: its category, the row's
/// title, and extra search keywords. The registry is the
/// single source of truth for search; entries exist only
/// for rows the pages actually render.
pub(crate) struct SettingEntry {
    pub(crate) id: &'static str,
    pub(crate) tab: &'static str,
    pub(crate) title_en: &'static str,
    pub(crate) keywords: &'static str,
}

const SETTINGS_REGISTRY: &[SettingEntry] = &[
    SettingEntry {
        id: "appearance.theme",
        tab: "Appearance",
        title_en: "Theme",
        keywords: "dark light auto mode nord monokai gray whatsapp preset palette",
    },
    SettingEntry {
        id: "appearance.font_size",
        tab: "Appearance",
        title_en: "Font size",
        keywords: "zoom interface size scale text",
    },
    SettingEntry {
        id: "appearance.motion",
        tab: "Appearance",
        title_en: "Motion",
        keywords: "animations reduced off",
    },
    SettingEntry {
        id: "appearance.doodle",
        tab: "Appearance",
        title_en: "Chat doodle background",
        keywords: "wallpaper pattern background chat doodle",
    },
    SettingEntry {
        id: "chats.theme",
        tab: "Chats",
        title_en: "Theme",
        keywords: "dark light system default appearance",
    },
    SettingEntry {
        id: "chats.chat_background",
        tab: "Chats",
        title_en: "Default chat background",
        keywords: "wallpaper doodle pattern background",
    },
    SettingEntry {
        id: "chats.spell_check",
        tab: "Chats",
        title_en: "Spell check",
        keywords: "spelling dictionary underline misspelled ejaan kamus garis bawah salah eja",
    },
    SettingEntry {
        id: "chats.replace_emoticons",
        tab: "Chats",
        title_en: "Replace text with emoji",
        keywords: "emoticon smiley convert typing",
    },
    SettingEntry {
        id: "chats.enter_sends",
        tab: "Chats",
        title_en: "Enter sends",
        keywords: "ctrl enter keyboard",
    },
    SettingEntry {
        id: "chats.animated_autoplay",
        tab: "Chats",
        title_en: "Autoplay animated images",
        keywords: "gif animation move automatically emoji",
    },
    SettingEntry {
        id: "notifications.messages",
        tab: "Notifications",
        title_en: "Message notifications",
        keywords: "desktop alerts",
    },
    SettingEntry {
        id: "notifications.groups",
        tab: "Notifications",
        title_en: "Group notifications",
        keywords: "mentions replies",
    },
    SettingEntry {
        id: "notifications.sound",
        tab: "Notifications",
        title_en: "Sound",
        keywords: "play sound incoming",
    },
    SettingEntry {
        id: "notifications.preview",
        tab: "Notifications",
        title_en: "Show preview",
        keywords: "message text inside notification",
    },
    SettingEntry {
        id: "privacy.read_receipts",
        tab: "Privacy & Security",
        title_en: "Read receipts",
        keywords: "blue ticks",
    },
    SettingEntry {
        id: "privacy.link_previews",
        tab: "Privacy & Security",
        title_en: "Link previews",
        keywords: "link preview url fetch open graph",
    },
    SettingEntry {
        id: "privacy.default_timer",
        tab: "Privacy & Security",
        title_en: "Default message timer",
        keywords: "disappearing ephemeral timer",
    },
    SettingEntry {
        id: "privacy.call_adds",
        tab: "Privacy & Security",
        title_en: "Call adds",
        keywords: "call adds known contacts",
    },
    SettingEntry {
        id: "privacy.messages_row",
        tab: "Privacy & Security",
        title_en: "Messages",
        keywords: "who can message me anti brigading",
    },
    SettingEntry {
        id: "privacy.defense_mode",
        tab: "Privacy & Security",
        title_en: "Defense mode",
        keywords: "defense mode protection",
    },
    SettingEntry {
        id: "privacy.status_privacy",
        tab: "Privacy & Security",
        title_en: "Status privacy",
        keywords: "status audience except share with story",
    },
    // Linux-only: the tray lives on StatusNotifier over D-Bus,
    // which macOS and Windows hosts do not run, so the row (and
    // its search hit) exists only where the toggle can act.
    #[cfg(target_os = "linux")]
    SettingEntry {
        id: "notifications.tray",
        tab: "Notifications",
        title_en: "Keep in system tray",
        keywords: "tray minimize close hide",
    },
    SettingEntry {
        id: "privacy.blocked",
        tab: "Privacy & Security",
        title_en: "Blocked contacts",
        keywords: "block blocked unblock",
    },
    SettingEntry {
        id: "privacy.lock_code",
        tab: "Privacy & Security",
        title_en: "Lock code",
        keywords: "lock code pin password folder locked chats",
    },
    SettingEntry {
        id: "privacy.app_lock",
        tab: "Privacy & Security",
        title_en: "App lock",
        keywords: "lock screen start",
    },
    SettingEntry {
        id: "shortcut_mark_unread",
        tab: "Shortcuts",
        title_en: "Mark as unread",
        keywords: "keyboard shortcut ctrl alt shift u unread",
    },
    SettingEntry {
        id: "shortcut_archive",
        tab: "Shortcuts",
        title_en: "Archive chat",
        keywords: "keyboard shortcut ctrl alt shift e archive",
    },
    SettingEntry {
        id: "shortcut_search",
        tab: "Shortcuts",
        title_en: "Search",
        keywords: "keyboard shortcut ctrl alt slash search",
    },
    SettingEntry {
        id: "shortcut_new_chat",
        tab: "Shortcuts",
        title_en: "New chat",
        keywords: "keyboard shortcut ctrl alt n",
    },
    SettingEntry {
        id: "shortcut_prev_chat",
        tab: "Shortcuts",
        title_en: "Previous chat",
        keywords: "keyboard shortcut ctrl alt shift bracket",
    },
    SettingEntry {
        id: "shortcut_close_chat",
        tab: "Shortcuts",
        title_en: "Close chat",
        keywords: "keyboard shortcut escape close",
    },
    SettingEntry {
        id: "shortcut_profile_about",
        tab: "Shortcuts",
        title_en: "Profile and About",
        keywords: "keyboard shortcut ctrl alt p profile about",
    },
    SettingEntry {
        id: "shortcut_voice_speed_down",
        tab: "Shortcuts",
        title_en: "Decrease voice speed",
        keywords: "keyboard shortcut shift comma voice speed",
    },
    SettingEntry {
        id: "shortcut_emoji_panel",
        tab: "Shortcuts",
        title_en: "Emoji panel",
        keywords: "keyboard shortcut ctrl alt e emoji",
    },
    SettingEntry {
        id: "shortcut_sticker_panel",
        tab: "Shortcuts",
        title_en: "Sticker panel",
        keywords: "keyboard shortcut ctrl alt s sticker",
    },
    SettingEntry {
        id: "shortcut_mute",
        tab: "Shortcuts",
        title_en: "Mute",
        keywords: "keyboard shortcut ctrl alt shift m mute",
    },
    SettingEntry {
        id: "shortcut_pin",
        tab: "Shortcuts",
        title_en: "Pin chat",
        keywords: "keyboard shortcut ctrl alt shift p pin",
    },
    SettingEntry {
        id: "shortcut_search_chat",
        tab: "Shortcuts",
        title_en: "Search chat",
        keywords: "keyboard shortcut ctrl shift f search chat",
    },
    SettingEntry {
        id: "shortcut_next_chat",
        tab: "Shortcuts",
        title_en: "Next chat",
        keywords: "keyboard shortcut ctrl alt shift bracket",
    },
    SettingEntry {
        id: "shortcut_new_group",
        tab: "Shortcuts",
        title_en: "New group",
        keywords: "keyboard shortcut ctrl alt shift n group",
    },
    SettingEntry {
        id: "shortcut_voice_speed_up",
        tab: "Shortcuts",
        title_en: "Increase voice speed",
        keywords: "keyboard shortcut shift period voice speed",
    },
    SettingEntry {
        id: "shortcut_open_settings",
        tab: "Shortcuts",
        title_en: "Settings",
        keywords: "keyboard shortcut ctrl alt comma settings",
    },
    SettingEntry {
        id: "shortcut_extended_search",
        tab: "Shortcuts",
        title_en: "Extended search",
        keywords: "keyboard shortcut alt k extended search",
    },
    SettingEntry {
        id: "shortcut_lock_app",
        tab: "Shortcuts",
        title_en: "Lock app",
        keywords: "keyboard shortcut ctrl alt l lock",
    },
    SettingEntry {
        id: "shortcut_block",
        tab: "Shortcuts",
        title_en: "Block chat",
        keywords: "keyboard shortcut ctrl shift b block",
    },
    SettingEntry {
        id: "shortcut_send_ptt",
        tab: "Shortcuts",
        title_en: "Send PTT",
        keywords: "keyboard shortcut ctrl enter ptt voice",
    },
    SettingEntry {
        id: "shortcut_chat_info",
        tab: "Shortcuts",
        title_en: "Open chat info",
        keywords: "keyboard shortcut alt i info",
    },
    SettingEntry {
        id: "shortcut_attach_options",
        tab: "Shortcuts",
        title_en: "Open attachment options",
        keywords: "keyboard shortcut alt a attachment",
    },
    SettingEntry {
        id: "shortcut_edit_last",
        tab: "Shortcuts",
        title_en: "Edit last message",
        keywords: "keyboard shortcut ctrl arrowup edit",
    },
    SettingEntry {
        id: "shortcut_call_camera",
        tab: "Shortcuts",
        title_en: "Toggle camera",
        keywords: "keyboard shortcut ctrl alt v call camera",
    },
    SettingEntry {
        id: "shortcut_call_mute",
        tab: "Shortcuts",
        title_en: "Toggle mute",
        keywords: "keyboard shortcut ctrl alt m call mute",
    },
    SettingEntry {
        id: "shortcut_call_hand",
        tab: "Shortcuts",
        title_en: "Raise hand",
        keywords: "keyboard shortcut ctrl alt h call hand",
    },
    SettingEntry {
        id: "shortcut_call_end",
        tab: "Shortcuts",
        title_en: "End call",
        keywords: "keyboard shortcut ctrl alt w call end",
    },
    SettingEntry {
        id: "storage.archive",
        tab: "Data & Storage",
        title_en: "Archive database & messages",
        keywords: "storage size",
    },
    SettingEntry {
        id: "storage.session",
        tab: "Data & Storage",
        title_en: "Linked account data",
        keywords: "storage session size",
    },
    SettingEntry {
        id: "storage.other",
        tab: "Data & Storage",
        title_en: "Feature data, settings & logs",
        keywords: "storage size",
    },
    SettingEntry {
        id: "about.version",
        tab: "About",
        title_en: "Version",
        keywords: "build version",
    },
    SettingEntry { id: "about.license", tab: "About", title_en: "License", keywords: "mit" },
    SettingEntry {
        id: "about.repository",
        tab: "About",
        title_en: "Repository",
        keywords: "github source code",
    },
    SettingEntry {
        id: "about.status",
        tab: "About",
        title_en: "Status",
        keywords: "updates check",
    },
    SettingEntry {
        id: "about.check_updates",
        tab: "About",
        title_en: "Version check",
        keywords: "check for updates",
    },
    SettingEntry {
        id: "about.auto_check",
        tab: "About",
        title_en: "Automatic checks",
        keywords: "automatic daily update check",
    },
    SettingEntry {
        id: "about.created_by",
        tab: "About",
        title_en: "Created by",
        keywords: "author t3z4",
    },
    SettingEntry {
        id: "about.report_bug",
        tab: "About",
        title_en: "Report a bug",
        keywords: "github issue",
    },
];

/// Every searchable row as (tab, id, title, lowercase
/// haystack): the static registry, in panel order.
fn search_candidates() -> Vec<(&'static str, &'static str, String, String)> {
    let out: Vec<(&'static str, &'static str, String, String)> = SETTINGS_REGISTRY
        .iter()
        .map(|e| {
            let haystack = format!("{} {}", e.title_en.to_lowercase(), e.keywords);
            (e.tab, e.id, e.title_en.to_owned(), haystack)
        })
        .collect();
    out
}

/// The settings rows a search query matches, as (tab, id,
/// title), in registry order. A row matches when every
/// whitespace-separated token of the query appears in its
/// haystack: the title plus keywords for registry rows,
/// name plus description for the feature switchboard rows.
fn settings_search_results(query: &str) -> Vec<(&'static str, &'static str, String)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<&str> = query.split_whitespace().collect();
    search_candidates()
        .into_iter()
        .filter(|c| tokens.iter().all(|tok| c.3.contains(tok)))
        .map(|(tab, id, title, _)| (tab, id, title))
        .collect()
}

/// Paints the search-jump highlight over `rect` while the
/// active highlight targets `id`: a faint accent wash plus a
/// 3 px accent bar on the row's left edge, fading out over the
/// motion-scaled 1.2 s. The first paint for the row also
/// scrolls it into view.
pub(super) fn paint_highlight(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    rect: egui::Rect,
    t: core::theme::Tokens,
) {
    let Some(h) = hl.as_ref() else { return };
    if h.id != id {
        return;
    }
    let total = (motion.duration(1200.0) / 1000.0) as f32;
    let now = ui.ctx().input(|i| i.time);
    let elapsed = (now - h.started) as f32;
    if total <= 0.0 || elapsed >= total {
        *hl = None;
        return;
    }
    let fade = 1.0 - (elapsed / total).clamp(0.0, 1.0);
    let accent = rgb(t.accent);
    let wash = egui::Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        (52.0 * fade) as u8,
    );
    let expanded = rect.expand2(Vec2::new(SP_2, SP_1));
    ui.painter().rect_filled(expanded, CornerRadius::same(8), wash);
    ui.painter().rect_filled(
        egui::Rect::from_min_size(expanded.min, Vec2::new(3.0, expanded.height())),
        CornerRadius::same(2),
        egui::Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            (220.0 * fade) as u8,
        ),
    );
    if h.scroll {
        ui.scroll_to_rect(expanded, Some(egui::Align::Center));
        if let Some(h2) = hl.as_mut() {
            h2.scroll = false;
        }
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

/// `row_with` plus the search-jump highlight for the row with
/// registry id `id`.
#[allow(clippy::too_many_arguments)]
pub(super) fn row_hl(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) {
    let rect = row_with(ui, t, title, desc, control);
    paint_highlight(ui, hl, motion, id, rect, t);
}

/// `row_hl` with the control stacked under the label, for
/// rows whose control cannot sit beside the title at the
/// row's width (see `single_control_row_stacks`).
#[allow(clippy::too_many_arguments)]
pub(super) fn row_hl_stacked(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) {
    let rect = row_with_stacked(ui, t, title, desc, control);
    paint_highlight(ui, hl, motion, id, rect, t);
}

/// One row of the native settings panel: its icon, its
/// localized title and subtitle, and the destination it
/// opens. `tab` is the existing settings page the row shows
/// in the content area; the Profile row has none because it
/// opens the profile editor, the existing profile surface.
pub(crate) struct SettingsPanelRow {
    pub(crate) id: &'static str,
    pub(crate) icon: crate::icons::Icon,
    pub(crate) title_key: &'static str,
    pub(crate) sub_key: &'static str,
    pub(crate) tab: Option<&'static str>,
}

/// The native settings panel's rows, in the native order.
/// Every row opens a real existing page or surface: Account
/// and Privacy both land on the Privacy & Security page,
/// whose account group carries the security notifications
/// and account info and whose remaining groups carry the
/// blocked contacts and disappearing-message rows the
/// native Privacy row names; Help and feedback lands on
/// the About page, the help content the app has.
pub(crate) const SETTINGS_PANEL_ROWS: &[SettingsPanelRow] = &[
    SettingsPanelRow {
        id: "profile",
        icon: crate::icons::Icon::Person,
        title_key: "settings.panel_profile",
        sub_key: "settings.panel_profile_sub",
        tab: None,
    },
    SettingsPanelRow {
        id: "account",
        icon: crate::icons::Icon::Shield,
        title_key: "settings.panel_account",
        sub_key: "settings.panel_account_sub",
        tab: Some("Privacy & Security"),
    },
    SettingsPanelRow {
        id: "privacy",
        icon: crate::icons::Icon::Lock,
        title_key: "settings.panel_privacy",
        sub_key: "settings.panel_privacy_sub",
        tab: Some("Privacy & Security"),
    },
    SettingsPanelRow {
        id: "chats",
        icon: crate::icons::Icon::Chat,
        title_key: "settings.chats",
        sub_key: "settings.panel_chats_sub",
        tab: Some("Chats"),
    },
    SettingsPanelRow {
        id: "notifications",
        icon: crate::icons::Icon::Bell,
        title_key: "settings.notifications",
        sub_key: "settings.panel_notifications_sub",
        tab: Some("Notifications"),
    },
    SettingsPanelRow {
        id: "shortcuts",
        icon: crate::icons::Icon::Keyboard,
        title_key: "settings.panel_shortcuts",
        sub_key: "settings.panel_shortcuts_sub",
        tab: Some("Shortcuts"),
    },
    SettingsPanelRow {
        id: "help",
        icon: crate::icons::Icon::Info,
        title_key: "settings.panel_help",
        sub_key: "settings.panel_help_sub",
        tab: Some("About"),
    },
];

/// The panel rows a search query keeps, in panel order. A
/// row matches when every whitespace-separated token of the
/// query appears in its title or subtitle (the localized
/// strings the panel paints). An empty query keeps them all.
fn panel_rows_for_query(query: &str) -> Vec<&'static SettingsPanelRow> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return SETTINGS_PANEL_ROWS.iter().collect();
    }
    let tokens: Vec<&str> = query.split_whitespace().collect();
    SETTINGS_PANEL_ROWS
        .iter()
        .filter(|row| {
            let haystack = format!(
                "{} {}",
                crate::i18n::t(row.title_key).to_lowercase(),
                crate::i18n::t(row.sub_key).to_lowercase()
            );
            tokens.iter().all(|tok| haystack.contains(tok))
        })
        .collect()
}

impl App {
    pub(crate) fn draw_simple_list_panel(&mut self, root: &mut egui::Ui, title: &str) {
        let t = self.tokens();
        let panel = egui::Panel::left("simple_list")
            .exact_size(280.0)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                ui.label(
                    RichText::new(title).font(crate::theme::semibold(crate::theme::TEXT_HEADING)),
                );
                ui.add_space(SP_2_5);
                for item in panel_items(title) {
                    let selected = false;
                    let icon: Option<crate::icons::Icon> = None;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    // Selected is the steady panel-alt fill;
                    // hover and press are the eased washes, so
                    // the row under the pointer never reads as
                    // the selected one.
                    if selected {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(crate::theme::RADIUS_SMALL),
                            rgb(t.bg_panel_alt),
                        );
                    } else {
                        let hov = crate::anim::hover_factor(
                            ui,
                            ("settings_simple_row", item),
                            response.hovered(),
                        );
                        if hov > 0.001 {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(crate::theme::RADIUS_SMALL),
                                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                            );
                        }
                        let press = crate::anim::press_factor(
                            ui,
                            ("settings_simple_row", item),
                            response.is_pointer_button_down_on(),
                        );
                        if press > 0.001 {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(crate::theme::RADIUS_SMALL),
                                crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
                            );
                        }
                    }
                    let label_color =
                        if selected { rgb(t.text_primary) } else { rgb(t.text_secondary) };
                    let mut text_x = rect.left() + 12.0;
                    if let Some(icon) = icon {
                        crate::icons::draw(
                            ui.painter(),
                            icon,
                            Pos2::new(rect.left() + 21.0, rect.center().y),
                            crate::icons::SIZE_ROW,
                            if selected { rgb(t.accent) } else { rgb(t.text_secondary) },
                            rgb(t.bg_panel),
                        );
                        text_x = rect.left() + 40.0;
                    }
                    ui.painter().text(
                        Pos2::new(text_x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        tab_label(item),
                        FontId::proportional(15.0),
                        label_color,
                    );
                }
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
    }

    pub(crate) fn draw_settings(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        // A paint that does not directly follow the previous
        // settings paint is a reopen: the visit
        // ended while Settings was closed, so the own
        // business profile's failed-fetch latch releases
        // here too, before the page paints. Without this,
        // closing Settings on the Business tab and reopening
        // straight onto it never passed a non-Business frame,
        // and the release in settings_page never
        // fired, leaving the fetch latched all session.
        let frame = root.ctx().cumulative_frame_nr();
        let reopened = match self.settings_painted_frame {
            None => true,
            Some(last) => frame > last + 1,
        };
        if reopened {
            self.business.own_profile_failed = None;
        }
        self.settings_painted_frame = Some(frame);
        if self.single_pane {
            self.draw_settings_single_pane(root, t);
            return;
        }
        // Two-pane: the settings panel replaces the chat list
        // at the standard list-panel width, and the content
        // area on its right shows the picked row's page, or
        // the empty conversation placeholder until a row is
        // picked (the native landing state).
        let width = crate::state::effective_list_width(
            root.ctx().content_rect().width(),
            self.list_panel_pref,
        );
        let panel = egui::Panel::left("settings_panel")
            .exact_size(width)
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| {
                self.settings_panel_body(ui, t);
            });
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                if self.settings_dest_open || self.settings_blocked_open {
                    egui::Frame::new().inner_margin(Margin::symmetric(28, SP_SECTION as i8)).show(
                        ui,
                        |ui| {
                            self.settings_page(ui, t);
                        },
                    );
                } else {
                    self.settings_placeholder(ui, t);
                }
            },
        );
    }

    /// Single-pane Settings: the panel takes the whole width
    /// (its header chevron leaves Settings for the chats);
    /// picking a row swaps the panel for that row's page, and
    /// the page's chevron steps back to the panel. The
    /// two-step pattern the old full-screen settings used,
    /// generalized to the panel.
    fn draw_settings_single_pane(&mut self, root: &mut egui::Ui, t: core::theme::Tokens) {
        if !self.settings_page_open {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel))
                        .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
                )
                .show(root, |ui| {
                    if crate::widgets::icon_button(
                        ui,
                        t,
                        crate::icons::Icon::ChevronLeft,
                        32.0,
                        &crate::i18n::t("settings.back_chats"),
                        None,
                    )
                    .clicked()
                    {
                        self.screen = crate::state::Screen::Chats;
                        self.business.own_profile_failed = None;
                    }
                    self.settings_panel_body(ui, t);
                });
            // A panel frame ends the page visit: clearing the
            // painted frame makes the next page frame count as
            // a reopen in draw_settings, so backing out to the
            // panel and re-entering a page releases the own
            // business latch like a full close does.
            self.settings_painted_frame = None;
            return;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_app))
                    .inner_margin(Margin::symmetric(28, SP_SECTION as i8)),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    if crate::widgets::icon_button(
                        ui,
                        t,
                        crate::icons::Icon::ChevronLeft,
                        32.0,
                        &crate::i18n::t("common.back"),
                        None,
                    )
                    .clicked()
                    {
                        self.settings_page_open = false;
                    }
                    ui.add_space(SP_1);
                    ui.label(
                        RichText::new(tab_label(self.settings_tab))
                            .font(crate::theme::semibold(19.0)),
                    );
                });
                ui.add_space(SP_3_5);
                self.settings_page(ui, t);
            });
    }

    /// The content area's landing state while no panel row
    /// has been picked: the empty conversation placeholder
    /// (brand mark, product name, one quiet link), the same
    /// presentation the conversation pane takes when no chat
    /// is selected, and the state the native client keeps on
    /// the right while its settings panel is open.
    fn settings_placeholder(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.36).max(0.0));
            if let Some(mark) = crate::widgets::brand_texture(ui.ctx(), t) {
                ui.add(egui::Image::new((mark, egui::Vec2::splat(64.0))));
                ui.add_space(SP_4);
            }
            ui.label(
                RichText::new("WhatsHaven")
                    .size(crate::theme::TEXT_DISPLAY)
                    .color(rgb(t.text_primary)),
            );
            ui.add_space(SP_2);
            ui.hyperlink_to(
                RichText::new("GitHub").size(15.0).color(rgb(t.text_secondary)),
                "https://github.com/t3z4/whatshaven",
            );
        });
    }

    /// The account name the panel header titles itself with:
    /// the profile's own name once seeded, else the account
    /// read-back's name, else the signed-in session's label,
    /// else the demo account's name (the same fallback chain
    /// the account modal's header uses).
    fn settings_account_name(&self) -> String {
        let own = self.my_profile.name.trim();
        if !own.is_empty() {
            return own.to_owned();
        }
        if let Some(account) = &self.my_profile.account {
            if !account.name.trim().is_empty() {
                return account.name.clone();
            }
        }
        if self.live_mode {
            return self.live.as_ref().map_or_else(
                || "Live account".to_owned(),
                |s| {
                    if s.account.is_empty() {
                        "Live account".to_owned()
                    } else {
                        s.account.clone()
                    }
                },
            );
        }
        "t3z4".to_owned()
    }

    /// The settings panel's body, shared by the two-pane
    /// left panel and the single-pane full-width panel: the
    /// account name as the title, the search field under it,
    /// the centred avatar block, the menu rows the search
    /// keeps, and the red Log out row pinned to the bottom.
    fn settings_panel_body(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let name = self.settings_account_name();
        let name = crate::widgets::ellipsize(
            ui,
            &name,
            crate::theme::semibold(22.0),
            ui.available_width(),
        );
        ui.label(RichText::new(name).font(crate::theme::semibold(22.0)));
        ui.add_space(SP_2_5);
        crate::widgets::text_field(
            ui,
            t,
            &mut self.settings_search,
            &crate::i18n::t("settings.panel_search"),
            ui.available_width().max(120.0),
        );
        ui.add_space(SP_2);
        let query = self.settings_search.trim().to_lowercase();
        // The Log out row pins to the panel's bottom; the
        // scroll area above it takes what remains.
        let logout_h = 52.0;
        let scroll_h = (ui.available_height() - logout_h).max(80.0);
        crate::widgets::show_scroll_area(
            ui,
            "settings_panel",
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(scroll_h),
            |ui| {
                if query.is_empty() {
                    self.settings_avatar_block(ui, t);
                    ui.add_space(SP_3);
                }
                let rows = panel_rows_for_query(&query);
                for row in rows {
                    let selected = self.settings_dest_open
                        && row.tab.is_some()
                        && row.tab == Some(self.settings_tab);
                    let dot = row.id == "help" && self.update_available();
                    if settings_panel_row(ui, t, row, selected, dot) {
                        match row.tab {
                            Some(tab) => {
                                self.settings_tab = tab;
                                // Row navigation leaves the blocked
                                // page: it belongs to Privacy &
                                // Security's flow, not to the panel.
                                self.settings_blocked_open = false;
                                self.settings_dest_open = true;
                                // In single-pane mode this swaps the
                                // panel for the page (ignored in
                                // two-pane mode).
                                self.settings_page_open = true;
                            }
                            None => {
                                // The Profile row opens the profile
                                // editor, the existing profile
                                // surface (its panel rebuild is a
                                // separate slice).
                                self.open_my_profile();
                            }
                        }
                    }
                }
                if !query.is_empty() {
                    self.settings_search_result_list(ui, t, &query);
                }
            },
        );
        // Log out, in red, at the panel's bottom: the row
        // parks the same house confirmation the account menu
        // parks, and its confirm button performs the real
        // logout. With no linked session there is nothing to
        // log out of, so the row stays inert, as the account
        // menu's row stays hidden there.
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), logout_h), Sense::click());
        let hov = crate::anim::hover_factor(ui, "settings_logout_row", response.hovered());
        if hov > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
            );
        }
        crate::icons::draw(
            ui.painter(),
            crate::icons::Icon::LogOut,
            Pos2::new(rect.left() + 22.0, rect.center().y),
            crate::icons::SIZE_MENU,
            rgb(t.danger),
            rgb(t.bg_panel),
        );
        ui.painter().text(
            Pos2::new(rect.left() + 52.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t("account.log_out"),
            FontId::proportional(16.0),
            rgb(t.danger),
        );
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && self.can_log_out()
        {
            self.ui_confirm = Some(crate::state::UiConfirm::LogOut);
        }
    }

    /// The panel's centred identity block: the thought
    /// bubble over a large own avatar. The bubble carries
    /// the profile's about line (the existing status text)
    /// when one is set, and the native placeholder line
    /// otherwise. The whole block is the account surface's
    /// entry point: it opens the account modal (My Profile,
    /// connection, log out, quit), the door the old profile
    /// header row carried, so every account action stays
    /// reachable from the panel. The opening frame is
    /// recorded so the modal's outside-click check does not
    /// read this click as a dismissal.
    fn settings_avatar_block(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        let about = self.my_profile.about.trim();
        let bubble_text = if about.is_empty() {
            crate::i18n::t("settings.panel_mood_hint")
        } else {
            about.to_owned()
        };
        let bubble_font = FontId::proportional(14.0);
        let text_w = ui.ctx().fonts_mut(|f| {
            f.layout_no_wrap(bubble_text.clone(), bubble_font.clone(), egui::Color32::WHITE)
                .size()
                .x
        });
        let bubble_w = (text_w + 36.0).min(ui.available_width());
        let bubble_h = 34.0;
        let avatar_r = 52.0;
        let total_h = bubble_h + 10.0 + avatar_r * 2.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), total_h), Sense::click());
        let bubble = egui::Rect::from_min_size(
            Pos2::new(rect.center().x - bubble_w / 2.0, rect.top()),
            Vec2::new(bubble_w, bubble_h),
        );
        ui.painter().rect_filled(
            bubble,
            CornerRadius::same((bubble_h / 2.0) as u8),
            rgb(t.bg_panel_alt),
        );
        // The thought bubble's tail: one small circle under
        // the pill, pointing at the avatar.
        ui.painter().circle_filled(
            Pos2::new(rect.center().x, bubble.bottom() + 5.0),
            4.0,
            rgb(t.bg_panel_alt),
        );
        let shown =
            crate::widgets::ellipsize(ui, &bubble_text, bubble_font.clone(), bubble_w - 24.0);
        ui.painter().text(
            bubble.center(),
            egui::Align2::CENTER_CENTER,
            shown,
            bubble_font,
            rgb(t.text_secondary),
        );
        crate::profile::paint_my_avatar_disc(
            ui.painter(),
            Pos2::new(rect.center().x, rect.top() + bubble_h + 10.0 + avatar_r),
            avatar_r,
            &self.my_profile,
            t,
        );
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.account_menu_open = true;
            self.account_menu_open_frame = Some(ui.ctx().cumulative_frame_nr());
        }
    }

    /// The registry results under the panel's filtered rows
    /// while a query is typed, grouped by category. Results
    /// are an index only: activating one switches the page
    /// and highlights the row there; no control is ever
    /// duplicated here.
    fn settings_search_result_list(
        &mut self,
        ui: &mut egui::Ui,
        t: core::theme::Tokens,
        query: &str,
    ) {
        let results = settings_search_results(query);
        let mut activate: Option<(&'static str, &'static str)> = None;
        let mut any = false;
        for tab in panel_items("Settings") {
            let matches: Vec<&(&'static str, &'static str, String)> =
                results.iter().filter(|c| c.0 == tab).collect();
            if matches.is_empty() {
                continue;
            }
            any = true;
            ui.add_space(SP_2);
            group_label(ui, t, &tab_label(tab));
            for (_, id, title) in &matches {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
                let hov =
                    crate::anim::hover_factor(ui, ("settings_search_row", *id), response.hovered());
                if hov > 0.001 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(crate::theme::RADIUS_MICRO),
                        crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
                    );
                }
                let press = crate::anim::press_factor(
                    ui,
                    ("settings_search_row", *id),
                    response.is_pointer_button_down_on(),
                );
                if press > 0.001 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(crate::theme::RADIUS_MICRO),
                        crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
                    );
                }
                ui.painter().text(
                    Pos2::new(rect.left() + 12.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(12.0),
                    rgb(t.text_secondary),
                );
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    activate = Some((tab, id));
                }
            }
            ui.add_space(SP_2);
        }
        if !any && panel_rows_for_query(query).is_empty() {
            ui.label(
                RichText::new(crate::i18n::t("settings.no_match"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        if let Some((tab, id)) = activate {
            self.open_setting(tab, id, ui.ctx().input(|i| i.time));
        }
    }

    /// The selected category's page in its scroll area, shared
    /// by the two-pane layout (beside the nav column) and the
    /// single-pane layout (the whole width).
    fn settings_page(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        // A tab switch (or the blocked page opening or closing)
        // crossfades the page in on the motion system's SWITCH
        // run, the way screen switches fade in the shell: the
        // nav column beside it never fades, only the page does.
        // The key is compared before the page draws, and the nav
        // is drawn earlier in the same frame, so a click's first
        // frame of the new page already starts at zero.
        let key = (self.settings_tab, self.settings_blocked_open);
        match self.anim.settings_key {
            None => self.anim.settings_key = Some(key),
            Some(prev) if prev != key => {
                self.anim.settings_key = Some(key);
                self.anim.settings_fade =
                    Some(self.fresh_anim(crate::motion::dur::SWITCH, ui.ctx()));
            }
            _ => {}
        }
        let now = ui.ctx().input(|i| i.time);
        let fade_p = crate::motion::Anim::drive(&mut self.anim.settings_fade, ui.ctx(), now);
        crate::widgets::show_scroll_area(
            ui,
            "settings_page",
            egui::ScrollArea::vertical().auto_shrink([false, false]),
            |ui| {
                if fade_p < 0.999 {
                    ui.set_opacity(fade_p);
                }
                // The scroll area inherits the horizontal layout of
                // the nav row in two-pane mode; the page itself is a
                // vertical stack, so force it here.
                ui.vertical(|ui| {
                    // The 680 cap holds when the window offers
                    // it; below that the column takes what the
                    // window actually has, so the page shrinks
                    // instead of clipping at the window edge
                    // under display scaling.
                    ui.set_max_width(ui.available_width().min(680.0));
                    // The storage page's measured sizes are cached
                    // per visit (see storage.rs): showing any other
                    // page ends the visit, so the next open measures
                    // again.
                    if self.settings_tab != "Data & Storage" {
                        self.storage_sizes = None;
                    }
                    // The Shortcuts visit ends the same way:
                    // showing any other page re-arms the page's
                    // once-per-visit raise of the shortcuts
                    // dialog.
                    if self.settings_tab != "Shortcuts" {
                        self.shortcuts_page_seen = false;
                    }
                    // The own business profile's failed-fetch
                    // latch releases the same way:
                    // showing any other page ends the Business
                    // visit, so reopening it asks again, the
                    // release the contact profile's latch gets
                    // on profile dock close.
                    if self.settings_tab != "Business" {
                        self.business.own_profile_failed = None;
                    }
                    if self.settings_blocked_open {
                        // The blocked-contacts page lives inside
                        // the settings panel (reached from Privacy
                        // & Security): a left list panel like every
                        // secondary surface, never a full screen.
                        self.page_blocked(ui, t);
                    } else {
                        // Settings pages carry the reference
                        // client's 24 px content inset: the page
                        // title, the section headers and the row
                        // titles all share that one left axis, and
                        // controls end the same distance from the
                        // right edge. The blocked page above is a
                        // list panel and keeps the list geometry.
                        egui::Frame::new().inner_margin(Margin::symmetric(24, 0)).show(ui, |ui| {
                            match self.settings_tab {
                                "Appearance" => self.page_appearance(ui, t),
                                "Chats" => self.page_chats(ui, t),
                                "Notifications" => self.page_notifications(ui, t),
                                "Privacy & Security" => self.page_privacy(ui, t),
                                "Shortcuts" => self.page_shortcuts(ui, t),
                                "Business" => self.page_business(ui, t),
                                "Data & Storage" => self.page_storage(ui, t),
                                _ => self.page_about(ui, t),
                            }
                        });
                    }
                    ui.add_space(SP_3);
                });
            },
        );
    }

    /// Jumps to one settings row, the search field's
    /// activation: switch to the row's page, open it (in
    /// single-pane mode the page replaces the category list),
    /// arm the row highlight, and clear the search field.
    pub(crate) fn open_setting(&mut self, tab: &'static str, id: &'static str, now: f64) {
        self.settings_tab = tab;
        self.settings_blocked_open = false;
        self.settings_dest_open = true;
        self.settings_page_open = true;
        self.settings_highlight = Some(SettingHighlight { id, started: now, scroll: true });
        self.settings_search.clear();
    }
}

/// One row of the settings panel: its icon, its title and
/// subtitle on the native two-line rhythm, and the update
/// dot on the Help row while an update waits. Selected is
/// the steady panel-alt fill; hover and press are the eased
/// washes, so the row under the pointer never reads as the
/// selected one.
fn settings_panel_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    row: &SettingsPanelRow,
    selected: bool,
    update_dot: bool,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::click());
    if selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(crate::theme::RADIUS_SMALL),
            rgb(t.bg_panel_alt),
        );
    } else {
        let hov = crate::anim::hover_factor(ui, ("settings_panel_row", row.id), response.hovered());
        if hov > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
            );
        }
        let press = crate::anim::press_factor(
            ui,
            ("settings_panel_row", row.id),
            response.is_pointer_button_down_on(),
        );
        if press > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
            );
        }
    }
    crate::icons::draw(
        ui.painter(),
        row.icon,
        Pos2::new(rect.left() + 22.0, rect.center().y),
        crate::icons::SIZE_MENU,
        rgb(t.text_secondary),
        rgb(t.bg_panel),
    );
    let text_x = rect.left() + 52.0;
    let budget = (rect.right() - text_x - 8.0).max(0.0);
    let title = crate::widgets::ellipsize(
        ui,
        &crate::i18n::t(row.title_key),
        FontId::proportional(16.0),
        budget,
    );
    ui.painter().text(
        Pos2::new(text_x, rect.center().y - 11.0),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.0),
        rgb(t.text_primary),
    );
    let sub = crate::widgets::ellipsize(
        ui,
        &crate::i18n::t(row.sub_key),
        FontId::proportional(13.0),
        budget,
    );
    ui.painter().text(
        Pos2::new(text_x, rect.center().y + 12.0),
        egui::Align2::LEFT_CENTER,
        sub,
        FontId::proportional(13.0),
        rgb(t.text_secondary),
    );
    if update_dot {
        ui.painter().circle_filled(
            Pos2::new(rect.right() - 14.0, rect.center().y),
            4.0,
            rgb(t.accent),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The About page version label: the release version only (the
/// workspace version). Build detail (commit, target) is not
/// permanent UI; it stays available in the debug bundle export
/// and in the version and OS context the bug-report and
/// crash-report flows already carry.
pub(crate) fn version_label() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Display label for a settings tab id (the ids stay English
/// internally; only the rendering is localized).
fn tab_label(item: &str) -> String {
    match item {
        "Appearance" => crate::i18n::t("settings.appearance"),
        "Chats" => crate::i18n::t("settings.chats"),
        "Notifications" => crate::i18n::t("settings.notifications"),
        "Privacy & Security" => crate::i18n::t("settings.privacy"),
        "Shortcuts" => crate::i18n::t("settings.shortcuts"),
        "Business" => crate::i18n::t("business.title"),
        "Data & Storage" => crate::i18n::t("settings.storage"),
        "About" => crate::i18n::t("settings.about"),
        // Anything else is already a display string.
        other => other.to_owned(),
    }
}

/// Page title, the same on every settings page: the heading
/// step in semibold, the reference client's settings page
/// title. No description line under it: entries in this app
/// read as title plus control, the native settings pattern.
fn page_header(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).font(crate::theme::semibold(crate::theme::TEXT_HEADING)));
    ui.add_space(SP_4);
}

/// Section header above a settings group: sentence case,
/// secondary colour, at the 14 px step the reference client's
/// settings pages use for their section lines (no all-caps
/// labels, no eyebrows).
fn group_label(ui: &mut egui::Ui, t: core::theme::Tokens, text: &str) {
    ui.label(RichText::new(text).font(FontId::proportional(14.0)).color(rgb(t.text_secondary)));
    ui.add_space(SP_2);
}

/// One group of settings rows. The group is flat, the
/// reference client's presentation: no card fill, no radius,
/// no shadow; the rows sit on the page itself at the page
/// inset, and the group closes with the section hairline
/// (a full-width 1 px line in the border token) that
/// separates it from the next section.
fn settings_card(ui: &mut egui::Ui, t: core::theme::Tokens, body: impl FnOnce(&mut egui::Ui)) {
    body(ui);
    ui.add_space(SP_4);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, rgb(t.border));
    ui.add_space(SP_4);
}

/// The canonical segmented toggle (DESIGN.md): a surface-2
/// track, the active segment a surface pill. Selection is tone
/// alone: no border, no accent fill. Returns the clicked
/// segment's index. Segment geometry follows the shared chip
/// (label plus (28, 12) padding) so a row keeps its height
/// when it converts.
fn segmented(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    id: &str,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let font = egui::FontId::proportional(crate::theme::TEXT_LABEL);
    let widths: Vec<f32> = options
        .iter()
        .map(|label| {
            ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap((*label).to_owned(), font.clone(), egui::Color32::WHITE).size().x
            }) + 28.0
        })
        .collect();
    let text_h = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let seg_h = text_h + 12.0;
    let inset = 2.0;
    let track_w = widths.iter().sum::<f32>() + inset * 2.0;
    let track_h = seg_h + inset * 2.0;
    let (track, _) = ui.allocate_exact_size(egui::vec2(track_w, track_h), egui::Sense::hover());
    let radius = egui::CornerRadius::same((track_h / 2.0).round() as u8);
    ui.painter().rect_filled(track, radius, rgb(t.bg_panel_alt));
    let mut clicked = None;
    let mut x = track.left() + inset;
    for (i, label) in options.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, track.top() + inset),
            egui::vec2(widths[i], seg_h),
        );
        x += widths[i];
        let resp = ui.interact(rect, egui::Id::unique((id, i)), egui::Sense::click());
        let seg_radius = egui::CornerRadius::same((seg_h / 2.0).round() as u8);
        if i == selected {
            ui.painter().rect_filled(rect, seg_radius, rgb(t.bg_panel));
        } else {
            let hov = crate::anim::hover_factor(ui, ("segmented", id, i), resp.hovered());
            let press = crate::anim::press_factor(
                ui,
                ("segmented", id, i),
                resp.is_pointer_button_down_on(),
            );
            if hov > 0.001 || press > 0.001 {
                let fill = core::theme::mix(
                    core::theme::mix(t.bg_panel_alt, t.bg_panel, hov * 0.55),
                    core::theme::pressed_step(t.bg_panel),
                    press,
                );
                ui.painter().rect_filled(rect, seg_radius, rgb(fill));
            }
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                seg_radius,
                egui::Stroke::new(1.5_f32, rgb(t.accent)),
                egui::StrokeKind::Inside,
            );
        }
        let color = if i == selected { t.text_primary } else { t.text_secondary };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font.clone(),
            rgb(color),
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Break between rows inside one group: air alone, the
/// reference client's settings rhythm (rows in a section
/// carry no hairlines; the hairline belongs between
/// sections, where settings_card closes the group). The
/// compact pass (owner, 1 Dec 2026) halves the break from
/// 16 px to 8 px.
fn divider(ui: &mut egui::Ui, t: core::theme::Tokens) {
    divider_inset(ui, t, 0.0);
}

/// Inset variant of the row break: the inset named the old
/// hairline's start column (the theme rows name 66, the
/// timer rows 34); with the in-group hairline gone it only
/// keeps the call sites' spacing.
fn divider_inset(ui: &mut egui::Ui, _t: core::theme::Tokens, _inset: f32) {
    ui.add_space(SP_2);
}

/// The height the row grammar gives a label column: the
/// title (16 px) and the description (14 px), the reference
/// client's settings text pairing, each wrapped at the
/// column's capped width, with 6 px of air above and
/// below (compact pass, owner, 1 Dec 2026), floored at
/// 44 px so a bare title row still reads as a settings row
/// instead of a line of text.
fn row_height(ui: &egui::Ui, title: &str, desc: &str, label_w: f32) -> f32 {
    let (title_h, desc_h) = ui.ctx().fonts_mut(|f| {
        let title_h = {
            let galley = f.layout(
                title.to_owned(),
                FontId::proportional(16.0),
                egui::Color32::WHITE,
                label_w,
            );
            galley.rows.len() as f32 * f.row_height(&FontId::proportional(16.0))
        };
        let desc_h = if desc.is_empty() {
            0.0
        } else {
            let galley = f.layout(
                desc.to_owned(),
                FontId::proportional(14.0),
                egui::Color32::WHITE,
                label_w,
            );
            galley.rows.len() as f32 * f.row_height(&FontId::proportional(14.0)) + 3.0
        };
        (title_h, desc_h)
    });
    (title_h + desc_h + 12.0).max(44.0)
}

/// A settings row: title + description on the left, control on
/// the right. Returns the row's rect (the search highlight
/// paints over it; see row_hl).
///
/// The label column must be width-capped before it renders:
/// uncapped, it claims the full row width, so a long
/// description wraps at the full width and runs underneath the
/// control, clipped mid-sentence.
fn row_with(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    // The label column renders first, capped so the description
    // wraps clear of the control instead of running underneath
    // it. The cap reserves a fixed allowance for the control:
    // every control used with this variant (switches, buttons,
    // hyperlinks) is narrower than the reserve, so the label
    // keeps the rest of the row. The row's height is the
    // grammar's measured height for its label column (see
    // row_height), allocated up front and centred into, so
    // rows keep one rhythm whatever their control is; a
    // right-to-left outer layout would claim the card's full
    // available height and stretch the row to fill it.
    let reserve = 208.0;
    let width = ui.available_width();
    let label_w = (width - reserve).max(120.0);
    let height = row_height(ui, title, desc, label_w);
    let resp = ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.scope(|ui| {
                ui.set_max_width(label_w);
                label_column(ui, t, title, desc);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                control(ui);
            });
        },
    );
    resp.response.rect
}

/// Whether a two-button control of the given width must
/// stack under its row's label: side by side it paints
/// left from the row's right edge, and a control wider
/// than the row minus the label column's floor reaches
/// the title glyphs and past the row's left edge.
pub(super) fn two_button_row_stacks(row_w: f32, control_w: f32) -> bool {
    control_w > row_w - 128.0
}

/// Whether a single-control row must stack its control
/// under the label: the control paints left from the row's
/// right edge, so when the title, a gap and the control
/// together exceed the row, the control's left edge lands
/// on the title's glyphs (the About version-check
/// button over the title's tail at the minimum window).
pub(super) fn single_control_row_stacks(row_w: f32, title_w: f32, control_w: f32) -> bool {
    title_w + 8.0 + control_w > row_w
}

/// `row_with` with the control on its own line under the
/// label column, right-aligned: for controls too wide to
/// sit beside the label at the row's width (the privacy
/// rows' value plus exceptions buttons at the minimum
/// window). The label wraps at the full row width.
fn row_with_stacked(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let width = ui.available_width();
    let label_h = row_height(ui, title, desc, width);
    let resp = ui.allocate_ui_with_layout(
        Vec2::new(width, label_h + 44.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            label_column(ui, t, title, desc);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_min_height(40.0);
                control(ui);
            });
        },
    );
    resp.response.rect
}

/// The stacked row for a control that is itself a pair
/// too wide to share one line: the label, then
/// the control's own scope, a top-down column in which
/// the caller paints each part on its own right-aligned
/// line. A pair painted on one right-to-left line wider
/// than the row runs past the row's left edge, off the
/// card and, in the widest locale, off the window.
fn row_with_stacked_pair(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let width = ui.available_width();
    let label_h = row_height(ui, title, desc, width);
    let resp = ui.allocate_ui_with_layout(
        Vec2::new(width, label_h + 92.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            label_column(ui, t, title, desc);
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                control(ui);
            });
        },
    );
    resp.response.rect
}

/// Whether a stacked two-button control must split onto
/// two lines: the pair paints left from the row's right
/// edge on one line, so a pair wider than the row itself
/// escapes the row's left edge.
pub(super) fn two_button_pair_splits(row_w: f32, control_w: f32) -> bool {
    control_w > row_w
}

/// Whether a wrapped-text row stacks its text under the
/// title: below this width the side-by-side text column
/// is too narrow for running text, so the text wraps at
/// the full row width instead.
pub(super) fn wrapped_text_stacks(row_w: f32) -> bool {
    row_w < 420.0
}

/// Whether a business-hours day row must put its hour
/// fields on their own line: on one line the row takes
/// the day label (up to about 68 px for the widest day
/// at 12 px), the 150 px mode picker and, in
/// specific-hours mode, two 52 px fields around the
/// dash, plus four gaps: about 360 px. Below that the
/// close field paints past the row's right edge and the
/// vertical-only scroll area cannot reach it.
pub(super) fn business_day_stacks(row_w: f32) -> bool {
    row_w < 360.0
}

/// The wrapped height of a text control at a column
/// width, measured with the same fonts call the row
/// grammar budgets titles with.
fn wrapped_text_height(ui: &egui::Ui, text: &str, size: f32, width: f32) -> f32 {
    ui.ctx().fonts_mut(|f| {
        let font = FontId::proportional(size);
        let galley = f.layout(text.to_owned(), font.clone(), egui::Color32::WHITE, width);
        galley.rows.len() as f32 * f.row_height(&font)
    })
}

/// A settings row whose control is running text that must
/// wrap (the About status line, the release-notes
/// summary): the text sits in a bounded column beside the
/// title, or under it at narrow widths, and the row's
/// height budgets the wrapped text. A plain label in
/// `row_with`'s right-to-left scope instead claims its
/// single-line width and paints across the title and past
/// the row's edge.
fn row_with_wrapped_text(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    text: &str,
    size: f32,
    color: core::theme::Rgb,
) -> egui::Rect {
    let width = ui.available_width();
    if wrapped_text_stacks(width) {
        let label_h = row_height(ui, title, desc, width);
        let text_h = wrapped_text_height(ui, text, size, width);
        let resp = ui.allocate_ui_with_layout(
            Vec2::new(width, label_h + text_h + 4.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                label_column(ui, t, title, desc);
                ui.label(RichText::new(text).size(size).color(rgb(color)));
            },
        );
        return resp.response.rect;
    }
    let label_w = width * 0.38;
    let control_w = width - label_w - 8.0;
    let height = row_height(ui, title, desc, label_w)
        .max(wrapped_text_height(ui, text, size, control_w) + 16.0)
        .max(44.0);
    let resp = ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.scope(|ui| {
                ui.set_max_width(label_w);
                label_column(ui, t, title, desc);
            });
            ui.scope(|ui| {
                ui.set_max_width(control_w);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(text).size(size).color(rgb(color)));
                });
            });
        },
    );
    resp.response.rect
}

/// `row_with_wrapped_text` plus the search-jump highlight
/// for the row with registry id `id`.
#[allow(clippy::too_many_arguments)]
pub(super) fn row_hl_wrapped_text(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    text: &str,
    size: f32,
    color: core::theme::Rgb,
) {
    let rect = row_with_wrapped_text(ui, t, title, desc, text, size, color);
    paint_highlight(ui, hl, motion, id, rect, t);
}

/// `row_with` for rows whose control is running text (the About
/// status line, the release-notes summary): the text may wrap
/// and may claim up to 62% of the row, but it may not squeeze
/// the title column out.
fn row_with_text_control(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let row_width = ui.available_width();
    let height = row_height(ui, title, desc, row_width * 0.38);
    let resp = ui.allocate_ui_with_layout(
        Vec2::new(row_width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.scope(|ui| {
                ui.set_max_width(row_width * 0.38);
                label_column(ui, t, title, desc);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.scope(|ui| {
                    ui.set_max_width(row_width * 0.62);
                    control(ui);
                });
            });
        },
    );
    resp.response.rect
}

/// The settings row's label column: the title with its optional
/// wrapping description under it, in the secondary text token.
fn label_column(ui: &mut egui::Ui, t: core::theme::Tokens, title: &str, desc: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(title).size(16.0));
        if !desc.is_empty() {
            ui.label(RichText::new(desc).size(14.0).color(rgb(t.text_secondary)));
        }
    });
}

/// The label column of a switch row: the row's height is
/// budgeted for the floored label width, so the painted
/// column is built from that same width. Building it from
/// the unfloored reserve instead paints the label into a
/// sliver at narrow widths while the row keeps the tall
/// height the floored width was budgeted for.
fn switch_label_rect(rect: egui::Rect, label_w: f32) -> egui::Rect {
    egui::Rect::from_min_max(rect.min, Pos2::new(rect.left() + label_w, rect.bottom()))
}

/// A toggle row: the whole row is the switch's hit area, so
/// the target is the row (at least 52 px tall, the full row
/// width) instead of the 46 px track alone. The row answers
/// hover and press with the radio row's wash language, the
/// switch sits on the shared right edge and runs on the row's
/// own interaction state, and a click anywhere on the row
/// toggles. Plus the search-jump highlight, like row_hl.
#[allow(clippy::too_many_arguments)]
pub(super) fn switch_row_hl(
    ui: &mut egui::Ui,
    hl: &mut Option<SettingHighlight>,
    motion: crate::motion::MotionSetting,
    id: &str,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    on: &mut bool,
) {
    let width = ui.available_width();
    let label_w = (width - 208.0).max(120.0);
    let height = row_height(ui, title, desc, label_w);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("switch_row", id), response.hovered());
    let press =
        crate::anim::press_factor(ui, ("switch_row", id), response.is_pointer_button_down_on());
    if press > 0.001 {
        let fill =
            core::theme::mix(t.bg_panel_alt, core::theme::pressed_step(t.bg_panel_alt), press);
        ui.painter().rect_filled(rect, crate::theme::RADIUS_MICRO, rgb(fill));
    } else if hov > 0.001 {
        let fill = core::theme::mix(t.bg_panel, t.bg_panel_alt, hov);
        ui.painter().rect_filled(rect, crate::theme::RADIUS_MICRO, rgb(fill));
    }
    let label_rect = switch_label_rect(rect, label_w);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            label_column(ui, t, title, desc);
        },
    );
    let srect = egui::Rect::from_min_size(
        Pos2::new(
            rect.right() - crate::widgets::SWITCH_W,
            rect.center().y - crate::widgets::SWITCH_H / 2.0,
        ),
        Vec2::new(crate::widgets::SWITCH_W, crate::widgets::SWITCH_H),
    );
    crate::widgets::switch_hosted(
        ui,
        srect,
        t,
        *on,
        response.id,
        response.hovered(),
        response.is_pointer_button_down_on(),
        response.has_focus(),
    );
    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *on = !*on;
    }
    paint_highlight(ui, hl, motion, id, rect, t);
}

/// Whether a choice row of this width must stack its
/// segmented track under the label: the side-by-side split
/// floors the label column at 120 next to a 216 reserve,
/// and below 336 the two no longer fit without the track
/// painting over the label text.
fn choice_row_stacks(width: f32) -> bool {
    width < 336.0
}

/// A choice row: the label column on the left, the canonical
/// segmented toggle on the shared right edge. Returns the
/// clicked segment's index and the row's rect (for the search
/// highlight), so a choice inside a card reads as a settings
/// row instead of a control floating in an empty card.
pub(super) fn choice_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    title: &str,
    desc: &str,
    id: &str,
    options: &[&str],
    selected: usize,
) -> (Option<usize>, egui::Rect) {
    let width = ui.available_width();
    let label_w = (width - 216.0).max(120.0);
    // Side by side only while the label column keeps its
    // floored width next to the track's reserve: below that
    // the track would paint over the label text, so it
    // stacks under the label instead, right-aligned.
    let stacked = choice_row_stacks(width);
    let label_h = row_height(ui, title, desc, if stacked { width } else { label_w });
    let track_h =
        ui.ctx().fonts_mut(|f| f.row_height(&egui::FontId::proportional(crate::theme::TEXT_LABEL)))
            + 14.0;
    let height = if stacked { label_h + SP_2 + track_h } else { label_h.max(48.0) };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let (label_rect, seg_rect) = if stacked {
        (
            egui::Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + label_h)),
            egui::Rect::from_min_max(Pos2::new(rect.left(), rect.top() + label_h + SP_2), rect.max),
        )
    } else {
        (
            egui::Rect::from_min_max(rect.min, Pos2::new(rect.left() + label_w, rect.bottom())),
            egui::Rect::from_min_max(Pos2::new(rect.right() - 216.0, rect.top()), rect.max),
        )
    };
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            label_column(ui, t, title, desc);
        },
    );
    let clicked = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(seg_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| segmented(ui, t, id, options, selected),
        )
        .inner;
    (clicked, rect)
}

pub(crate) fn panel_items(title: &str) -> Vec<&'static str> {
    match title {
        "Settings" => vec![
            "Appearance",
            "Chats",
            "Notifications",
            "Privacy & Security",
            "Shortcuts",
            "Business",
            "Data & Storage",
            "About",
        ],
        _ => vec![],
    }
}

/// The storage page's three measurements over a data dir:
/// the archive database file, the linked-accounts tree, and
/// the whole tree.
fn measure_storage(data_dir: &std::path::Path) -> (u64, u64, u64) {
    (
        std::fs::metadata(data_dir.join("archive.db")).map_or(0, |m| m.len()),
        dir_size(&data_dir.join("accounts")),
        dir_size(data_dir),
    )
}

/// Total size of a directory tree (0 when missing/unreadable).
fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(read) = std::fs::read_dir(path) {
        for entry in read.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(m) = entry.metadata() {
                total += m.len();
            }
        }
    }
    total
}

/// Human-readable byte size.
fn fmt_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Args;

    /// A scratch directory tree under the system temp dir,
    /// removed again when the test ends.
    struct TempTree(std::path::PathBuf);

    impl TempTree {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("whatshaven-settings-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, rel: &str, bytes: usize) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![0u8; bytes]).unwrap();
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The switch row's painted label column is the floored
    /// width its height is budgeted for: at a 232 px row the
    /// unfloored reserve would leave a 24 px sliver, and at
    /// a wide row the reserve rules unchanged.
    #[test]
    fn switch_label_rect_uses_the_floored_label_width() {
        let narrow = egui::Rect::from_min_max(Pos2::new(44.0, 32.0), Pos2::new(276.0, 112.0));
        let label_w = (narrow.width() - 208.0).max(120.0);
        assert_eq!(switch_label_rect(narrow, label_w).width(), 120.0);
        let wide = egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(680.0, 80.0));
        let label_w = (wide.width() - 208.0).max(120.0);
        assert_eq!(switch_label_rect(wide, label_w).width(), 472.0);
    }

    #[test]
    fn choice_row_stacks_below_the_side_by_side_fit() {
        assert!(choice_row_stacks(232.0));
        assert!(choice_row_stacks(335.0));
        assert!(!choice_row_stacks(336.0));
        assert!(!choice_row_stacks(550.0));
        assert!(!choice_row_stacks(1440.0));
    }

    #[test]
    fn single_control_row_stacks_when_the_control_reaches_the_title() {
        // The About version-check row at the minimum
        // window: title 101.4 + gap 8 + button 134 over a
        // 232 row.
        assert!(single_control_row_stacks(232.0, 101.4, 134.0));
        assert!(!single_control_row_stacks(592.0, 101.4, 134.0));
    }

    #[test]
    fn two_button_row_stacks_when_the_control_reaches_the_label() {
        // The widest privacy pair (value plus exceptions,
        // measured at 292) stacks at the minimum row and
        // sits beside the label at desktop widths.
        assert!(two_button_row_stacks(232.0, 292.0));
        assert!(two_button_row_stacks(400.0, 292.0));
        assert!(!two_button_row_stacks(592.0, 292.0));
        // A lone value button never stacks.
        assert!(!two_button_row_stacks(232.0, 100.0));
    }

    #[test]
    fn two_button_pair_splits_when_wider_than_the_row() {
        // The Indonesian exception-list pair
        // (152.1 + 8 + 132.9 = 293.0) is wider than the
        // 232 minimum row and must split; the English
        // contacts pair (239.7) splits too; a pair that
        // fits the row stays on one line.
        assert!(two_button_pair_splits(232.0, 293.0));
        assert!(two_button_pair_splits(232.0, 239.7));
        assert!(!two_button_pair_splits(232.0, 200.0));
        assert!(!two_button_pair_splits(592.0, 293.0));
    }

    #[test]
    fn wrapped_text_stacks_below_the_column_fit() {
        assert!(wrapped_text_stacks(232.0));
        assert!(wrapped_text_stacks(419.0));
        assert!(!wrapped_text_stacks(420.0));
        assert!(!wrapped_text_stacks(592.0));
    }

    #[test]
    fn business_day_stacks_below_the_single_line_fit() {
        // The minimum window's 232 px row stacks, so the
        // close field stays inside the card; a desktop
        // row keeps the single line.
        assert!(business_day_stacks(232.0));
        assert!(business_day_stacks(359.0));
        assert!(!business_day_stacks(360.0));
        assert!(!business_day_stacks(592.0));
    }

    #[test]
    fn dir_size_sums_files_across_nested_dirs() {
        let tree = TempTree::new("dir-size");
        tree.write("a.bin", 10);
        tree.write("sub/b.bin", 20);
        tree.write("sub/deep/c.bin", 30);
        assert_eq!(dir_size(&tree.0), 60);
        assert_eq!(dir_size(&tree.0.join("sub")), 50);
    }

    #[test]
    fn dir_size_of_an_empty_or_missing_dir_is_zero() {
        let tree = TempTree::new("dir-size-empty");
        assert_eq!(dir_size(&tree.0), 0);
        assert_eq!(dir_size(&tree.0.join("not-there")), 0);
    }

    #[test]
    fn measure_storage_splits_archive_accounts_and_the_whole_tree() {
        let tree = TempTree::new("measure");
        tree.write("archive.db", 100);
        tree.write("accounts/one/session.bin", 40);
        tree.write("accounts/two.bin", 2);
        tree.write("logs.txt", 7);
        let (archive, accounts, total) = measure_storage(&tree.0);
        assert_eq!(archive, 100, "the archive database file alone");
        assert_eq!(accounts, 42, "the linked-accounts tree");
        assert_eq!(total, 149, "everything under the data dir");
        assert_eq!(total - archive - accounts, 7, "what the page reports as other data");
    }

    #[test]
    fn measure_storage_of_a_missing_dir_is_all_zero() {
        let missing = std::env::temp_dir().join("whatshaven-settings-test-not-a-dir");
        assert_eq!(measure_storage(&missing), (0, 0, 0));
    }

    fn result_ids(query: &str) -> Vec<(&'static str, &'static str)> {
        settings_search_results(query).into_iter().map(|(tab, id, _)| (tab, id)).collect()
    }

    #[test]
    fn search_matches_by_title_and_by_haystack_only_keywords() {
        assert!(result_ids("theme").contains(&("Appearance", "appearance.theme")));
        // "nord" is in no title; it only exists in the Theme
        // row's keyword haystack.
        assert!(result_ids("nord").contains(&("Appearance", "appearance.theme")));
        // Matching trims the query and ignores case.
        assert!(result_ids("  NoRd ").contains(&("Appearance", "appearance.theme")));
    }

    #[test]
    fn search_finds_the_new_privacy_rows() {
        assert!(result_ids("call adds").contains(&("Privacy & Security", "privacy.call_adds")));
        assert!(result_ids("defense").contains(&("Privacy & Security", "privacy.defense_mode")));
        assert!(result_ids("status privacy")
            .contains(&("Privacy & Security", "privacy.status_privacy")));
        assert!(result_ids("audience").contains(&("Privacy & Security", "privacy.status_privacy")));
    }

    #[test]
    fn removed_contributors_row_is_not_searchable() {
        // The About page dropped its Contributors row (it
        // repeated the Repository link), but the registry
        // entry stayed behind: search offered a result whose
        // activation switched the page and armed a highlight
        // for a row that does not exist. The entry is gone;
        // the queries that used to find it, in both
        // languages, must not surface it.
        for query in ["contributors", "kontributor", "solo project"] {
            assert!(
                !result_ids(query).iter().any(|(_, id)| *id == "about.contributors"),
                "the removed row must not surface for {query:?}"
            );
        }
    }

    #[test]
    fn every_registry_entry_is_painted_by_a_page() {
        // The registry's contract (see SettingEntry): entries
        // exist only for rows the pages actually render, and
        // a search activation highlights the row through the
        // id the page paints. An entry no page paints is a
        // dead result: the jump switches the page and arms a
        // highlight nothing ever shows or consumes. The
        // painted ids live in the page sources (the Shortcuts
        // page paints the ids from the SHORTCUTS table, so
        // that file is part of the corpus).
        let corpus = concat!(
            include_str!("about.rs"),
            include_str!("appearance.rs"),
            include_str!("blocked.rs"),
            include_str!("business.rs"),
            include_str!("chats.rs"),
            include_str!("notifications.rs"),
            include_str!("privacy.rs"),
            include_str!("shortcuts.rs"),
            include_str!("storage.rs"),
            include_str!("../shortcuts.rs"),
        );
        for entry in SETTINGS_REGISTRY {
            let quoted = format!("\"{}\"", entry.id);
            assert!(
                corpus.contains(&quoted),
                "registry entry {} is painted by no settings page",
                entry.id
            );
        }
    }

    #[test]
    fn removed_feature_switches_are_not_searchable() {
        // The Features switch rows are gone (the features
        // are built in), so their registry entries went
        // with them; the queries that used to find the
        // switches must not surface them. The GIF search
        // rows went with the feature itself, so its switch
        // query must not surface anything either.
        for (query, id) in
            [("markdown", "export-chat"), ("stickers", "stickers"), ("gif search", "giphy")]
        {
            assert!(
                !result_ids(query).iter().any(|(_, found)| *found == id),
                "the removed switch must not surface for {query:?}"
            );
        }
    }

    #[test]
    fn removed_dynamic_color_is_not_searchable() {
        // The Dynamic color card is gone (appearance is
        // theme-based, with no user seed), and its registry
        // entry and locale keys went with it.
        for query in ["dynamic color", "warna dinamis"] {
            assert!(
                !result_ids(query).iter().any(|(_, id)| *id == "appearance.dynamic_color"),
                "the removed setting must not surface for {query:?}"
            );
        }
    }

    #[test]
    fn search_requires_every_token_to_match() {
        assert!(result_ids("dark light").contains(&("Appearance", "appearance.theme")));
        assert!(result_ids("dark zzznomatch").is_empty());
        assert!(result_ids("zzznomatch").is_empty());
        assert!(result_ids("").is_empty());
        assert!(result_ids("   ").is_empty());
    }

    #[test]
    fn removed_title_bar_setting_is_not_searchable() {
        // The Custom title bar toggle was a dead control: its
        // field was read nowhere, it never reached the settings
        // document, and the window always used the system
        // decorations. The row and this registry entry were
        // removed together; these are the queries that used to
        // find it.
        for query in ["custom title bar", "titlebar", "bilah judul kustom", "window controls"] {
            assert!(
                !result_ids(query).iter().any(|(_, id)| *id == "appearance.title_bar"),
                "the removed setting must not surface for {query:?}"
            );
        }
        assert!(result_ids("titlebar").is_empty());
        assert!(result_ids("bilah judul kustom").is_empty());
    }

    #[test]
    fn open_setting_switches_the_page_and_arms_the_highlight() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here and wants the plain demo shell.
        app.live = None;
        app.live_mode = false;
        app.settings_search = "gelap".to_owned();
        app.open_setting("Appearance", "appearance.theme", 2.5);
        assert_eq!(app.settings_tab, "Appearance");
        assert!(app.settings_page_open);
        let hl = app.settings_highlight.expect("the jump arms a highlight");
        assert_eq!(hl.id, "appearance.theme");
        assert_eq!(hl.started, 2.5);
        assert!(hl.scroll);
        assert!(app.settings_search.is_empty(), "the search field clears after a jump");
    }

    #[test]
    fn panel_rows_carry_the_native_order_and_real_destinations() {
        // The native panel's rows, in its order: Profile
        // opens the profile editor (no page tab), Account and
        // Privacy land on the Privacy & Security page (its
        // account group and its blocked / disappearing rows),
        // Chats, Notifications and Keyboard shortcuts land on
        // their pages, and Help and feedback lands on About.
        let ids: Vec<&str> = SETTINGS_PANEL_ROWS.iter().map(|r| r.id).collect();
        assert_eq!(
            ids,
            ["profile", "account", "privacy", "chats", "notifications", "shortcuts", "help"]
        );
        let tabs: Vec<Option<&str>> = SETTINGS_PANEL_ROWS.iter().map(|r| r.tab).collect();
        assert_eq!(
            tabs,
            [
                None,
                Some("Privacy & Security"),
                Some("Privacy & Security"),
                Some("Chats"),
                Some("Notifications"),
                Some("Shortcuts"),
                Some("About"),
            ]
        );
        // Every destination is a page the settings shell can
        // actually render.
        for row in SETTINGS_PANEL_ROWS {
            if let Some(tab) = row.tab {
                assert!(
                    panel_items("Settings").contains(&tab),
                    "{} is not a settings page",
                    row.id
                );
            }
        }
    }

    #[test]
    fn panel_search_filters_rows_by_title_and_subtitle() {
        assert_eq!(panel_rows_for_query("").len(), SETTINGS_PANEL_ROWS.len());
        assert_eq!(panel_rows_for_query("   ").len(), SETTINGS_PANEL_ROWS.len());
        let ids = |q: &str| -> Vec<&str> { panel_rows_for_query(q).iter().map(|r| r.id).collect() };
        // By title.
        assert_eq!(ids("keyboard"), ["shortcuts"]);
        assert_eq!(ids("profile"), ["profile"]);
        // By subtitle only: "blocked" appears in no title.
        assert_eq!(ids("blocked"), ["privacy"]);
        assert_eq!(ids("wallpaper"), ["chats"]);
        // Every token must match, and matching ignores case.
        assert_eq!(ids("Help Center"), ["help"]);
        assert!(ids("profile zzznomatch").is_empty());
    }

    #[test]
    fn version_label_is_the_release_version_only() {
        // No build code folded into the patch slot, no hash:
        // the label is exactly the workspace version the
        // updater compares against.
        assert_eq!(version_label(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn removed_build_row_is_not_searchable() {
        // The permanent Build row (commit, build kind, target
        // triple) was removed from the About page; build detail
        // lives in the debug bundle export and the report
        // flows. Its registry entry went with it, so the
        // queries that used to find it find nothing.
        for query in ["build", "git commit", "channel platform"] {
            assert!(
                !result_ids(query).iter().any(|(_, id)| *id == "about.build"),
                "the removed row must not surface for {query:?}"
            );
        }
    }
}
