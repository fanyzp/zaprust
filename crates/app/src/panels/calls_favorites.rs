//! The Calls panel's Favorites section: the chats the user
//! marked as favorites (the same flag the chat list's
//! Favorites filter reads, persisted in the store and adopted
//! from the phone's app-state sync), drawn above the Recent
//! section the way the native panel draws them: a section
//! header with a green outline "See all" pill at its right,
//! and one row per favorite carrying a video and a phone
//! action at its trailing edge. Both actions start the real
//! call flow the Recent rows and the new call picker use
//! ([`App::call_chat_kind`]); the row itself opens the chat.
//! "See all" switches the panel to the full favorites list
//! in-panel (see `draw_calls_favorites_page` in the parent
//! module); the view flag is pure view state and rides egui
//! frame data, the status viewer's precedent, so it needs no
//! state partition entry.
//!
//! Only chats that can be called take part: channels carry
//! no call flow, and locked chats stay out, the same rule
//! the chat list's favorites count follows. A favorite with
//! no call history still lists here: the section is built
//! from the chat roster, never from the call log.

use crate::theme::rgb;
use core::model::{Chat, ChatKind};
use eframe::egui::{self, CornerRadius, FontId, Pos2, Sense, Stroke, Vec2};

/// How many favorites the collapsed section shows before
/// "See all" becomes the door to the rest.
pub(super) const FAVORITES_COLLAPSED: usize = 3;

/// The favorite chats the Calls surfaces may offer, in
/// roster order: favorite, unlocked, callable (not a
/// channel), and matching the panel search when one is
/// typed (the query arrives trimmed and lowercased, the
/// same normalization the Recent filter applies).
pub(super) fn favorite_chats<'a>(chats: &'a [Chat], query: &str) -> Vec<&'a Chat> {
    chats
        .iter()
        .filter(|c| c.favorite && !c.locked && c.kind != ChatKind::Channel)
        .filter(|c| query.is_empty() || c.title.to_lowercase().contains(query))
        .collect()
}

/// What one pass over the favorites surfaces can ask the
/// panel to do: open a chat, start a call (chat id, video
/// flag), or switch between the collapsed section and the
/// full list.
#[derive(Default)]
pub(super) struct FavoriteActions {
    pub(super) open: Option<u64>,
    pub(super) call: Option<(u64, bool)>,
    pub(super) see_all: bool,
    pub(super) back: bool,
}

impl FavoriteActions {
    /// Folds another pass's outcomes into this one, keeping
    /// the first open and call asks (a frame acts on one).
    pub(super) fn absorb(&mut self, other: FavoriteActions) {
        if self.open.is_none() {
            self.open = other.open;
        }
        if self.call.is_none() {
            self.call = other.call;
        }
        self.see_all |= other.see_all;
        self.back |= other.back;
    }
}

/// The full-list view flag: pure view state in egui frame
/// persisted data (temp data is cleared each frame; the
/// status viewer snapshot precedent does not carry across
/// frames, this flag must), read at's snapshot precedent), read at
/// the top of the panel draw and written by the section's
/// "See all" pill and the full list's back button.
pub(super) fn favorites_all_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_persisted::<bool>(egui::Id::unique("calls_favorites_all")).unwrap_or(false))
}

pub(super) fn set_favorites_all_open(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("calls_favorites_all"), open));
}

/// The native section's "See all": a pill with a green
/// outline and a green label on the panel fill, hand-painted
/// like the shared chips so hover and press crossfade
/// through the animation helpers instead of snapping.
fn green_outline_pill(ui: &mut egui::Ui, t: core::theme::Tokens, label: &str) -> egui::Response {
    let font = FontId::proportional(13.0);
    let text_size = ui
        .ctx()
        .fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font.clone(), rgb(t.accent)).size());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(text_size.x + 24.0, 28.0), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("calls_see_all", label), response.hovered());
    let fill = core::theme::mix(t.bg_panel, core::theme::hover_step(t.bg_panel), hov);
    let radius = CornerRadius::same((rect.height() / 2.0).round() as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, rgb(fill));
    painter.rect_stroke(rect, radius, Stroke::new(1.0, rgb(t.accent)), egui::StrokeKind::Inside);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, font, rgb(t.accent));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A panel section header in the native treatment the
/// portrait slice already uses for "Recent" (semibold 15 in
/// the primary color), with the "See all" pill at the right
/// edge when the caller offers one. Returns the pill's
/// click.
pub(super) fn section_header(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    label: &str,
    see_all: bool,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .font(crate::theme::semibold(15.0))
                .color(rgb(t.text_primary)),
        );
        if see_all {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if green_outline_pill(ui, t, &crate::i18n::t("calls.see_all")).clicked() {
                    clicked = true;
                }
            });
        }
    });
    clicked
}

/// One favorite row: avatar and name, with the video and
/// phone actions at the trailing edge in the native order
/// (video first). The actions start real calls through the
/// same outcome the picker rows produce; the row body opens
/// the chat. The video action follows the picker's rule: it
/// is not offered on Windows, where the camera crate is a
/// no-op and a video call could never open a camera.
pub(super) fn draw_favorite_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    chat: &Chat,
    photo: Option<egui::TextureId>,
) -> FavoriteActions {
    let mut actions = FavoriteActions::default();
    let row =
        crate::widgets::list_row_std(ui, t, ("call_favorite_row", chat.id), false, Sense::click());
    let rect = row.rect;
    let painter = ui.painter();
    crate::widgets::paint_chat_avatar_photo(
        painter,
        row.avatar_center(),
        crate::chat_list::AVATAR_R,
        chat,
        photo,
    );
    let text_left = rect.left() + crate::chat_list::TEXT_X;
    let name_budget = (rect.right() - 88.0 - text_left).max(0.0);
    let name_text =
        crate::widgets::ellipsize(ui, &chat.title, crate::theme::medium(15.0), name_budget);
    painter.text(
        Pos2::new(text_left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name_text,
        crate::theme::medium(15.0),
        rgb(t.text_primary),
    );
    // Trailing actions, phone at the edge and video inside
    // it, each in its own click zone over the row's.
    let mut zones: Vec<(bool, f32, crate::icons::Icon, &'static str)> =
        vec![(false, rect.right() - 22.0, crate::icons::Icon::Phone, "calls.voice")];
    if !cfg!(target_os = "windows") {
        zones.push((true, rect.right() - 58.0, crate::icons::Icon::Video, "calls.video"));
    }
    for (video, cx, icon, label_key) in zones {
        let zone = egui::Rect::from_center_size(Pos2::new(cx, rect.center().y), Vec2::splat(34.0));
        let resp =
            ui.interact(zone, egui::Id::unique(("call_favorite", chat.id, video)), Sense::click());
        if resp.hovered() {
            painter.circle_filled(zone.center(), 17.0, rgb(t.bg_panel_alt));
        }
        crate::icons::draw(
            painter,
            icon,
            zone.center(),
            crate::icons::SIZE_MENU,
            rgb(t.text_secondary),
            rgb(t.bg_panel),
        );
        let resp = resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::i18n::t(label_key));
        if resp.clicked() {
            actions.call = Some((chat.id, video));
        }
    }
    if row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        && actions.call.is_none()
    {
        actions.open = Some(chat.id);
    }
    actions
}

/// The collapsed Favorites section: the header with its
/// "See all" pill, then up to [`FAVORITES_COLLAPSED`] rows.
/// The full list is one click away on the pill, so the cap
/// hides nothing.
pub(super) fn draw_favorites_section(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    favorites: &[Chat],
    photos: &std::collections::HashMap<u64, egui::TextureId>,
) -> FavoriteActions {
    let mut actions = FavoriteActions::default();
    if section_header(ui, t, &crate::i18n::t("calls.favorites"), true) {
        actions.see_all = true;
    }
    ui.add_space(crate::theme::SP_1);
    for chat in favorites.iter().take(FAVORITES_COLLAPSED) {
        let row_actions = draw_favorite_row(ui, t, chat, photos.get(&chat.id).copied());
        if row_actions.open.is_some() {
            actions.open = row_actions.open;
        }
        if row_actions.call.is_some() {
            actions.call = row_actions.call;
        }
    }
    actions
}
