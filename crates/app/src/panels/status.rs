//! Updates screen: the status surface. Its structure follows
//! the reference layout in every mode: the title with its
//! kebab and outline plus circle, a My Status row (my avatar
//! with an add badge, the row title, and a subtitle that
//! reflects the real state), a "Recent updates" section, and
//! the feed of other people's statuses under it, split into
//! recent and viewed like the reference client, with muted
//! authors filed behind the one Hidden row and its Show
//! action. In two-pane mode the right side is the Status
//! destination's own share placeholder, not the generic
//! conversation placeholder.
//!
//! What is real here is dictated by how statuses move: the
//! pinned protocol library posts text, photo and video
//! statuses and revokes them (`BackendCommand::PostTextStatus`,
//! `PostMediaStatus`, `DeleteStatus`), and received statuses
//! arrive with the message flow (live, and redelivered by
//! history sync at link time) as `StatusReceived` events.
//! There is no fetch for a status in the library, so the feed
//! is exactly what arrived while linked
//! (plus what history sync still held), kept for this session
//! only, and a status expires out of it 24 hours after it was
//! posted. Nothing is fabricated: an account whose contacts
//! posted nothing sees the honest empty state.
//!
//! Layout: on desktop the screen is a left list panel in the
//! Starred / Calls family (see `App::list_panel`), with the
//! conversation placeholder in the right pane. In single-pane
//! modes (portrait included) this content is the top section
//! of the combined Updates surface (portrait.rs), over the
//! Channels section. The viewer is a full-screen overlay in
//! the media viewer's family, opened from a feed row or from
//! My Status.

use crate::state::upsert_status;
use crate::state::{App, Notice, PhotoFetchState, StagedStatusMedia, StatusEntry, StatusViewer};
use crate::theme::{rgb, SP_1, SP_1_5, SP_2, SP_3, SP_4};
use eframe::egui::{self, Align2, CornerRadius, FontId, Margin, Pos2, RichText, Sense, Vec2};

/// The portrait status card's size: the phone client's
/// tall card, wide enough for three across a phone width
/// with the row's gaps.
const STATUS_CARD_W: f32 = 104.0;
const STATUS_CARD_H: f32 = 156.0;

/// The status card's corner radius.
const STATUS_CARD_RADIUS: f32 = 16.0;

/// The status card's avatar radius: the ringed disc near
/// the card's top, at the phone client's proportion.
const STATUS_CARD_AVATAR_R: f32 = 21.0;

/// A status's lifetime: it leaves the feed 24 hours after it
/// was posted.
const STATUS_LIFETIME_SECS: i64 = 24 * 3600;

/// One feed section label: the reference panel's small
/// uppercase section language ("RECENT UPDATES", "VIEWED
/// UPDATES", "HIDDEN"), not a sentence-case header.
fn section_label(ui: &mut egui::Ui, t: core::theme::Tokens, key: &str) {
    ui.label(
        RichText::new(crate::i18n::t(key).to_uppercase())
            .font(crate::theme::semibold(12.0))
            .color(rgb(t.text_secondary)),
    );
}

/// The background a text status post carries, as an ARGB
/// word: the house green. The backend stamps the same value
/// on the wire (its own copy lives with the post path); this
/// one colors the locally applied demo post's stage.
const TEXT_STATUS_BACKGROUND_ARGB: u32 = 0xFF00_A884;

/// One feed row's display data, gathered before painting so
/// the row pass holds no borrow of the app while it clicks.
/// What one status media pick attempt did, so a caller can
/// react: the header opens the composer for a staged file
/// and for a refusal (the composer is where the refusal
/// renders), while a cancelled dialog changes nothing and
/// stays silent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusPickOutcome {
    Staged,
    Refused,
    Cancelled,
}

struct FeedRow {
    /// The author's JID.
    author_jid: String,
    /// The author's display name.
    name: String,
    /// The author's newest status's preview line.
    preview: String,
    /// The author's newest status's timestamp.
    latest: i64,
    /// How many statuses the author has in the feed.
    count: usize,
    /// How many of them are still unviewed.
    unviewed: usize,
    /// Index into the author's run (oldest first) the viewer
    /// opens at: the first unviewed status, or the first.
    open_index: usize,
    /// The author is muted: their row files under the feed's
    /// Muted section instead of Recent or Viewed.
    muted: bool,
}

/// What one feed row interaction asked for.
enum FeedRowAction {
    /// Nothing.
    None,
    /// Open the author's run in the viewer.
    Open,
    /// Flip the author's status mute.
    ToggleMute,
}
/// The status create menu (Photos & videos, Text): the
/// panel header's outline plus, the portrait Add status
/// card and the portrait compose FAB all open this same
/// menu, same entries, same order. The picks land in the
/// flags and the caller applies them with
/// `App::open_status_create`.
pub(crate) fn status_create_menu(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    anchor: &egui::Response,
    media: &mut bool,
    composer: &mut bool,
) {
    egui::Popup::menu(anchor)
        .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
        .width(220.0)
        .show(|ui| {
            if crate::widgets::menu_item_icon(
                ui,
                t,
                None,
                &crate::i18n::t("updates.menu_photos_videos"),
                None,
            )
            .clicked()
            {
                *media = true;
                ui.close();
            }
            if crate::widgets::menu_item_icon(
                ui,
                t,
                None,
                &crate::i18n::t("updates.menu_text"),
                None,
            )
            .clicked()
            {
                *composer = true;
                ui.close();
            }
        });
    crate::anim::stock_popup_enter(
        ui.ctx(),
        egui::Popup::default_response_id(anchor),
        anchor.rect.center(),
    );
}

impl App {
    /// The Updates screen: a left list panel with the
    /// conversation placeholder beside it in two-pane mode,
    /// the same content full-screen in single-pane modes,
    /// and in portrait the phone client's combined surface
    /// takes over (see `draw_updates_portrait` in
    /// portrait.rs: the Status section over the Channels
    /// section, one scroll).
    pub(crate) fn draw_updates(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        if self.shell.portrait {
            self.draw_updates_portrait(root);
            return;
        }
        if self.shell.single_pane {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(rgb(t.bg_panel))
                        .inner_margin(Margin::symmetric(16, 10)),
                )
                .show(root, |ui| {
                    // The content renders its rows directly
                    // with no scroll of its own, so the
                    // single-pane surface wraps it in the
                    // panel-edge vertical scroll the other
                    // list panels use: without it a feed
                    // taller than the window leaves its lower
                    // rows unreachable.
                    crate::widgets::show_scroll_area_at_panel_edge(
                        ui,
                        "updates_single_pane",
                        egui::ScrollArea::vertical().auto_shrink([false, false]),
                        |ui| self.updates_content(ui, false),
                    );
                });
            return;
        }
        let panel = self.list_panel(root);
        let panel = panel
            .frame(
                egui::Frame::new()
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::symmetric(crate::theme::LIST_PANEL_INSET_X, 8)),
            )
            .show(root, |ui| self.updates_content(ui, true));
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
        self.draw_status_placeholder(root);
    }

    /// The Status destination's own right side, per the native
    /// catalogue: the grey status glyph, the "Share status"
    /// title and one subtitle line, nothing else. Creation
    /// lives in the panel header's plus menu, not here. The
    /// surface is the right side's ladder rung (the rail
    /// token), not the chat ground.
    fn draw_status_placeholder(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.30).max(0.0));
                    // The bare extracted raster pictogram, no
                    // disc, at its native display size (NUI-9).
                    let (glyph_rect, _) =
                        ui.allocate_exact_size(Vec2::new(83.0, 78.0), Sense::hover());
                    crate::empty_states::paint_pictogram(
                        ui,
                        crate::empty_states::Pictogram::Status,
                        glyph_rect,
                    );
                    ui.add_space(SP_3);
                    ui.label(
                        RichText::new(crate::i18n::t("updates.share_title"))
                            .size(28.0)
                            .color(rgb(t.text_primary)),
                    );
                    ui.add_space(SP_1);
                    ui.label(
                        RichText::new(crate::i18n::t("updates.share_subtitle"))
                            .size(14.0)
                            .color(rgb(t.text_secondary)),
                    );
                });
            },
        );
    }

    /// The Updates content, shared by the panel and the
    /// portrait combined surface's Status section: title, My
    /// Status row, then the feed grouped by author under
    /// Recent updates / Viewed headers, or the feed's empty
    /// state. The title is the panel-header semibold 19 on
    /// both surfaces, the reference client's panel header
    /// treatment.
    pub(crate) fn updates_content(&mut self, ui: &mut egui::Ui, _panel: bool) {
        let t = self.tokens();
        let now = self.status_now();
        self.prune_statuses();
        // Header: the shared panel treatment (destination
        // title at semibold 22), the kebab, and the outline
        // plus circle, the reference panel's construction. The
        // plus opens the native create menu (Photos & videos,
        // Text); the kebab carries Status privacy alone, which
        // lives on the Settings privacy page.
        let mut header_composer = false;
        let mut header_media = false;
        let mut header_privacy = false;
        ui.horizontal(|ui| {
            crate::widgets::panel_title(ui, t, &crate::i18n::t("updates.title"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let plus = crate::widgets::outline_plus_circle_response(
                    ui,
                    t,
                    "status_header_plus",
                    &crate::i18n::t("updates.composer_title"),
                );
                status_create_menu(ui, t, &plus, &mut header_media, &mut header_composer);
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
                            Some(crate::icons::Icon::Lock),
                            &crate::i18n::t("updates.status_privacy"),
                            None,
                        )
                        .clicked()
                        {
                            header_privacy = true;
                            ui.close();
                        }
                    });
                crate::anim::stock_popup_enter(
                    ui.ctx(),
                    egui::Popup::default_response_id(&kebab),
                    kebab.rect.center(),
                );
            });
        });
        self.open_status_create(header_media, header_composer);
        if header_privacy {
            // Status privacy lives on the Settings privacy
            // page: land there, not on the Settings root.
            self.shell.screen = crate::state::Screen::Settings;
            self.settings.settings_tab = "Privacy & Security";
            self.shell.settings_page_open = true;
            self.shell.settings_dest_open = true;
            self.shell.conversation_open = false;
        }
        ui.add_space(SP_2);
        // The My Status row: my avatar with the add badge, the
        // title, and the state subtitle. The badge zone opens
        // the composer; the rest of the row opens my statuses
        // in the viewer when I have any, and the composer when
        // I have none (the reference client's split).
        let mut open_composer = false;
        let mut open_mine = false;
        let mut open_privacy = false;
        {
            // The My Status row is a shared list row, on the
            // shared grid like every other panel row.
            let row = crate::widgets::list_row_std(ui, t, "my_status_row", false, Sense::click());
            let rect = row.rect;
            let resp = &row.response;
            let painter = ui.painter();
            let avatar_center = row.avatar_center();
            crate::profile::paint_my_avatar_disc(
                painter,
                avatar_center,
                crate::widgets::AVATAR_R,
                &self.panels.my_profile,
                t,
            );
            // The ring: my newest status is unexpired, so the
            // avatar wears the status ring like the reference
            // client's.
            if !self.panels.updates.mine.is_empty() {
                painter.circle_stroke(
                    avatar_center,
                    crate::widgets::AVATAR_R + 2.5,
                    egui::Stroke::new(2.0, rgb(t.accent)),
                );
            }
            // The add badge: a near-white disc on the avatar's
            // lower right with a dark plus, the native badge's
            // measured colors (#FAFAFA disc, near-black glyph),
            // ringed in the panel color so it reads as sitting
            // on the avatar, not beside it.
            let badge_center = avatar_center + Vec2::new(17.0, 17.0);
            painter.circle_filled(badge_center, 10.0, rgb(t.bg_panel));
            painter.circle_filled(badge_center, 8.5, egui::Color32::from_rgb(250, 250, 250));
            crate::icons::draw(
                painter,
                crate::icons::Icon::Plus,
                badge_center,
                crate::icons::SIZE_BADGE,
                egui::Color32::from_rgb(18, 18, 18),
                egui::Color32::from_rgb(250, 250, 250),
            );
            let text_left = row.text_left();
            // The Privacy pill at the row's right edge, the
            // native list area's trailing control: a lock glyph
            // and the Privacy label on a quiet filled pill,
            // routing to the same Status privacy destination
            // as the header kebab. Its width comes off the
            // subtitle's ellipsis budget.
            let pill_label = crate::i18n::t("updates.privacy_pill");
            let pill_font = crate::theme::medium(13.0);
            let pill_text_w = painter
                .layout_no_wrap(pill_label.clone(), pill_font.clone(), rgb(t.text_primary))
                .size()
                .x;
            let pill_w = 12.0 + 14.0 + 5.0 + pill_text_w + 12.0;
            let pill_rect = egui::Rect::from_min_size(
                Pos2::new(rect.right() - 8.0 - pill_w, rect.center().y - 14.0),
                Vec2::new(pill_w, 28.0),
            );
            painter.text(
                Pos2::new(text_left, rect.top() + crate::widgets::TITLE_DY),
                Align2::LEFT_CENTER,
                crate::i18n::t("updates.my_status"),
                crate::theme::medium(17.0),
                rgb(t.text_primary),
            );
            let subtitle = crate::widgets::ellipsize(
                ui,
                &self.my_status_subtitle(),
                FontId::proportional(14.0),
                (rect.right() - 16.0 - pill_w - text_left).max(0.0),
            );
            painter.text(
                Pos2::new(text_left, rect.top() + crate::widgets::SNIPPET_DY),
                Align2::LEFT_CENTER,
                subtitle,
                FontId::proportional(14.0),
                rgb(t.text_secondary),
            );
            painter.rect_filled(pill_rect, CornerRadius::same(14), rgb(t.bg_search));
            crate::icons::draw(
                painter,
                crate::icons::Icon::Lock,
                Pos2::new(pill_rect.left() + 19.0, pill_rect.center().y),
                14.0,
                rgb(t.text_primary),
                rgb(t.bg_search),
            );
            painter.text(
                Pos2::new(pill_rect.left() + 31.0, pill_rect.center().y),
                Align2::LEFT_CENTER,
                pill_label,
                pill_font,
                rgb(t.text_primary),
            );
            let pointer_pos = resp.interact_pointer_pos();
            if row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if let Some(pos) = pointer_pos {
                    // The pill is its own control inside the
                    // row's bounds; the badge zone always opens
                    // the composer; the rest of the row opens
                    // the viewer, or the composer when there is
                    // nothing of mine to view yet.
                    if pill_rect.contains(pos) {
                        open_privacy = true;
                    } else if pos.x < rect.left() + 64.0 || self.panels.updates.mine.is_empty() {
                        open_composer = true;
                    } else {
                        open_mine = true;
                    }
                }
            }
        }
        if open_composer {
            self.panels.updates.composer_open = true;
            self.panels.updates.error = None;
        }
        if open_mine {
            self.open_status_viewer(None, true, 0);
        }
        if open_privacy {
            // The pill takes the header kebab's Status privacy
            // route: the Settings privacy page, not the root.
            self.shell.screen = crate::state::Screen::Settings;
            self.settings.settings_tab = "Privacy & Security";
            self.shell.settings_page_open = true;
            self.shell.settings_dest_open = true;
            self.shell.conversation_open = false;
        }
        ui.add_space(SP_3);
        // The feed, grouped by author. Recent holds the
        // authors with anything unviewed; Viewed the rest.
        let rows = self.feed_rows();
        if rows.is_empty() {
            section_label(ui, t, "updates.recent");
            crate::widgets::empty_state(ui, t, &crate::i18n::t("updates.empty"));
            return;
        }
        let mut header_shown = false;
        let mut open: Option<(String, usize)> = None;
        let mut mute_toggle: Option<String> = None;
        for row in rows.iter().filter(|r| !r.muted && r.unviewed > 0) {
            if !header_shown {
                section_label(ui, t, "updates.recent");
                header_shown = true;
            }
            match self.feed_row(ui, row, now) {
                FeedRowAction::Open => open = Some((row.author_jid.clone(), row.open_index)),
                FeedRowAction::ToggleMute => mute_toggle = Some(row.author_jid.clone()),
                FeedRowAction::None => {}
            }
        }
        let mut viewed_header_shown = false;
        for row in rows.iter().filter(|r| !r.muted && r.unviewed == 0) {
            if !viewed_header_shown {
                ui.add_space(SP_3);
                section_label(ui, t, "updates.viewed");
                viewed_header_shown = true;
            }
            match self.feed_row(ui, row, now) {
                FeedRowAction::Open => open = Some((row.author_jid.clone(), row.open_index)),
                FeedRowAction::ToggleMute => mute_toggle = Some(row.author_jid.clone()),
                FeedRowAction::None => {}
            }
        }
        // Muted authors file behind the one Hidden row, like
        // the reference client: the row carries the green Show
        // action, and the muted rows themselves appear only
        // once it is used (Show becomes Hide while expanded).
        // Muted updates never surface as recent or carry the
        // unviewed ring there.
        let muted_rows: Vec<&FeedRow> = rows.iter().filter(|r| r.muted).collect();
        if !muted_rows.is_empty() {
            ui.add_space(SP_3);
            let mut toggle_muted = false;
            ui.horizontal(|ui| {
                // The Hidden row's own label stays sentence
                // case at row size: in the reference only the
                // Recent and Viewed section labels are
                // uppercase; Hidden reads as a plain row label
                // beside its green Show action (critique pass
                // 3, measured on the native zoom crop).
                ui.label(
                    RichText::new(crate::i18n::t("updates.hidden"))
                        .size(14.0)
                        .color(rgb(t.text_secondary)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let action = crate::i18n::t(if self.panels.updates.muted_expanded {
                        "updates.hide"
                    } else {
                        "updates.show"
                    });
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(action.to_uppercase())
                                    .font(crate::theme::medium(13.0))
                                    .color(rgb(t.accent)),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        toggle_muted = true;
                    }
                });
            });
            if toggle_muted {
                self.panels.updates.muted_expanded = !self.panels.updates.muted_expanded;
            }
            if self.panels.updates.muted_expanded {
                for row in muted_rows {
                    match self.feed_row(ui, row, now) {
                        FeedRowAction::Open => {
                            open = Some((row.author_jid.clone(), row.open_index));
                        }
                        FeedRowAction::ToggleMute => {
                            mute_toggle = Some(row.author_jid.clone());
                        }
                        FeedRowAction::None => {}
                    }
                }
            }
        }
        if let Some(author) = mute_toggle {
            let muted = !self.panels.updates.status_muted.contains(&author);
            self.set_status_muted(&author, muted);
        }
        if let Some((author, index)) = open {
            self.open_status_viewer(Some(author), false, index);
        }
    }

    /// Applies a status create-menu pick: Text opens the
    /// composer; Photos & videos runs the media picker and
    /// opens the composer once a photo or video is staged,
    /// or when the pick is refused, so the refusal renders.
    pub(crate) fn open_status_create(&mut self, media: bool, composer: bool) {
        if composer {
            self.panels.updates.composer_open = true;
            self.panels.updates.error = None;
        }
        if media {
            // While a post is in flight the composer sits in
            // its posting state; staging another file here
            // would swap the media under that post, so the
            // header pick waits for the post to settle (the
            // composer's own pick is guarded the same way).
            if !self.panels.updates.posting {
                match self.pick_status_media() {
                    StatusPickOutcome::Staged => {
                        self.panels.updates.composer_open = true;
                    }
                    StatusPickOutcome::Refused => {
                        // The refusal renders inside the
                        // composer; open it with the error
                        // intact instead of leaving the error
                        // set where nothing paints it.
                        self.panels.updates.composer_open = true;
                    }
                    StatusPickOutcome::Cancelled => {}
                }
            }
        }
    }

    /// The portrait Updates surface's Status section: the
    /// phone client's anatomy, a horizontal row of tall
    /// cards under the section title. My own newest status
    /// leads when I have one, then the Add status card,
    /// then one card per author (unviewed first, then
    /// viewed, then muted, newest first inside each class:
    /// the feed's own grouping, laid out as cards).
    /// `query` is the surface's one search text; authors
    /// filter by name. With no feed the Add card stands
    /// over the section's honest empty note.
    pub(crate) fn updates_status_section_portrait(&mut self, ui: &mut egui::Ui, query: &str) {
        let t = self.tokens();
        self.prune_statuses();
        ui.label(
            RichText::new(crate::i18n::t("updates.title"))
                .font(crate::theme::semibold(19.0))
                .color(rgb(t.text_primary)),
        );
        ui.add_space(SP_2);
        let rows = self.feed_rows();
        let query = query.trim().to_lowercase();
        let mut open: Option<(String, usize)> = None;
        let mut mute_toggle: Option<String> = None;
        let mut create_media = false;
        let mut create_text = false;
        egui::ScrollArea::horizontal()
            .id_salt("updates_status_cards")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SP_2;
                    if !self.panels.updates.mine.is_empty() && self.my_status_card(ui) {
                        self.open_status_viewer(None, true, 0);
                    }
                    self.add_status_card(ui, &mut create_media, &mut create_text);
                    let ordered = rows
                        .iter()
                        .filter(|r| !r.muted && r.unviewed > 0)
                        .chain(rows.iter().filter(|r| !r.muted && r.unviewed == 0))
                        .chain(rows.iter().filter(|r| r.muted));
                    for row in ordered {
                        if !query.is_empty() && !row.name.to_lowercase().contains(&query) {
                            continue;
                        }
                        match self.status_card(ui, row) {
                            FeedRowAction::Open => {
                                open = Some((row.author_jid.clone(), row.open_index));
                            }
                            FeedRowAction::ToggleMute => {
                                mute_toggle = Some(row.author_jid.clone());
                            }
                            FeedRowAction::None => {}
                        }
                    }
                });
            });
        if rows.is_empty() {
            ui.add_space(SP_2);
            ui.label(
                RichText::new(crate::i18n::t("updates.empty"))
                    .size(13.0)
                    .color(rgb(t.text_secondary)),
            );
        }
        self.open_status_create(create_media, create_text);
        if let Some(author) = mute_toggle {
            let muted = !self.panels.updates.status_muted.contains(&author);
            self.set_status_muted(&author, muted);
        }
        if let Some((author, index)) = open {
            self.open_status_viewer(Some(author), false, index);
        }
    }

    /// One author card in the portrait Status row: the
    /// author's newest status as the cover, the ringed
    /// avatar near the top (the accent ring while anything
    /// is unviewed, the faint ring once viewed, the feed
    /// rows' split), and the author's name at the bottom.
    /// Clicking opens the viewer at the row's open index;
    /// the context menu carries the feed row's mute toggle.
    fn status_card(&mut self, ui: &mut egui::Ui, row: &FeedRow) -> FeedRowAction {
        let t = self.tokens();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(STATUS_CARD_W, STATUS_CARD_H),
            Sense::click(),
        );
        let entry = self
            .panels
            .updates
            .feed
            .iter()
            .filter(|e| e.status.author_jid == row.author_jid)
            .max_by_key(|e| e.status.timestamp)
            .cloned();
        let dark_cover = match &entry {
            Some(entry) => self.status_card_cover(ui, entry, rect),
            None => {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(STATUS_CARD_RADIUS as u8),
                    rgb(t.bg_panel_alt),
                );
                false
            }
        };
        let painter = ui.painter().with_clip_rect(rect);
        let center = Pos2::new(rect.center().x, rect.top() + 44.0);
        let ring = if row.unviewed > 0 && !row.muted {
            rgb(t.accent)
        } else {
            rgb(t.text_faint)
        };
        painter.circle_stroke(center, STATUS_CARD_AVATAR_R + 3.0, egui::Stroke::new(2.5, ring));
        crate::widgets::paint_avatar(
            &painter,
            center,
            STATUS_CARD_AVATAR_R,
            &row.name,
            false,
            (crate::live::jid_id(&row.author_jid) & 0xff) as u8,
        );
        let name_color = if dark_cover {
            egui::Color32::WHITE
        } else {
            rgb(t.text_primary)
        };
        let galley = painter.layout(
            row.name.clone(),
            crate::theme::semibold(13.0),
            name_color,
            rect.width() - 16.0,
        );
        painter.galley(
            Pos2::new(rect.left() + 8.0, rect.bottom() - 8.0 - galley.size().y),
            galley,
            name_color,
        );
        let mut action = FeedRowAction::None;
        resp.context_menu(|ui| {
            let label = crate::i18n::t(if row.muted {
                "updates.unmute"
            } else {
                "updates.mute"
            });
            if ui.button(label).clicked() {
                action = FeedRowAction::ToggleMute;
                ui.close();
            }
        });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            action = FeedRowAction::Open;
        }
        action
    }

    /// The cached poster texture for my newest status,
    /// when one is already decoded: the card paints from
    /// it without touching the entry's media bytes at all,
    /// so a video post's whole file is never copied to
    /// paint a poster that already exists.
    fn my_status_cover_cached(&self) -> Option<egui::TextureHandle> {
        let entry = self.panels.updates.mine.last()?;
        let vid = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &entry.status.id);
        self.media.textures.get(&vid).cloned()
    }

    /// My own card in the portrait Status row: my newest
    /// status as the cover, my avatar near the top, and the
    /// My status label at the bottom. Returns whether the
    /// card was clicked (the caller opens the viewer).
    fn my_status_card(&mut self, ui: &mut egui::Ui) -> bool {
        let t = self.tokens();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(STATUS_CARD_W, STATUS_CARD_H),
            Sense::click(),
        );
        // The cached poster first: my newest status may
        // carry a whole video file in `local_bytes`, and
        // cloning the entry to paint the card copied that
        // file on every frame even when the poster texture
        // was already cached. On a hit the card paints from
        // the texture alone; only a miss takes the cloned
        // path, and the miss decodes (and caches) the
        // thumbnail on the first frame, so the steady state
        // copies nothing.
        let dark_cover = match self.my_status_cover_cached() {
            Some(tex) => {
                paint_cover_image(ui, &tex, rect);
                paint_card_scrim(&ui.painter(), rect);
                true
            }
            None => {
                let entry = self.panels.updates.mine.last().cloned();
                match &entry {
                    Some(entry) => self.status_card_cover(ui, entry, rect),
                    None => {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(STATUS_CARD_RADIUS as u8),
                            rgb(t.bg_panel_alt),
                        );
                        false
                    }
                }
            }
        };
        let painter = ui.painter().with_clip_rect(rect);
        let center = Pos2::new(rect.center().x, rect.top() + 44.0);
        crate::profile::paint_my_avatar_disc(
            &painter,
            center,
            STATUS_CARD_AVATAR_R,
            &self.panels.my_profile,
            t,
        );
        let label_color = if dark_cover {
            egui::Color32::WHITE
        } else {
            rgb(t.text_primary)
        };
        let galley = painter.layout(
            crate::i18n::t("updates.my_status"),
            crate::theme::semibold(13.0),
            label_color,
            rect.width() - 16.0,
        );
        painter.galley(
            Pos2::new(rect.left() + 8.0, rect.bottom() - 8.0 - galley.size().y),
            galley,
            label_color,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// The Add status card that leads the portrait Status
    /// row: my avatar with the add badge (the My Status
    /// row's badge construction) on the panel step, and the
    /// Add status label at the bottom. The card opens the
    /// shared create menu; the picks land in the flags.
    fn add_status_card(&mut self, ui: &mut egui::Ui, media: &mut bool, composer: &mut bool) {
        let t = self.tokens();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(STATUS_CARD_W, STATUS_CARD_H),
            Sense::click(),
        );
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            CornerRadius::same(STATUS_CARD_RADIUS as u8),
            rgb(t.bg_panel_alt),
        );
        let center = Pos2::new(rect.center().x, rect.top() + 44.0);
        crate::profile::paint_my_avatar_disc(
            painter,
            center,
            STATUS_CARD_AVATAR_R,
            &self.panels.my_profile,
            t,
        );
        let badge_center = center + Vec2::new(15.0, 15.0);
        painter.circle_filled(badge_center, 10.5, rgb(t.bg_panel));
        painter.circle_filled(badge_center, 8.5, egui::Color32::from_rgb(250, 250, 250));
        crate::icons::draw(
            painter,
            crate::icons::Icon::Plus,
            badge_center,
            11.0,
            egui::Color32::from_rgb(18, 18, 18),
            egui::Color32::from_rgb(250, 250, 250),
        );
        let galley = painter.layout(
            crate::i18n::t("updates.add_status"),
            crate::theme::semibold(13.0),
            rgb(t.text_primary),
            rect.width() - 16.0,
        );
        painter.galley(
            Pos2::new(rect.left() + 8.0, rect.bottom() - 8.0 - galley.size().y),
            galley,
            rgb(t.text_primary),
        );
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        status_create_menu(ui, t, &resp, media, composer);
    }

    /// Paints one status card's cover into `rect` and
    /// reports whether the cover is dark (a photo, a video
    /// frame, or a coloured text background), which decides
    /// the label colour over it. A media status whose bytes
    /// have not landed gets the plain panel step: there is
    /// no stock imagery to invent a cover from.
    fn status_card_cover(
        &mut self,
        ui: &mut egui::Ui,
        entry: &StatusEntry,
        rect: egui::Rect,
    ) -> bool {
        let t = self.tokens();
        let status = &entry.status;
        if let Some(tex) = self.status_cover_texture(ui, entry) {
            let painter = ui.painter();
            paint_cover_image(ui, &tex, rect);
            paint_card_scrim(&painter, rect);
            return true;
        }
        if status.kind == backend::LiveMessageKind::Text {
            let argb = status.background_argb.unwrap_or(TEXT_STATUS_BACKGROUND_ARGB);
            let painter = ui.painter().with_clip_rect(rect);
            painter.rect_filled(
                rect,
                CornerRadius::same(STATUS_CARD_RADIUS as u8),
                argb_color(argb),
            );
            if !status.body.is_empty() {
                let galley = painter.layout(
                    status.body.clone(),
                    crate::theme::medium(13.0),
                    egui::Color32::WHITE,
                    rect.width() - 20.0,
                );
                let pos = Pos2::new(
                    rect.center().x - galley.size().x / 2.0,
                    rect.center().y - galley.size().y / 2.0 + 18.0,
                );
                painter.galley(pos, galley, egui::Color32::WHITE);
            }
            paint_card_scrim(&painter, rect);
            return true;
        }
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(STATUS_CARD_RADIUS as u8),
            rgb(t.bg_panel_alt),
        );
        false
    }

    /// The cover texture for one status: the decoded photo
    /// or video frame the status itself carries (its full
    /// media bytes when they are already local, else the
    /// embedded thumbnail), decoded into the shared texture
    /// map under the viewer's own id so either surface
    /// reuses it. A photo status with no bytes yet kicks
    /// the same fetch opening the viewer would, so the
    /// cover lands when the download does.
    fn status_cover_texture(
        &mut self,
        ui: &egui::Ui,
        entry: &StatusEntry,
    ) -> Option<egui::TextureHandle> {
        let status = &entry.status;
        let vid = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &status.id);
        if let Some(tex) = self.media.textures.get(&vid) {
            return Some(tex.clone());
        }
        // Each candidate is tried in turn, stopping at the
        // first that decodes: a video posted from this
        // device carries its video bytes in `local_bytes`,
        // which never decodes as a photo, so stopping at
        // the first candidate left the card posterless
        // even though the video thumbnail decodes fine.
        // An empty candidate decodes nothing and is
        // skipped without a wasted attempt.
        let candidates = [
            entry.local_bytes.as_deref(),
            status.photo_thumbnail.as_deref(),
            status.video_thumbnail.as_deref(),
        ];
        for bytes in candidates.into_iter().flatten().filter(|b| !b.is_empty()) {
            if let Some(tex) = crate::media::decode_photo(ui.ctx(), bytes) {
                self.media.textures.insert(vid, tex.clone());
                return Some(tex);
            }
        }
        if matches!(
            status.kind,
            backend::LiveMessageKind::Media {
                media: backend::MediaKind::Photo,
                ..
            }
        ) {
            self.ensure_status_photo_fetch(status);
        }
        None
    }

    /// Mutes or unmutes one status author. In a live session
    /// the account-level app-state action goes through the
    /// backend first, so the mute syncs to the user's other
    /// devices, and the local mirror (which re-files the
    /// author's row under Muted, or back) flips only once the
    /// command has left.
    pub(crate) fn set_status_muted(&mut self, author_jid: &str, muted: bool) {
        // Dispatch first: a dead channel leaves
        // the mirror alone.
        if self.session.live.is_some()
            && !self.send_backend_outcome(backend::BackendCommand::SetStatusMute {
                author_jid: author_jid.to_owned(),
                muted,
            })
        {
            return;
        }
        if muted {
            self.panels.updates.status_muted.insert(author_jid.to_owned());
        } else {
            self.panels.updates.status_muted.remove(author_jid);
        }
    }

    /// A status mute state landed from the account (the
    /// backend's `StatusMuteChanged`): the author was muted
    /// or unmuted on another device, or a full sync reported
    /// the standing state. The session mirror adopts it and
    /// nothing is sent back: the device that made the change
    /// already wrote the app-state action this report came
    /// from.
    pub(crate) fn apply_status_mute_changed(&mut self, author_jid: &str, muted: bool) {
        if muted {
            self.panels.updates.status_muted.insert(author_jid.to_owned());
        } else {
            self.panels.updates.status_muted.remove(author_jid);
        }
    }

    /// One feed row: the author's avatar (ringed while
    /// anything of theirs is unviewed, unless the author is
    /// muted), name, and the newest status's preview with its
    /// age. A click opens the viewer; the row's context menu
    /// carries the author's status mute toggle.
    fn feed_row(&mut self, ui: &mut egui::Ui, row: &FeedRow, now: i64) -> FeedRowAction {
        let t = self.tokens();
        // A feed row is a shared list row, on the shared grid.
        let lrow = crate::widgets::list_row_std(
            ui,
            t,
            ("status_row", row.author_jid.as_str()),
            false,
            Sense::click(),
        );
        let rect = lrow.rect;
        let painter = ui.painter();
        let avatar_center = lrow.avatar_center();
        if row.unviewed > 0 && !row.muted {
            painter.circle_stroke(
                avatar_center,
                crate::widgets::AVATAR_R + 2.5,
                egui::Stroke::new(2.0, rgb(t.accent)),
            );
        }
        crate::widgets::paint_person_avatar(
            painter,
            avatar_center,
            crate::widgets::AVATAR_R,
            &row.name,
            (crate::live::jid_id(&row.author_jid) & 0xff) as u8,
        );
        let text_left = lrow.text_left();
        painter.text(
            Pos2::new(text_left, rect.top() + crate::widgets::TITLE_DY),
            Align2::LEFT_CENTER,
            crate::widgets::ellipsize(
                ui,
                &row.name,
                crate::theme::medium(17.0),
                (rect.right() - 8.0 - text_left).max(0.0),
            ),
            crate::theme::medium(17.0),
            rgb(t.text_primary),
        );
        let age = status_age_label(now, row.latest);
        let subtitle = if row.count > 1 {
            format!("{} · {age}", crate::i18n::tf("updates.count", "count", &row.count.to_string()))
        } else {
            age
        };
        // The " · {subtitle}" suffix is reserved first
        // the chat-list/call-row discipline: the
        // preview ellipsizes to what the row leaves after
        // the composed suffix is measured at its own font,
        // so preview plus suffix never overspend the row.
        let suffix_w = if row.preview.is_empty() {
            0.0
        } else {
            let suffix = format!(" · {subtitle}");
            ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap(suffix, FontId::proportional(14.0), rgb(t.text_secondary)).size().x
            })
        };
        let preview = crate::widgets::ellipsize(
            ui,
            &row.preview,
            FontId::proportional(14.0),
            (rect.right() - 8.0 - text_left - suffix_w).max(0.0),
        );
        painter.text(
            Pos2::new(text_left, rect.top() + crate::widgets::SNIPPET_DY),
            Align2::LEFT_CENTER,
            if preview.is_empty() { subtitle.clone() } else { format!("{preview} · {subtitle}") },
            FontId::proportional(14.0),
            rgb(t.text_secondary),
        );
        let mut action = FeedRowAction::None;
        lrow.response.context_menu(|ui| {
            let label = crate::i18n::t(if row.muted { "updates.unmute" } else { "updates.mute" });
            if ui.button(label).clicked() {
                action = FeedRowAction::ToggleMute;
                ui.close();
            }
        });
        if lrow.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            action = FeedRowAction::Open;
        }
        action
    }

    /// Whether the Updates tab carries its unviewed dot: any
    /// feed status not yet viewed whose author is not muted,
    /// the same split the feed rows draw (recent versus
    /// viewed, muted apart).
    pub(crate) fn updates_has_unviewed(&mut self) -> bool {
        // Only statuses inside their 24-hour lifetime count:
        // an expired entry can still sit in the feed until the
        // next prune, and it must not hold the dot lit for a
        // status the panel itself would no longer show.
        let horizon = self.status_now() - STATUS_LIFETIME_SECS;
        self.panels.updates.feed.iter().any(|entry| {
            entry.status.timestamp > horizon
                && !self.panels.updates.viewed.contains(&entry.status.id)
                && !self.panels.updates.status_muted.contains(&entry.status.author_jid)
        })
    }

    /// The feed grouped for display: one row per author,
    /// authors ordered by their newest status, newest first.
    fn feed_rows(&self) -> Vec<FeedRow> {
        let mut authors: Vec<FeedRow> = Vec::new();
        for entry in &self.panels.updates.feed {
            let status = &entry.status;
            let pos = authors.iter().position(|r| r.author_jid == status.author_jid);
            let idx = match pos {
                Some(i) => i,
                None => {
                    authors.push(FeedRow {
                        author_jid: status.author_jid.clone(),
                        // An unnamed author shows the fallback
                        // person label: the full number for a
                        // number-addressed author, the masked
                        // identifier for a LID.
                        name: status.author_name.clone().unwrap_or_else(|| {
                            crate::live::fallback_person_label(&status.author_jid)
                        }),
                        preview: String::new(),
                        latest: 0,
                        count: 0,
                        unviewed: 0,
                        open_index: 0,
                        muted: self.panels.updates.status_muted.contains(&status.author_jid),
                    });
                    authors.len() - 1
                }
            };
            let row = &mut authors[idx];
            row.count += 1;
            if !self.panels.updates.viewed.contains(&status.id) {
                row.unviewed += 1;
            }
            if status.timestamp >= row.latest {
                row.latest = status.timestamp;
                row.preview = status_preview(status);
            }
        }
        // The viewer's open index is into the author's run
        // oldest first: the first unviewed position.
        for row in &mut authors {
            let run: Vec<&StatusEntry> = self
                .panels
                .updates
                .feed
                .iter()
                .filter(|e| e.status.author_jid == row.author_jid)
                .collect();
            let mut sorted: Vec<&StatusEntry> = run;
            sorted.sort_by_key(|e| e.status.timestamp);
            row.open_index = sorted
                .iter()
                .position(|e| !self.panels.updates.viewed.contains(&e.status.id))
                .unwrap_or(0);
        }
        authors.sort_by_key(|r| std::cmp::Reverse(r.latest));
        authors
    }

    /// The My Status row's subtitle, the row's real state in
    /// one line: the add prompt before anything is posted, the
    /// newest post afterwards (its text, or its caption, or
    /// the media kind's word).
    pub(crate) fn my_status_subtitle(&self) -> String {
        match self.panels.updates.mine.last() {
            Some(entry) => {
                let status = &entry.status;
                if !status.body.trim().is_empty() {
                    status.body.clone()
                } else {
                    status_preview(status)
                }
            }
            None => crate::i18n::t("updates.add_prompt"),
        }
    }

    /// The status timeline's "now": the newest status
    /// timestamp the session has seen, plus the real time
    /// elapsed since it was seen (the clock anchor in
    /// `UpdatesState`). In a live session the anchor tracks
    /// the wall clock through arrivals; in test mode the
    /// scripted timeline ages in its own era.
    pub(crate) fn status_now(&mut self) -> i64 {
        let newest = self
            .panels
            .updates
            .feed
            .iter()
            .chain(self.panels.updates.mine.iter())
            .map(|e| e.status.timestamp)
            .max()
            .unwrap_or(0);
        let instant = std::time::Instant::now();
        match self.panels.updates.clock_anchor {
            Some((anchor_ts, anchor_instant)) if newest <= anchor_ts => {
                anchor_ts + anchor_instant.elapsed().as_secs() as i64
            }
            _ => {
                if newest > 0 {
                    self.panels.updates.clock_anchor = Some((newest, instant));
                }
                newest
            }
        }
    }

    /// Drops statuses past their 24-hour lifetime, read on
    /// the status timeline's own clock.
    pub(crate) fn prune_statuses(&mut self) {
        let horizon = self.status_now() - STATUS_LIFETIME_SECS;
        if horizon <= 0 {
            return;
        }
        self.panels.updates.feed.retain(|e| e.status.timestamp > horizon);
        self.panels.updates.mine.retain(|e| e.status.timestamp > horizon);
        // The maps keyed by status protocol ID must not
        // outlive the statuses they describe: a pruned status
        // takes its viewed mark and its reaction actors with
        // it, or both maps grow by every status ever received.
        let live: std::collections::HashSet<&str> = self
            .panels
            .updates
            .feed
            .iter()
            .chain(self.panels.updates.mine.iter())
            .map(|e| e.status.id.as_str())
            .collect();
        self.panels.updates.viewed.retain(|id| live.contains(id.as_str()));
        self.panels.updates.reaction_actors.retain(|id, _| live.contains(id.as_str()));
        // The viewer lists belong to own statuses alone: a
        // pruned own status takes its list with it.
        let surviving: std::collections::HashSet<&str> =
            self.panels.updates.mine.iter().map(|e| e.status.id.as_str()).collect();
        self.panels.updates.status_viewers.retain(|id, _| surviving.contains(id.as_str()));
    }

    /// Opens the viewer on one author's run. `author` is the
    /// feed author's JID; `mine` opens my own run instead.
    pub(crate) fn open_status_viewer(&mut self, author: Option<String>, mine: bool, index: usize) {
        let author_jid = if mine {
            self.panels
                .updates
                .mine
                .first()
                .map(|e| e.status.author_jid.clone())
                .unwrap_or_default()
        } else {
            author.unwrap_or_default()
        };
        self.panels.updates.viewer = Some(StatusViewer {
            author_jid,
            mine,
            index,
            reply: String::new(),
            error: None,
            deleting: false,
            dispatched: None,
            show_viewers: false,
        });
    }

    /// The author's run the viewer walks, oldest first.
    pub(crate) fn status_run(&self, viewer: &StatusViewer) -> Vec<StatusEntry> {
        let source: &Vec<StatusEntry> =
            if viewer.mine { &self.panels.updates.mine } else { &self.panels.updates.feed };
        let mut run: Vec<StatusEntry> = source
            .iter()
            .filter(|e| viewer.mine || e.status.author_jid == viewer.author_jid)
            .cloned()
            .collect();
        run.sort_by_key(|e| e.status.timestamp);
        run
    }
}

/// The recipient list one status audience mode computes from
/// the account's status contacts and the mode's JID list:
/// `contacts` takes every contact, `except` takes the contacts
/// minus the list, `share_with` takes exactly the list (in the
/// list's own order, duplicates dropped). An unknown mode is
/// the contacts audience, the protocol default. Both sides are
/// canonical person keys by the time they reach this compare:
/// the contacts are the saved set's canonical JIDs and the
/// caller canonicalizes the list, so the exact string compare
/// here compares person to person, never form to form.
fn status_audience(contacts: &[String], mode: &str, list: &[String]) -> Vec<String> {
    match mode {
        "except" => contacts.iter().filter(|j| !list.contains(j)).cloned().collect(),
        "share_with" => {
            let mut out: Vec<String> = Vec::new();
            for jid in list {
                if !out.contains(jid) {
                    out.push(jid.clone());
                }
            }
            out
        }
        _ => contacts.to_vec(),
    }
}

/// One status's one-line preview: its text, its caption, or
/// the typed kind label it carries (a media post without a
/// caption previews as its kind's word).
fn status_preview(status: &backend::LiveStatus) -> String {
    let body = status.body.trim();
    if !body.is_empty() {
        return body.to_owned();
    }
    match &status.kind {
        backend::LiveMessageKind::Media { media, .. } => match media {
            backend::MediaKind::Photo => crate::i18n::t("updates.photo"),
            backend::MediaKind::Video => crate::i18n::t("updates.video"),
            backend::MediaKind::Voice | backend::MediaKind::Audio => {
                crate::i18n::t("updates.voice")
            }
            _ => crate::i18n::t("updates.media"),
        },
        backend::LiveMessageKind::Other(label) => label.clone(),
        _ => String::new(),
    }
}

/// A status's age in the compact form the reference client
/// uses: minutes, then hours, then the clock time for
/// anything older (a status never lives past 24 hours, so
/// the clock time is always today's or yesterday's).
fn status_age_label(now: i64, ts: i64) -> String {
    let age = now.saturating_sub(ts);
    if age < 60 {
        crate::i18n::t("updates.age_now")
    } else if age < 3600 {
        crate::i18n::tf("updates.age_minutes", "count", &(age / 60).to_string())
    } else if age < 6 * 3600 {
        crate::i18n::tf("updates.age_hours", "count", &(age / 3600).to_string())
    } else {
        crate::live::fmt_time(ts)
    }
}

/// Paints `tex` into `rect` covering it (centre-cropped)
/// with the status card's rounded corners, through the
/// image painter's own cover fit.
fn paint_cover_image(ui: &egui::Ui, tex: &egui::TextureHandle, rect: egui::Rect) {
    let size = tex.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return;
    }
    egui::Image::new((tex.id(), size))
        .uv(cover_uv(size.x / size.y, rect.width() / rect.height()))
        .corner_radius(CornerRadius::same(STATUS_CARD_RADIUS as u8))
        .paint_at(ui, rect);
}

/// The cover-fit UV rect: the centred sub-rectangle of a
/// texture with aspect `aspect` (width over height) that
/// fills a target of aspect `target` without distortion.
fn cover_uv(aspect: f32, target: f32) -> egui::Rect {
    if aspect > target {
        let w = target / aspect;
        egui::Rect::from_min_max(
            Pos2::new((1.0 - w) / 2.0, 0.0),
            Pos2::new((1.0 + w) / 2.0, 1.0),
        )
    } else {
        let h = aspect / target;
        egui::Rect::from_min_max(
            Pos2::new(0.0, (1.0 - h) / 2.0),
            Pos2::new(1.0, (1.0 + h) / 2.0),
        )
    }
}

/// The status card's bottom scrim: the flat translucent
/// strip the poster's name rests on over a photo or
/// coloured cover.
fn paint_card_scrim(painter: &egui::Painter, rect: egui::Rect) {
    let strip = egui::Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 46.0), rect.max);
    painter.rect_filled(
        strip,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: STATUS_CARD_RADIUS as u8,
            se: STATUS_CARD_RADIUS as u8,
        },
        egui::Color32::from_black_alpha(110),
    );
}

/// The egui color of a status's wire background (an ARGB
/// word), for the text stage.
fn argb_color(argb: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((argb >> 16) & 0xff) as u8,
        ((argb >> 8) & 0xff) as u8,
        (argb & 0xff) as u8,
    )
}

impl App {
    /// Records the first view of someone else's status: the
    /// local viewed mark lands (the UI shows the status as
    /// seen), and the view receipt goes to the author only
    /// when read receipts are on. The gate lives here, in the
    /// app, because the library downgrades read receipts to
    /// read-self only for newsletters and private chats and
    /// would send a full read receipt for a status broadcast;
    /// with receipts off nothing is sent, matching how
    /// WhatsApp suppresses status views in that configuration.
    /// The viewed set is the once-guard: a status already
    /// marked sends nothing again.
    pub(crate) fn mark_status_viewed(&mut self, status: &backend::LiveStatus) {
        if self.panels.updates.viewed.contains(&status.id) {
            return;
        }
        if self.session.live.is_some() && self.settings.read_receipts {
            // The viewed mark is spent only once the receipt
            // has left, so a failed dispatch can be retried on
            // a later opening instead of stranding the view.
            let dispatched = self.send_backend_outcome(backend::BackendCommand::MarkAsRead {
                chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
                sender_jid: Some(status.author_jid.clone()),
                message_ids: vec![status.id.clone()],
            });
            if !dispatched {
                return;
            }
        }
        self.panels.updates.viewed.insert(status.id.clone());
    }

    /// A receipt addressed to the status broadcast landed.
    /// The broadcast's receipts carry the surface's two view
    /// signals, and neither is answered: the reporting device
    /// already sent the author the only receipt there is.
    ///
    /// A read receipt names one of my statuses and its actor
    /// is the viewer (the library's status addressing puts
    /// the viewer in the sender slot and the author in the
    /// recipient slot): the viewer joins the status's
    /// "Viewed by" list, a repeat view refreshing the time
    /// instead of double-counting the person. A read-self
    /// receipt is my own view from another device: the named
    /// feed statuses count as viewed here too, so the feed
    /// files them under Viewed and opening one does not send
    /// the author a second receipt. Delivered and played
    /// receipts carry no status view signal and are ignored.
    pub(crate) fn apply_status_receipt(
        &mut self,
        message_ids: &[String],
        kind: backend::ReceiptKind,
        actor: Option<&str>,
        at: i64,
    ) {
        match kind {
            backend::ReceiptKind::ReadSelf => {
                for id in message_ids {
                    self.panels.updates.viewed.insert(id.clone());
                }
            }
            backend::ReceiptKind::Read => {
                let Some(actor) = actor else { return };
                for id in message_ids {
                    if !self.panels.updates.mine.iter().any(|e| &e.status.id == id) {
                        continue;
                    }
                    let viewers = self.panels.updates.status_viewers.entry(id.clone()).or_default();
                    if let Some(slot) = viewers.iter_mut().find(|(jid, _)| jid == actor) {
                        // A replayed receipt (history sync
                        // redelivery) can carry an older view
                        // time than the one already recorded:
                        // the latest time stands.
                        slot.1 = slot.1.max(at);
                    } else {
                        viewers.push((actor.to_owned(), at));
                    }
                }
            }
            _ => {}
        }
    }

    /// A status arrived (`StatusReceived`): someone in the
    /// audience posted, my own post was delivered back, or
    /// history sync redelivered one. Re-delivery of a status
    /// already held replaces it (keeping any local bytes of an
    /// own post); a new one joins its list, and expired ones
    /// are pruned on the way.
    pub(crate) fn apply_status_received(&mut self, status: backend::LiveStatus) {
        let entry = StatusEntry { status, local_bytes: None };
        if entry.status.from_me {
            upsert_status(&mut self.panels.updates.mine, entry);
        } else {
            upsert_status(&mut self.panels.updates.feed, entry);
        }
        self.prune_statuses();
    }

    /// A text post landed (the backend's `StatusPosted`, or a
    /// demo-mode local post): the post joins My Status under
    /// its protocol ID, the composer closes, and the notice
    /// line confirms it, the app's existing feedback pattern
    /// for a completed action. The matching `StatusReceived`
    /// echo, when it lands, replaces this entry by ID.
    pub(crate) fn apply_status_posted(&mut self, text: String, message_id: String) {
        // The post's own audience, recorded for its revoke.
        self.panels
            .updates
            .post_audiences
            .insert(message_id.clone(), self.panels.updates.last_audience.clone());
        let status = backend::LiveStatus {
            id: message_id,
            author_jid: String::new(),
            author_name: None,
            body: text,
            timestamp: self.status_now(),
            from_me: true,
            kind: backend::LiveMessageKind::Text,
            background_argb: Some(TEXT_STATUS_BACKGROUND_ARGB),
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
        };
        upsert_status(&mut self.panels.updates.mine, StatusEntry { status, local_bytes: None });
        self.panels.updates.posting = false;
        self.panels.updates.composer_open = false;
        self.panels.updates.draft.clear();
        self.panels.updates.staged = None;
        self.panels.updates.error = None;
        self.shell.notice = Some(Notice::info(crate::i18n::t("updates.posted")));
    }

    /// A media post landed (the backend's
    /// `StatusMediaPosted`): the post joins My Status carrying
    /// the bytes that were just posted (the only copy the
    /// session view can show until the post is redelivered
    /// with references), and the composer settles like a text
    /// post's.
    pub(crate) fn apply_status_media_posted(&mut self, status: backend::LiveStatus) {
        self.panels
            .updates
            .post_audiences
            .insert(status.id.clone(), self.panels.updates.last_audience.clone());
        let local_bytes = self.panels.updates.pending_media.take().map(|staged| staged.data);
        upsert_status(&mut self.panels.updates.mine, StatusEntry { status, local_bytes });
        self.panels.updates.posting = false;
        self.panels.updates.composer_open = false;
        self.panels.updates.draft.clear();
        self.panels.updates.staged = None;
        self.panels.updates.error = None;
        self.shell.notice = Some(Notice::info(crate::i18n::t("updates.posted")));
    }

    /// A live status post failed (the backend's
    /// `StatusPostFailed`): the previous status state is kept,
    /// and the failure is shown inside the still-open composer
    /// instead of being dressed up as a success. A staged
    /// media file goes back to the composer so the post can be
    /// retried. The message passes through the display
    /// scrubber first, like every backend failure the app
    /// renders.
    pub(crate) fn apply_status_post_failed(&mut self, message: String) {
        let message = core::crash::scrub_for_display(&message);
        tracing::warn!("status post failed: {message}");
        self.panels.updates.posting = false;
        if let Some(staged) = self.panels.updates.pending_media.take() {
            if self.panels.updates.staged.is_none() {
                self.panels.updates.staged = Some(staged);
            }
        }
        self.panels.updates.error = Some(crate::live::human_error(&message));
    }

    /// A delete of one of my statuses landed (the backend's
    /// `StatusDeleted`): the post leaves My Status, the
    /// viewer's run follows, and the notice confirms it.
    pub(crate) fn apply_status_deleted(&mut self, message_id: &str) {
        self.panels.updates.post_audiences.remove(message_id);
        self.panels.updates.mine.retain(|e| e.status.id != message_id);
        self.panels.updates.status_viewers.remove(message_id);
        if let Some(viewer) = &mut self.panels.updates.viewer {
            viewer.deleting = false;
            viewer.error = None;
        }
        self.shell.notice = Some(Notice::info(crate::i18n::t("updates.deleted")));
    }

    /// A delete failed (the backend's `StatusDeleteFailed`):
    /// the status stays, and the failure shows inside the
    /// viewer where the delete was attempted.
    pub(crate) fn apply_status_delete_failed(&mut self, message_id: &str, message: String) {
        let message = core::crash::scrub_for_display(&message);
        tracing::warn!("status delete failed for {message_id}: {message}");
        if let Some(viewer) = &mut self.panels.updates.viewer {
            viewer.deleting = false;
            viewer.error = Some(crate::live::human_error(&message));
        } else {
            self.shell.notice = Some(Notice::error(crate::live::human_error(&message)));
        }
    }

    /// A status was revoked (a `MessageRevoked` addressed to
    /// the broadcast): the author's delete, or my own delete
    /// landing from another device. The status leaves
    /// whichever list held it.
    pub(crate) fn apply_status_revoked(&mut self, message_id: &str) {
        self.panels.updates.feed.retain(|e| e.status.id != message_id);
        self.panels.updates.mine.retain(|e| e.status.id != message_id);
        self.panels.updates.viewed.remove(message_id);
        self.panels.updates.status_viewers.remove(message_id);
    }

    /// A reaction update addressed to the broadcast: it
    /// belongs to a status. My own reaction settles from it
    /// (the server has spoken); anyone else's updates the
    /// status's reaction summary through the per-actor map,
    /// the same accounting the chat path keeps.
    pub(crate) fn apply_status_reaction(&mut self, message_id: &str, actor: &str, emoji: &str) {
        if actor == "Me" {
            self.panels.updates.reaction_pending.remove(message_id);
            if let Some(entry) = self.find_status_mut(message_id) {
                entry.status.my_reaction =
                    if emoji.is_empty() { None } else { Some(emoji.to_owned()) };
            }
            return;
        }
        let actors = self.panels.updates.reaction_actors.entry(message_id.to_owned()).or_default();
        if emoji.is_empty() {
            actors.remove(actor);
        } else {
            actors.insert(actor.to_owned(), emoji.to_owned());
        }
        let counts = count_status_reactions(actors);
        if counts.is_empty() {
            self.panels.updates.reaction_actors.remove(message_id);
        }
        if let Some(entry) = self.find_status_mut(message_id) {
            entry.status.reactions = counts;
        }
    }

    /// A reaction to a status failed (a `ReactionFailed`
    /// addressed to the broadcast): my optimistic reaction
    /// rolls back to what it was, and the failure shows inside
    /// the viewer.
    pub(crate) fn apply_status_reaction_failed(&mut self, message_id: &str, message: &str) {
        let message = core::crash::scrub_for_display(message);
        tracing::warn!("status reaction failed: {message}");
        if let Some(previous) = self.panels.updates.reaction_pending.remove(message_id) {
            if let Some(entry) = self.find_status_mut(message_id) {
                entry.status.my_reaction = previous;
            }
        }
        if let Some(viewer) = &mut self.panels.updates.viewer {
            viewer.error = Some(crate::live::human_error(&message));
        }
    }

    /// Finds a status entry by protocol ID, in the feed first,
    /// then in My Status.
    fn find_status_mut(&mut self, message_id: &str) -> Option<&mut StatusEntry> {
        if let Some(entry) = self.panels.updates.feed.iter_mut().find(|e| e.status.id == message_id)
        {
            return Some(entry);
        }
        self.panels.updates.mine.iter_mut().find(|e| e.status.id == message_id)
    }

    /// The status composer's Post action. A staged media file
    /// posts as a media status; otherwise the draft posts as a
    /// text status. Returns nothing: the outcome lands in the
    /// state. In demo mode (no live session) the post is local
    /// state only, and the composer closes at once. With a
    /// session, the command goes to the backend with the
    /// audience its status privacy setting computes, the
    /// composer stays open in its posting state, and the
    /// result event settles it: the posted events close it, a
    /// failure keeps it open with the failure inside.
    /// Validation failures refuse in the modal and send
    /// nothing.
    pub(crate) fn post_my_status(&mut self) {
        if self.panels.updates.staged.is_some() {
            self.post_my_media_status();
            return;
        }
        let text = self.panels.updates.draft.trim().to_owned();
        if text.is_empty() {
            self.panels.updates.error = Some(crate::i18n::t("updates.empty_error"));
            return;
        }
        self.panels.updates.error = None;
        if self.session.live.is_some() {
            let recipients = self.status_recipients();
            if recipients.is_empty() {
                self.panels.updates.error = Some(crate::i18n::t("updates.no_recipients"));
                return;
            }
            self.panels.updates.last_audience = recipients.clone();
            self.panels.updates.posting = true;
            // The posting flag clears only in the backend's
            // answer handlers, so a dispatch failure must
            // clear it here: no answer can ever arrive for
            // a command that never left, and the composer
            // would stay disabled for the session.
            let dispatched = self.send_backend_outcome(backend::BackendCommand::PostTextStatus {
                text,
                recipients,
                privacy: self.status_post_privacy(),
            });
            if !dispatched {
                self.panels.updates.posting = false;
            }
            return;
        }
        self.panels.updates.local_seq += 1;
        let id = format!("local-status-{}", self.panels.updates.local_seq);
        self.apply_status_posted(text, id);
    }

    /// The media half of the composer's Post action: the
    /// staged file goes out as a photo or video status with
    /// the draft as its caption.
    fn post_my_media_status(&mut self) {
        let Some(staged) = self.panels.updates.staged.take() else {
            return;
        };
        let caption = self.panels.updates.draft.trim().to_owned();
        self.panels.updates.error = None;
        if self.session.live.is_some() {
            let recipients = self.status_recipients();
            if recipients.is_empty() {
                self.panels.updates.error = Some(crate::i18n::t("updates.no_recipients"));
                self.panels.updates.staged = Some(staged);
                return;
            }
            self.panels.updates.last_audience = recipients.clone();
            self.panels.updates.posting = true;
            let command = backend::BackendCommand::PostMediaStatus {
                kind: staged.kind,
                data: staged.data.clone(),
                mime: staged.mime.clone(),
                caption,
                thumbnail: staged.thumbnail.clone(),
                seconds: staged.seconds,
                recipients,
                privacy: self.status_post_privacy(),
            };
            self.panels.updates.pending_media = Some(staged);
            let dispatched = self.send_backend_outcome(command);
            if !dispatched {
                // The media leg: same stranded
                // posting flag, and the staged file goes
                // back to the composer exactly as the
                // backend failure handler restores it.
                self.panels.updates.posting = false;
                if let Some(staged) = self.panels.updates.pending_media.take() {
                    if self.panels.updates.staged.is_none() {
                        self.panels.updates.staged = Some(staged);
                    }
                }
            }
            return;
        }
        // Demo mode: the post is local state, carrying its
        // bytes for the session view.
        self.panels.updates.local_seq += 1;
        let status = backend::LiveStatus {
            id: format!("local-status-{}", self.panels.updates.local_seq),
            author_jid: String::new(),
            author_name: None,
            body: caption.clone(),
            timestamp: self.status_now(),
            from_me: true,
            kind: backend::LiveMessageKind::Media {
                media: staged.kind,
                caption,
                seconds: staged.seconds,
                size_bytes: staged.data.len() as u64,
            },
            background_argb: None,
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: if matches!(staged.kind, backend::MediaKind::Photo) {
                Some(staged.thumbnail.clone())
            } else {
                None
            },
            video_ref: None,
            video_thumbnail: if matches!(staged.kind, backend::MediaKind::Video) {
                Some(staged.thumbnail.clone())
            } else {
                None
            },
            poster_ref: None,
            video_width: None,
            video_height: None,
        };
        let local_bytes = staged.data;
        self.panels.updates.pending_media = None;
        upsert_status(
            &mut self.panels.updates.mine,
            StatusEntry { status, local_bytes: Some(local_bytes) },
        );
        self.panels.updates.posting = false;
        self.panels.updates.composer_open = false;
        self.panels.updates.draft.clear();
        self.shell.notice = Some(Notice::info(crate::i18n::t("updates.posted")));
    }

    /// The account's status contacts: the saved contacts the
    /// backend surfaces from its identity book (history-sync
    /// inline contacts and contact updates), as the session's
    /// saved-contacts map holds them. Sorted, so the audience
    /// is deterministic. Empty without a session, or before
    /// the backend's first report lands.
    ///
    /// The base set is the backend's address book, not the
    /// chat list: the direct-chat list is no longer consulted,
    /// so a DM partner who is not a saved contact is never in
    /// the audience. A contact the phone has not synced into
    /// the book yet is missing, so the audience can only be
    /// narrower than the address book, never wider.
    fn status_contact_jids(&self) -> Vec<String> {
        let Some(session) = &self.session.live else {
            return Vec::new();
        };
        let mut jids: Vec<String> = session.saved_contacts.keys().cloned().collect();
        jids.sort();
        jids
    }

    /// The audience of a status post under the current status
    /// privacy setting: every status contact for `contacts`,
    /// the contacts minus the exception list for `except`, and
    /// exactly the share list for `share_with`. The base set
    /// is the saved contacts the backend surfaces from its
    /// identity book (see [`Self::status_contact_jids`]); a
    /// contact the phone has not synced into the book yet is
    /// missing, so the audience can only be narrower than the
    /// address book, never wider. The library's send takes an
    /// explicit recipient list and does not filter it, so this
    /// computation is the enforcement at post time; the
    /// account-level record the Privacy page writes (see
    /// `BackendCommand::SetStatusPrivacy`) is what the phone
    /// and other devices apply to their own posts.
    ///
    /// The stored privacy list can carry any JID form (the
    /// phone may have written it, or a pick may have recorded
    /// a LID form), while the base set is keyed by canonical
    /// JID, so each list entry is resolved through the
    /// session's stored-JID resolution before the compare:
    /// the saved-contact form map first, then the retired
    /// forms a re-point left behind, so an entry recorded
    /// under a number the contact has since left still names
    /// that person. (The stored list itself is also followed
    /// at report and adoption time; this pass is the backstop
    /// that keeps the compare person-to-person whatever state
    /// the mirror is in.) An entry no resolution knows passes
    /// through unchanged. Without a session the list passes
    /// through as stored.
    fn status_recipients(&self) -> Vec<String> {
        let canonical_list: Vec<String> = match &self.session.live {
            Some(session) => self
                .panels
                .updates
                .status_privacy_list
                .iter()
                .map(|jid| session.resolve_stored_jid(jid))
                .collect(),
            None => self.panels.updates.status_privacy_list.clone(),
        };
        status_audience(
            &self.status_contact_jids(),
            &self.panels.updates.status_privacy_mode,
            &canonical_list,
        )
    }

    /// The post commands' privacy spelling for the current
    /// status privacy mode (the library's `status_setting`
    /// spellings).
    fn status_post_privacy(&self) -> String {
        match self.panels.updates.status_privacy_mode.as_str() {
            "except" => "denylist".to_owned(),
            "share_with" => "allowlist".to_owned(),
            _ => "contacts".to_owned(),
        }
    }

    /// Deletes one of my own statuses (the confirm modal's
    /// decision). With a session the revoke fans out to the
    /// audience the posts used (or the current saved contacts
    /// when that list is gone); the result event settles it.
    /// In demo mode the post is local state and leaves at
    /// once.
    pub(crate) fn delete_my_status(&mut self, message_id: &str) {
        if self.session.live.is_none() {
            self.apply_status_deleted(message_id);
            return;
        }
        // The revoke fans out to the audience this post
        // itself used, not the most recent post's list.
        let recipients = match self.panels.updates.post_audiences.get(message_id) {
            Some(audience) if !audience.is_empty() => audience.clone(),
            _ if !self.panels.updates.last_audience.is_empty() => {
                self.panels.updates.last_audience.clone()
            }
            _ => self.status_recipients(),
        };
        if recipients.is_empty() {
            self.apply_status_delete_failed(message_id, crate::i18n::t("updates.no_recipients"));
            return;
        }
        let dispatched = self.send_backend_outcome(backend::BackendCommand::DeleteStatus {
            message_id: message_id.to_owned(),
            recipients,
        });
        if dispatched {
            if let Some(viewer) = &mut self.panels.updates.viewer {
                viewer.deleting = true;
                viewer.error = None;
            }
        }
    }

    /// Sends the viewer's reply to the shown status: a text
    /// message to the author's direct chat, quoting the status
    /// (the quote's home is the broadcast, so the quote
    /// carries it as its remote chat). The local echo lands in
    /// the author's conversation like a composer's send, so
    /// the reply is visible there afterwards.
    pub(crate) fn send_status_reply(&mut self) {
        let Some(viewer) = &self.panels.updates.viewer else {
            return;
        };
        let run = self.status_run(viewer);
        let Some(entry) = run.get(viewer.index.min(run.len().saturating_sub(1))) else {
            return;
        };
        let status = entry.status.clone();
        let text = viewer.reply.trim().to_owned();
        if text.is_empty() || status.from_me {
            return;
        }
        // Demo mode lands the same local echo with nothing
        // dispatched, like every other demo send; the early
        // return this replaces swallowed the typed reply
        // whole, with no echo, no save, and no explanation.
        let live = self.session.live.is_some();
        let quoted = backend::QuotedRef {
            message_id: status.id.clone(),
            sender_jid: Some(status.author_jid.clone()),
            excerpt: status.body.chars().take(200).collect(),
            remote_jid: Some(crate::live::STATUS_BROADCAST_JID.to_owned()),
        };
        let proto_id = backend::mint_message_id();
        let dispatched = live
            && self.send_backend_outcome(backend::BackendCommand::SendText {
                chat_jid: status.author_jid.clone(),
                send_id: Some(proto_id.clone()),
                body: text.clone(),
                quoted: Some(quoted),
                ephemeral_secs: 0,
            });
        // The local echo, the composer's own pattern: a Sending
        // message in the author's conversation, filed under the
        // protocol ID minted here and archived at once, so a
        // quit before the confirmation lands cannot lose it.
        let chat_id = crate::live::jid_id(&status.author_jid);
        let now = crate::live::unix_now_secs() as i64;
        self.conversation.sent_counter += 1;
        let echo_id = crate::live::message_id(&status.author_jid, &proto_id);
        let mut echo = core::model::Message::mine(echo_id, text.clone(), "\u{2026}");
        // A live echo wears its dispatch state; a demo echo
        // wears the demo composer's settled state and the
        // demo clock's stamp.
        if live {
            echo.delivery = Some(if dispatched {
                core::model::Delivery::Sending
            } else {
                core::model::Delivery::Failed
            });
        } else {
            echo.delivery = Some(core::model::Delivery::Delivered);
            echo.time = self.demo_send_stamp().0;
        }
        echo.quoted_sender = status.author_name.clone();
        echo.quoted_body = Some(status.body.chars().take(200).collect());
        if live {
            self.session.protocol_ids.insert(echo_id, proto_id.clone());
        }
        if live {
            self.push_local_message(chat_id, now, echo);
        } else {
            // The demo landing, the demo composer's own
            // pattern: the echo joins the author's stored
            // messages (the sync below rebuilds the open
            // conversation from that store when it is this
            // chat). A status author with no chat yet gains
            // the direct chat a reply starts, the way the
            // real client opens one.
            match self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                Some(chat) => {
                    chat.messages.push(echo);
                    chat.sync_preview_from_last();
                }
                None => {
                    let title = status
                        .author_name
                        .clone()
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| {
                            status.author_jid.split('@').next().unwrap_or_default().to_owned()
                        });
                    let mut chat = core::model::Chat {
                        id: chat_id,
                        kind: core::model::ChatKind::Dm,
                        title,
                        subtitle: String::new(),
                        preview: String::new(),
                        preview_sender: None,
                        preview_mine: false,
                        preview_delivery: None,
                        preview_media: None,
                        time: String::new(),
                        unread: 0,
                        mentions: 0,
                        pinned: false,
                        muted: false,
                        mute_until: 0,
                        favorite: false,
                        avatar_seed: (chat_id.wrapping_mul(53) % 251) as u8,
                        verified: false,
                        meta_ai: false,
                        community: None,
                        archived: false,
                        locked: false,
                        ephemeral_secs: 0,
                        messages: vec![echo],
                    };
                    chat.sync_preview_from_last();
                    self.chatlist.chats.push(chat);
                }
            }
        }
        if let Some(session) = &mut self.session.live {
            if let Some(store) = &session.store {
                let mut archived = backend::LiveMessage::text(
                    proto_id,
                    status.author_jid.clone(),
                    None,
                    text,
                    now,
                    true,
                );
                archived.delivery = Some(if dispatched {
                    backend::DeliveryState::Sending
                } else {
                    backend::DeliveryState::Failed
                });
                archived.quoted_sender = status.author_name.clone();
                archived.quoted_body = Some(status.body.chars().take(200).collect());
                let _ = store.upsert_message(&archived, 0);
            }
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
        if let Some(viewer) = &mut self.panels.updates.viewer {
            viewer.reply.clear();
            viewer.error = None;
        }
        if dispatched {
            // The success words only when the command
            // actually left; on a dispatch failure the
            // error notice stands.
            self.shell.notice = Some(Notice::info(crate::i18n::t("updates.reply_sent")));
        }
    }

    /// Reacts to the shown status (or removes my reaction
    /// when the same emoji is tapped again): optimistic, with
    /// the previous reaction parked for the failure rollback.
    /// The reaction targets the status under the broadcast,
    /// with the author as its sender.
    pub(crate) fn react_to_status(&mut self, status: &backend::LiveStatus, emoji: &str) {
        if status.from_me {
            return;
        }
        let previous = status.my_reaction.clone();
        let next = if previous.as_deref() == Some(emoji) { "" } else { emoji };
        if self.session.live.is_some() {
            // Dispatch first: the optimistic write
            // and its rollback snapshot land only once the
            // command has left.
            if !self.send_backend_outcome(backend::BackendCommand::React {
                chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
                message_id: status.id.clone(),
                sender_jid: Some(status.author_jid.clone()),
                from_me: false,
                emoji: next.to_owned(),
            }) {
                return;
            }
            self.panels.updates.reaction_pending.insert(status.id.clone(), previous);
        }
        // In demo mode the write below is the whole action:
        // the reaction lands on the local status, like a
        // demo post. The early return this replaces made the
        // viewer's emoji row inert without a session.
        if let Some(entry) = self.find_status_mut(status.id.as_str()) {
            entry.status.my_reaction = if next.is_empty() { None } else { Some(next.to_owned()) };
        }
    }

    /// Starts the byte fetch for a status photo, unless its
    /// bytes are already here or a fetch is already running:
    /// the ordinary fetch command addressed to the broadcast,
    /// whose protocol cache holds the status payload like any
    /// received message's.
    pub(crate) fn ensure_status_photo_fetch(&mut self, status: &backend::LiveStatus) {
        let id = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &status.id);
        if self.media.photo_fetch.contains_key(&id) || self.session.live.is_none() {
            return;
        }
        let sent = self.send_backend_outcome(backend::BackendCommand::FetchPhoto {
            chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
            message_id: status.id.clone(),
            photo_ref: status.photo_ref.clone(),
        });
        self.media
            .photo_fetch
            .insert(id, if sent { PhotoFetchState::Loading } else { PhotoFetchState::Failed });
    }

    /// Starts the byte fetch for a status video, mirroring
    /// `ensure_video_fetch`'s bookkeeping with the broadcast
    /// addressing. A post made from this client has no
    /// reference to fetch by: its local bytes are seeded into
    /// the player's map instead.
    pub(crate) fn ensure_status_video_fetch(&mut self, entry: &StatusEntry) {
        let status = &entry.status;
        let id = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &status.id);
        if self.media.video_files.contains_key(&id)
            || self.media.video_bytes.contains_key(&id)
            || self.media.video_fetch.contains_key(&id)
            || self.session.live.is_none()
        {
            return;
        }
        if let Some(bytes) = &entry.local_bytes {
            self.media.video_bytes.insert(id, bytes.clone());
            return;
        }
        let sent = self.send_backend_outcome(backend::BackendCommand::FetchVideo {
            chat_jid: crate::live::STATUS_BROADCAST_JID.to_owned(),
            message_id: status.id.clone(),
            video_ref: status.video_ref.clone(),
            view_once: false,
        });
        self.media
            .video_fetch
            .insert(id, if sent { PhotoFetchState::Loading } else { PhotoFetchState::Failed });
    }

    /// Retries a failed status video fetch (the video stage's
    /// retry signal, dispatched against the status source
    /// instead of the open chat).
    pub(crate) fn retry_status_video_fetch(&mut self, entry: &StatusEntry) {
        let id = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &entry.status.id);
        if self.media.video_fetch.get(&id) == Some(&PhotoFetchState::Failed) {
            self.media.video_fetch.remove(&id);
        }
        self.ensure_status_video_fetch(entry);
    }
}

/// Counts a per-actor reaction map into the (emoji, count)
/// summary a status carries, in first-seen emoji order: the
/// chat path's accounting, for one status's actor map.
fn count_status_reactions(
    actors: &std::collections::HashMap<String, String>,
) -> Vec<(String, u32)> {
    let mut counts: Vec<(String, u32)> = Vec::new();
    for emoji in actors.values() {
        if let Some((_, count)) = counts.iter_mut().find(|(e, _)| e == emoji) {
            *count += 1;
        } else {
            counts.push((emoji.clone(), 1));
        }
    }
    counts
}

impl App {
    /// Opens the file picker for a status media post and
    /// stages the picked file in the composer: kind and MIME
    /// from the extension (the attach picker's rules), the
    /// JPEG thumbnail made here (the photo at preview
    /// fidelity, or the video's own first frame), and the
    /// video's duration probed with the app's demuxer. A file
    /// that is neither photo nor video, or cannot be read, is
    /// refused in the composer, named and with the reason.
    pub(crate) fn pick_status_media(&mut self) -> StatusPickOutcome {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(
                crate::i18n::t("attach.filter_media").as_str(),
                &["jpg", "jpeg", "png", "webp", "gif", "mp4", "mkv", "webm", "mov", "avi"],
            )
            .pick_file()
        else {
            return StatusPickOutcome::Cancelled;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned());
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let kind = if ["jpg", "jpeg", "png", "webp", "gif"].contains(&ext.as_str()) {
            Some(backend::MediaKind::Photo)
        } else if ["mp4", "mkv", "webm", "mov", "avi"].contains(&ext.as_str()) {
            Some(backend::MediaKind::Video)
        } else {
            None
        };
        let Some(kind) = kind else {
            self.panels.updates.error = Some(crate::i18n::t("updates.media_kind_error"));
            return StatusPickOutcome::Refused;
        };
        let data = match std::fs::read(&path) {
            Ok(data) if !data.is_empty() => data,
            _ => {
                self.panels.updates.error = Some(crate::i18n::t("updates.media_read_error"));
                return StatusPickOutcome::Refused;
            }
        };
        let mime = match kind {
            backend::MediaKind::Photo => {
                format!("image/{}", if ext == "jpg" { "jpeg".to_owned() } else { ext.clone() })
            }
            _ => format!("video/{ext}"),
        };
        let (thumbnail, seconds) = match kind {
            backend::MediaKind::Photo => (crate::media::jpeg_thumbnail(&data), 0),
            _ => {
                let seconds = crate::video::demux(&data)
                    .map(|d| d.info.duration_secs.round() as u32)
                    .unwrap_or(0);
                (crate::media::video_poster_jpeg(&data).unwrap_or_default(), seconds)
            }
        };
        self.panels.updates.error = None;
        self.panels.updates.staged =
            Some(StagedStatusMedia { kind, name, data, mime, thumbnail, seconds });
        StatusPickOutcome::Staged
    }

    /// The status composer modal: the house centered-modal
    /// pattern (the create-group dialog's shape), one text
    /// field, an optional staged media file, and a Post
    /// action. Drawn from the shell so it floats over
    /// whichever layout the Updates screen took.
    pub(crate) fn draw_status_composer(&mut self, ctx: &egui::Context) {
        let Some(p) = crate::anim::popup_phase(
            ctx,
            "status_composer",
            self.panels.updates.composer_open,
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = !self.panels.updates.composer_open;
        let t = self.tokens();
        let mut post = false;
        let mut close = false;
        let mut pick = false;
        let mut unstage = false;
        egui::Area::new(egui::Id::unique("status_composer"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                let frame = crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL)
                    .inner_margin(Margin::symmetric(12, 10));
                let _inner = frame.show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.add_enabled_ui(!exiting && !self.panels.updates.posting, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("updates.composer_title"))
                                .size(15.0)
                                .strong(),
                        );
                        ui.add_space(SP_1_5);
                        if let Some(staged) = &self.panels.updates.staged {
                            // The staged file's chip: kind icon,
                            // name, size, and the remove action.
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                crate::icons::draw(
                                    ui.painter(),
                                    if matches!(staged.kind, backend::MediaKind::Video) {
                                        crate::icons::Icon::Video
                                    } else {
                                        crate::icons::Icon::Image
                                    },
                                    icon_rect.center(),
                                    crate::icons::SIZE_ROW,
                                    rgb(t.text_secondary),
                                    rgb(t.bg_panel),
                                );
                                ui.label(
                                    RichText::new(crate::widgets::ellipsize(
                                        ui,
                                        &staged.name,
                                        FontId::proportional(12.0),
                                        180.0,
                                    ))
                                    .size(12.0),
                                );
                                ui.label(
                                    RichText::new(crate::shell::video_size(
                                        staged.data.len() as u64
                                    ))
                                    .size(12.0)
                                    .color(rgb(t.text_faint)),
                                );
                                if crate::widgets::icon_button(
                                    ui,
                                    t,
                                    crate::icons::Icon::X,
                                    22.0,
                                    &crate::i18n::t("common.remove"),
                                    None,
                                )
                                .clicked()
                                {
                                    unstage = true;
                                }
                            });
                            ui.add_space(SP_1_5);
                        }
                        crate::widgets::text_field(
                            ui,
                            t,
                            &mut self.panels.updates.draft,
                            &crate::i18n::t(if self.panels.updates.staged.is_some() {
                                "updates.caption_hint"
                            } else {
                                "updates.composer_hint"
                            }),
                            280.0,
                        );
                        if self.panels.updates.staged.is_none() {
                            ui.add_space(SP_1_5);
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("updates.attach_media"),
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                pick = true;
                            }
                        }
                        if self.session.live.is_none() {
                            ui.label(
                                RichText::new(crate::i18n::t("updates.demo_note"))
                                    .size(10.0)
                                    .color(rgb(t.text_faint)),
                            );
                        }
                        if let Some(error) = &self.panels.updates.error {
                            ui.add_space(SP_1);
                            ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
                        }
                        ui.add_space(SP_2);
                        if self.panels.updates.posting {
                            crate::widgets::loading_row(
                                ui,
                                &crate::i18n::t("updates.posting"),
                                14.0,
                                t.text_secondary,
                            );
                            ui.add_space(SP_2);
                        }
                        ui.horizontal(|ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("common.cancel"),
                                crate::widgets::Btn::Secondary,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            if crate::widgets::button(
                                ui,
                                t,
                                &crate::i18n::t("updates.post"),
                                crate::widgets::Btn::Primary,
                            )
                            .clicked()
                            {
                                post = true;
                            }
                        });
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("status_composer"),
            ctx.content_rect().center(),
            p,
        );
        if pick {
            self.pick_status_media();
        }
        if unstage {
            self.panels.updates.staged = None;
        }
        if post {
            self.post_my_status();
        }
        if close {
            self.panels.updates.composer_open = false;
            self.panels.updates.error = None;
            self.panels.updates.staged = None;
        }
    }
}

impl App {
    /// The status viewer overlay: a full-screen dark stage in
    /// the media viewer's family. The header names the author
    /// over progress segments (one per status in the run), the
    /// stage presents the post (text on its own background, a
    /// photo fitted, a video through the shared video stage),
    /// and the bottom bar carries the run's actions: reply and
    /// quick reactions for someone else's status, delete for
    /// my own. Drawn from the shell.
    pub(crate) fn draw_status_viewer(&mut self, ctx: &egui::Context) {
        // Snapshot the viewer state while open, like the other
        // popups: the exit animation outlives the state.
        if let Some(viewer) = &self.panels.updates.viewer {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::unique("status_viewer_snap"), viewer.clone());
            });
        }
        let Some(p) = crate::anim::popup_phase(
            ctx,
            "status_viewer",
            self.panels.updates.viewer.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.panels.updates.viewer.is_none();
        let Some(viewer) =
            ctx.data(|d| d.get_temp::<StatusViewer>(egui::Id::unique("status_viewer_snap")))
        else {
            return;
        };
        let run = self.status_run(&viewer);
        if run.is_empty() {
            if !exiting {
                self.panels.updates.viewer = None;
            }
            return;
        }
        let index = viewer.index.min(run.len() - 1);
        let entry = run[index].clone();
        let status = entry.status.clone();
        // The shown own status's viewers, display-ready: the
        // session name for the JID when one is known, the
        // masked identifier otherwise (a feed row's discipline:
        // never the raw number).
        let status_viewers: Vec<(String, i64)> = if viewer.mine {
            self.panels
                .updates
                .status_viewers
                .get(&status.id)
                .map(|viewers| {
                    viewers
                        .iter()
                        .map(|(jid, at)| {
                            let name = self
                                .session
                                .live
                                .as_ref()
                                .and_then(|s| s.names_resolve(jid).map(str::to_owned))
                                .unwrap_or_else(|| crate::live::masked_identifier(jid));
                            (name, *at)
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let viewers_shown = if viewer.show_viewers { status_viewers.len().min(8) } else { 0 };
        let vid = crate::live::message_id(crate::live::STATUS_BROADCAST_JID, &status.id);
        let media = match &status.kind {
            backend::LiveMessageKind::Media { media, seconds, .. } => Some((*media, *seconds)),
            _ => None,
        };
        // Opening an item is what starts its media fetch, once
        // per item: a photo's bytes (or its local copy for an
        // own post), a video's route dispatch.
        if !exiting {
            if !viewer.mine {
                // The first open marks the status viewed and,
                // when read receipts are on, sends the view
                // receipt (see `mark_status_viewed`).
                self.mark_status_viewed(&status);
            }
            match media {
                Some((backend::MediaKind::Photo, _)) => {
                    if viewer.dispatched.as_deref() != Some(status.id.as_str()) {
                        if let Some(bytes) = &entry.local_bytes {
                            if !self.media.textures.contains_key(&vid) {
                                if let Some(tex) = crate::media::decode_photo(ctx, bytes) {
                                    self.media.textures.insert(vid, tex);
                                }
                            }
                        } else {
                            if !self.media.textures.contains_key(&vid) {
                                if let Some(thumb) = &status.photo_thumbnail {
                                    if let Some(tex) = crate::media::decode_photo(ctx, thumb) {
                                        self.media.textures.insert(vid, tex);
                                    }
                                }
                            }
                            self.ensure_status_photo_fetch(&status);
                        }
                        if let Some(live_viewer) = &mut self.panels.updates.viewer {
                            live_viewer.dispatched = Some(status.id.clone());
                        }
                    }
                }
                Some((backend::MediaKind::Video, seconds)) => match self.video_play_route(vid) {
                    crate::media::VideoPlayRoute::Idle => {
                        self.ensure_status_video_fetch(&entry);
                    }
                    crate::media::VideoPlayRoute::Ready => {
                        self.start_video_player(vid, seconds);
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        let screen = ctx.content_rect();
        let stage_w = (screen.width() - 32.0).clamp(200.0, 430.0);
        let stage_x = screen.center().x - stage_w / 2.0;
        let bottom_h = if viewer.mine {
            // The bar grows by the viewers header and the
            // expanded list's rows when the list is open.
            76.0 + if viewer.show_viewers { 30.0 + viewers_shown as f32 * 22.0 } else { 0.0 }
        } else {
            132.0
        };
        let header_rect = egui::Rect::from_min_size(
            Pos2::new(stage_x, screen.top() + 10.0),
            Vec2::new(stage_w, 62.0),
        );
        let stage_rect = egui::Rect::from_min_max(
            Pos2::new(stage_x, header_rect.bottom() + 8.0),
            Pos2::new(stage_x + stage_w, screen.bottom() - bottom_h - 10.0),
        );

        let mut close = false;
        let mut step: i32 = 0;
        let mut retry_photo = false;
        if !exiting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        egui::Area::new(egui::Id::unique("status_viewer"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                let painter = ui.painter().clone();
                painter.rect_filled(
                    screen,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(10, 10, 10, (235.0 * p) as u8),
                );
                // Progress segments: one per status in the run,
                // filled up to and including the current one.
                let seg_gap = 4.0;
                let seg_w = (stage_w - seg_gap * (run.len() as f32 - 1.0).max(0.0))
                    / run.len().max(1) as f32;
                for i in 0..run.len() {
                    let seg = egui::Rect::from_min_size(
                        Pos2::new(stage_x + i as f32 * (seg_w + seg_gap), screen.top() + 10.0),
                        Vec2::new(seg_w, 3.0),
                    );
                    let fill = if i <= index {
                        crate::shell::VIEWER_TEXT
                    } else {
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 60)
                    };
                    painter.rect_filled(seg, CornerRadius::same(2), fill);
                }
                // Header: the author's avatar and name, the
                // post's age, and the close control.
                let avatar_center =
                    Pos2::new(header_rect.left() + 20.0, header_rect.center().y + 4.0);
                let name = if viewer.mine {
                    crate::i18n::t("updates.my_status")
                } else {
                    status
                        .author_name
                        .clone()
                        .unwrap_or_else(|| crate::live::fallback_person_label(&status.author_jid))
                };
                if viewer.mine {
                    crate::profile::paint_my_avatar_disc(
                        &painter,
                        avatar_center,
                        18.0,
                        &self.panels.my_profile,
                        self.tokens(),
                    );
                } else {
                    crate::widgets::paint_person_avatar(
                        &painter,
                        avatar_center,
                        18.0,
                        &name,
                        (crate::live::jid_id(&status.author_jid) & 0xff) as u8,
                    );
                }
                painter.text(
                    Pos2::new(header_rect.left() + 48.0, header_rect.center().y - 4.0),
                    Align2::LEFT_CENTER,
                    name,
                    crate::theme::medium(16.0),
                    crate::shell::VIEWER_TEXT,
                );
                painter.text(
                    Pos2::new(header_rect.left() + 48.0, header_rect.center().y + 14.0),
                    Align2::LEFT_CENTER,
                    status_age_label(self.status_now(), status.timestamp),
                    FontId::proportional(13.0),
                    crate::shell::VIEWER_TEXT_SECONDARY,
                );
                let close_rect = egui::Rect::from_center_size(
                    Pos2::new(header_rect.right() - 18.0, header_rect.center().y + 4.0),
                    Vec2::splat(32.0),
                );
                crate::icons::draw(
                    &painter,
                    crate::icons::Icon::X,
                    close_rect.center(),
                    crate::icons::SIZE_TAB,
                    crate::shell::VIEWER_TEXT,
                    egui::Color32::TRANSPARENT,
                );
                if ui
                    .interact(close_rect, egui::Id::unique("status_viewer_close"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && !exiting
                {
                    close = true;
                }

                // The stage itself, per kind.
                match &status.kind {
                    backend::LiveMessageKind::Text => {
                        let fill = status
                            .background_argb
                            .map(argb_color)
                            .unwrap_or_else(|| rgb(self.tokens().accent));
                        painter.rect_filled(stage_rect, CornerRadius::same(12), fill);
                        let mut slot = ui.new_child(
                            egui::UiBuilder::new().max_rect(stage_rect.shrink(24.0)).layout(
                                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                            ),
                        );
                        slot.label(
                            RichText::new(&status.body)
                                .font(crate::theme::semibold(23.0))
                                .color(egui::Color32::WHITE),
                        );
                    }
                    backend::LiveMessageKind::Media { media: kind, caption, seconds, .. } => {
                        match kind {
                            backend::MediaKind::Photo => {
                                self.paint_status_photo(ui, stage_rect, vid);
                                if self
                                    .media
                                    .photo_fetch
                                    .get(&vid)
                                    .is_some_and(|s| *s == PhotoFetchState::Failed)
                                {
                                    let resp = ui.interact(
                                        stage_rect,
                                        egui::Id::unique("status_photo_retry"),
                                        Sense::click(),
                                    );
                                    if resp.clicked() && !exiting {
                                        retry_photo = true;
                                    }
                                }
                            }
                            backend::MediaKind::Video => {
                                let route = self.video_play_route(vid);
                                let (_, retry) = self.paint_video_stage(
                                    ui, stage_rect, vid, false, *seconds, exiting, route, false,
                                );
                                if retry && !exiting {
                                    self.retry_status_video_fetch(&entry);
                                }
                            }
                            _ => {
                                self.paint_status_label(ui, stage_rect, &status);
                            }
                        }
                        if !caption.trim().is_empty() {
                            painter.text(
                                Pos2::new(stage_rect.center().x, stage_rect.bottom() - 10.0),
                                Align2::CENTER_BOTTOM,
                                crate::widgets::ellipsize(
                                    ui,
                                    caption,
                                    FontId::proportional(12.0),
                                    stage_w - 32.0,
                                ),
                                FontId::proportional(12.0),
                                crate::shell::VIEWER_TEXT,
                            );
                        }
                    }
                    _ => {
                        self.paint_status_label(ui, stage_rect, &status);
                    }
                }

                // Previous / next controls at the stage's
                // edges, when the run has somewhere to go.
                if run.len() > 1 {
                    for (dx, icon, delta) in [
                        (-1.0f32, crate::icons::Icon::ChevronLeft, -1i32),
                        (1.0f32, crate::icons::Icon::ChevronRight, 1i32),
                    ] {
                        let center = Pos2::new(
                            if dx < 0.0 {
                                stage_rect.left() + 24.0
                            } else {
                                stage_rect.right() - 24.0
                            },
                            stage_rect.center().y,
                        );
                        let zone = egui::Rect::from_center_size(center, Vec2::splat(40.0));
                        painter.circle_filled(
                            center,
                            18.0,
                            egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                        );
                        crate::icons::draw(
                            &painter,
                            icon,
                            center,
                            crate::icons::SIZE_TAB,
                            crate::shell::VIEWER_TEXT,
                            egui::Color32::TRANSPARENT,
                        );
                        if ui
                            .interact(
                                zone,
                                egui::Id::unique(format!("status_step_{delta}")),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            && !exiting
                        {
                            step = delta;
                        }
                    }
                }
            });

        // The bottom bar: the run's actions, as real widgets
        // in their own area over the stage.
        let mut send_reply = false;
        let mut react: Option<String> = None;
        let mut ask_delete = false;
        let mut toggle_viewers = false;
        egui::Area::new(egui::Id::unique("status_viewer_bar"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(stage_x, screen.bottom() - bottom_h - 4.0))
            .show(ctx, |ui| {
                if p < 0.999 {
                    ui.set_opacity(p);
                }
                let frame = egui::Frame::new()
                    .fill(egui::Color32::from_rgb(26, 26, 26))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(12, 8));
                let _ = frame.show(ui, |ui| {
                    ui.set_width(stage_w - 24.0);
                    ui.add_enabled_ui(!exiting, |ui| {
                        if !status.reactions.is_empty() {
                            let summary = status
                                .reactions
                                .iter()
                                .map(|(emoji, count)| format!("{emoji} {count}"))
                                .collect::<Vec<_>>()
                                .join("   ");
                            ui.label(
                                RichText::new(summary)
                                    .size(12.0)
                                    .color(crate::shell::VIEWER_TEXT_SECONDARY),
                            );
                            ui.add_space(SP_1);
                        }
                        if let Some(error) = &viewer.error {
                            ui.label(
                                RichText::new(error.clone())
                                    .size(12.0)
                                    .color(rgb(self.tokens().danger)),
                            );
                            ui.add_space(SP_1);
                        }
                        if viewer.mine {
                            // The viewers row: who has seen this
                            // status, from the read receipts the
                            // broadcast addresses back to the
                            // author. The header toggles the list;
                            // with no views yet it is the honest
                            // empty line and inert.
                            if status_viewers.is_empty() {
                                ui.label(
                                    RichText::new(crate::i18n::t("updates.no_viewers"))
                                        .size(12.0)
                                        .color(crate::shell::VIEWER_TEXT_SECONDARY),
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                    crate::icons::draw(
                                        ui.painter(),
                                        crate::icons::Icon::Eye,
                                        rect.center(),
                                        16.0,
                                        crate::shell::VIEWER_TEXT,
                                        egui::Color32::TRANSPARENT,
                                    );
                                    let header = format!(
                                        "{}  {}",
                                        crate::i18n::t("updates.viewed_by"),
                                        status_viewers.len()
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(header)
                                                    .size(13.0)
                                                    .color(crate::shell::VIEWER_TEXT),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        toggle_viewers = true;
                                    }
                                });
                            }
                            if viewer.show_viewers {
                                // The list scrolls inside the
                                // bar's bounded growth, so every
                                // recorded viewer stays reachable
                                // however long the list gets.
                                egui::ScrollArea::vertical()
                                    .max_height(viewers_shown as f32 * 22.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        for (name, at) in status_viewers.iter() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(name)
                                                        .size(13.0)
                                                        .color(crate::shell::VIEWER_TEXT),
                                                );
                                                ui.label(
                                                    RichText::new(crate::live::fmt_time(*at))
                                                        .size(12.0)
                                                        .color(crate::shell::VIEWER_TEXT_SECONDARY),
                                                );
                                            });
                                        }
                                    });
                            }
                            ui.add_space(SP_1);
                            if viewer.deleting {
                                crate::widgets::loading_row(
                                    ui,
                                    &crate::i18n::t("updates.deleting"),
                                    14.0,
                                    self.tokens().text_secondary,
                                );
                            } else if crate::widgets::button(
                                ui,
                                self.tokens(),
                                &crate::i18n::t("updates.delete"),
                                crate::widgets::Btn::Danger,
                            )
                            .clicked()
                            {
                                ask_delete = true;
                            }
                        } else {
                            ui.horizontal(|ui| {
                                for emoji in crate::rich_ui::QUICK_REACTIONS {
                                    let active = status.my_reaction.as_deref() == Some(emoji);
                                    let button = if active {
                                        egui::Button::new(RichText::new(emoji).size(19.0))
                                            .fill(rgb(self.tokens().accent))
                                    } else {
                                        egui::Button::new(RichText::new(emoji).size(19.0))
                                            .frame(false)
                                    };
                                    if ui.add(button).clicked() {
                                        react = Some(emoji.to_owned());
                                    }
                                }
                            });
                            ui.add_space(SP_1_5);
                            ui.horizontal(|ui| {
                                let field_w = (stage_w - 24.0 - 52.0).max(80.0);
                                let t = self.tokens();
                                if let Some(live_viewer) = &mut self.panels.updates.viewer {
                                    crate::widgets::text_field(
                                        ui,
                                        t,
                                        &mut live_viewer.reply,
                                        &crate::i18n::t("updates.reply_hint"),
                                        field_w,
                                    );
                                }
                                if crate::widgets::icon_button(
                                    ui,
                                    t,
                                    crate::icons::Icon::Send,
                                    30.0,
                                    &crate::i18n::t("updates.reply_send"),
                                    None,
                                )
                                .clicked()
                                {
                                    send_reply = true;
                                }
                            });
                        }
                    });
                });
            });

        // Settle the frame's actions against the live state.
        if retry_photo {
            self.media.photo_fetch.remove(&vid);
            if let Some(live_viewer) = &mut self.panels.updates.viewer {
                live_viewer.dispatched = None;
            }
        }
        if send_reply {
            self.send_status_reply();
        }
        if let Some(emoji) = react {
            self.react_to_status(&status, &emoji);
        }
        if ask_delete {
            self.shell.ui_confirm =
                Some(crate::state::UiConfirm::DeleteStatus { message_id: status.id.clone() });
        }
        if toggle_viewers {
            if let Some(live_viewer) = &mut self.panels.updates.viewer {
                live_viewer.show_viewers = !live_viewer.show_viewers;
            }
        }
        if step != 0 {
            if let Some(live_viewer) = &mut self.panels.updates.viewer {
                let next = (index as i32 + step).clamp(0, run.len() as i32 - 1) as usize;
                live_viewer.index = next;
                live_viewer.dispatched = None;
                live_viewer.error = None;
                live_viewer.show_viewers = false;
            }
        }
        if close {
            // A status video's player goes with the viewer,
            // like the photo viewer's close stops its player.
            if self.media.video_player.as_ref().is_some_and(|pl| pl.key == vid) {
                self.media.video_player = None;
            }
            self.panels.updates.viewer = None;
        }
    }

    /// Paints a photo status's stage: the photo fitted to the
    /// stage once its bytes are here, the spinner while they
    /// travel, and the honest failure line when they could not
    /// be fetched (clicking the stage retries).
    fn paint_status_photo(&mut self, ui: &mut egui::Ui, stage_rect: egui::Rect, vid: u64) {
        let painter = ui.painter().clone();
        if let Some(tex) = self.media.textures.get(&vid) {
            let aspect = tex.aspect_ratio();
            let size = if aspect.is_finite() && aspect > 0.05 {
                let w = stage_rect.width().min(stage_rect.height() * aspect);
                Vec2::new(w, w / aspect)
            } else {
                stage_rect.size()
            };
            let rect = egui::Rect::from_center_size(stage_rect.center(), size);
            painter.image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            return;
        }
        painter.rect_filled(
            stage_rect,
            CornerRadius::same(12),
            egui::Color32::from_rgb(32, 32, 32),
        );
        match self.media.photo_fetch.get(&vid) {
            Some(PhotoFetchState::Failed) => {
                painter.text(
                    stage_rect.center(),
                    Align2::CENTER_CENTER,
                    crate::i18n::t("updates.photo_failed"),
                    FontId::proportional(12.0),
                    crate::shell::VIEWER_TEXT_SECONDARY,
                );
            }
            _ => {
                let spinner_rect =
                    egui::Rect::from_center_size(stage_rect.center(), Vec2::splat(36.0));
                let mut slot = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(spinner_rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                crate::widgets::spinner(&mut slot, 28.0);
            }
        }
    }

    /// Paints a status kind the viewer cannot present as
    /// media (a voice status, an unsupported payload): the
    /// typed kind label it carries, centered, never a
    /// fabricated player.
    fn paint_status_label(
        &mut self,
        ui: &mut egui::Ui,
        stage_rect: egui::Rect,
        status: &backend::LiveStatus,
    ) {
        let painter = ui.painter().clone();
        painter.rect_filled(
            stage_rect,
            CornerRadius::same(12),
            egui::Color32::from_rgb(32, 32, 32),
        );
        painter.text(
            stage_rect.center(),
            Align2::CENTER_CENTER,
            status_preview(status),
            crate::theme::medium(15.0),
            crate::shell::VIEWER_TEXT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{status_age_label, status_audience, status_preview};
    use crate::state::{App, Args, Screen};
    use eframe::egui::{Pos2, Vec2};

    /// A demo-mode app (no live session) on the Updates
    /// screen, the harness the status tests drive state and
    /// frames through.
    fn updates_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here (the calls tests' pattern).
        let mut app = App::new(Args::parse(), ctx);
        app.session.live = None;
        app.shell.screen = Screen::Updates;
        app
    }

    fn status(
        id: &str,
        author_jid: &str,
        name: &str,
        body: &str,
        timestamp: i64,
        from_me: bool,
    ) -> backend::LiveStatus {
        backend::LiveStatus {
            id: id.to_owned(),
            author_jid: author_jid.to_owned(),
            author_name: if from_me { None } else { Some(name.to_owned()) },
            body: body.to_owned(),
            timestamp,
            from_me,
            kind: backend::LiveMessageKind::Text,
            background_argb: Some(0xFF00_A884),
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
        }
    }

    const SARAH: &str = "628111@s.whatsapp.net";
    const EMMA: &str = "628222@s.whatsapp.net";

    #[test]
    fn feed_groups_by_author_newest_first() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "morning", 1_000, false));
        app.apply_status_received(status("e1", EMMA, "Emma", "hi", 2_000, false));
        app.apply_status_received(status("s2", SARAH, "Sarah", "later", 3_000, false));
        let rows = app.feed_rows();
        assert_eq!(rows.len(), 2);
        // Sarah's newest (3000) outranks Emma's (2000).
        assert_eq!(rows[0].author_jid, SARAH);
        assert_eq!(rows[0].count, 2);
        assert_eq!(rows[0].unviewed, 2);
        assert_eq!(rows[0].preview, "later");
        assert_eq!(rows[1].author_jid, EMMA);
        assert_eq!(rows[1].count, 1);
    }

    #[test]
    fn muted_authors_are_flagged_on_their_feed_rows() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "morning", 1_000, false));
        app.apply_status_received(status("e1", EMMA, "Emma", "hi", 2_000, false));
        app.set_status_muted(SARAH, true);
        let rows = app.feed_rows();
        let sarah = rows.iter().find(|r| r.author_jid == SARAH).unwrap();
        let emma = rows.iter().find(|r| r.author_jid == EMMA).unwrap();
        assert!(sarah.muted, "the muted author files under the muted section");
        assert!(!emma.muted);
        app.set_status_muted(SARAH, false);
        let rows = app.feed_rows();
        assert!(!rows.iter().find(|r| r.author_jid == SARAH).unwrap().muted);
    }

    #[test]
    fn unviewed_dot_follows_the_feed_split() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        // An empty feed carries no dot.
        assert!(!app.updates_has_unviewed());
        app.apply_status_received(status("s1", SARAH, "Sarah", "morning", 1_000, false));
        app.apply_status_received(status("e1", EMMA, "Emma", "hi", 2_000, false));
        // Fresh statuses from either author light the dot.
        assert!(app.updates_has_unviewed());
        // Viewing one author's run leaves the other's dot.
        app.panels.updates.viewed.insert("s1".to_owned());
        assert!(app.updates_has_unviewed());
        // Viewing everything clears it.
        app.panels.updates.viewed.insert("e1".to_owned());
        assert!(!app.updates_has_unviewed());
        // A muted author's unviewed status never lights it.
        app.apply_status_received(status("s2", SARAH, "Sarah", "later", 3_000, false));
        app.set_status_muted(SARAH, true);
        assert!(!app.updates_has_unviewed());
        app.set_status_muted(SARAH, false);
        assert!(app.updates_has_unviewed());
    }

    #[test]
    fn unviewed_dot_ignores_expired_statuses() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "morning", 1_000, false));
        // In its own era the status is fresh and lights the dot.
        assert!(app.updates_has_unviewed());
        // A newer status moves the timeline more than a
        // lifetime past the first one; viewed, it contributes
        // nothing itself, and the expired first status must
        // not hold the dot lit either.
        app.apply_status_received(status("e1", EMMA, "Emma", "next day", 91_000, false));
        app.panels.updates.viewed.insert("e1".to_owned());
        assert!(!app.updates_has_unviewed());
    }

    #[test]
    fn status_audience_applies_the_privacy_mode() {
        let contacts: Vec<String> = ["a@s.whatsapp.net", "b@s.whatsapp.net", "c@s.whatsapp.net"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(status_audience(&contacts, "contacts", &[]), contacts);
        assert_eq!(
            status_audience(&contacts, "except", &["b@s.whatsapp.net".to_owned()]),
            ["a@s.whatsapp.net".to_owned(), "c@s.whatsapp.net".to_owned()]
        );
        assert_eq!(
            status_audience(
                &contacts,
                "share_with",
                &["c@s.whatsapp.net".to_owned(), "c@s.whatsapp.net".to_owned()],
            ),
            ["c@s.whatsapp.net".to_owned()],
            "the share list is the audience, duplicates dropped"
        );
        assert_eq!(
            status_audience(&contacts, "unknown-mode", &[]),
            contacts,
            "an unknown mode falls back to the contacts audience"
        );
    }

    #[test]
    fn viewed_marks_advance_the_open_index() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "one", 1_000, false));
        app.apply_status_received(status("s2", SARAH, "Sarah", "two", 2_000, false));
        app.panels.updates.viewed.insert("s1".to_owned());
        let rows = app.feed_rows();
        assert_eq!(rows[0].unviewed, 1);
        // The run is oldest first: s1 viewed, so the viewer
        // opens at s2 (index 1).
        assert_eq!(rows[0].open_index, 1);
        app.panels.updates.viewed.insert("s2".to_owned());
        let rows = app.feed_rows();
        assert_eq!(rows[0].unviewed, 0);
        assert_eq!(rows[0].open_index, 0);
    }

    #[test]
    fn posted_then_echo_keeps_one_entry() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_posted("Shipping day".to_owned(), "m1".to_owned());
        assert_eq!(app.panels.updates.mine.len(), 1);
        // The same post redelivered by the broadcast replaces
        // the local entry instead of doubling it.
        app.apply_status_received(status("m1", "", "", "Shipping day", 5_000, true));
        assert_eq!(app.panels.updates.mine.len(), 1);
        assert_eq!(app.my_status_subtitle(), "Shipping day");
    }

    #[test]
    fn revoke_removes_from_feed_and_mine() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "gone soon", 1_000, false));
        app.apply_status_received(status("m1", "", "", "mine", 2_000, true));
        app.panels.updates.viewed.insert("s1".to_owned());
        app.apply_status_revoked("s1");
        assert!(app.panels.updates.feed.is_empty());
        assert!(!app.panels.updates.viewed.contains("s1"));
        app.apply_status_revoked("m1");
        assert!(app.panels.updates.mine.is_empty());
    }

    #[test]
    fn prune_drops_the_maps_of_pruned_statuses() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("old", SARAH, "Sarah", "expired", 1_000, false));
        app.apply_status_received(status("new", SARAH, "Sarah", "fresh", 91_000, false));
        app.panels.updates.viewed.insert("old".to_owned());
        app.panels.updates.viewed.insert("new".to_owned());
        app.panels.updates.reaction_actors.insert(
            "old".to_owned(),
            std::collections::HashMap::from([(
                "628333@s.whatsapp.net".to_owned(),
                "❤️".to_owned(),
            )]),
        );
        app.panels.updates.reaction_actors.insert(
            "new".to_owned(),
            std::collections::HashMap::from([(
                "628333@s.whatsapp.net".to_owned(),
                "👍".to_owned(),
            )]),
        );
        app.prune_statuses();
        assert_eq!(app.panels.updates.feed.len(), 1);
        assert!(
            !app.panels.updates.viewed.contains("old"),
            "a pruned status takes its viewed mark with it"
        );
        assert!(
            !app.panels.updates.reaction_actors.contains_key("old"),
            "a pruned status takes its reaction actors with it"
        );
        assert!(app.panels.updates.viewed.contains("new"));
        assert!(app.panels.updates.reaction_actors.contains_key("new"));
    }

    #[test]
    fn reactions_count_by_actor_and_mine_settles() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "look", 1_000, false));
        app.apply_status_reaction("s1", "628333@s.whatsapp.net", "❤️");
        app.apply_status_reaction("s1", "628444@s.whatsapp.net", "❤️");
        app.apply_status_reaction("s1", "628555@s.whatsapp.net", "👍");
        let entry = &app.panels.updates.feed[0];
        let mut counts = entry.status.reactions.clone();
        counts.sort();
        assert_eq!(counts, vec![("❤️".to_owned(), 2), ("👍".to_owned(), 1)]);
        // An actor changing their reaction moves the count.
        app.apply_status_reaction("s1", "628555@s.whatsapp.net", "❤️");
        let entry = &app.panels.updates.feed[0];
        assert_eq!(entry.status.reactions, vec![("❤️".to_owned(), 3)]);
        // My own reaction settles from the server's word.
        app.apply_status_reaction("s1", "Me", "😂");
        assert_eq!(app.panels.updates.feed[0].status.my_reaction.as_deref(), Some("😂"));
        app.apply_status_reaction("s1", "Me", "");
        assert_eq!(app.panels.updates.feed[0].status.my_reaction, None);
    }

    #[test]
    fn reaction_failure_rolls_back_to_the_previous() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "look", 1_000, false));
        app.panels.updates.feed[0].status.my_reaction = Some("❤️".to_owned());
        app.panels.updates.reaction_pending.insert("s1".to_owned(), Some("❤️".to_owned()));
        app.panels.updates.feed[0].status.my_reaction = Some("👍".to_owned());
        app.apply_status_reaction_failed("s1", "boom");
        assert_eq!(app.panels.updates.feed[0].status.my_reaction.as_deref(), Some("❤️"));
        assert!(!app.panels.updates.reaction_pending.contains_key("s1"));
    }

    #[test]
    fn delete_landing_removes_and_settles_the_viewer() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("m1", "", "", "mine", 1_000, true));
        app.open_status_viewer(None, true, 0);
        app.panels.updates.viewer.as_mut().unwrap().deleting = true;
        app.apply_status_deleted("m1");
        assert!(app.panels.updates.mine.is_empty());
        assert!(!app.panels.updates.viewer.as_ref().unwrap().deleting);
    }

    #[test]
    fn prune_uses_the_status_timeline_clock() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        // A scripted-era timeline: the newest status anchors
        // "now", so the one 25 hours older is past its life
        // while both are far from the wall clock.
        app.apply_status_received(status("old", SARAH, "Sarah", "old", 1_000, false));
        app.apply_status_received(status("new", SARAH, "Sarah", "new", 1_000 + 25 * 3600, false));
        assert_eq!(app.panels.updates.feed.len(), 1);
        assert_eq!(app.panels.updates.feed[0].status.id, "new");
    }

    #[test]
    fn demo_text_post_is_local_and_closes_the_composer() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.panels.updates.composer_open = true;
        app.panels.updates.draft = "  Shipping day  ".to_owned();
        app.post_my_status();
        assert_eq!(app.panels.updates.mine.len(), 1);
        assert_eq!(app.panels.updates.mine[0].status.id, "local-status-1");
        assert_eq!(app.panels.updates.mine[0].status.body, "Shipping day");
        assert!(!app.panels.updates.composer_open);
        // An empty draft refuses inside the composer.
        app.panels.updates.composer_open = true;
        app.panels.updates.draft = "   ".to_owned();
        app.post_my_status();
        assert_eq!(app.panels.updates.mine.len(), 1);
        assert!(app.panels.updates.error.is_some());
        assert!(app.panels.updates.composer_open);
    }

    /// The viewer's reply in demo mode lands as a local echo
    /// in the author's chat: the regression test for the
    /// send that used to return early without a session and
    /// swallow the typed text whole.
    #[test]
    fn demo_status_reply_lands_in_the_authors_chat() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "hello status", 1_000, false));
        app.open_status_viewer(Some(SARAH.to_owned()), false, 0);
        app.panels.updates.viewer.as_mut().unwrap().reply = "  nice one  ".to_owned();
        app.send_status_reply();
        assert!(
            app.panels.updates.viewer.as_ref().unwrap().reply.is_empty(),
            "the reply field clears once the reply lands"
        );
        let chat_id = crate::live::jid_id(SARAH);
        let chat = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .expect("the reply opens the author's direct chat");
        let echo = chat.messages.last().expect("the echo landed in the chat");
        assert_eq!(echo.body, "nice one");
        assert_eq!(echo.quoted_body.as_deref(), Some("hello status"));
    }

    /// A demo-mode reaction lands on the local status and a
    /// second tap of the same emoji takes it back: the
    /// regression test for the emoji row that was inert
    /// without a session.
    #[test]
    fn demo_status_reaction_lands_on_the_status() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status("s1", SARAH, "Sarah", "hello status", 1_000, false));
        let shown = app.panels.updates.feed[0].status.clone();
        app.react_to_status(&shown, "\u{2764}");
        assert_eq!(
            app.panels.updates.feed[0].status.my_reaction.as_deref(),
            Some("\u{2764}"),
            "the reaction lands on the local status"
        );
        let shown = app.panels.updates.feed[0].status.clone();
        app.react_to_status(&shown, "\u{2764}");
        assert_eq!(
            app.panels.updates.feed[0].status.my_reaction, None,
            "the same emoji again removes it"
        );
    }

    #[test]
    fn previews_and_age_labels_read_like_the_reference() {
        let photo = status("p1", SARAH, "Sarah", "", 1_000, false);
        let mut photo = photo;
        photo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: String::new(),
            seconds: 0,
            size_bytes: 0,
        };
        assert_eq!(status_preview(&photo), "Photo");
        photo.body = "at the beach".to_owned();
        assert_eq!(status_preview(&photo), "at the beach");
        assert_eq!(status_age_label(1_030, 1_000), "Just now");
        assert_eq!(status_age_label(1_000 + 5 * 60, 1_000), "5m ago");
        assert_eq!(status_age_label(1_000 + 2 * 3600, 1_000), "2h ago");
    }

    /// The Updates screen, the viewer over a text status, and
    /// the composer all draw real frames without panicking:
    /// draw-time side effects (the viewed mark, the fetch
    /// dispatch) are exercised, not just state assignments.
    #[test]
    fn updates_surfaces_draw_frames() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.apply_status_received(status(
            "s1",
            SARAH,
            "Sarah",
            "hello status",
            1_700_000_000,
            false,
        ));
        app.apply_status_received(status("m1", "", "", "my own", 1_700_000_100, true));
        let mut time = 0.0f64;
        let drive = |app: &mut App, time: &mut f64| {
            *time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1180.0, 760.0))),
                time: Some(*time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ctx| {
                let mut root = egui::Ui::new(
                    ctx.clone(),
                    egui::Id::unique("updates_test_root"),
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1180.0, 760.0))),
                );
                app.draw_updates(&mut root);
                app.draw_status_composer(ctx);
                app.draw_status_viewer(ctx);
            });
            out.textures_delta.clear();
        };
        drive(&mut app, &mut time);
        app.open_status_viewer(Some(SARAH.to_owned()), false, 0);
        drive(&mut app, &mut time);
        drive(&mut app, &mut time);
        assert!(app.panels.updates.viewed.contains("s1"), "viewing marks the status viewed");
        app.panels.updates.viewer = None;
        app.panels.updates.composer_open = true;
        app.panels.updates.draft = "draft".to_owned();
        drive(&mut app, &mut time);
    }

    /// Every text a frame painted, recursively: the
    /// portrait composition tests read the surface by what
    /// is actually on it.
    fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for shape in shapes {
            collect(&shape.shape, &mut out);
        }
        out
    }

    /// Drives the portrait Updates surface at phone size
    /// and returns the texts the frame painted.
    fn drive_portrait(ctx: &egui::Context, app: &mut App) -> Vec<String> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(450.0, 800.0))),
            time: Some(1.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("portrait_updates_test_root"),
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(450.0, 800.0))),
            );
            app.draw_updates(&mut root);
        });
        // The headless frame's texture deltas (the font
        // atlas on a fresh context) have no renderer to
        // apply them; clear them, as the other frame
        // drivers do, so the drop does not panic.
        out.textures_delta.clear();
        painted_texts(&out.shapes)
    }

    /// The portrait Updates surface composes the phone
    /// anatomy: the surface title, the Add status card
    /// leading the card row, the author cards, and the
    /// channels under their own section title, with no
    /// search field anywhere while the search state is
    /// closed.
    #[test]
    fn portrait_updates_surface_composes_cards() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.shell.single_pane = true;
        app.shell.portrait = true;
        app.apply_status_received(status(
            "s1",
            SARAH,
            "Sarah",
            "hello status",
            1_700_000_000,
            false,
        ));
        let texts = drive_portrait(&ctx, &mut app);
        assert!(texts.iter().any(|x| x == "Updates"), "surface title: {texts:?}");
        assert!(texts.iter().any(|x| x == "Add status"), "add card: {texts:?}");
        assert!(texts.iter().any(|x| x == "Sarah"), "author card: {texts:?}");
        assert!(texts.iter().any(|x| x == "Channels"), "channels section: {texts:?}");
        assert!(
            !texts.iter().any(|x| x.contains("Search...")),
            "no search field while closed: {texts:?}"
        );
    }

    /// A text status's card cover is the status's own
    /// background colour at card size: the cover is the
    /// status itself, never stock imagery.
    #[test]
    fn portrait_status_card_cover_is_the_status_colour() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.shell.single_pane = true;
        app.shell.portrait = true;
        app.apply_status_received(status(
            "s1",
            SARAH,
            "Sarah",
            "hello status",
            1_700_000_000,
            false,
        ));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(450.0, 800.0))),
            time: Some(1.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("portrait_updates_cover_test_root"),
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(450.0, 800.0))),
            );
            app.draw_updates(&mut root);
        });
        out.textures_delta.clear();
        let cover = egui::Color32::from_rgb(0x00, 0xA8, 0x84);
        let found = out.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Rect(r) => {
                r.fill == cover
                    && (r.rect.width() - super::STATUS_CARD_W).abs() < 0.5
                    && (r.rect.height() - super::STATUS_CARD_H).abs() < 0.5
            }
            _ => false,
        });
        assert!(found, "the text status paints its colour as a card cover");
    }

    /// The portrait surface's one search filters both
    /// sections: status authors by name and channel rows
    /// by title, from the one field (its hint paints once
    /// while the field is empty).
    #[test]
    fn portrait_updates_search_filters_both_sections() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        app.shell.single_pane = true;
        app.shell.portrait = true;
        app.apply_status_received(status("s1", SARAH, "Sarah", "hello", 1_700_000_000, false));
        app.apply_status_received(status("e1", EMMA, "Emma", "hi", 1_700_000_100, false));
        app.panels.updates.portrait_search_open = true;
        let texts = drive_portrait(&ctx, &mut app);
        assert_eq!(
            texts.iter().filter(|x| x.contains("Search...")).count(),
            1,
            "exactly one search field on the surface: {texts:?}"
        );
        app.panels.updates.portrait_search = "sarah".to_owned();
        let texts = drive_portrait(&ctx, &mut app);
        assert!(texts.iter().any(|x| x == "Sarah"), "match stays: {texts:?}");
        assert!(!texts.iter().any(|x| x == "Emma"), "non-match filtered: {texts:?}");
        assert!(
            !texts.iter().any(|x| x == "City News Daily"),
            "channels filter by the same field: {texts:?}"
        );
    }

    /// One transparent pixel as a PNG: the smallest image
    /// `decode_photo` accepts, standing in for a video
    /// thumbnail in the cover tests.
    const ONE_PIXEL_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8,
        6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 252, 207, 192, 80,
        15, 0, 4, 133, 1, 128, 132, 169, 140, 33, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// A local video post's cover: its own bytes are video
    /// and never decode as a photo, so the cover must fall
    /// through to the video thumbnail instead of giving up
    /// on the first candidate.
    #[test]
    fn cover_texture_falls_through_to_the_video_thumbnail() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        let mut video = status("v1", "me", "", "", 1_700_000_000, true);
        video.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Video,
            caption: String::new(),
            seconds: 4,
            size_bytes: 1024,
        };
        video.video_thumbnail = Some(ONE_PIXEL_PNG.to_vec());
        let entry = crate::state::StatusEntry {
            status: video,
            // An MP4 header: image bytes it is not, so the
            // photo decode fails and the fall-through is
            // what the test exercises.
            local_bytes: Some(vec![
                0, 0, 0, 24, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm',
            ]),
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(500.0, 800.0));
        let ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("cover_test_root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        assert!(
            app.status_cover_texture(&ui, &entry).is_some(),
            "the video thumbnail covers a local video whose own bytes never decode as a photo"
        );
    }

    /// The first candidate still wins when it decodes: a
    /// photo post's own bytes are the cover, and the
    /// fall-through never runs.
    #[test]
    fn cover_texture_keeps_the_first_decodable_candidate() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        let mut photo = status("p1", "me", "", "", 1_700_000_000, true);
        photo.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: String::new(),
            seconds: 0,
            size_bytes: 70,
        };
        photo.photo_thumbnail = Some(ONE_PIXEL_PNG.to_vec());
        let entry = crate::state::StatusEntry {
            status: photo,
            local_bytes: Some(ONE_PIXEL_PNG.to_vec()),
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(500.0, 800.0));
        let ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("cover_first_candidate_root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        assert!(
            app.status_cover_texture(&ui, &entry).is_some(),
            "a photo post still covers from its own bytes"
        );
    }

    /// The My Status card reads a cached poster without
    /// the entry: once the thumbnail is decoded, the
    /// card's cover lookup needs no media bytes, so the
    /// video file behind the post is never copied to
    /// paint it.
    #[test]
    fn my_status_card_reads_the_cached_poster_without_the_entry() {
        let ctx = egui::Context::default();
        let mut app = updates_app(&ctx);
        let mut video = status("v1", "me", "", "", 1_700_000_000, true);
        video.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Video,
            caption: String::new(),
            seconds: 4,
            size_bytes: 1_000_000,
        };
        video.video_thumbnail = Some(ONE_PIXEL_PNG.to_vec());
        let entry = crate::state::StatusEntry {
            status: video,
            // A megabyte of video bytes: the copy the old
            // card made on every frame.
            local_bytes: Some(vec![0u8; 1_000_000]),
        };
        app.panels.updates.mine.push(entry.clone());
        assert!(app.my_status_cover_cached().is_none(), "no poster cached yet");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(500.0, 800.0));
        let ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("my_status_cached_root"),
            egui::UiBuilder::new().max_rect(screen),
        );
        assert!(
            app.status_cover_texture(&ui, &entry).is_some(),
            "the first frame decodes the thumbnail"
        );
        assert!(
            app.my_status_cover_cached().is_some(),
            "once cached, the card needs no entry bytes"
        );
    }
}
