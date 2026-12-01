//! Per-destination empty states for the content pane, plus the
//! end-to-end encryption footers (NUI-9, reworked after the
//! second critique pass).
//!
//! The native Windows client gives every rail destination its
//! own right-side empty state instead of one generic placeholder:
//! Chats carries a row of shortcut circles, Calls three large
//! tiles, Status and Channels a pictogram with two shortcut
//! circles, and Communities a pictogram with no actions at all.
//! The Chats circles are Send document, Add contact and Invite
//! friends; the native fourth circle (Ask Meta AI) is skipped
//! by the owner's ruling. Invite friends copies the account's
//! own click-to-chat link (`https://wa.me/<own number>`, built
//! from the adopted own-profile JID) to the clipboard and says
//! so in a notice: that is the invite artifact this app can
//! really issue, so the circle is wired, never dead.
//!
//! The destination pictograms are raster assets extracted from
//! the owner's native screenshots (see
//! [`pictogram_texture`]): native shows them large and bare on
//! the pane, with no disc behind them, and owner ruling 1
//! requires pictorial artwork to be native-derived raster, not
//! vector redraws.
//!
//! Encryption footers come in two native shapes. The list
//! panels (Chats, Calls) carry the line at the foot of the
//! panel with the encryption phrase in the accent green. The
//! right pane carries it only on Calls and Communities, in
//! plain secondary grey with no accent, painted on the pane's
//! own background so no darker band crosses it. Chats, Status
//! and Channels right panes have no footer at all.

use crate::state::{App, NewChatStep, Screen};
use crate::theme::rgb;
use core::theme::Tokens;
use eframe::egui::{self, Align2, FontId, Pos2, Sense, Vec2};

/// One shortcut on an empty state. Every variant performs the
/// real action it names; there are no decorative buttons here.
#[derive(Clone, Copy)]
enum EmptyAction {
    /// Open the new-chat picker (Send document lands here too:
    /// a document is sent into a chat, so the picker is the
    /// first real step of that flow).
    NewChatPicker,
    /// Open the new-chat popup on its new-contact form.
    AddContact,
    /// Copy the account's own click-to-chat invite link.
    InviteFriends,
    /// Open the Calls panel's contact picker to start a call.
    StartCall,
    /// Open the call-link creation dialog.
    NewCallLink,
    /// Open the status text composer.
    TextStatus,
    /// Open the system picker for a photo or video status.
    MediaStatus,
    /// Open the Channels panel's create form.
    CreateChannel,
    /// Open the Channels panel's find-by-link form.
    ExploreChannels,
}

/// The bare pictogram a destination's empty state carries,
/// extracted from the owner's native screenshots: Status from
/// S11, Channels from S12, Communities from S13 (tight crops,
/// the pane background turned into alpha, the measured native
/// grey kept as the fill). Calls has none: its native pane is
/// the tiles alone. The assets ship at twice the display size
/// recorded here, so the draw downscales cleanly.
#[derive(Clone, Copy)]
enum Pictogram {
    Status,
    Channels,
    Communities,
}

impl Pictogram {
    /// The embedded raster for this pictogram.
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Status => include_bytes!("../assets/empty-states/status.png"),
            Self::Channels => include_bytes!("../assets/empty-states/channels.png"),
            Self::Communities => include_bytes!("../assets/empty-states/communities.png"),
        }
    }

    /// The texture name the decoded pictogram is cached under.
    fn name(self) -> &'static str {
        match self {
            Self::Status => "empty-pictogram-status",
            Self::Channels => "empty-pictogram-channels",
            Self::Communities => "empty-pictogram-communities",
        }
    }

    /// The on-screen size in points: the size the pictogram
    /// measures in the native screenshots.
    fn display_size(self) -> Vec2 {
        match self {
            Self::Status => Vec2::new(83.0, 78.0),
            Self::Channels => Vec2::new(83.0, 83.0),
            Self::Communities => Vec2::new(96.0, 64.0),
        }
    }
}

/// The decoded pictogram texture, decoded once and kept for
/// the life of the app (the brand texture's caching pattern).
/// A decode failure yields no pictogram rather than a
/// substitute glyph: the artwork is never improvised.
fn pictogram_texture(ctx: &egui::Context, pictogram: Pictogram) -> Option<egui::TextureId> {
    thread_local! {
        static CACHE: std::cell::RefCell<[Option<Option<egui::TextureHandle>>; 3]> =
            const { std::cell::RefCell::new([None, None, None]) };
    }
    let idx = match pictogram {
        Pictogram::Status => 0,
        Pictogram::Channels => 1,
        Pictogram::Communities => 2,
    };
    CACHE.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots[idx].is_none() {
            slots[idx] = Some(image::load_from_memory(pictogram.bytes()).ok().map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture(pictogram.name(), color, egui::TextureOptions::LINEAR)
            }));
        }
        slots[idx].as_ref().unwrap().as_ref().map(egui::TextureHandle::id)
    })
}

/// The end-to-end encryption line for a surface: a lock glyph
/// and one sentence. `accent_phrase` colours the encryption
/// phrase with the accent, the list-panel construction; the
/// right pane's line is plain secondary grey throughout, the
/// way native paints it there.
fn e2ee_layout_job(t: Tokens, prefix: &str, accent_phrase: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = FontId::proportional(12.5);
    job.append(
        prefix,
        0.0,
        egui::text::TextFormat {
            font_id: font.clone(),
            color: rgb(t.text_secondary),
            ..Default::default()
        },
    );
    job.append(
        &crate::i18n::t("e2ee.phrase"),
        0.0,
        egui::text::TextFormat {
            font_id: font,
            color: if accent_phrase { rgb(t.accent) } else { rgb(t.text_secondary) },
            ..Default::default()
        },
    );
    job
}

/// Paints the encryption line centred in `strip`. The strip
/// is first filled with `fill`, so the line owns its strip
/// instead of painting over whatever the surface left there.
fn paint_e2ee_line(
    painter: &egui::Painter,
    strip: egui::Rect,
    t: Tokens,
    prefix: &str,
    accent_phrase: bool,
    fill: egui::Color32,
) {
    painter.rect_filled(strip, egui::CornerRadius::ZERO, fill);
    let galley = painter.layout_job(e2ee_layout_job(t, prefix, accent_phrase));
    let total_w = 14.0 + 6.0 + galley.size().x;
    let cy = strip.center().y;
    let mut x = strip.center().x - total_w / 2.0;
    crate::icons::draw(
        painter,
        crate::icons::Icon::Lock,
        Pos2::new(x + 7.0, cy),
        13.0,
        rgb(t.text_secondary),
        fill,
    );
    x += 14.0 + 6.0;
    painter.galley(Pos2::new(x, cy - galley.size().y / 2.0), galley, rgb(t.text_secondary));
}

/// The 30pt strip at the bottom of `rect`, where the pinned
/// encryption footers sit.
fn bottom_strip(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        Pos2::new(rect.left(), rect.bottom() - 30.0),
        Vec2::new(rect.width(), 30.0),
    )
}

/// The encryption footer at the foot of a list panel (Chats,
/// Calls): painted after the panel, from the panel's own rect,
/// with the accent phrase, on the panel ground.
pub(crate) fn paint_panel_e2ee_footer(
    root: &egui::Ui,
    panel_rect: egui::Rect,
    t: Tokens,
    prefix: &str,
) {
    paint_e2ee_line(root.painter(), bottom_strip(panel_rect), t, prefix, true, rgb(t.bg_panel));
}

/// The encryption line directly under a panel's content, with
/// a hairline above it: the Calls panel's native placement
/// (S10), where the footer follows the last content row instead
/// of pinning to the window's bottom edge. `strip` is the 30pt
/// band the line paints in, on the panel ground.
pub(crate) fn paint_panel_e2ee_footer_under(
    painter: &egui::Painter,
    strip: egui::Rect,
    t: Tokens,
    prefix: &str,
) {
    let top = strip.top();
    painter.line_segment(
        [Pos2::new(strip.left(), top), Pos2::new(strip.right(), top)],
        egui::Stroke::new(1.0, rgb(t.border)),
    );
    paint_e2ee_line(painter, strip, t, prefix, true, rgb(t.bg_panel));
}

/// One shortcut circle: a filled disc on the top ladder rung
/// (`bg_search`) with its glyph, and its label centred under it.
/// Returns true on click.
fn shortcut_circle(
    ui: &mut egui::Ui,
    t: Tokens,
    id: &str,
    icon: crate::icons::Icon,
    label: &str,
    center_x: f32,
    top: f32,
) -> bool {
    const D: f32 = 56.0;
    let rect = egui::Rect::from_min_size(Pos2::new(center_x - D / 2.0, top), Vec2::splat(D));
    let resp = ui.interact(rect, egui::Id::unique(("empty_circle", id)), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("empty_circle_hov", id), resp.hovered());
    let fill = rgb(core::theme::mix(t.bg_search, t.text_primary, 0.07 * hov));
    ui.painter().circle_filled(rect.center(), D / 2.0, fill);
    crate::icons::draw(ui.painter(), icon, rect.center(), 24.0, rgb(t.text_primary), fill);
    ui.painter().text(
        Pos2::new(center_x, top + D + 14.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        rgb(t.text_primary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One Calls tile: a large square on the tile rung (`bg_tile`,
/// the measured #262828), its glyph centred inside, and its
/// label outside and below it in secondary grey, the native
/// construction (S10). Returns true on click.
fn shortcut_tile(
    ui: &mut egui::Ui,
    t: Tokens,
    id: &str,
    icon: crate::icons::Icon,
    label: &str,
    left: f32,
    top: f32,
) -> bool {
    const W: f32 = 120.0;
    const H: f32 = 120.0;
    let rect = egui::Rect::from_min_size(Pos2::new(left, top), Vec2::new(W, H));
    let resp = ui.interact(rect, egui::Id::unique(("empty_tile", id)), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("empty_tile_hov", id), resp.hovered());
    let fill = rgb(core::theme::mix(t.bg_tile, t.text_primary, 0.07 * hov));
    ui.painter().rect_filled(rect, egui::CornerRadius::same(14), fill);
    crate::icons::draw(ui.painter(), icon, rect.center(), 26.0, rgb(t.text_primary), fill);
    ui.painter().text(
        Pos2::new(rect.center().x, top + H + 25.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        rgb(t.text_secondary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// The content pane's empty state for the active
    /// destination, replacing the old single generic placeholder
    /// (brand mark, product name, one link) that every
    /// destination shared. Shown while no conversation is open
    /// in the pane; the layout is the native one per destination
    /// (see the module note), centred in the pane. Only Calls
    /// and Communities carry the encryption line at the foot of
    /// the pane, in its plain right-pane form. In single-pane
    /// mode a back chevron at the top returns to the list,
    /// mirroring the conversation header.
    pub(crate) fn draw_conversation_placeholder(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let screen = self.screen;
        let mut action: Option<EmptyAction> = None;
        // The pane fill is the app background, not the chat
        // ground: the native empty right side measures #1D1F1F
        // (the rail rung, bg_app), while the open conversation's
        // ground measures #161717 (bg_chat). See
        // riset-nui/PALETTE-RECHECK-1.md.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                if self.single_pane {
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
                            self.conversation_open = false;
                        }
                    });
                }
                let rect = ui.available_rect_before_wrap();
                let cx = rect.center().x;
                // The destination's pictogram, heading and
                // subheading, where the native state carries
                // them. Chats has none of the three: its native
                // state is the circles row alone (the owner's
                // screenshots), so nothing is invented above it
                // here. Calls has none either: the tiles alone.
                let (pictogram, heading, sub): (
                    Option<Pictogram>,
                    Option<String>,
                    Option<String>,
                ) = match screen {
                    Screen::Updates => (
                        Some(Pictogram::Status),
                        Some(crate::i18n::t("empty.status_title")),
                        Some(crate::i18n::t("empty.status_sub")),
                    ),
                    Screen::Channels => (
                        Some(Pictogram::Channels),
                        Some(crate::i18n::t("empty.channels_title")),
                        Some(crate::i18n::t("empty.channels_sub")),
                    ),
                    Screen::Communities => (
                        Some(Pictogram::Communities),
                        Some(crate::i18n::t("empty.communities_title")),
                        Some(crate::i18n::t("empty.communities_sub")),
                    ),
                    _ => (None, None, None),
                };
                // Vertical budget: pictogram, heading,
                // subheading, then the action row; the block is
                // centred as one.
                let sub_galley = sub.as_ref().map(|s| {
                    ui.painter().layout(
                        s.clone(),
                        FontId::proportional(14.0),
                        rgb(t.text_secondary),
                        420.0,
                    )
                });
                // The Calls action block: two tiles on the top
                // row, one centred below, each label under its
                // tile (S10's measured geometry: 120pt tiles, a
                // 90pt gap in the row, the second row 116pt
                // below the first row's foot).
                const CALLS_BLOCK_H: f32 = 120.0 + 116.0 + 120.0 + 38.0;
                let mut block_h = 0.0;
                if let Some(p) = pictogram {
                    block_h += p.display_size().y + 18.0;
                }
                if heading.is_some() {
                    block_h += 30.0 + 8.0;
                }
                if let Some(g) = &sub_galley {
                    block_h += g.size().y + 20.0;
                }
                block_h += if screen == Screen::Calls { CALLS_BLOCK_H } else { 56.0 + 28.0 };
                // The pane footer (Calls, Communities) reserves
                // its strip at the foot; the block centres in
                // what remains above it.
                let has_pane_footer =
                    matches!(screen, Screen::Calls | Screen::Communities);
                let avail_h = rect.height() - if has_pane_footer { 30.0 } else { 0.0 };
                let mut y = rect.top() + ((avail_h - block_h) / 2.0).max(0.0);
                if let Some(p) = pictogram {
                    let size = p.display_size();
                    if let Some(tex) = pictogram_texture(ui.ctx(), p) {
                        let prect = egui::Rect::from_min_size(
                            Pos2::new(cx - size.x / 2.0, y),
                            size,
                        );
                        ui.painter().image(
                            tex,
                            prect,
                            egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    y += size.y + 18.0;
                }
                if let Some(heading) = &heading {
                    ui.painter().text(
                        Pos2::new(cx, y + 15.0),
                        Align2::CENTER_CENTER,
                        heading,
                        crate::theme::semibold(22.0),
                        rgb(t.text_primary),
                    );
                    y += 30.0 + 8.0;
                }
                if let Some(g) = sub_galley {
                    let size = g.size();
                    ui.painter().galley(Pos2::new(cx - size.x / 2.0, y), g, rgb(t.text_secondary));
                    y += size.y + 20.0;
                }
                // The action row, per destination.
                match screen {
                    Screen::Calls => {
                        let row_w = 120.0 * 2.0 + 90.0;
                        let mut x = cx - row_w / 2.0;
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_start",
                            crate::icons::Icon::VideoCall,
                            &crate::i18n::t("empty.calls_start"),
                            x,
                            y,
                        ) {
                            action = Some(EmptyAction::StartCall);
                        }
                        x += 120.0 + 90.0;
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_link",
                            crate::icons::Icon::Link,
                            &crate::i18n::t("empty.calls_link"),
                            x,
                            y,
                        ) {
                            action = Some(EmptyAction::NewCallLink);
                        }
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_dial",
                            crate::icons::Icon::Dialpad,
                            &crate::i18n::t("empty.calls_dial"),
                            cx - 60.0,
                            y + 120.0 + 116.0,
                        ) {
                            action = Some(EmptyAction::StartCall);
                        }
                    }
                    Screen::Updates => {
                        if shortcut_circle(
                            ui,
                            t,
                            "status_text",
                            crate::icons::Icon::Edit,
                            &crate::i18n::t("empty.status_text"),
                            cx - 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::TextStatus);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "status_media",
                            crate::icons::Icon::Camera,
                            &crate::i18n::t("empty.status_media"),
                            cx + 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::MediaStatus);
                        }
                    }
                    Screen::Channels => {
                        if shortcut_circle(
                            ui,
                            t,
                            "channels_create",
                            crate::icons::Icon::Plus,
                            &crate::i18n::t("empty.channels_create"),
                            cx - 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::CreateChannel);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "channels_explore",
                            crate::icons::Icon::GridView,
                            &crate::i18n::t("empty.channels_explore"),
                            cx + 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::ExploreChannels);
                        }
                    }
                    Screen::Communities => {
                        // No actions: the native Communities empty
                        // state carries none.
                    }
                    _ => {
                        // Chats (and the filtered chat-list modes):
                        // Send document, Add contact, Invite
                        // friends, the native row minus the
                        // owner-skipped Meta AI circle.
                        if shortcut_circle(
                            ui,
                            t,
                            "chats_document",
                            crate::icons::Icon::Document,
                            &crate::i18n::t("empty.chats_document"),
                            cx - 144.0,
                            y,
                        ) {
                            action = Some(EmptyAction::NewChatPicker);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "chats_add_contact",
                            crate::icons::Icon::GroupAdd,
                            &crate::i18n::t("chats.add_contact"),
                            cx,
                            y,
                        ) {
                            action = Some(EmptyAction::AddContact);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "chats_invite",
                            crate::icons::Icon::Mail,
                            &crate::i18n::t("empty.chats_invite"),
                            cx + 144.0,
                            y,
                        ) {
                            action = Some(EmptyAction::InviteFriends);
                        }
                    }
                }
                // The encryption line at the foot of the pane:
                // native carries it here only on Calls and
                // Communities, in plain grey, on the pane's own
                // background (no band, no accent phrase).
                if has_pane_footer {
                    let prefix = match screen {
                        Screen::Calls => crate::i18n::t("e2ee.calls_prefix"),
                        _ => crate::i18n::t("e2ee.communities_prefix"),
                    };
                    paint_e2ee_line(
                        ui.painter(),
                        bottom_strip(rect),
                        t,
                        &prefix,
                        false,
                        rgb(t.bg_app),
                    );
                }
            },
        );
        match action {
            Some(EmptyAction::NewChatPicker) => {
                self.new_chat.open = true;
            }
            Some(EmptyAction::AddContact) => {
                self.new_chat.open = true;
                self.new_chat.step = NewChatStep::ContactForm;
            }
            Some(EmptyAction::InviteFriends) => {
                self.copy_invite_link(root.ctx());
            }
            Some(EmptyAction::StartCall) => {
                self.calls.picker_search.clear();
                self.calls.picker_open = true;
            }
            Some(EmptyAction::NewCallLink) => {
                self.calls.link_create_open = true;
                self.calls.link_created = None;
            }
            Some(EmptyAction::TextStatus) => {
                self.updates.composer_open = true;
                self.updates.error = None;
            }
            Some(EmptyAction::MediaStatus) => {
                self.pick_status_media();
            }
            Some(EmptyAction::CreateChannel) => {
                self.channel_create_open = true;
                self.channel_find_open = false;
            }
            Some(EmptyAction::ExploreChannels) => {
                self.channel_find_open = true;
                self.channel_create_open = false;
            }
            None => {}
        }
    }

    /// The Invite friends action: copies the account's own
    /// click-to-chat link to the clipboard and confirms it in a
    /// notice. The link is built from the account's phone JID
    /// (the first of [`App::own_jids`]): `wa.me/<number>` is the
    /// invite artifact WhatsApp itself issues for an account.
    /// Before the own profile has been read back there is no
    /// number to invite to, and the notice says so instead of
    /// copying a dead link.
    fn copy_invite_link(&mut self, ctx: &egui::Context) {
        let number: String = self
            .own_jids()
            .first()
            .map(|jid| jid.chars().take_while(|c| c.is_ascii_digit()).collect())
            .unwrap_or_default();
        if number.is_empty() {
            self.notice = Some(crate::state::Notice::info(crate::i18n::t("empty.invite_unavailable")));
        } else {
            let link = format!("https://wa.me/{number}");
            ctx.copy_text(link.clone());
            self.notice = Some(crate::state::Notice::info(crate::i18n::tf(
                "empty.invite_copied",
                "link",
                &link,
            )));
        }
    }
}
