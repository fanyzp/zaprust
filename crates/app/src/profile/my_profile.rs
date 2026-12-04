//! The signed-in user's own profile editor panel: its state, its
//! intents, and the draw routine the settings flow hosts. Kept
//! apart from the chat profile dock because it edits instead of
//! presenting.
//!
//! In live mode the editor edits the account itself: the shell
//! seeds it from the backend's `OwnProfile` read-back, a save
//! issues `UpdateOwnProfile` with exactly the changed fields, and
//! the panel then shows the saving state until the backend's
//! re-read lands (adopted as the new truth) or its failure event
//! arrives (shown in the panel, buffers reverted to the account
//! values). The settings.json copies of the name and About are a
//! cache of the last adopted read-back only. In demo mode there
//! is no account, and the editor keeps its local behavior on the
//! persisted values.

use crate::icons::Icon;
use crate::theme::{rgb, SP_1, SP_1_5, SP_2_5, SP_4};
use crate::widgets::{button_enabled, text_field, Btn};
use core::theme::Tokens;
use eframe::egui::{self, RichText, Stroke, Vec2};

/// Which world the editor is running in, decided by the shell
/// from the session state on every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MyProfileMode {
    /// No live session: demo mode, the editor works on the
    /// locally persisted values.
    Demo,
    /// A linked live session: the editor works on the account's
    /// real profile through the backend.
    Live,
    /// A live session exists but is not linked yet: there is no
    /// account profile to edit, and the panel says so instead of
    /// offering a form that would save nowhere.
    NotLinked,
}

/// The account's own profile as last read back from the server:
/// the truth the editor's buffers are diffed and reconciled
/// against in live mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountProfile {
    /// The account's push name (display name).
    pub name: String,
    /// The account's own phone-number JID as the backend read
    /// it back (empty when unknown). Carried here, next to the
    /// rest of the read-back, because the self chat matching
    /// reads it from the same adopted truth.
    pub jid: String,
    /// The account's own LID as read back (empty when the
    /// account has none known): the self chat's other possible
    /// address form.
    pub lid: String,
    /// The account's About / text status (empty when unset).
    pub about: String,
    /// The account's current profile picture bytes, if any.
    pub photo: Option<Vec<u8>>,
}

/// Where a live-mode save stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SavePhase {
    /// No save in flight.
    #[default]
    Idle,
    /// The save command was sent; the panel waits for the
    /// backend's re-read (success) or failure event.
    Saving,
    /// The last save failed on the server; the message is in
    /// user words and the buffers were reverted to the account
    /// values.
    Failed(String),
}

/// One pending profile change, built from the editor buffers by
/// [`MyProfileState::pending_update`]: exactly the fields that
/// differ from the account read-back, in the shape the backend's
/// `UpdateOwnProfile` command carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnProfileUpdate {
    /// New push name, when changed.
    pub name: Option<String>,
    /// New About, when changed (empty clears it).
    pub about: Option<String>,
    /// New picture, when changed: `Some(Some(jpeg))` sets,
    /// `Some(None)` removes.
    pub photo: Option<Option<Vec<u8>>>,
}

/// What the preview texture was decoded from, so it reloads only
/// when the source actually changes. Byte sources key on a
/// content fingerprint, never on identity: a re-read that returns
/// the same picture must not redecode it every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PhotoKey {
    Path(String),
    Bytes(u64),
}

/// Editable state for the "My profile" screen.
///
/// `name` and `about` are edit buffers. In live mode they start
/// from the [`AccountProfile`] read-back and return to it after
/// every save outcome; in demo mode they are the persisted
/// values themselves (settings.json keys `my_name`, `my_about`,
/// `my_photo_path`), seeded by the shell at startup.
#[derive(Default)]
pub struct MyProfileState {
    /// Display name edit buffer.
    pub name: String,
    /// About / status line edit buffer.
    pub about: String,
    /// Filesystem path of the chosen profile photo in demo mode,
    /// persisted as `my_photo_path`. Live mode never reads it:
    /// the account's picture is bytes, not a local file.
    pub photo_path: Option<String>,
    /// Decoded preview of the current effective photo.
    pub photo_texture: Option<egui::TextureHandle>,
    /// The source `photo_texture` was decoded from.
    photo_key: Option<PhotoKey>,
    /// True when the current photo source failed to decode.
    pub photo_error: bool,
    /// Set once the shell has seeded the persisted values, so the
    /// screen never overwrites them with defaults.
    pub seeded: bool,
    /// The account's profile as last read back (live mode only).
    pub account: Option<AccountProfile>,
    /// Where the in-flight live save stands.
    pub save_phase: SavePhase,
    /// A photo picked in live mode, as the file's raw bytes,
    /// waiting for the in-place save the pick raises
    /// (converted to a sized JPEG when the update is built).
    pub picked_photo: Option<Vec<u8>>,
    /// The user removed the account's photo in the editor;
    /// the removal is issued by the in-place save the
    /// removal raises.
    pub photo_removed: bool,
}

impl MyProfileState {
    /// Adopts a fresh account read-back as the editor's truth:
    /// the buffers take its values and any pending photo pick or
    /// removal is dropped, because the read-back already reflects
    /// what the server holds.
    pub fn adopt_account(&mut self, profile: AccountProfile) {
        self.name = profile.name.clone();
        self.about = profile.about.clone();
        self.account = Some(profile);
        self.picked_photo = None;
        self.photo_removed = false;
        self.photo_error = false;
    }

    /// Drops everything that came from the linked account when
    /// its session ends (log out): the read-back, the decoded
    /// photo and any unsaved photo change stop being presented
    /// as the user's profile. The demo-mode persisted values
    /// (name, about, photo path) are untouched: they were never
    /// the account's.
    pub fn forget_account(&mut self) {
        self.account = None;
        self.photo_texture = None;
        self.photo_key = None;
        self.picked_photo = None;
        self.photo_removed = false;
        self.save_phase = SavePhase::Idle;
    }

    /// True when the buffers differ from the account read-back
    /// (live mode). Always false before the first read-back.
    pub fn live_dirty(&self) -> bool {
        let Some(account) = &self.account else {
            return false;
        };
        self.name.trim() != account.name
            || self.about.trim() != account.about
            || self.picked_photo.is_some()
            || self.photo_removed
    }

    /// True when the editor shows a photo right now: a pending
    /// pick, or the account's (demo: the picked file's) photo
    /// that was not removed.
    pub fn has_effective_photo(&self, mode: MyProfileMode) -> bool {
        match mode {
            MyProfileMode::Demo => self.photo_path.is_some(),
            MyProfileMode::Live | MyProfileMode::NotLinked => {
                self.picked_photo.is_some()
                    || (!self.photo_removed
                        && self.account.as_ref().is_some_and(|a| a.photo.is_some()))
            }
        }
    }

    /// Builds the pending live-mode change from the buffers, or
    /// `None` when nothing differs from the account read-back.
    /// A picked photo is converted to the sized square JPEG the
    /// protocol carries here, so a conversion failure surfaces
    /// before any command is sent.
    pub fn pending_update(&self) -> Result<Option<OwnProfileUpdate>, String> {
        let Some(account) = &self.account else {
            return Ok(None);
        };
        let name = (self.name.trim() != account.name).then(|| self.name.trim().to_owned());
        let about = (self.about.trim() != account.about).then(|| self.about.trim().to_owned());
        let photo = if let Some(picked) = &self.picked_photo {
            Some(Some(prepare_profile_jpeg(picked)?))
        } else if self.photo_removed && account.photo.is_some() {
            Some(None)
        } else {
            None
        };
        if name.is_none() && about.is_none() && photo.is_none() {
            return Ok(None);
        }
        Ok(Some(OwnProfileUpdate { name, about, photo }))
    }
}

/// Prepares picked image bytes for the profile picture the
/// protocol carries: decoded, center-cropped to a square, sized
/// down to at most 640 by 640, and encoded as JPEG. WhatsApp
/// stores profile pictures at that size; sending the camera
/// original would upload megabytes the server discards.
pub fn prepare_profile_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let err = || crate::i18n::t("profile.my_photo_error");
    let img = image::load_from_memory(bytes).map_err(|_| err())?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let sized = if side > 640 {
        cropped.resize(640, 640, image::imageops::FilterType::Lanczos3)
    } else {
        cropped
    };
    let rgb = sized.to_rgb8();
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    image::ImageEncoder::write_image(
        encoder,
        rgb.as_raw(),
        rgb.width(),
        rgb.height(),
        image::ExtendedColorType::Rgb8,
    )
    .map_err(|_| err())?;
    Ok(out)
}

/// A cheap content fingerprint for picture bytes (FNV-1a over
/// the bytes, seeded with the length), used only to notice when
/// the preview's source changed.
fn photo_fingerprint(bytes: &[u8]) -> u64 {
    crate::media::byte_fingerprint(bytes)
}

/// The photo the preview should show, as a decode key plus the
/// bytes or path to decode. Live mode: the pending pick wins,
/// then the account's picture unless removed. Demo mode: the
/// picked file's path.
fn photo_source(state: &MyProfileState, mode: MyProfileMode) -> Option<(PhotoKey, PhotoData)> {
    match mode {
        MyProfileMode::Demo => {
            state.photo_path.clone().map(|p| (PhotoKey::Path(p.clone()), PhotoData::Path(p)))
        }
        MyProfileMode::Live | MyProfileMode::NotLinked => {
            if let Some(picked) = &state.picked_photo {
                return Some((
                    PhotoKey::Bytes(photo_fingerprint(picked)),
                    PhotoData::Bytes(picked.clone()),
                ));
            }
            if state.photo_removed {
                return None;
            }
            state.account.as_ref().and_then(|a| a.photo.as_ref()).map(|bytes| {
                (PhotoKey::Bytes(photo_fingerprint(bytes)), PhotoData::Bytes(bytes.clone()))
            })
        }
    }
}

// The decode half of `photo_source`'s return, kept at module
// level so the sync below reads linearly.
enum PhotoData {
    Path(String),
    Bytes(Vec<u8>),
}

/// Loads (or reloads) the preview texture for the state's
/// current effective photo. A source that fails to decode sets
/// `photo_error` and drops the preview instead of panicking.
/// Called by the panel draw and by the shell for the account
/// surfaces, so the account menu and the rail show the same
/// photo as the editor.
pub fn my_profile_sync_photo(ctx: &egui::Context, state: &mut MyProfileState, mode: MyProfileMode) {
    let source = photo_source(state, mode);
    let key = source.as_ref().map(|(k, _)| k.clone());
    if state.photo_key == key {
        return;
    }
    state.photo_key = key;
    state.photo_texture = None;
    state.photo_error = false;
    let Some((_, data)) = source else {
        return;
    };
    let decoded = match &data {
        PhotoData::Path(path) => image::open(path),
        PhotoData::Bytes(bytes) => image::load_from_memory(bytes),
    };
    match decoded {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let color =
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            state.photo_texture =
                Some(ctx.load_texture("my-profile-photo", color, egui::TextureOptions::LINEAR));
        }
        Err(_) => {
            state.photo_error = true;
        }
    }
}

/// Draws the self avatar for the "My profile" screen: the photo
/// clipped to a disc when one is loaded, otherwise the own
/// account's neutral gray default avatar (the same avatar the
/// rail paints for the signed-in user).
fn paint_my_avatar(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    state: &MyProfileState,
    t: Tokens,
) {
    if let Some(tex) = &state.photo_texture {
        let rect = egui::Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        // egui shapes have no circular clip; a rounded rect with
        // the radius at half the size reads as a disc.
        painter.image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        painter.circle_stroke(center, radius, Stroke::new(1.0_f32, rgb(t.border)));
    } else {
        crate::widgets::paint_own_avatar(painter, center, radius);
    }
}

/// Paints the signed-in user's avatar (photo when one is loaded,
/// the neutral gray default otherwise) for the account surfaces
/// outside the editor: the account menu header and the rail's
/// account button. `radius` is the disc radius.
pub fn paint_my_avatar_disc(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    state: &MyProfileState,
    t: Tokens,
) {
    paint_my_avatar(painter, center, radius, state, t);
}

/// Intents from the "My profile" screen, applied by the shell
/// after the draw (same pattern as [`ProfileIntents`]).
#[derive(Debug, Default)]
pub struct MyProfileIntents {
    /// Close the screen.
    pub close: bool,
    /// A change is ready to persist: a field editor was
    /// committed, or a photo change must take effect. The
    /// shell saves in place through the existing save path
    /// (demo persists the buffers; live issues the pending
    /// update) and the panel stays open, the native per-field
    /// rhythm: there is no global save button.
    pub save: bool,
    /// "Change photo" was clicked: the shell opens the file
    /// picker and hands the chosen file's bytes (live) or path
    /// (demo) back into the state.
    pub pick_photo: bool,
    /// "Remove photo" was clicked: the state already reflects
    /// the removal; the shell persists it at once through
    /// the in-place save.
    pub remove_photo: bool,
}

/// Which field the panel's inline editor is open on. View
/// state only, held in egui's frame data like the business
/// panel's hours expansion: not account state, so it does
/// not belong in [`MyProfileState`] (the statefield fence).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditField {
    Name,
    About,
}

/// The frame-data slot for [`EditField`], as a plain tag.
fn editing_tag(ui: &egui::Ui) -> u8 {
    ui.data_mut(|d| d.get_persisted::<u8>(egui::Id::unique("my_profile_editing"))).unwrap_or(0)
}

fn editing_field(ui: &egui::Ui) -> Option<EditField> {
    match editing_tag(ui) {
        1 => Some(EditField::Name),
        2 => Some(EditField::About),
        _ => None,
    }
}

fn set_editing_field(ui: &mut egui::Ui, field: Option<EditField>) {
    let tag: u8 = match field {
        None => 0,
        Some(EditField::Name) => 1,
        Some(EditField::About) => 2,
    };
    ui.data_mut(|d| d.insert_persisted(egui::Id::unique("my_profile_editing"), tag));
    if field.is_some() {
        ui.data_mut(|d| d.insert_persisted(egui::Id::unique("my_profile_focus"), tag));
    }
}

/// True once per editor opening: the caller focuses the
/// field and the flag is spent.
fn take_focus_request(ui: &mut egui::Ui, field: EditField) -> bool {
    let want: u8 = match field {
        EditField::Name => 1,
        EditField::About => 2,
    };
    let pending =
        ui.data_mut(|d| d.get_persisted::<u8>(egui::Id::unique("my_profile_focus"))).unwrap_or(0);
    if pending == want {
        ui.data_mut(|d| d.insert_persisted(egui::Id::unique("my_profile_focus"), 0_u8));
        true
    } else {
        false
    }
}

/// Opens `field`'s inline editor, remembering the buffer's
/// current value as the cancel snapshot: the text field
/// edits the buffer live, so without a snapshot there
/// would be nothing to restore.
fn open_editor(ui: &mut egui::Ui, field: EditField, current: &str) {
    set_editing_field(ui, Some(field));
    ui.data_mut(|d| {
        d.insert_persisted(egui::Id::unique("my_profile_snapshot"), current.to_owned())
    });
}

/// The cancel snapshot left by [`open_editor`] (empty when
/// the editor was opened without one, as the test harness
/// does when it seeds the editing tag directly).
fn editor_snapshot(ui: &egui::Ui) -> String {
    ui.data_mut(|d| d.get_persisted::<String>(egui::Id::unique("my_profile_snapshot")))
        .unwrap_or_default()
}

/// The "Edit profile" panel body: drawn by the settings
/// flow into the left panel at the standard list width
/// (the native S5 layout), replacing the settings panel
/// list while it is open. Header: a back arrow (the close
/// intent, which the settings flow answers by returning
/// to the settings landing) plus the "Profile" title.
/// Under it: the large avatar (the native camera-plus
/// placeholder disc while the account has no photo), then
/// the native sections in the S5 order (About, Name,
/// reserved username, Phone), each a muted section label
/// over its content row. The About row carries the green
/// smiley, the thought itself (or the "Share a thought"
/// prompt while unset) and a pencil, with the muted
/// duration line under it; Name carries its value and a
/// pencil; the reserved username row carries the @ icon,
/// the value and a chevron; Phone carries the phone icon,
/// the number and its copy button. There is no global
/// save button: a field's inline editor commits that
/// field through the same save path the old modal used,
/// and photo changes save as they are made. The reserved
/// username row is display-only (no pencil: no username
/// edit path exists in this client) and is drawn only
/// when the host supplied a username (`rows.username`):
/// the live account model carries no username, so a live
/// host passes none and the row stays absent, while the
/// demo account seed carries one. The native row's
/// key-number line under the username is not drawn: no
/// data anywhere in the client backs it (the backend's
/// `OwnProfile` read-back carries no username at all, let
/// alone its key, and the demo seed carries no key), and
/// the row never fabricates one. The Phone row is drawn
/// only when the read-back supplied a number
/// (`rows.phone`); its copy button copies it through the
/// real clipboard path.
/// Modes behave as the modal's did: demo edits the local
/// values, live edits the account (loading / saving /
/// failure notes), not-linked explains itself.
/// The panel's display-only rows, supplied by the host
/// from its read-backs: the reserved username and the
/// phone number. Each row is drawn only when its value
/// is present and non-empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct MyProfileRows<'a> {
    /// The account's reserved username, when the host's
    /// world carries one (the demo seed does; the live
    /// account model does not).
    pub username: Option<&'a str>,
    /// The account's phone number, when the read-back
    /// supplied one.
    pub phone: Option<&'a str>,
}

pub fn draw_my_profile_body(
    ui: &mut egui::Ui,
    t: Tokens,
    state: &mut MyProfileState,
    mode: MyProfileMode,
    rows: MyProfileRows<'_>,
) -> MyProfileIntents {
    let mut intents = MyProfileIntents::default();
    my_profile_sync_photo(ui.ctx(), state, mode);
    ui.horizontal(|ui| {
        if crate::widgets::icon_button(
            ui,
            t,
            Icon::ArrowBack,
            32.0,
            &crate::i18n::t("common.back"),
            None,
        )
        .clicked()
        {
            intents.close = true;
        }
        ui.add_space(SP_1);
        ui.label(
            RichText::new(crate::i18n::t("profile.my_edit_title"))
                .font(crate::theme::semibold(crate::theme::TEXT_HEADING)),
        );
    });
    ui.add_space(SP_4);
    crate::widgets::show_scroll_area_at_panel_edge(
        ui,
        "my_profile_editor",
        egui::ScrollArea::vertical().auto_shrink([false, false]),
        |ui| match mode {
            MyProfileMode::NotLinked => {
                ui.label(
                    RichText::new(crate::i18n::t("profile.my_not_linked"))
                        .size(12.0)
                        .color(rgb(t.text_secondary)),
                );
            }
            MyProfileMode::Live if state.account.is_none() => {
                crate::widgets::loading_row(
                    ui,
                    &crate::i18n::t("profile.my_loading"),
                    14.0,
                    t.text_secondary,
                );
            }
            _ => draw_editor_form(ui, t, state, mode, rows, &mut intents),
        },
    );
    intents
}

/// Vertical space between two profile sections: the
/// native page separates its sections with air, not with
/// the hairlines the old stacked rows used.
const SECTION_GAP: f32 = 26.0;

/// Height of one native content row (leading icon, value,
/// trailing affordance on one line).
const ROW_H: f32 = 46.0;

/// The editable form itself, shared by demo and live mode:
/// the two modes differ only in what a save does and in the
/// status line (demo saves locally at once; live reports the
/// save's progress and outcome).
fn draw_editor_form(
    ui: &mut egui::Ui,
    t: Tokens,
    state: &mut MyProfileState,
    mode: MyProfileMode,
    rows: MyProfileRows<'_>,
    intents: &mut MyProfileIntents,
) {
    let saving = state.save_phase == SavePhase::Saving;
    avatar_block(ui, t, state, mode, saving, intents);
    ui.add_space(SP_4 + SP_2_5);
    // While a live save is in flight the rows lock: the
    // read-back that resolves it adopts the account values.
    ui.add_enabled_ui(!saving, |ui| {
        about_block(ui, t, state, intents);
        ui.add_space(SECTION_GAP);
        name_block(ui, t, state, intents);
        if let Some(username) = rows.username.filter(|name| !name.trim().is_empty()) {
            ui.add_space(SECTION_GAP);
            section_label(ui, t, &crate::i18n::t("profile.my_username"));
            profile_row(
                ui,
                t,
                "username",
                Some((Icon::AtSign, rgb(t.text_secondary))),
                username,
                false,
                RowTrailing::Chevron,
            );
        }
        if let Some(phone) = rows.phone {
            ui.add_space(SECTION_GAP);
            section_label(ui, t, &crate::i18n::t("profile.my_phone"));
            if profile_row(
                ui,
                t,
                "phone",
                Some((Icon::Phone, rgb(t.text_secondary))),
                phone,
                false,
                RowTrailing::Copy,
            ) {
                ui.ctx().copy_text(phone.to_owned());
            }
        }
    });
    status_lines(ui, t, state, mode);
}

/// The About section: the muted label, the smiley row and
/// the duration line. The row's text is the thought itself,
/// or the native "Share a thought" prompt while none is
/// set; the pencil (or the row) opens the inline editor,
/// which replaces the row and the line while it is open.
fn about_block(
    ui: &mut egui::Ui,
    t: Tokens,
    state: &mut MyProfileState,
    intents: &mut MyProfileIntents,
) {
    if editing_field(ui) == Some(EditField::About) {
        editor_block(
            ui,
            t,
            EditField::About,
            &crate::i18n::t("profile.my_about"),
            Some(&crate::i18n::t("profile.my_about_hint")),
            &crate::i18n::t("profile.my_about_placeholder"),
            &mut state.about,
            intents,
        );
        return;
    }
    section_label(ui, t, &crate::i18n::t("profile.my_about"));
    let current = state.about.clone();
    let unset = current.trim().is_empty();
    let shown = if unset { crate::i18n::t("profile.my_about_prompt") } else { current.clone() };
    if profile_row(
        ui,
        t,
        "about",
        Some((Icon::Smile, rgb(t.accent))),
        &shown,
        unset,
        RowTrailing::Pencil,
    ) {
        open_editor(ui, EditField::About, &current);
    }
    ui.add_space(SP_1);
    sub_line(ui, t, &crate::i18n::t("profile.my_about_duration"));
}

/// The Name section: the muted label over the value row;
/// the pencil (or the row) opens the inline editor.
fn name_block(
    ui: &mut egui::Ui,
    t: Tokens,
    state: &mut MyProfileState,
    intents: &mut MyProfileIntents,
) {
    if editing_field(ui) == Some(EditField::Name) {
        editor_block(
            ui,
            t,
            EditField::Name,
            &crate::i18n::t("profile.my_name"),
            Some(&crate::i18n::t("profile.my_name_hint")),
            &crate::i18n::t("profile.my_name_placeholder"),
            &mut state.name,
            intents,
        );
        return;
    }
    section_label(ui, t, &crate::i18n::t("profile.my_name"));
    let current = state.name.clone();
    let unset = current.trim().is_empty();
    let shown = if unset { crate::i18n::t("profile.my_name_placeholder") } else { current.clone() };
    if profile_row(ui, t, "name", None, &shown, unset, RowTrailing::Pencil) {
        open_editor(ui, EditField::Name, &current);
    }
}

/// The centred avatar: the whole disc is the change-photo
/// button (the existing pick intent) and Remove photo
/// stays reachable under the disc. With a photo, the disc
/// shows it under the small camera badge; without one it
/// shows the native placeholder instead of the silhouette:
/// the camera-plus glyph on a dark teal disc, in the pair
/// measured from the native client (disc #092D2F, glyph
/// #42C7B8, the same pair the new-chat self row uses).
fn avatar_block(
    ui: &mut egui::Ui,
    t: Tokens,
    state: &mut MyProfileState,
    mode: MyProfileMode,
    saving: bool,
    intents: &mut MyProfileIntents,
) {
    ui.vertical_centered(|ui| {
        let radius = (ui.available_width() / 6.0).clamp(40.0, 80.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(radius * 2.0), egui::Sense::click());
        if state.photo_texture.is_some() {
            paint_my_avatar(ui.painter(), rect.center(), radius, state, t);
            let badge_c = rect.center() + Vec2::new(radius * 0.72, radius * 0.72);
            ui.painter().circle_filled(badge_c, 14.0, rgb(t.accent));
            crate::icons::draw(
                ui.painter(),
                Icon::PhotoCamera,
                badge_c,
                crate::icons::SIZE_ROW,
                rgb(t.on_accent()),
                rgb(t.accent),
            );
        } else {
            let disc = egui::Color32::from_rgb(0x09, 0x2D, 0x2F);
            ui.painter().circle_filled(rect.center(), radius, disc);
            crate::icons::draw(
                ui.painter(),
                Icon::AddPhoto,
                rect.center(),
                radius * 0.95,
                egui::Color32::from_rgb(0x42, 0xC7, 0xB8),
                disc,
            );
        }
        if !saving
            && resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(crate::i18n::t("profile.my_change_photo"))
                .clicked()
        {
            intents.pick_photo = true;
        }
        if state.has_effective_photo(mode) {
            ui.add_space(SP_1_5);
            if button_enabled(
                ui,
                t,
                &crate::i18n::t("profile.my_remove_photo"),
                Btn::Danger,
                !saving,
            )
            .clicked()
            {
                match mode {
                    MyProfileMode::Demo => state.photo_path = None,
                    MyProfileMode::Live | MyProfileMode::NotLinked => {
                        if state.picked_photo.is_some() {
                            state.picked_photo = None;
                        } else {
                            state.photo_removed = true;
                        }
                    }
                }
                intents.remove_photo = true;
            }
        }
    });
}

/// A section's muted label, the native page's section
/// voice: small, secondary, with a short gap before its
/// content row.
fn section_label(ui: &mut egui::Ui, t: Tokens, label: &str) {
    ui.label(RichText::new(label).size(14.0).color(rgb(t.text_secondary)));
    ui.add_space(SP_1_5);
}

/// A section's muted sub-line under its content row,
/// aligned with the section label (the About duration
/// line).
fn sub_line(ui: &mut egui::Ui, t: Tokens, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new(text).size(13.0).color(rgb(t.text_secondary)));
    });
}

/// One field's inline editor, shown in place of the
/// field's row while the pencil has it open: the section
/// label, the shared text field, then the hint and the
/// commit / cancel pair. Committing (the check, or Enter)
/// closes the editor and raises the save intent, which
/// persists exactly this field's change through the
/// existing save path; cancelling (the cross, or Escape)
/// restores the snapshot taken when the editor opened.
#[allow(clippy::too_many_arguments)]
fn editor_block(
    ui: &mut egui::Ui,
    t: Tokens,
    field: EditField,
    label: &str,
    hint: Option<&str>,
    placeholder: &str,
    buffer: &mut String,
    intents: &mut MyProfileIntents,
) {
    section_label(ui, t, label);
    let resp = text_field(ui, t, buffer, placeholder, ui.available_width());
    if take_focus_request(ui, field) {
        resp.request_focus();
    }
    ui.add_space(SP_1);
    let mut commit = false;
    let mut cancel = false;
    ui.horizontal(|ui| {
        if let Some(hint) = hint {
            ui.label(RichText::new(hint).size(11.0).color(rgb(t.text_secondary)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::widgets::icon_button(
                ui,
                t,
                Icon::Check,
                28.0,
                &crate::i18n::t("common.save"),
                None,
            )
            .clicked()
            {
                commit = true;
            }
            if crate::widgets::icon_button(
                ui,
                t,
                Icon::X,
                28.0,
                &crate::i18n::t("common.cancel"),
                None,
            )
            .clicked()
            {
                cancel = true;
            }
        });
    });
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if cancel || escape {
        *buffer = editor_snapshot(ui);
        set_editing_field(ui, None);
    } else if commit || enter {
        set_editing_field(ui, None);
        intents.save = true;
    }
}

/// A content row's right-edge affordance.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowTrailing {
    /// The pencil button that opens the field's inline
    /// editor.
    Pencil,
    /// The copy button (the Phone row).
    Copy,
    /// The painted chevron of a navigation row (the
    /// reserved username row): part of the native anatomy,
    /// with no destination page behind it in this client.
    Chevron,
}

/// One native profile content row: an optional leading
/// icon, the value on one line, and the trailing
/// affordance at the right edge. Returns true when the
/// row's action fired: the pencil or copy button, or the
/// row itself on an editable (pencil) row. Painted like
/// the settings rows: hover and press are the eased
/// washes over the panel fill.
fn profile_row(
    ui: &mut egui::Ui,
    t: Tokens,
    id_label: &str,
    leading: Option<(Icon, egui::Color32)>,
    value: &str,
    value_muted: bool,
    trailing: RowTrailing,
) -> bool {
    let width = ui.available_width();
    // Only the pencil rows act from their body (a body click
    // opens the editor), so only they sense clicks: the copy
    // row's button is its own control, and the chevron row
    // is a readout whose value has no editor behind it yet.
    let body_sense =
        if trailing == RowTrailing::Pencil { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_H), body_sense);
    let hov = crate::anim::hover_factor(ui, ("my_profile_row", id_label), response.hovered());
    if hov > 0.001 {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
        );
    }
    let press = crate::anim::press_factor(
        ui,
        ("my_profile_row", id_label),
        response.is_pointer_button_down_on(),
    );
    if press > 0.001 {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            crate::theme::glass_wash(t, t.bg_panel_alt, (press * 170.0) as u8),
        );
    }
    let cy = rect.center().y;
    let mut text_x = rect.left() + 12.0;
    if let Some((icon, color)) = leading {
        crate::icons::draw(
            ui.painter(),
            icon,
            egui::Pos2::new(rect.left() + 23.0, cy),
            22.0,
            color,
            rgb(t.bg_panel),
        );
        text_x = rect.left() + 48.0;
    }
    let value_color = if value_muted { t.text_secondary } else { t.text_primary };
    let shown = crate::widgets::ellipsize(
        ui,
        value,
        egui::FontId::proportional(16.0),
        (width - (text_x - rect.left()) - 52.0).max(80.0),
    );
    ui.painter().text(
        egui::Pos2::new(text_x, cy),
        egui::Align2::LEFT_CENTER,
        shown,
        egui::FontId::proportional(16.0),
        rgb(value_color),
    );
    let mut action = false;
    match trailing {
        RowTrailing::Pencil | RowTrailing::Copy => {
            let (icon, tip) = match trailing {
                RowTrailing::Pencil => (Icon::Edit, crate::i18n::t("common.edit")),
                _ => (Icon::Copy, crate::i18n::t("crash.copy")),
            };
            let slot = egui::Rect::from_min_size(
                egui::Pos2::new(rect.right() - 40.0, cy - 14.0),
                Vec2::splat(28.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                if crate::widgets::icon_button(ui, t, icon, 28.0, &tip, None).clicked() {
                    action = true;
                }
            });
        }
        RowTrailing::Chevron => {
            crate::icons::draw(
                ui.painter(),
                Icon::ChevronRight,
                egui::Pos2::new(rect.right() - 22.0, cy),
                20.0,
                rgb(t.text_secondary),
                rgb(t.bg_panel),
            );
        }
    }
    // A click anywhere on an editable row opens its editor,
    // like the pencil; the other rows' bodies are inert, and
    // only the acting body earns the pointing hand (the copy
    // button sets its own).
    let row_clicked = match trailing {
        RowTrailing::Pencil => response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked(),
        _ => response.clicked(),
    };
    action || (trailing == RowTrailing::Pencil && row_clicked)
}

/// The form's tail: the photo error and the live save's
/// status line. There is no save button: field editors
/// commit per field and photo changes save as they are
/// made, so all that remains to show is progress and
/// failure.
fn status_lines(ui: &mut egui::Ui, t: Tokens, state: &mut MyProfileState, mode: MyProfileMode) {
    if state.photo_error {
        ui.add_space(SP_1_5);
        ui.label(
            RichText::new(crate::i18n::t("profile.my_photo_error")).size(10.0).color(rgb(t.danger)),
        );
    }
    if mode == MyProfileMode::Live {
        match &state.save_phase {
            SavePhase::Saving => {
                ui.add_space(SP_2_5);
                crate::widgets::loading_row(
                    ui,
                    &crate::i18n::t("profile.my_saving"),
                    14.0,
                    t.text_secondary,
                );
            }
            SavePhase::Failed(message) => {
                ui.add_space(SP_2_5);
                ui.label(RichText::new(message.clone()).size(12.0).color(rgb(t.danger)));
            }
            SavePhase::Idle => {}
        }
    }
}

#[cfg(test)]
#[path = "my_profile_tests.rs"]
mod tests;
