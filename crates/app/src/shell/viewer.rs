use crate::state::App;
use crate::theme::rgb;
use eframe::egui::{self};

/// The media viewer's stage palette: the viewer is a
/// fixed dark stage in both themes (the WhatsApp viewer
/// convention), so its greys do not come from the theme
/// tokens; they are named once here instead of scattered as
/// literals across the paint code.
fn viewer_backdrop() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(8, 10, 12, 242)
}

/// Primary text on the viewer stage.
pub(crate) const VIEWER_TEXT: egui::Color32 = egui::Color32::from_rgb(234, 238, 241);

/// Secondary text on the viewer stage.
pub(crate) const VIEWER_TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(200, 208, 214);

/// Faint text on the viewer stage.
pub(crate) const VIEWER_TEXT_FAINT: egui::Color32 = egui::Color32::from_rgb(160, 170, 178);

impl App {
    /// Full-screen photo viewer. Regular photos open freely; a
    /// view-once photo consumes its allowance on close, and only
    /// when its real pixels were actually shown during the
    /// viewing: the bubble then collapses to the "Opened" receipt
    /// and can never be viewed again, like the real thing. A
    /// view-once photo whose bytes never arrived keeps its
    /// allowance (see `App::close_photo_viewer`).
    pub(crate) fn draw_photo_viewer(&mut self, root: &mut egui::Ui) {
        // Snapshot the photo id while open: the exit animation
        // outlives the state, like the other popups.
        if let Some(id) = self.media.viewing_photo {
            root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("photo_snap"), id));
        }
        let Some(view_p) = crate::anim::popup_phase(
            root.ctx(),
            "photo_viewer",
            self.media.viewing_photo.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.media.viewing_photo.is_none();
        let Some(id) = root.ctx().data(|d| d.get_temp::<u64>(egui::Id::unique("photo_snap")))
        else {
            return;
        };
        let t = self.tokens();
        // The reveal run restarts on every open: a short loading
        // phase, then the photo crossfades in. Closing stays manual
        // (Close button or Escape); nothing here auto-closes.
        let open_now = !exiting;
        let was_open: bool =
            root.ctx().data(|d| d.get_temp(egui::Id::unique("viewer_was_open"))).unwrap_or(false);
        // Navigation inside the viewer swaps the viewed item
        // without closing: the reveal and the fetch trigger below
        // key on the item changing, not only on the viewer
        // opening, so a stepped-to photo loads and reveals
        // exactly like a freshly opened one.
        let last_id: Option<u64> =
            root.ctx().data(|d| d.get_temp(egui::Id::unique("viewer_last_id")));
        let id_changed = open_now && was_open && last_id != Some(id);
        if open_now && (!was_open || id_changed) {
            self.shell.anim.viewer_reveal =
                Some(self.fresh_anim(crate::motion::dur::VIEWER, root.ctx()));
        }
        root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("viewer_was_open"), open_now));
        root.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("viewer_last_id"), id));
        let now = root.ctx().input(|i| i.time);
        let reveal_p =
            crate::motion::Anim::drive(&mut self.shell.anim.viewer_reveal, root.ctx(), now);
        let (caption, view_once, is_photo, video_secs, sender_name, day_label, time_label) = self
            .conversation
            .conversation
            .iter()
            .find(|m| m.id == id)
            .map(|m| {
                let (caption, view_once, is_photo, video_secs) = match &m.kind {
                    core::model::MessageKind::Image { caption, view_once } => {
                        (caption.clone(), *view_once, true, 0)
                    }
                    core::model::MessageKind::Video { caption, view_once, secs } => {
                        (caption.clone(), *view_once, false, *secs)
                    }
                    _ => (String::new(), false, false, 0),
                };
                // The metadata row's sender: the message's own
                // sender, or the account itself for outgoing media
                // (Message::sender is None for "me" by contract).
                let sender_name = m.sender.clone().unwrap_or_else(|| crate::i18n::t("viewer.you"));
                (
                    caption,
                    view_once,
                    is_photo,
                    video_secs,
                    sender_name,
                    m.day.clone(),
                    m.time.clone(),
                )
            })
            .unwrap_or_default();
        // The conversation's media items in stream order: the
        // viewer's navigation set. No view-once item but the
        // current one is part of it: an already-opened one has
        // collapsed to its receipt, and an unopened one's
        // thumbnail must not be shown here (the bubble withholds
        // it until the item is opened from the stream, and the
        // filmstrip below paints whatever this set carries).
        // The item currently open always is part of it, because
        // its single view is spent only when this viewing ends.
        let media_ids: Vec<u64> = self
            .conversation
            .conversation
            .iter()
            .filter(|m| {
                matches!(
                    m.kind,
                    core::model::MessageKind::Image { .. } | core::model::MessageKind::Video { .. }
                ) && !(m.is_view_once() && m.id != id)
            })
            .map(|m| m.id)
            .collect();
        let media_index = media_ids.iter().position(|&mid| mid == id);
        let prev_id = media_index.and_then(|i| i.checked_sub(1)).map(|i| media_ids[i]);
        let next_id = media_index.and_then(|i| media_ids.get(i + 1)).copied();
        // The size half of the metadata row, where the session
        // actually holds the bytes: a fetched video's byte count.
        // Photos keep no byte store (textures only), and the
        // Image/Video kinds carry no file name, so those parts of
        // the row are simply absent rather than invented.
        let size_label = if is_photo {
            None
        } else {
            self.media
                .video_bytes
                .get(&id)
                .map(|b| b.len() as u64)
                .or_else(|| {
                    self.media
                        .video_files
                        .get(&id)
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| m.len())
                })
                .map(video_size)
        };
        // Opening the viewer on a photo is what starts (or
        // retries) its display fetch: bubbles fetch regular
        // photos on sight, but a view-once photo is fetched only
        // once the user actually opens it.
        if open_now && (!was_open || id_changed) && is_photo {
            match self.photo_tile(id) {
                crate::media::PhotoTile::Idle => self.ensure_photo_fetch(id),
                crate::media::PhotoTile::Failed => self.retry_photo_fetch(id),
                _ => {}
            }
        }
        let tile = self.photo_tile(id);
        let paintable =
            matches!(tile, crate::media::PhotoTile::Real | crate::media::PhotoTile::Demo);
        // 0.0-0.55: loading only. 0.55-1.0: the photo crossfades in
        // with a slight scale-up. The reveal completes only when
        // there is something true to reveal: while a live photo is
        // still being fetched the loading phase holds, and a
        // failed fetch never reveals a substitute image.
        let photo_a =
            if paintable || exiting { ((reveal_p - 0.55) / 0.45).clamp(0.0, 1.0) } else { 0.0 };
        let spinner_a = if exiting || tile == crate::media::PhotoTile::Failed {
            0.0
        } else if paintable {
            (1.0 - photo_a * 1.6).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if tile == crate::media::PhotoTile::Demo && self.media.photo_texture.is_none() {
            self.media.photo_texture = Some(crate::media::demo_photo(root.ctx()));
        }
        let header = if is_photo {
            if view_once {
                crate::i18n::t("viewer.view_once")
            } else {
                crate::i18n::t("viewer.photo")
            }
        } else if view_once {
            crate::i18n::t("viewer.view_once_video")
        } else {
            crate::i18n::t("viewer.video")
        };
        let screen_rect = root.ctx().content_rect();
        let mut close = !exiting && root.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        // Keyboard navigation rides the same focus the Escape
        // close already assumes: while the viewer is up, the
        // arrow keys step through the conversation's media.
        let mut nav_to: Option<u64> = None;
        let mut download_clicked = false;
        if open_now {
            if root.ctx().input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                nav_to = prev_id.or(nav_to);
            }
            if root.ctx().input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                nav_to = next_id.or(nav_to);
            }
        }
        egui::Area::new(egui::Id::unique("photo_viewer"))
            .fixed_pos(screen_rect.min)
            .order(egui::Order::Foreground)
            .show(root.ctx(), |ui| {
                if view_p < 0.999 {
                    ui.set_opacity(view_p);
                }
                let (rect, _) = ui.allocate_exact_size(screen_rect.size(), egui::Sense::hover());
                ui.painter().rect_filled(rect, egui::CornerRadius::ZERO, viewer_backdrop());
                // Videos paint through their own body (the real
                // thumbnail, real decoded frames, honest states);
                // photos keep the reveal sequence below.
                let mut video_a = 0.0;
                if !is_photo {
                    video_a = self.draw_video_body(ui, rect, id, view_once, video_secs, exiting);
                }
                // The loading phase: a small spinner where the
                // photo will sit, fading out as the photo reveals.
                if is_photo && spinner_a > 0.001 {
                    ui.set_opacity(spinner_a * view_p);
                    let spinner_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                        egui::Vec2::splat(40.0),
                    );
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spinner_rect)
                            .layout(egui::Layout::top_down(egui::Align::Center)),
                    );
                    crate::widgets::spinner(&mut slot, 28.0);
                    ui.set_opacity(view_p);
                }
                // The photo's own pixels: the decoded real bytes,
                // or the demo fixture where that is the disclosed
                // content. A live photo whose bytes are not here
                // paints nothing in this block; the loading phase
                // or the failure note speaks for it instead.
                let mut photo_bottom: Option<f32> = None;
                if is_photo && photo_a > 0.001 {
                    ui.set_opacity(photo_a);
                    let tex = self.media.textures.get(&id).cloned().or_else(|| {
                        if tile == crate::media::PhotoTile::Demo {
                            self.media.photo_texture.clone()
                        } else {
                            None
                        }
                    });
                    if let Some(tex) = &tex {
                        if view_once && tile == crate::media::PhotoTile::Real {
                            // The real pixels are on screen: this
                            // viewing is what spends the single
                            // view, recorded for the close path.
                            self.media.view_once_shown = Some(id);
                        }
                        let max_w = (rect.width() - 120.0).min(620.0);
                        let scale = crate::motion::MODAL_SCALE
                            + (1.0 - crate::motion::MODAL_SCALE) * photo_a;
                        // Fit the texture's real aspect inside
                        // the stage, letterboxed: a portrait or
                        // square photo must never be stretched
                        // into a fixed landscape frame.
                        let tex_size = tex.size_vec2();
                        let aspect = if tex_size.y > 0.0 {
                            (tex_size.x / tex_size.y).clamp(0.05, 20.0)
                        } else {
                            1.0
                        };
                        let max_h = (rect.height() - 180.0).max(80.0);
                        let mut size = egui::Vec2::new(max_w, max_w / aspect);
                        if size.y > max_h {
                            size = egui::Vec2::new(max_h * aspect, max_h);
                        }
                        size *= scale;
                        let img_rect = egui::Rect::from_center_size(
                            egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                            size,
                        );
                        photo_bottom = Some(img_rect.bottom());
                        ui.painter().image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(
                                egui::Pos2::new(0.0, 0.0),
                                egui::Pos2::new(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                    }
                    ui.set_opacity(view_p);
                }
                // A failed fetch says so, in place of any image.
                if is_photo && !exiting && tile == crate::media::PhotoTile::Failed {
                    ui.painter().text(
                        egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("viewer.photo_failed"),
                        egui::FontId::proportional(15.0),
                        VIEWER_TEXT_SECONDARY,
                    );
                }
                // The caption reveals with the content, not
                // before it. It renders through the SAME
                // markdown pipeline the bubble caption uses
                // (markdown::galley: WhatsApp formatting, mention
                // color, wrapped at a width), so a long caption
                // wraps inside the stage instead of running off
                // it as the old single painter run did.
                let content_a = if is_photo { photo_a } else { video_a };
                if content_a > 0.001 && !caption.is_empty() {
                    let cap_y = photo_bottom.map_or_else(
                        || rect.center().y + (rect.width().min(740.0) * 400.0 / 600.0) / 2.0 + 2.0,
                        |bottom| bottom + 8.0,
                    );
                    ui.set_opacity(content_a * view_p);
                    let galley = crate::markdown::galley(
                        ui,
                        &core::bidi::display(&caption),
                        crate::theme::TEXT_BODY,
                        egui::Color32::from_rgb(230, 235, 240),
                        egui::Color32::from_rgb(38, 42, 46),
                        rgb(t.tick_read),
                        (rect.width() - 120.0).clamp(80.0, 620.0),
                    );
                    ui.painter().galley(
                        egui::Pos2::new(rect.center().x - galley.size().x / 2.0, cap_y),
                        galley,
                        egui::Color32::from_rgb(230, 235, 240),
                    );
                    ui.set_opacity(view_p);
                }
                ui.painter().text(
                    egui::Pos2::new(rect.center().x, rect.top() + 18.0),
                    egui::Align2::CENTER_TOP,
                    header,
                    egui::FontId::proportional(12.0),
                    VIEWER_TEXT_FAINT,
                );
                // The metadata row: who sent this, and when, in
                // the stage's secondary voice, under the kind
                // header. The size joins when the session holds
                // the bytes (see size_label); the media kinds
                // carry no file name, so none is shown.
                if !exiting {
                    let mut meta_parts = vec![sender_name.clone()];
                    let when = if day_label.is_empty() {
                        time_label.clone()
                    } else {
                        format!("{} {time_label}", crate::live::day_label_display(&day_label))
                    };
                    if !when.trim().is_empty() {
                        meta_parts.push(when);
                    }
                    if let Some(size) = &size_label {
                        meta_parts.push(size.clone());
                    }
                    ui.painter().text(
                        egui::Pos2::new(rect.center().x, rect.top() + 38.0),
                        egui::Align2::CENTER_TOP,
                        meta_parts.join("  ·  "),
                        egui::FontId::proportional(12.0),
                        VIEWER_TEXT_SECONDARY,
                    );
                }
                // Filmstrip: one thumbnail per media item in
                // the conversation, windowed around the current
                // position, each thumb a click target that steps
                // the viewer to it. The current thumb rides at
                // full strength with an accent bar under it; the
                // rest are dimmed, so the position reads without
                // a frame stroke (section 8: tone, not lines).
                if !exiting && media_ids.len() > 1 {
                    const THUMB: f32 = 40.0;
                    const THUMB_GAP: f32 = 6.0;
                    let idx = media_index.unwrap_or(0);
                    let visible = media_ids.len().min(11);
                    let start = idx.saturating_sub(visible / 2).min(media_ids.len() - visible);
                    let strip_w = visible as f32 * THUMB + (visible - 1) as f32 * THUMB_GAP;
                    let mut x = rect.center().x - strip_w / 2.0;
                    let strip_y = rect.bottom() - 108.0;
                    for (off, mid) in media_ids.iter().skip(start).take(visible).enumerate() {
                        let thumb_rect = egui::Rect::from_min_size(
                            egui::Pos2::new(x, strip_y),
                            egui::Vec2::splat(THUMB),
                        );
                        x += THUMB + THUMB_GAP;
                        let current = start + off == idx;
                        // The best pixels already on hand for
                        // this item: its decoded texture, its
                        // wire thumbnail or poster, or the demo
                        // fixture in demo mode. Nothing is
                        // fetched for the strip's sake.
                        let tex_id = self
                            .media
                            .textures
                            .get(mid)
                            .or_else(|| self.media.photo_thumb_textures.get(mid))
                            .or_else(|| self.media.video_textures.get(mid))
                            .map(|h| h.id())
                            .or_else(|| {
                                if self.photo_tile(*mid) == crate::media::PhotoTile::Demo {
                                    self.media.photo_texture.as_ref().map(|h| h.id())
                                } else {
                                    None
                                }
                            });
                        ui.painter().rect_filled(
                            thumb_rect,
                            egui::CornerRadius::same(crate::theme::RADIUS_MICRO),
                            egui::Color32::from_rgb(38, 42, 46),
                        );
                        if let Some(tex) = tex_id {
                            let tint = if current {
                                egui::Color32::WHITE
                            } else {
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 150)
                            };
                            ui.painter().image(
                                tex,
                                thumb_rect,
                                egui::Rect::from_min_max(
                                    egui::Pos2::new(0.0, 0.0),
                                    egui::Pos2::new(1.0, 1.0),
                                ),
                                tint,
                            );
                        }
                        if current {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    egui::Pos2::new(thumb_rect.left(), thumb_rect.bottom() + 4.0),
                                    egui::Vec2::new(THUMB, 3.0),
                                ),
                                egui::CornerRadius::same(2),
                                rgb(t.accent),
                            );
                        }
                        let resp = ui
                            .interact(
                                thumb_rect,
                                egui::Id::unique(("viewer_thumb", *mid)),
                                egui::Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() && !current {
                            nav_to = Some(*mid);
                        }
                    }
                }
                // Chrome row (bottom centre): the shared button
                // components, hosted in child Uis at absolute
                // rects because the stage paints in absolute
                // coordinates. Previous and next are the shared
                // icon button (absent at the ends of the media
                // list, never painted dead), download is the
                // shared icon button over download_media (absent
                // for view-once media, which is never saved), and
                // Close is the shared Primary button.
                if !exiting {
                    let row_y = rect.bottom() - 64.0;
                    // The Close button's own width is its label
                    // plus the component's padding (14 per side,
                    // see widgets::button), so its slot is sized
                    // to the component instead of cropping it.
                    let close_label = crate::i18n::t("common.close");
                    let close_w = ui.ctx().fonts_mut(|f| {
                        f.layout_no_wrap(
                            close_label.clone(),
                            crate::theme::medium(12.0),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x
                    }) + 28.0;
                    // The row centres on the segments actually
                    // present (prev/next/download come and go
                    // with position and kind), 8 px apart.
                    let mut widths: Vec<f32> = Vec::new();
                    if prev_id.is_some() {
                        widths.push(36.0);
                    }
                    if !view_once {
                        widths.push(36.0);
                    }
                    widths.push(close_w);
                    if next_id.is_some() {
                        widths.push(36.0);
                    }
                    let total_w = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
                    let mut slot_x = rect.center().x - total_w / 2.0;
                    let slot = |ui: &mut egui::Ui, x: f32, w: f32| {
                        ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(egui::Rect::from_min_size(
                                    egui::Pos2::new(x, row_y),
                                    egui::Vec2::new(w, 40.0),
                                ))
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        )
                    };
                    if prev_id.is_some() {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::ChevronLeft,
                            36.0,
                            &crate::i18n::t("viewer.previous"),
                            None,
                        )
                        .clicked()
                        {
                            nav_to = prev_id;
                        }
                        slot_x += 44.0;
                    }
                    if !view_once {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::Download,
                            36.0,
                            &crate::i18n::t("viewer.download"),
                            None,
                        )
                        .clicked()
                        {
                            download_clicked = true;
                        }
                        slot_x += 44.0;
                    }
                    {
                        let mut s = slot(ui, slot_x, close_w);
                        if crate::widgets::button(
                            &mut s,
                            t,
                            &close_label,
                            crate::widgets::Btn::Primary,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    }
                    slot_x += close_w + 8.0;
                    if next_id.is_some() {
                        let mut s = slot(ui, slot_x, 36.0);
                        if crate::widgets::icon_button(
                            &mut s,
                            t,
                            crate::icons::Icon::ChevronRight,
                            36.0,
                            &crate::i18n::t("viewer.next"),
                            None,
                        )
                        .clicked()
                        {
                            nav_to = next_id;
                        }
                    }
                }
            });
        if download_clicked && !exiting {
            // The same save-to-device path the bubble's context
            // menu owns: it fetches through the backend and
            // speaks its outcome as a notice.
            self.download_media(id);
        }
        if let Some(target) = nav_to.filter(|&target| target != id && !close) {
            if !exiting {
                // Stepping away from a view-once item ends its
                // viewing exactly like closing does (the spend
                // decision and cleanup live in
                // close_photo_viewer); the viewer then reopens
                // on the target item in the same frame, so the
                // popup phase never sees the viewer close.
                self.close_photo_viewer(id, view_once);
                self.media.viewing_photo = Some(target);
            }
        }
        if close && !exiting {
            // Only a view-once photo consumes its allowance, and
            // only when its real pixels were actually shown;
            // regular photos reopen freely. The decision and the
            // cleanup live in close_photo_viewer.
            self.close_photo_viewer(id, view_once);
        }
    }
}

impl App {
    /// The video half of the media viewer. The video's own
    /// thumbnail is its poster; once its bytes are here the real
    /// player presents decoded frames with a working play/pause
    /// and seek bar; while the bytes are missing the states are
    /// honest (loading, failed with a retry, the test-mode note
    /// in demo mode). No substitute image is ever painted.
    /// Returns 1.0 when real content (the thumbnail or a decoded
    /// frame) is on screen, else 0.0; presenting real content of
    /// a view-once video is recorded here for the close path's
    /// spend decision.
    fn draw_video_body(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: u64,
        view_once: bool,
        secs: u32,
        exiting: bool,
    ) -> f32 {
        let route = self.video_play_route(id);
        // A GIF loops and wears no transport: the player starts
        // playing on sight and restarts at the end.
        let is_gif = self.session.live.as_ref().is_some_and(|s| s.gif_videos.contains(&id));
        // Opening the viewer is what starts the byte fetch, and
        // landed bytes start the player (paused on its first
        // frame).
        if !exiting {
            match route {
                crate::media::VideoPlayRoute::Idle => self.ensure_video_fetch(id, view_once),
                crate::media::VideoPlayRoute::Ready => self.start_video_player(id, secs),
                _ => {}
            }
        }
        let (content_a, retry) =
            self.paint_video_stage(ui, rect, id, view_once, secs, exiting, route, is_gif);
        if retry {
            self.retry_video_fetch(id, view_once);
        }
        content_a
    }
}

impl App {
    /// Paints the video stage itself: the poster or decoded
    /// frame, the transport when a player is running, and the
    /// loading / failed / demo states of the fetch. Shared by
    /// the photo viewer's video body and the status viewer:
    /// the two surfaces differ in chrome and in which fetch a
    /// retry re-runs, never in how a video presents. The retry
    /// click is reported back (`true` in the second return
    /// value) for the caller to dispatch against its own
    /// message source; the first value is the painted
    /// content's opacity factor, as in `draw_video_body`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_video_stage(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id: u64,
        view_once: bool,
        secs: u32,
        exiting: bool,
        route: crate::media::VideoPlayRoute,
        is_gif: bool,
    ) -> (f32, bool) {
        let t = self.tokens();
        let mut retry_clicked = false;
        // The poster: the video's own thumbnail.
        let thumb =
            Self::video_thumb_texture(&mut self.media, self.session.live.as_ref(), ui.ctx(), id)
                .map(|(id, _aspect)| id);
        let thumb_aspect = self
            .media
            .video_textures
            .get(&id)
            .map(|h| h.aspect_ratio())
            .filter(|a| a.is_finite() && *a > 0.05);
        // Pump the player and upload its presented frame.
        let mut playing = false;
        let mut position = 0.0;
        let mut duration = f64::from(secs);
        let mut player_failed: Option<String> = None;
        let mut audio_note: Option<String> = None;
        let mut has_player = false;
        if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
            has_player = true;
            player.pump();
            if is_gif && self.settings.animated_autoplay && player.ended {
                // The loop: an ended GIF starts over at once.
                player.play();
            }
            if let Some(frame) = &player.current {
                let key = (id, frame.pts.to_bits());
                if self.media.video_frame_key != Some(key) {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [frame.width as usize, frame.height as usize],
                        &frame.rgba,
                    );
                    match &mut self.media.video_frame {
                        Some(handle) => handle.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            self.media.video_frame = Some(ui.ctx().load_texture(
                                "video-frame",
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.media.video_frame_key = Some(key);
                }
            }
            playing = player.is_playing();
            position = player.position();
            duration = player.info.duration_secs;
            player_failed = player.failed.clone();
            audio_note = player.audio_note.clone();
            if player.current.is_some() && view_once {
                self.media.video_presented = Some(id);
            }
            if playing {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            } else if player.current.is_none() && player_failed.is_none() {
                // The first frame is still decoding.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        // A player that exists but has presented no frame and
        // has not failed is still decoding its first frame: a
        // wait the body must show, not a silent neutral tile.
        let player_waiting_frame = has_player
            && player_failed.is_none()
            && self
                .media
                .video_player
                .as_ref()
                .filter(|p| p.key == id)
                .is_some_and(|p| p.current.is_none());
        let frame_aspect = self
            .media
            .video_player
            .as_ref()
            .filter(|p| p.key == id)
            .and_then(|p| p.current.as_ref())
            .map(|f| f.width as f32 / f.height.max(1) as f32)
            .filter(|a| a.is_finite() && *a > 0.05);
        let aspect = frame_aspect.or(thumb_aspect).unwrap_or(600.0 / 400.0);
        let max_w = (rect.width() - 120.0).min(620.0);
        let mut frame_rect = egui::Rect::from_center_size(
            egui::Pos2::new(rect.center().x, rect.center().y - 24.0),
            egui::Vec2::new(max_w, max_w / aspect),
        );
        // A tall video in a short stage (a portrait status in a
        // short window) must fit the stage's height too: the
        // frame shrinks to the height the stage can spare,
        // keeping its aspect, instead of painting over the
        // chrome above and below it.
        let max_h = (rect.height() - 120.0).max(80.0);
        if frame_rect.height() > max_h {
            frame_rect = egui::Rect::from_center_size(
                frame_rect.center(),
                egui::Vec2::new(max_h * aspect, max_h),
            );
        }
        let painter = ui.painter().clone();
        painter.rect_filled(frame_rect, egui::CornerRadius::same(8), rgb(t.bg_panel_alt));
        let mut content_a = 0.0;
        // A decoded frame wins; the thumbnail is the poster
        // until (and unless) the player presents.
        let frame_tex = if self.media.video_frame_key.is_some_and(|(mid, _)| mid == id) {
            self.media.video_frame.as_ref().map(egui::TextureHandle::id)
        } else {
            None
        };
        if let Some(tex) = frame_tex {
            painter.image(
                tex,
                frame_rect,
                egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            content_a = 1.0;
        } else if let Some(tex) = thumb {
            painter.image(
                tex,
                frame_rect,
                egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            content_a = 1.0;
            if view_once {
                self.media.video_presented = Some(id);
            }
        } else {
            // The neutral tile: a video glyph on the panel, the
            // same presentation as the bubble without a
            // thumbnail.
            crate::icons::draw(
                &painter,
                crate::icons::Icon::Video,
                frame_rect.center(),
                crate::icons::SIZE_DISPLAY,
                rgb(t.text_faint),
                rgb(t.bg_panel_alt),
            );
        }
        let note_color = VIEWER_TEXT_SECONDARY;
        if let Some(message) = &player_failed {
            // A decode or read failure, in the player's own
            // user-facing words.
            painter.text(
                frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(12.0),
                note_color,
            );
        } else if player_waiting_frame {
            // The first frame is still decoding: the same shared
            // spinner the byte-loading state uses, in the frame
            // centre, instead of transport controls for a frame
            // that is not on screen yet.
            let spinner_rect =
                egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(36.0));
            let mut slot = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(spinner_rect)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            crate::widgets::spinner(&mut slot, 28.0);
        } else if has_player && is_gif && self.settings.animated_autoplay {
            // A GIF wears no transport: it plays and loops. The
            // badge at the frame's corner is its whole chrome.
            // With animated autoplay off a GIF falls through
            // to the transport below and plays on demand.
            painter.text(
                frame_rect.left_bottom() + egui::Vec2::new(10.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "GIF",
                egui::FontId::proportional(12.0),
                note_color,
            );
        } else if has_player {
            // Transport: a play/pause disc over the frame, and a
            // seek bar with real positions under it.
            let disc = egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(56.0));
            let resp = ui
                .interact(disc, egui::Id::unique("video_toggle"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.circle_filled(frame_rect.center(), 28.0, rgb(t.accent));
            crate::icons::draw(
                &painter,
                if playing { crate::icons::Icon::Pause } else { crate::icons::Icon::Play },
                frame_rect.center(),
                crate::icons::SIZE_TAB,
                egui::Color32::WHITE,
                rgb(t.accent),
            );
            if resp.clicked() && !exiting {
                if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
                    player.toggle();
                }
            }
            // Seek bar: the filled part is the presented
            // position over the real duration; clicking or
            // dragging seeks there.
            let bar = egui::Rect::from_min_size(
                egui::Pos2::new(frame_rect.left(), frame_rect.bottom() + 14.0),
                egui::Vec2::new(frame_rect.width(), 4.0),
            );
            painter.rect_filled(
                bar,
                egui::CornerRadius::same(2),
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 60),
            );
            if duration > 0.0 {
                let frac = (position / duration).clamp(0.0, 1.0) as f32;
                let filled =
                    egui::Rect::from_min_size(bar.min, egui::Vec2::new(bar.width() * frac, 4.0));
                painter.rect_filled(filled, egui::CornerRadius::same(2), rgb(t.accent));
            }
            let bar_resp = ui
                .interact(
                    bar.expand2(egui::Vec2::new(0.0, 6.0)),
                    egui::Id::unique("video_seek"),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if !exiting && (bar_resp.clicked() || bar_resp.dragged()) {
                if let Some(pos) = bar_resp.interact_pointer_pos() {
                    let frac = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                    if let Some(player) = self.media.video_player.as_mut().filter(|p| p.key == id) {
                        player.seek(f64::from(frac) * duration);
                    }
                }
            }
            painter.text(
                egui::Pos2::new(bar.left(), bar.bottom() + 8.0),
                egui::Align2::LEFT_TOP,
                format!("{} / {}", video_clock(position), video_clock(duration)),
                egui::FontId::proportional(12.0),
                note_color,
            );
            if let Some(note) = &audio_note {
                // The sound situation, stated plainly under the
                // transport: a sound track that exists but is
                // not playing is never left as unexplained
                // silence.
                painter.text(
                    egui::Pos2::new(bar.left(), bar.bottom() + 26.0),
                    egui::Align2::LEFT_TOP,
                    note,
                    egui::FontId::proportional(12.0),
                    note_color,
                );
            }
        } else {
            match route {
                crate::media::VideoPlayRoute::DemoUnavailable => {
                    painter.text(
                        frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("video.demo_unavailable"),
                        egui::FontId::proportional(12.0),
                        note_color,
                    );
                }
                crate::media::VideoPlayRoute::Failed => {
                    painter.text(
                        frame_rect.center() + egui::Vec2::new(0.0, 44.0),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("viewer.video_failed"),
                        egui::FontId::proportional(12.0),
                        note_color,
                    );
                    // Clicking the tile retries the fetch.
                    let resp = ui
                        .interact(frame_rect, egui::Id::unique("video_retry"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() && !exiting {
                        retry_clicked = true;
                    }
                }
                crate::media::VideoPlayRoute::Loading | crate::media::VideoPlayRoute::Idle => {
                    // The bytes are on their way: a spinner over
                    // the poster, and a repaint tick so it lands
                    // without waiting for input.
                    let spinner_rect =
                        egui::Rect::from_center_size(frame_rect.center(), egui::Vec2::splat(36.0));
                    let mut slot = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spinner_rect)
                            .layout(egui::Layout::top_down(egui::Align::Center)),
                    );
                    crate::widgets::spinner(&mut slot, 28.0);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                }
                crate::media::VideoPlayRoute::Ready => {}
            }
            // The video's facts, under the poster: duration and,
            // once the bytes are here, their size.
            let size_bytes =
                self.media.video_bytes.get(&id).map(|b| b.len() as u64).or_else(|| {
                    self.media
                        .video_files
                        .get(&id)
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| m.len())
                });
            let facts = match size_bytes {
                Some(bytes) => {
                    format!("{}  ·  {}", video_clock(f64::from(secs)), video_size(bytes))
                }
                None => video_clock(f64::from(secs)),
            };
            painter.text(
                egui::Pos2::new(frame_rect.center().x, frame_rect.bottom() + 12.0),
                egui::Align2::CENTER_TOP,
                facts,
                egui::FontId::proportional(12.0),
                note_color,
            );
        }
        (content_a, retry_clicked)
    }
}

/// A playback clock reading: `m:ss` under an hour, `h:mm:ss`
/// above it. Pure formatting for the viewer's transport line.
fn video_clock(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, (total % 3600) / 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// A byte count in the viewer's facts line.
pub(crate) fn video_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}
