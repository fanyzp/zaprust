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
use core::theme::{Rgb, Tokens};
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
    /// Open the Calls dial sheet: enter a number, check it
    /// against WhatsApp, and call the resolved contact.
    CallNumber,
    /// Open the call-link creation dialog.
    NewCallLink,
    /// Open the status text composer.
    TextStatus,
    /// Open the system picker for a photo or video status.
    MediaStatus,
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
pub(crate) enum Pictogram {
    Status,
    Channels,
    Communities,
    /// The Communities panel's empty-state illustration: the
    /// pictorial artwork (pale card, pencil, bottle, people
    /// doodle) extracted from the owner's native reference
    /// screenshot, the panel background turned into alpha like
    /// the destination pictograms above.
    CommunitiesIntro,
}

impl Pictogram {
    /// The embedded raster for this pictogram.
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Status => include_bytes!("../assets/empty-states/status.png"),
            Self::Channels => include_bytes!("../assets/empty-states/channels.png"),
            Self::Communities => include_bytes!("../assets/empty-states/communities.png"),
            Self::CommunitiesIntro => {
                include_bytes!("../assets/empty-states/communities-intro.png")
            }
        }
    }

    /// The texture name the decoded pictogram is cached under.
    fn name(self) -> &'static str {
        match self {
            Self::Status => "empty-pictogram-status",
            Self::Channels => "empty-pictogram-channels",
            Self::Communities => "empty-pictogram-communities",
            Self::CommunitiesIntro => "empty-pictogram-communities-intro",
        }
    }

    /// The on-screen size in points: the size the pictogram
    /// measures in the native screenshots.
    pub(crate) fn display_size(self) -> Vec2 {
        match self {
            Self::Status => Vec2::new(83.0, 78.0),
            Self::Channels => Vec2::new(83.0, 83.0),
            Self::Communities => Vec2::new(96.0, 64.0),
            Self::CommunitiesIntro => Vec2::new(168.0, 156.0),
        }
    }
}

/// The decoded pictogram texture, decoded once and kept for
/// the life of the app (the brand texture's caching pattern).
/// A decode failure yields no pictogram rather than a
/// substitute glyph: the artwork is never improvised.
pub(crate) fn pictogram_texture(
    ctx: &egui::Context,
    pictogram: Pictogram,
) -> Option<egui::TextureId> {
    thread_local! {
        static CACHE: std::cell::RefCell<[Option<Option<egui::TextureHandle>>; 4]> =
            const { std::cell::RefCell::new([None, None, None, None]) };
    }
    let idx = match pictogram {
        Pictogram::Status => 0,
        Pictogram::Channels => 1,
        Pictogram::Communities => 2,
        Pictogram::CommunitiesIntro => 3,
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

/// Paints a destination pictogram bare in `rect` (no disc
/// behind it, owner ruling 1), at the caller's size.
pub(crate) fn paint_pictogram(ui: &egui::Ui, pictogram: Pictogram, rect: egui::Rect) {
    if let Some(tex) = pictogram_texture(ui.ctx(), pictogram) {
        ui.painter().image(
            tex,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

/// The encryption line directly under a panel's content when
/// the content leaves room for it (the Calls panel's native
/// S10 placement): paints the strip under `content_bottom`
/// inside the panel's inner rect and reports whether it fit.
pub(crate) fn paint_panel_e2ee_footer_under_content(
    ui: &egui::Ui,
    content_bottom: Option<f32>,
    t: Tokens,
    prefix: &str,
) -> bool {
    let Some(bottom) = content_bottom else { return false };
    let inner = ui.max_rect();
    let strip = egui::Rect::from_min_size(
        Pos2::new(inner.left(), bottom + crate::theme::SP_2),
        Vec2::new(inner.width(), 30.0),
    );
    if strip.bottom() > inner.bottom() {
        return false;
    }
    paint_panel_e2ee_footer_under(ui.painter(), strip, t, prefix);
    true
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

/// One Calls tile: a large square on a tile rung, its glyph
/// centred inside, and its label outside and below it in
/// secondary grey, the native construction (S10). The first
/// tile rests on `bg_tile` (#262828); the second and third
/// rest one step higher on `bg_tile_alt` (#343636), the two
/// fills S10 measures. Returns true on click.
/// What one Calls tile shows and the rung it rests on.
struct TileSpec<'a> {
    id: &'a str,
    icon: crate::icons::Icon,
    label: &'a str,
    rung: Rgb,
}

fn shortcut_tile(ui: &mut egui::Ui, t: Tokens, spec: TileSpec<'_>, left: f32, top: f32) -> bool {
    const W: f32 = 120.0;
    const H: f32 = 120.0;
    let rect = egui::Rect::from_min_size(Pos2::new(left, top), Vec2::new(W, H));
    let resp = ui.interact(rect, egui::Id::unique(("empty_tile", spec.id)), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("empty_tile_hov", spec.id), resp.hovered());
    let fill = rgb(core::theme::mix(spec.rung, t.text_primary, 0.07 * hov));
    ui.painter().rect_filled(rect, egui::CornerRadius::same(14), fill);
    crate::icons::draw(ui.painter(), spec.icon, rect.center(), 26.0, rgb(t.text_primary), fill);
    ui.painter().text(
        Pos2::new(rect.center().x, top + H + 25.0),
        Align2::CENTER_CENTER,
        spec.label,
        FontId::proportional(12.5),
        rgb(t.text_secondary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The Calls action block: two tiles on the top row, one
/// centred below, each label under its tile (S10's measured
/// geometry: 120pt tiles, a 90pt gap in the row, the second
/// row 116pt below the first row's foot).
fn calls_tiles(ui: &mut egui::Ui, t: Tokens, cx: f32, y: f32) -> Option<EmptyAction> {
    let mut action = None;
    let row_w = 120.0 * 2.0 + 90.0;
    let mut x = cx - row_w / 2.0;
    if shortcut_tile(
        ui,
        t,
        TileSpec {
            id: "calls_start",
            icon: crate::icons::Icon::VideoCall,
            label: &crate::i18n::t("empty.calls_start"),
            rung: t.bg_tile,
        },
        x,
        y,
    ) {
        action = Some(EmptyAction::StartCall);
    }
    x += 120.0 + 90.0;
    if shortcut_tile(
        ui,
        t,
        TileSpec {
            id: "calls_link",
            icon: crate::icons::Icon::Link,
            label: &crate::i18n::t("empty.calls_link"),
            rung: t.bg_tile_alt,
        },
        x,
        y,
    ) {
        action = Some(EmptyAction::NewCallLink);
    }
    if shortcut_tile(
        ui,
        t,
        TileSpec {
            id: "calls_dial",
            icon: crate::icons::Icon::Dialpad,
            label: &crate::i18n::t("empty.calls_dial"),
            rung: t.bg_tile_alt,
        },
        cx - 60.0,
        y + 120.0 + 116.0,
    ) {
        action = Some(EmptyAction::CallNumber);
    }
    action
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
        let screen = self.shell.screen;
        let mut action: Option<EmptyAction> = None;
        // The pane fill is the app background, not the chat
        // ground: the native empty right side measures #1D1F1F
        // (the rail rung, bg_app), while the open conversation's
        // ground measures #161717 (bg_chat). See
        // riset-nui/PALETTE-RECHECK-1.md.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                if self.shell.single_pane {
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
                            self.shell.conversation_open = false;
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
                let (pictogram, heading, sub): (Option<Pictogram>, Option<String>, Option<String>) =
                    match screen {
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
                let has_pane_footer = matches!(screen, Screen::Calls | Screen::Communities);
                let avail_h = rect.height() - if has_pane_footer { 30.0 } else { 0.0 };
                let mut y = rect.top() + ((avail_h - block_h) / 2.0).max(0.0);
                if let Some(p) = pictogram {
                    let size = p.display_size();
                    let prect = egui::Rect::from_min_size(Pos2::new(cx - size.x / 2.0, y), size);
                    paint_pictogram(ui, p, prect);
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
                        if let Some(a) = calls_tiles(ui, t, cx, y) {
                            action = Some(a);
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
                            crate::icons::Icon::PhotoCamera,
                            &crate::i18n::t("empty.status_media"),
                            cx + 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::MediaStatus);
                        }
                    }
                    Screen::Channels => {
                        // One circle only: native's Find
                        // channels state carries Explore
                        // alone, centred. Creation lives in
                        // the Channels panel header, not here.
                        if shortcut_circle(
                            ui,
                            t,
                            "channels_explore",
                            crate::icons::Icon::GridView,
                            &crate::i18n::t("empty.channels_explore"),
                            cx,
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
                self.panels.new_chat.open = true;
            }
            Some(EmptyAction::AddContact) => {
                self.panels.new_chat.open = true;
                self.panels.new_chat.step = NewChatStep::ContactForm;
            }
            Some(EmptyAction::InviteFriends) => {
                self.copy_invite_link(root.ctx());
            }
            Some(EmptyAction::StartCall) => {
                self.calls.picker_search.clear();
                self.calls.picker_open = true;
            }
            Some(EmptyAction::CallNumber) => {
                self.calls.dial.number.clear();
                self.calls.dial.checking = None;
                self.calls.dial.not_found = None;
                self.calls.dial.error = None;
                self.calls.dial.open = true;
            }
            Some(EmptyAction::NewCallLink) => {
                self.calls.link_create_open = true;
                self.calls.link_created = None;
            }
            Some(EmptyAction::TextStatus) => {
                self.panels.updates.composer_open = true;
                self.panels.updates.error = None;
            }
            Some(EmptyAction::MediaStatus) => {
                self.pick_status_media();
            }
            Some(EmptyAction::ExploreChannels) => {
                self.panels.channel_find_open = true;
                self.panels.channel_create_open = false;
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
            self.shell.notice =
                Some(crate::state::Notice::info(crate::i18n::t("empty.invite_unavailable")));
        } else {
            let link = format!("https://wa.me/{number}");
            ctx.copy_text(link.clone());
            self.shell.notice = Some(crate::state::Notice::info(crate::i18n::tf(
                "empty.invite_copied",
                "link",
                &link,
            )));
        }
    }
}

/// The composed empty state for a call history with no calls
/// at all: a soft disc with the phone glyph, a title and a
/// supporting line, centred in the space the panel hands it.
/// The search and filter no-match case keeps the plain
/// `widgets::empty_state` label; this one is only for a truly
/// empty history, so it can afford to be a small illustration.
pub(crate) fn calls_empty_state(ui: &mut egui::Ui, t: core::theme::Tokens) {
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
