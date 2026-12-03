//! The profile dock's gallery (design standard section 25):
//! the open chat's media, links and documents, collected from
//! the conversation by the pure core derivations beside the
//! counts that advertise them. Every item acts through the
//! path its kind already owns: a photo opens the photo
//! viewer, a video, sticker, carousel or document locates its
//! message in the stream (its own player and download live
//! there), and a link opens through the system opener. Like
//! the dock bodies, this is a free function over state pieces;
//! the clicks it gathers land in [`GalleryActions`] and the
//! panel applies them after the draw.

use crate::icons::Icon;
use crate::state::GallerySection;
use crate::theme::{rgb, SP_1, SP_2, SP_2_5, SP_HALF};
use core::model::{Message, MessageKind};
use core::theme::Tokens;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// Clicks gathered while the gallery renders, applied by the
/// panel after the draw.
#[derive(Default)]
pub(crate) struct GalleryActions {
    /// Back to the profile body.
    pub back: bool,
    /// Switch to this gallery section.
    pub section: Option<GallerySection>,
    /// Open this photo in the viewer.
    pub view_photo: Option<u64>,
    /// Locate this message in the stream.
    pub locate: Option<u64>,
    /// Locate this message, named with the chat that owns
    /// it: message ids are only unique within a chat, so a
    /// cross-chat surface (the media hub) resolves through
    /// this pair, never the bare id above.
    pub locate_item: Option<(u64, u64)>,
    /// Start the display fetch for these photo messages.
    pub fetch_photos: Vec<u64>,
    /// Start the display fetch for these sticker messages.
    pub fetch_stickers: Vec<u64>,
    /// Open the global media hub (the Media empty state
    /// "See media from all chats" row).
    pub open_media_hub: bool,
}

/// Paints a texture into a cell with cover cropping (the cell
/// is filled; the overflow is cropped symmetrically), the
/// gallery grid's one image treatment.
pub(super) fn paint_cover(
    painter: &egui::Painter,
    tex: egui::TextureId,
    rect: Rect,
    tex_aspect: f32,
) {
    let cell_aspect = rect.width() / rect.height().max(1.0);
    let uv = if tex_aspect > cell_aspect {
        let w = cell_aspect / tex_aspect;
        let x0 = (1.0 - w) / 2.0;
        Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + w, 1.0))
    } else {
        let h = tex_aspect / cell_aspect.max(0.01);
        let y0 = (1.0 - h) / 2.0;
        Rect::from_min_max(Pos2::new(0.0, y0), Pos2::new(1.0, y0 + h))
    };
    painter.image(tex, rect, uv, Color32::WHITE);
}

/// The URL's host for a link row's title line: the scheme and
/// path fall away, leaving the site the link leads to.
fn link_host(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/').next().unwrap_or(rest).to_owned()
}

/// A document's size line, in the units the document bubble
/// uses: bytes below 1 KiB, KiB below a MiB, one-decimal MiB
/// above it.
fn doc_size(size_bytes: u64) -> String {
    if size_bytes < 1024 {
        format!("{size_bytes} B")
    } else if size_bytes < 1024 * 1024 {
        format!("{} KB", size_bytes / 1024)
    } else {
        format!("{:.1} MB", size_bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The height of the empty-state text block: the 20 pt title
/// line, the SP_1 gap and the 13 pt body line.
const EMPTY_STATE_BLOCK_H: f32 = 44.0;

/// The native empty state for one gallery tab: a centred
/// title over its explanation, nothing else. The block is
/// centred in the space under the tabs: in the native
/// reference (image-007ea6df, 583x1141) the block spans
/// y 593-722 under a tabs baseline at y 179, so its centre
/// sits at 49.7 percent of the region below the tabs. The
/// native Media tab also carries a "See media from all
/// chats" link under the text (see `media_section`),
/// which opens the global media hub.
pub(crate) fn native_empty_state(ui: &mut egui::Ui, t: Tokens, title: &str, body: &str) {
    ui.add_space(((ui.available_height() - EMPTY_STATE_BLOCK_H) / 2.0).max(0.0));
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).size(20.0).color(rgb(t.text_primary)));
        ui.add_space(SP_1);
        ui.label(RichText::new(body).size(13.0).color(rgb(t.text_secondary)));
    });
}

/// The gallery body: back row, the section tabs, and the
/// active section's content, newest first.
#[allow(clippy::too_many_arguments)]
pub(crate) fn profile_gallery_body(
    ui: &mut egui::Ui,
    t: Tokens,
    media: &mut crate::state::MediaState,
    live: Option<&crate::live::LiveSession>,
    demo_allowed: bool,
    source: &[Message],
    section: GallerySection,
    actions: &mut GalleryActions,
) {
    // Back row: the way back to the profile. The native
    // surface carries no title here; the tabs below name the
    // sections.
    ui.horizontal(|ui| {
        if crate::widgets::icon_button(
            ui,
            t,
            Icon::ArrowBack,
            28.0,
            &crate::i18n::t("common.back"),
            None,
        )
        .clicked()
        {
            actions.back = true;
        }
    });
    ui.add_space(SP_2);
    // Section tabs in the native order (Media, Docs, Links):
    // equal-width labels, the active one in the primary text
    // colour with the accent underline, the rest secondary.
    // The cross-chat "see media from all chats" row the
    // native empty state carries is not drawn: this client
    // has no all-chats media hub for it to open (UNVERIFIED).
    let tab_w = ui.available_width() / 3.0;
    let (tab_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
    for (i, (label, sec)) in [
        (crate::i18n::t("profile.counts_media"), GallerySection::Media),
        (crate::i18n::t("profile.counts_docs"), GallerySection::Docs),
        (crate::i18n::t("profile.counts_links"), GallerySection::Links),
    ]
    .iter()
    .enumerate()
    {
        let cell = Rect::from_min_size(
            Pos2::new(tab_rect.left() + tab_w * i as f32, tab_rect.top()),
            Vec2::new(tab_w, tab_rect.height()),
        );
        let resp = ui.interact(cell, ui.scope_id().with(("gallery_tab", i)), Sense::click());
        let active = section == *sec;
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(14.0),
            rgb(if active { t.text_primary } else { t.text_secondary }),
        );
        if active {
            ui.painter().hline(
                cell.x_range(),
                cell.bottom() - 1.0,
                Stroke::new(2.0_f32, rgb(t.accent)),
            );
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            actions.section = Some(*sec);
        }
    }
    ui.painter().hline(
        tab_rect.x_range(),
        tab_rect.bottom() - 0.5,
        Stroke::new(1.0_f32, rgb(t.border)),
    );
    ui.add_space(SP_2_5);
    match section {
        GallerySection::Media => media_section(ui, t, media, live, demo_allowed, source, actions),
        GallerySection::Links => links_section(ui, t, source, actions),
        GallerySection::Docs => docs_section(ui, t, source, actions),
    }
}

/// The Media section: a three-column grid of square cells,
/// one per media message, newest first. Photos paint their
/// own thumbnail or bytes (the same tile states the stream
/// decides by); videos paint their embedded frame; stickers
/// their bytes; view-once and carousel cells are placeholders
/// that locate the message, never content.
pub(crate) fn media_section(
    ui: &mut egui::Ui,
    t: Tokens,
    media: &mut crate::state::MediaState,
    live: Option<&crate::live::LiveSession>,
    demo_allowed: bool,
    source: &[Message],
    actions: &mut GalleryActions,
) {
    let items = core::model::gallery_media(source);
    if items.is_empty() {
        native_empty_state(
            ui,
            t,
            &crate::i18n::t("profile.gallery_media_empty"),
            &crate::i18n::t("profile.gallery_media_empty_body"),
        );
        // The native Media empty state carries one more row:
        // the green link to the global media hub, which the
        // rail gallery entry also opens.
        ui.add_space(SP_2);
        ui.vertical_centered(|ui| {
            let link = ui
                .add(
                    egui::Label::new(
                        RichText::new(crate::i18n::t("profile.gallery_see_all_media"))
                            .size(13.0)
                            .color(rgb(t.accent)),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if link.clicked() {
                actions.open_media_hub = true;
            }
        });
        return;
    }
    let gap = 4.0;
    let cols = 3usize;
    let cell = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(48.0);
    let ctx = ui.ctx().clone();
    for row in items.iter().rev().collect::<Vec<_>>().chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for msg in row {
                media_cell(ui, t, media, live, demo_allowed, &ctx, msg, cell, actions);
            }
        });
        ui.add_space(gap);
    }
}

/// One media grid cell: paints the message's tile and records
/// its click.
#[allow(clippy::too_many_arguments)]
pub(crate) fn media_cell(
    ui: &mut egui::Ui,
    t: Tokens,
    media: &mut crate::state::MediaState,
    live: Option<&crate::live::LiveSession>,
    demo_allowed: bool,
    ctx: &egui::Context,
    msg: &Message,
    cell: f32,
    actions: &mut GalleryActions,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
    // Pointer factors are read here, before the match arms move
    // the response into their cursor calls; the wash itself is
    // painted after the match so it lies over the cell content.
    let cell_hov = crate::anim::hover_factor(ui, ("gallery_cell", msg.id), resp.hovered());
    let cell_press =
        crate::anim::press_factor(ui, ("gallery_cell", msg.id), resp.is_pointer_button_down_on());
    let painter = ui.painter();
    // Cell base: the panel-alt surface every placeholder and
    // not-yet-loaded tile stands on.
    painter.rect_filled(rect, CornerRadius::same(crate::theme::RADIUS_MICRO), rgb(t.bg_panel_alt));
    let view_once = msg.is_view_once();
    match &msg.kind {
        MessageKind::Image { .. } if !view_once => {
            let tex = crate::state::App::photo_thumb_texture(media, live, ctx, msg.id)
                .or_else(|| {
                    media
                        .textures
                        .get(&msg.id)
                        .map(|h| (h.id(), h.size_vec2().x / h.size_vec2().y.max(1.0)))
                })
                .or_else(|| {
                    demo_allowed.then(|| {
                        // The shared demo texture, built once
                        // like every other surface's: building
                        // it here per cell per frame regenerates
                        // and re-uploads the whole image for
                        // every photo cell on every frame.
                        let handle = media
                            .photo_texture
                            .get_or_insert_with(|| crate::media::demo_photo(ctx));
                        (handle.id(), 1.0)
                    })
                });
            match tex {
                Some((id, aspect)) => paint_cover(painter, id, rect, aspect),
                None => {
                    // No pixels yet: the photo glyph, and the
                    // display fetch starts (the stream's rule:
                    // fetch on render while the tile is idle).
                    crate::icons::draw(
                        painter,
                        Icon::Image,
                        rect.center(),
                        crate::icons::SIZE_CONTROL,
                        rgb(t.text_faint),
                        rgb(t.bg_panel_alt),
                    );
                    if !media.textures.contains_key(&msg.id)
                        && !media.photo_fetch.contains_key(&msg.id)
                    {
                        actions.fetch_photos.push(msg.id);
                    }
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.view_photo = Some(msg.id);
            }
        }
        MessageKind::Video { secs, .. } if !view_once => {
            if let Some((id, aspect)) =
                crate::state::App::video_thumb_texture(media, live, ctx, msg.id)
            {
                // The frame's own aspect is the texture's; the
                // cell crops it like a photo.
                paint_cover(painter, id, rect, aspect);
            } else {
                crate::icons::draw(
                    painter,
                    Icon::Video,
                    rect.center(),
                    crate::icons::SIZE_CONTROL,
                    rgb(t.text_faint),
                    rgb(t.bg_panel_alt),
                );
            }
            // Play marker and duration: the cell leads to the
            // stream's player, and says so.
            crate::icons::draw(
                painter,
                Icon::Play,
                rect.center(),
                crate::icons::SIZE_CONTROL,
                rgb(t.text_primary),
                rgb(t.bg_panel_alt),
            );
            painter.text(
                Pos2::new(rect.right() - 5.0, rect.bottom() - 5.0),
                egui::Align2::RIGHT_BOTTOM,
                format!("{}:{:02}", secs / 60, secs % 60),
                egui::FontId::proportional(10.0),
                rgb(t.text_primary),
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.locate = Some(msg.id);
            }
        }
        MessageKind::Sticker if !view_once => {
            match media.textures.get(&msg.id) {
                Some(handle) => {
                    let size = handle.size_vec2();
                    let scale =
                        (rect.width() / size.x.max(1.0)).min(rect.height() / size.y.max(1.0));
                    let fitted = Rect::from_center_size(rect.center(), size * scale);
                    painter.image(
                        handle.id(),
                        fitted,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => {
                    crate::icons::draw(
                        painter,
                        Icon::Smile,
                        rect.center(),
                        crate::icons::SIZE_CONTROL,
                        rgb(t.text_faint),
                        rgb(t.bg_panel_alt),
                    );
                    if !media.sticker_fetch.contains_key(&msg.id) {
                        actions.fetch_stickers.push(msg.id);
                    }
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.locate = Some(msg.id);
            }
        }
        _ => {
            // View-once media and carousels: a placeholder cell
            // (the lock for view-once, the blocks glyph for a
            // carousel) that locates the message in the stream,
            // where its own rules apply. View-once content is
            // never painted here.
            let icon = if view_once { Icon::Lock } else { Icon::Blocks };
            crate::icons::draw(
                painter,
                icon,
                rect.center(),
                crate::icons::SIZE_CONTROL,
                rgb(t.text_faint),
                rgb(t.bg_panel_alt),
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.locate = Some(msg.id);
            }
        }
    }
    // Pointer feedback, painted last so it lies over whatever
    // the cell holds. The wash is
    // lighter than a list row's (it lies over imagery) and
    // crossfades on the shared factors.
    let hov = cell_hov;
    let press = cell_press;
    if press > 0.001 {
        painter.rect_filled(
            rect,
            CornerRadius::same(crate::theme::RADIUS_MICRO),
            crate::theme::glass_wash(t, t.bg_panel_alt, (press * 115.0) as u8),
        );
    } else if hov > 0.001 {
        painter.rect_filled(
            rect,
            CornerRadius::same(crate::theme::RADIUS_MICRO),
            crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 70.0) as u8),
        );
    }
}

/// The Links section: one row per link, newest first, the
/// preview's title (or the host) over the URL. A click opens
/// the URL through the system opener.
pub(crate) fn links_section(
    ui: &mut egui::Ui,
    t: Tokens,
    source: &[Message],
    actions: &mut GalleryActions,
) {
    let rows: Vec<(Option<u64>, &Message, String)> = core::model::gallery_links(source)
        .into_iter()
        .map(|link| (None, link.message, link.url))
        .collect();
    links_rows(ui, t, &rows, actions, false);
}

/// The Links section over cross-chat hub items, each named
/// with the chat that owns it, in the style of
/// `docs_section_keyed`: a click reports the (chat, message)
/// pair in `locate_item`, so the hub acts on the item's own
/// chat even when another chat carries a message with the
/// same id (ids are only unique within a chat). While the
/// hub is selecting, the caller routes that pair to its
/// selection toggle instead of opening the URL.
pub(crate) fn links_section_keyed(
    ui: &mut egui::Ui,
    t: Tokens,
    items: &[(u64, Message)],
    actions: &mut GalleryActions,
    selecting: bool,
) {
    let rows: Vec<(Option<u64>, &Message, String)> = items
        .iter()
        .filter_map(|(chat_id, m)| {
            core::model::gallery_links(std::slice::from_ref(m))
                .into_iter()
                .next()
                .map(|link| (Some(*chat_id), link.message, link.url))
        })
        .collect();
    links_rows(ui, t, &rows, actions, selecting);
}

/// What a link row click reports: in selection mode, the
/// item's (chat, message) pair, for the caller to toggle;
/// otherwise nothing, and the row opens the URL itself. A
/// per-chat row carries no chat, so it can never report a
/// pair.
pub(crate) fn link_click_item(
    selecting: bool,
    chat_id: Option<u64>,
    msg_id: u64,
) -> Option<(u64, u64)> {
    if selecting {
        chat_id.map(|chat_id| (chat_id, msg_id))
    } else {
        None
    }
}

/// The Links rows themselves: `rows` are the section's
/// links in source order, each optionally named with its
/// owning chat; the rows paint newest first. A click opens
/// the URL through the system opener, except in the keyed
/// hub's selection mode, where it reports the item's
/// (chat, message) pair in `locate_item` for the caller to
/// toggle, exactly like the hub's Media and Docs branches.
fn links_rows(
    ui: &mut egui::Ui,
    t: Tokens,
    rows: &[(Option<u64>, &Message, String)],
    actions: &mut GalleryActions,
    selecting: bool,
) {
    if rows.is_empty() {
        native_empty_state(
            ui,
            t,
            &crate::i18n::t("profile.gallery_links_empty"),
            &crate::i18n::t("profile.gallery_links_empty_body"),
        );
        return;
    }
    for (chat_id, msg, url) in rows.iter().rev() {
        let chat_id = *chat_id;
        let url = url.as_str();
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
        let hov = crate::anim::hover_factor(ui, ("gallery_link_row", msg.id), resp.hovered());
        if hov > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
            );
        }
        let press = crate::anim::press_factor(
            ui,
            ("gallery_link_row", msg.id),
            resp.is_pointer_button_down_on(),
        );
        if press > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
            );
        }
        let painter = ui.painter();
        let title = msg
            .link_preview
            .as_ref()
            .map(|p| p.title.trim())
            .filter(|title| !title.is_empty())
            .map_or_else(|| link_host(url), str::to_owned);
        let left = rect.left() + 10.0;
        let budget = (rect.width() - 20.0).max(0.0);
        let title = crate::widgets::ellipsize(ui, &title, crate::theme::medium(15.0), budget);
        painter.text(
            Pos2::new(left, rect.top() + 15.0),
            egui::Align2::LEFT_CENTER,
            title,
            crate::theme::medium(15.0),
            rgb(t.text_primary),
        );
        let url_text = crate::widgets::ellipsize(ui, url, egui::FontId::proportional(12.0), budget);
        painter.text(
            Pos2::new(left, rect.top() + 35.0),
            egui::Align2::LEFT_CENTER,
            url_text,
            egui::FontId::proportional(12.0),
            rgb(t.accent),
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            if let Some(key) = link_click_item(selecting, chat_id, msg.id) {
                actions.locate_item = Some(key);
            } else if !selecting {
                let _ = open::that(url);
            }
        }
        ui.add_space(SP_HALF);
    }
}

/// The Docs section: one row per document, newest first, the
/// file's name over its size and date. A click locates the
/// message in the stream, where the document's own download
/// lives.
pub(crate) fn docs_section(
    ui: &mut egui::Ui,
    t: Tokens,
    source: &[Message],
    actions: &mut GalleryActions,
) {
    let rows: Vec<(Option<u64>, &Message)> =
        core::model::gallery_docs(source).into_iter().map(|m| (None, m)).collect();
    docs_rows(ui, t, &rows, actions);
}

/// The Docs section over cross-chat hub items, each named
/// with the chat that owns it: a click reports the (chat,
/// message) pair in `locate_item`, so the hub acts on the
/// item's own chat even when another chat carries a message
/// with the same id (ids are only unique within a chat).
pub(crate) fn docs_section_keyed(
    ui: &mut egui::Ui,
    t: Tokens,
    items: &[(u64, Message)],
    actions: &mut GalleryActions,
) {
    let rows: Vec<(Option<u64>, &Message)> = items
        .iter()
        .filter(|(_, m)| !core::model::gallery_docs(std::slice::from_ref(m)).is_empty())
        .map(|(chat_id, m)| (Some(*chat_id), m))
        .collect();
    docs_rows(ui, t, &rows, actions);
}

/// The Docs rows themselves: `rows` are the section's
/// documents in source order, each optionally named with
/// its owning chat; the rows paint newest first.
fn docs_rows(
    ui: &mut egui::Ui,
    t: Tokens,
    rows: &[(Option<u64>, &Message)],
    actions: &mut GalleryActions,
) {
    if rows.is_empty() {
        native_empty_state(
            ui,
            t,
            &crate::i18n::t("profile.gallery_docs_empty"),
            &crate::i18n::t("profile.gallery_docs_empty_body"),
        );
        return;
    }
    for &(chat_id, msg) in rows.iter().rev() {
        let MessageKind::Document { name, size_bytes, .. } = &msg.kind else {
            continue;
        };
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
        let hov = crate::anim::hover_factor(ui, ("gallery_doc_row", msg.id), resp.hovered());
        if hov > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
            );
        }
        let press = crate::anim::press_factor(
            ui,
            ("gallery_doc_row", msg.id),
            resp.is_pointer_button_down_on(),
        );
        if press > 0.001 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(crate::theme::RADIUS_SMALL),
                crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
            );
        }
        let painter = ui.painter();
        crate::icons::draw(
            painter,
            Icon::Document,
            Pos2::new(rect.left() + 18.0, rect.center().y),
            crate::icons::SIZE_CONTROL,
            rgb(t.text_secondary),
            rgb(t.bg_panel),
        );
        let left = rect.left() + 38.0;
        let budget = (rect.width() - 48.0).max(0.0);
        let name = crate::widgets::ellipsize(ui, name, crate::theme::medium(15.0), budget);
        painter.text(
            Pos2::new(left, rect.top() + 15.0),
            egui::Align2::LEFT_CENTER,
            name,
            crate::theme::medium(15.0),
            rgb(t.text_primary),
        );
        let day = msg.day_label();
        let meta = if day.is_empty() || day == "Today" {
            format!("{} · {}", doc_size(*size_bytes), msg.time)
        } else {
            format!(
                "{} · {} · {}",
                doc_size(*size_bytes),
                crate::live::day_label_display(day),
                msg.time
            )
        };
        painter.text(
            Pos2::new(left, rect.top() + 35.0),
            egui::Align2::LEFT_CENTER,
            meta,
            egui::FontId::proportional(12.0),
            rgb(t.text_secondary),
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            actions.locate = Some(msg.id);
            if let Some(chat_id) = chat_id {
                actions.locate_item = Some((chat_id, msg.id));
            }
        }
        ui.add_space(SP_HALF);
    }
}
