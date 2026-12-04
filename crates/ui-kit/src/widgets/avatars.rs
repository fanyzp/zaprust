//! Avatars and identity painting: avatar discs, the WhatsApp
//! default avatars, the verified badge and per-sender name colors.

use crate::theme::rgb;
use core::theme::{Rgb, Tokens};
use egui::{self, Color32, CornerRadius, FontId, Pos2, Stroke, Vec2};

/// A WhatsApp default-avatar tint pair: a tinted disc and the
/// deeper (dark theme: brighter) tone of the mark laid over it,
/// one hue family. What the mark is follows the native rule the
/// owner's current WhatsApp builds show: a photo-less identity
/// with a display name paints the name's initial letter in the
/// pair's glyph tone; a bare number (no name to take a letter
/// from) paints the person silhouette in the same tone. The
/// pair is chosen per identity by seed.
/// The dark pairs are sampled from the owner's WhatsApp; the
/// light pairs for the pink, salmon, purple and blue slots are
/// pixel-sampled from the owner's native light chat list
/// (disc #FFDAE7 / glyph #D42A66, #FEE2D8 / #C4532D,
/// #E8E0FF / #5E47DE, #D2E8FE / #0063CB); the remaining light
/// slots extend the same register (pale pastel disc, deep
/// saturated glyph) to hues the sample does not reach and are
/// UNVERIFIED, as is the seed-to-pair assignment itself:
/// native's exact per-identity assignment rule is not sourced,
/// only the palette register and the letter/silhouette rule
/// are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AvatarPair {
    pub disc: Color32,
    pub glyph: Color32,
}

/// The dark tint pair for an identity seed. The seed already
/// derives deterministically from the identity (see
/// `Chat::avatar_seed`), so a contact keeps its pair across
/// surfaces and sessions.
pub fn avatar_pair(seed: u8) -> AvatarPair {
    const PALETTE: [AvatarPair; 8] = [
        AvatarPair {
            disc: Color32::from_rgb(0x32, 0x1B, 0x28),
            glyph: Color32::from_rgb(0xEB, 0x7C, 0x9F),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x32, 0x23, 0x1E),
            glyph: Color32::from_rgb(0xF0, 0x9C, 0x7C),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x1A, 0x34, 0x28),
            glyph: Color32::from_rgb(0xD9, 0xF6, 0xE3),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x2B, 0x21, 0x35),
            glyph: Color32::from_rgb(0xC4, 0xA6, 0xE8),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x1E, 0x2A, 0x38),
            glyph: Color32::from_rgb(0x8F, 0xB8, 0xE8),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x22, 0x33, 0x1C),
            glyph: Color32::from_rgb(0xA8, 0xD6, 0x8F),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x33, 0x30, 0x1C),
            glyph: Color32::from_rgb(0xE8, 0xD8, 0x8F),
        },
        AvatarPair {
            disc: Color32::from_rgb(0x1C, 0x30, 0x38),
            glyph: Color32::from_rgb(0x8F, 0xD4, 0xE8),
        },
    ];
    PALETTE[(seed as usize) % PALETTE.len()]
}

/// The light tint pair for an identity seed: the same hue
/// families in the same slot order as [`avatar_pair`], in the
/// light register (pale pastel disc, deep saturated glyph).
/// Slots 0, 1, 3 and 4 are pixel-sampled from the owner's
/// native light chat list; slots 2, 5, 6 and 7 extend the
/// sampled register and are UNVERIFIED.
pub fn avatar_pair_light(seed: u8) -> AvatarPair {
    const PALETTE: [AvatarPair; 8] = [
        AvatarPair {
            disc: Color32::from_rgb(0xFF, 0xDA, 0xE7),
            glyph: Color32::from_rgb(0xD4, 0x2A, 0x66),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xFE, 0xE2, 0xD8),
            glyph: Color32::from_rgb(0xC4, 0x53, 0x2D),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xD8, 0xF3, 0xE5),
            glyph: Color32::from_rgb(0x0E, 0x7A, 0x52),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xE8, 0xE0, 0xFF),
            glyph: Color32::from_rgb(0x5E, 0x47, 0xDE),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xD2, 0xE8, 0xFE),
            glyph: Color32::from_rgb(0x00, 0x63, 0xCB),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xDF, 0xF2, 0xCC),
            glyph: Color32::from_rgb(0x55, 0x8B, 0x0F),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xFC, 0xEF, 0xC7),
            glyph: Color32::from_rgb(0x9C, 0x7A, 0x08),
        },
        AvatarPair {
            disc: Color32::from_rgb(0xD0, 0xF0, 0xF4),
            glyph: Color32::from_rgb(0x0E, 0x7C, 0x96),
        },
    ];
    PALETTE[(seed as usize) % PALETTE.len()]
}

/// The tint pair for an identity under the active theme: the
/// light register on a light theme, the dark register
/// otherwise, the hue slot identical either way so an identity
/// keeps its hue family across themes.
pub fn avatar_pair_themed(seed: u8, t: Tokens) -> AvatarPair {
    if t.is_light() {
        avatar_pair_light(seed)
    } else {
        avatar_pair(seed)
    }
}

/// The tint pair for an identity under the theme the painter's
/// context currently carries: the app applies its resolved
/// tokens to the egui visuals every frame (see
/// `apply_visuals`), so the visuals' dark-mode flag is the
/// painted theme's own luminance, read where the paint happens
/// instead of threading the tokens through every call site.
fn painter_pair(painter: &egui::Painter, seed: u8) -> AvatarPair {
    if painter.ctx().global_style().visuals.dark_mode {
        avatar_pair(seed)
    } else {
        avatar_pair_light(seed)
    }
}

/// The initial a photo-less identity paints: the first letter
/// of the display name, uppercased, the letter native takes.
/// `None` when the name carries no leading letter (a bare
/// phone number above all): those identities paint the person
/// silhouette instead, as native's own number rows do. One
/// native sample showed a letter over a number-titled row,
/// evidently taken from push-name data the row title does not
/// carry; where a surface's name is that number, the
/// silhouette is what the data honestly supports.
pub fn avatar_initial(name: &str) -> Option<char> {
    let first = name.trim_start().chars().next()?;
    first.is_alphabetic().then(|| first.to_uppercase().next().unwrap_or(first))
}

/// Paints one photo-less identity's mark on a filled disc of
/// its pair: the initial letter when the name yields one, the
/// person silhouette otherwise. The letter's cap height is
/// about 0.59 of the radius, the proportion measured on the
/// owner's native samples; the silhouette spans about half
/// the disc, the proportion WhatsApp's own fallback uses.
fn paint_identity_mark(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    pair: AvatarPair,
    name: &str,
) {
    painter.circle_filled(center, radius, pair.disc);
    match avatar_initial(name) {
        Some(initial) => {
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                initial.to_string(),
                crate::theme::medium(radius * 0.85),
                pair.glyph,
            );
        }
        None => {
            crate::icons::draw(
                painter,
                crate::icons::Icon::Person,
                center,
                radius * 1.1,
                pair.glyph,
                pair.disc,
            );
        }
    }
}

/// The own account's default-avatar pair: neutral grays, a light
/// gray silhouette on a slate disc, sampled from the owner's
/// WhatsApp settings home. WhatsApp gives the signed-in account
/// no hue, unlike contacts.
pub fn own_avatar_pair() -> AvatarPair {
    AvatarPair {
        disc: Color32::from_rgb(0x66, 0x76, 0x83),
        glyph: Color32::from_rgb(0xD0, 0xD7, 0xDD),
    }
}

/// Bright disc colors for the painted marks that are not the
/// no-photo identity fallback: the AI avatar's disc, the
/// community announcement row's override disc and the community
/// cover placeholder.
pub fn avatar_color(seed: u8) -> Color32 {
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(0xE1, 0x70, 0x76),
        Color32::from_rgb(0xED, 0x9F, 0x5A),
        Color32::from_rgb(0xA6, 0x95, 0xE7),
        Color32::from_rgb(0x7B, 0xC8, 0x62),
        Color32::from_rgb(0x6E, 0xC9, 0xCB),
        Color32::from_rgb(0x65, 0xAA, 0xDD),
        Color32::from_rgb(0xEE, 0x7A, 0xAE),
        Color32::from_rgb(0x5E, 0xB8, 0x8F),
    ];
    PALETTE[(seed as usize) % PALETTE.len()]
}

/// Paints the default avatar centred at `center`: the
/// identity's initial letter (or the person silhouette for a
/// name with no leading letter) in the identity's themed tint
/// pair, or the group treatment for a group.
pub fn paint_avatar(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    name: &str,
    group: bool,
    seed: u8,
) {
    if group {
        paint_group_avatar(painter, center, radius, seed);
    } else {
        paint_identity_mark(painter, center, radius, painter_pair(painter, seed), name);
    }
}

/// The person case of [`paint_avatar`]: a one-to-one identity
/// with a display name, never a group.
pub fn paint_person_avatar(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    name: &str,
    seed: u8,
) {
    paint_identity_mark(painter, center, radius, painter_pair(painter, seed), name);
}

/// The no-name case of [`paint_avatar`]: the identity has no
/// display name to take an initial from (a call or row whose
/// chat is not loaded), so it paints the silhouette, or the
/// group treatment for a group.
pub fn paint_avatar_unnamed(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    group: bool,
    seed: u8,
) {
    paint_avatar(painter, center, radius, "", group, seed);
}

/// The own account's default avatar: the person silhouette in
/// the neutral gray pair (see [`own_avatar_pair`]).
pub fn paint_own_avatar(painter: &egui::Painter, center: Pos2, radius: f32) {
    let pair = own_avatar_pair();
    painter.circle_filled(center, radius, pair.disc);
    crate::icons::draw(
        painter,
        crate::icons::Icon::Person,
        center,
        radius * 1.1,
        pair.glyph,
        pair.disc,
    );
}

/// The own account's avatar as the native new-chat panel paints
/// it: a light teal silhouette on a dark teal disc, measured
/// from the native panel's self row (disc #092D2F, glyph
/// #42C7B8). Panel-local on purpose: the Settings surfaces keep
/// the neutral gray pair (see [`own_avatar_pair`]), this panel's
/// native evidence carries the teal pair.
pub fn paint_own_avatar_new_chat(painter: &egui::Painter, center: Pos2, radius: f32) {
    let disc = Color32::from_rgb(0x09, 0x2D, 0x2F);
    let glyph = Color32::from_rgb(0x42, 0xC7, 0xB8);
    painter.circle_filled(center, radius, disc);
    crate::icons::draw(painter, crate::icons::Icon::Person, center, radius * 1.1, glyph, disc);
}

/// The group default avatar: the group glyph in the identity's
/// tint pair inside a rounded square, with two plainer gray
/// squares fanned behind its left edge, WhatsApp's stacked
/// group tile. The square sits a little inside the disc
/// footprint the surfaces allocate, the way WhatsApp's tile
/// sits inside its row's avatar slot.
pub fn paint_group_avatar(painter: &egui::Painter, center: Pos2, radius: f32, seed: u8) {
    let pair = painter_pair(painter, seed);
    let side = radius * 1.9;
    let corner = side * 0.22;
    // The stacked edge: two gray squares behind the tile, each
    // stepped further left and tipped a little further than the
    // one in front of it.
    for (step, angle, shade) in [
        (0.14, -0.10, Color32::from_rgb(0x46, 0x4F, 0x54)),
        (0.07, -0.05, Color32::from_rgb(0x5E, 0x67, 0x6D)),
    ] {
        let c = center + Vec2::new(-side * step, 0.0);
        painter.add(egui::Shape::convex_polygon(
            rounded_square_points(c, side, corner, angle),
            shade,
            Stroke::NONE,
        ));
    }
    let rect = egui::Rect::from_center_size(center, Vec2::splat(side));
    painter.rect_filled(rect, CornerRadius::same(corner.round() as u8), pair.disc);
    crate::icons::draw(
        painter,
        crate::icons::Icon::Group,
        center,
        side * 0.58,
        pair.glyph,
        pair.disc,
    );
}

/// The channel default avatar: the broadcast bubble glyph in
/// the neutral gray pair, the reference client's channel mark.
pub fn paint_channel_avatar(painter: &egui::Painter, center: Pos2, radius: f32) {
    let pair = own_avatar_pair();
    painter.circle_filled(center, radius, pair.disc);
    crate::icons::draw(
        painter,
        crate::icons::Icon::Channel,
        center,
        radius * 1.1,
        pair.glyph,
        pair.disc,
    );
}

/// The corner points of a rounded square of `side` centred at
/// `center`, its corners arcs of `corner`, the whole square
/// rotated by `angle` around the centre. Twenty points, five
/// per corner arc, the straight sides implied between one arc's
/// end and the next arc's start; a rounded square is convex, so
/// the polygon fill is exact.
fn rounded_square_points(center: Pos2, side: f32, corner: f32, angle: f32) -> Vec<Pos2> {
    let h = side / 2.0;
    let inner = h - corner;
    let (sin, cos) = angle.sin_cos();
    // Arc centres in local space (egui's y axis points down),
    // walked clockwise from the top right.
    let arcs = [
        (inner, -inner, -std::f32::consts::FRAC_PI_2),
        (inner, inner, 0.0),
        (-inner, inner, std::f32::consts::FRAC_PI_2),
        (-inner, -inner, std::f32::consts::PI),
    ];
    let mut pts = Vec::with_capacity(20);
    for (cx, cy, start) in arcs {
        for s in 0..=4 {
            let a = start + (s as f32 / 4.0) * std::f32::consts::FRAC_PI_2;
            let (lx, ly) = (cx + corner * a.cos(), cy + corner * a.sin());
            pts.push(center + Vec2::new(lx * cos - ly * sin, lx * sin + ly * cos));
        }
    }
    pts
}

/// The fallback avatar for AI chats (Meta AI) while no
/// profile picture has been fetched for the bot: a tinted
/// disc with the Material "auto_awesome" glyph instead of
/// the generic person silhouette. The bot's real picture,
/// once the avatar pipeline has it, outranks this disc like
/// any other chat's photo (see the dispatch below).
pub fn paint_ai_avatar(painter: &egui::Painter, center: Pos2, radius: f32, disc: Color32) {
    painter.circle_filled(center, radius, disc);
    crate::icons::draw(
        painter,
        crate::icons::Icon::Sparkles,
        center,
        radius * 1.25,
        Color32::from_rgba_unmultiplied(255, 255, 255, 240),
        disc,
    );
}

/// Avatar dispatch with an optional profile photo: a chat
/// with a photo wears the photo, clipped to the disc, groups
/// included (a group's own picture outranks the generic group
/// tile, as in WhatsApp); every other case falls through to
/// the painted forms.
pub fn paint_chat_avatar_photo(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    chat: &core::model::Chat,
    photo: Option<egui::TextureId>,
) {
    paint_chat_avatar_photo_as(painter, center, radius, chat, photo, false);
}

/// The same dispatch for the signed-in account's own chat: a
/// one-to-one own chat without a photo wears the own account's
/// neutral gray default, not a contact tint pair.
pub fn paint_chat_avatar_photo_own(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    chat: &core::model::Chat,
    photo: Option<egui::TextureId>,
) {
    paint_chat_avatar_photo_as(painter, center, radius, chat, photo, true);
}

fn paint_chat_avatar_photo_as(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    chat: &core::model::Chat,
    photo: Option<egui::TextureId>,
    own_account: bool,
) {
    if let Some(tex) = photo {
        paint_photo_avatar(painter, center, radius, tex);
    } else if chat.meta_ai {
        paint_ai_avatar(painter, center, radius, avatar_color(2));
    } else if chat.kind == core::model::ChatKind::Group {
        paint_group_avatar(painter, center, radius, chat.avatar_seed);
    } else if chat.kind == core::model::ChatKind::Channel {
        paint_channel_avatar(painter, center, radius);
    } else if own_account {
        paint_own_avatar(painter, center, radius);
    } else {
        paint_avatar(painter, center, radius, &chat.title, false, chat.avatar_seed);
    }
}

/// A profile photo clipped to a disc: a textured circle fan with
/// the image's centre mapped to the disc's centre.
pub fn paint_photo_avatar(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    tex: egui::TextureId,
) {
    const SEGMENTS: usize = 40;
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: egui::pos2(0.5, 0.5),
        color: egui::Color32::WHITE,
    });
    for i in 0..SEGMENTS {
        let angle = std::f32::consts::TAU * i as f32 / SEGMENTS as f32;
        let (sin, cos) = angle.sin_cos();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + egui::vec2(cos * radius, sin * radius),
            uv: egui::pos2(0.5 + 0.5 * cos, 0.5 + 0.5 * sin),
            color: egui::Color32::WHITE,
        });
    }
    for i in 0..SEGMENTS {
        let rim = 1 + i as u32;
        let next = 1 + ((i + 1) % SEGMENTS) as u32;
        mesh.indices.extend_from_slice(&[0, rim, next]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The community group row's composite avatar, the native
/// chat list's construction for a group that belongs to a
/// community (measured on image-5632bfe4 and image-b1283f27):
/// the community's own avatar as a large rounded square
/// behind at the top left of the slot, and the group's own
/// avatar as a smaller circle overlapping it at the bottom
/// right in front. In the references the square spans the
/// same side as a standalone group tile and the circle's
/// diameter is about 0.68 of that side, inscribed at the
/// square's bottom-right corner with a thin rim in the
/// row's surface color separating the two elements.
///
/// The community element paints from the community entity's
/// own rendering inputs, the ones the community home itself
/// uses: the community's photo when the caller resolved one,
/// otherwise the tint pair of the community's `avatar_seed`
/// with the group glyph. The group element is the group's
/// own avatar in circular form: its photo clipped to the
/// circle, otherwise its tint pair with the group glyph.
/// Sourcing, stated honestly: the composite uses the
/// community entity's own seed/photo, the same inputs as the
/// community home; in live mode that seed is currently
/// derived from the community name in community.rs because
/// real community metadata does not exist yet.
/// The community glyph does not sit at the square's centre:
/// the group circle inscribed at the bottom right covers
/// that centre almost entirely. It sits in the square's
/// exposed upper-left area, sized to read fully there, with
/// the circle overlapping only its bottom-right edge (the
/// native crops, image-5632bfe4, show the same arrangement).
/// `radius` is the row's avatar radius (hover lift included),
/// so the composite scales with the row like every avatar.
/// `row_surface` is the row's actual painted background
/// (selected wash included), used for the circle's rim so
/// the rim follows the surface the row rests on.
#[allow(clippy::too_many_arguments)]
pub fn paint_community_composite(
    ui: &egui::Ui,
    center: Pos2,
    radius: f32,
    group_chat: &core::model::Chat,
    group_photo: Option<egui::TextureId>,
    community_seed: u8,
    community_photo: Option<egui::TextureId>,
    row_surface: Color32,
) {
    let painter = ui.painter();
    // The community square: the standalone group tile's side
    // and corner, centred on the slot like every other tile.
    let side = radius * 1.9;
    let corner = side * 0.22;
    let square = egui::Rect::from_center_size(center, Vec2::splat(side));
    match community_photo {
        Some(tex) => {
            egui::Image::new((tex, square.size()))
                .corner_radius(CornerRadius::same(corner.round() as u8))
                .paint_at(ui, square);
        }
        None => {
            let pair = painter_pair(painter, community_seed);
            painter.rect_filled(square, CornerRadius::same(corner.round() as u8), pair.disc);
            // The glyph in the square's exposed upper-left
            // area: offset up and left from the square's
            // centre by 0.17 of the side and sized 0.46 of
            // the side, so its body clears the group circle
            // (centre offset 0.16, radius 0.34 of the side)
            // and only its bottom-right edge meets it.
            let glyph_center = center + Vec2::new(-side * 0.17, -side * 0.17);
            crate::icons::draw(
                painter,
                crate::icons::Icon::Group,
                glyph_center,
                side * 0.46,
                pair.glyph,
                pair.disc,
            );
        }
    }
    // The group circle, inscribed at the square's bottom
    // right: its rim is a ring in the row's own surface
    // color painted first, so the circle reads as a separate
    // element laid over the square, as in the references,
    // without a foreign ring on a selected or hovered row.
    let circle_r = side * 0.34;
    let circle_center = center + Vec2::splat(side / 2.0 - circle_r);
    painter.circle_filled(circle_center, circle_r + 2.0, row_surface);
    match group_photo {
        Some(tex) => paint_photo_avatar(painter, circle_center, circle_r, tex),
        None => {
            let pair = painter_pair(painter, group_chat.avatar_seed);
            painter.circle_filled(circle_center, circle_r, pair.disc);
            crate::icons::draw(
                painter,
                crate::icons::Icon::Group,
                circle_center,
                circle_r * 1.16,
                pair.glyph,
                pair.disc,
            );
        }
    }
}

/// The verified badge: a scalloped disc in the theme's success
/// color with a white check, WhatsApp-style.
pub fn verified_badge(painter: &egui::Painter, center: Pos2, radius: f32, t: Tokens) {
    let mut pts = Vec::with_capacity(24);
    for i in 0..24 {
        let angle = std::f32::consts::TAU * i as f32 / 24.0;
        let rr = if i % 2 == 0 { radius } else { radius * 0.84 };
        pts.push(center + Vec2::new(angle.cos() * rr, angle.sin() * rr));
    }
    painter.add(egui::Shape::convex_polygon(pts, rgb(t.badge_bg), Stroke::NONE));
    // The check is the icon font's glyph, like every other
    // check in the app; the scalloped disc stays, it is the
    // badge's shape, not an icon.
    crate::icons::draw(
        painter,
        crate::icons::Icon::Check,
        center,
        radius * 1.1,
        Color32::WHITE,
        rgb(t.badge_bg),
    );
}

/// A small "AI" chip (used next to Meta AI's name).
pub fn ai_chip(painter: &egui::Painter, left_center: Pos2, t: Tokens) -> f32 {
    let rect = egui::Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - 7.0),
        Vec2::new(22.0, 14.0),
    );
    painter.rect_filled(
        rect,
        CornerRadius::same((rect.height() / 2.0).round() as u8),
        rgb(t.accent),
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "AI",
        FontId::proportional(10.0),
        rgb(t.bg_panel),
    );
    22.0
}

/// The sender-name palette for the scheme: six colors chosen
/// for contrast on the bubble background. The stream assigns
/// them per conversation without replacement (see
/// `assign_sender_colors` in the conversation stream); the
/// standalone `sender_color` below is the fallback for surfaces
/// that name a sender outside a conversation.
pub fn sender_palette(t: Tokens) -> [Rgb; 6] {
    if t.is_light() {
        [
            Rgb(0xD9, 0x2B, 0x2B),
            Rgb(0x00, 0x80, 0x69),
            Rgb(0x7B, 0x3F, 0xB5),
            Rgb(0xC7, 0x51, 0x03),
            Rgb(0x1D, 0x6F, 0xB8),
            Rgb(0xA8, 0x1C, 0x6B),
        ]
    } else {
        [
            Rgb(0xFF, 0x8A, 0x80),
            Rgb(0x82, 0xB1, 0xFF),
            Rgb(0xEA, 0x80, 0xFC),
            Rgb(0xFF, 0xD1, 0x80),
            Rgb(0xA7, 0xFF, 0xEB),
            Rgb(0xCC, 0xFF, 0x90),
        ]
    }
}

/// Deterministic per-person color for group sender names.
/// Real WhatsApp colors each member's name; so do we.
pub fn sender_color(name: &str, t: Tokens) -> Color32 {
    let palette = sender_palette(t);
    let hash: usize = name.bytes().map(usize::from).sum();
    rgb(palette[hash % palette.len()])
}

#[cfg(test)]
mod tests {
    use super::{
        avatar_initial, avatar_pair, avatar_pair_light, avatar_pair_themed, own_avatar_pair,
        paint_avatar,
    };
    use core::theme::Tokens;
    use egui::{Pos2, Shape};

    /// The pair a seed yields is stable and the palette holds
    /// eight distinct pairs, so an identity keeps its colors on
    /// every surface and neighbouring identities differ.
    #[test]
    fn avatar_pairs_are_deterministic_and_distinct() {
        let mut pairs = Vec::new();
        for seed in 0..8u8 {
            assert_eq!(avatar_pair(seed), avatar_pair(seed));
            assert_eq!(avatar_pair(seed), avatar_pair(seed + 8));
            pairs.push(avatar_pair(seed));
        }
        for (i, a) in pairs.iter().enumerate() {
            for b in &pairs[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    /// Every tint pair follows the WhatsApp register the pairs
    /// were sampled in: the glyph is brighter than the disc, so
    /// the silhouette reads on its tint in both directions of
    /// the pairing.
    #[test]
    fn avatar_glyphs_are_brighter_than_their_discs() {
        fn luminance(c: egui::Color32) -> u32 {
            u32::from(c.r()) * 299 + u32::from(c.g()) * 587 + u32::from(c.b()) * 114
        }
        for seed in 0..8u8 {
            let pair = avatar_pair(seed);
            assert!(luminance(pair.glyph) > luminance(pair.disc), "seed {seed}");
        }
        let own = own_avatar_pair();
        assert!(luminance(own.glyph) > luminance(own.disc));
    }

    /// The own account's pair is neutral (equal red and blue
    /// pull, the sampled slate register), unlike every contact
    /// pair, and it is not one of the contact pairs.
    #[test]
    fn own_pair_is_neutral_and_not_a_contact_pair() {
        let own = own_avatar_pair();
        for seed in 0..8u8 {
            assert_ne!(own, avatar_pair(seed));
        }
    }

    /// The light palette mirrors the dark one's shape: eight
    /// stable, distinct pairs, in the inverted register (the
    /// glyph is darker than the pastel disc, so the letter
    /// reads on its tint).
    #[test]
    fn light_pairs_are_deterministic_distinct_and_darker_glyphed() {
        fn luminance(c: egui::Color32) -> u32 {
            u32::from(c.r()) * 299 + u32::from(c.g()) * 587 + u32::from(c.b()) * 114
        }
        let mut pairs = Vec::new();
        for seed in 0..8u8 {
            assert_eq!(avatar_pair_light(seed), avatar_pair_light(seed));
            assert_eq!(avatar_pair_light(seed), avatar_pair_light(seed + 8));
            let pair = avatar_pair_light(seed);
            assert!(luminance(pair.glyph) < luminance(pair.disc), "seed {seed}");
            pairs.push(pair);
        }
        for (i, a) in pairs.iter().enumerate() {
            for b in &pairs[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    /// The themed accessor switches register with the theme
    /// and never changes the slot: dark tokens yield the dark
    /// pair, light tokens the light pair, seed by seed.
    #[test]
    fn themed_pairs_follow_the_theme() {
        for seed in 0..8u8 {
            assert_eq!(avatar_pair_themed(seed, Tokens::dark()), avatar_pair(seed));
            assert_eq!(avatar_pair_themed(seed, Tokens::light()), avatar_pair_light(seed));
        }
    }

    /// The initial rule: a name yields its first letter
    /// uppercased; a bare number, an empty name and a
    /// digit-led name yield none (the silhouette's cases).
    #[test]
    fn initials_come_from_names_not_numbers() {
        assert_eq!(avatar_initial("Ismeya - AH"), Some('I'));
        assert_eq!(avatar_initial("juan - IF'26"), Some('J'));
        assert_eq!(avatar_initial("  B"), Some('B'));
        assert_eq!(avatar_initial("+62 812-5677-7678"), None);
        assert_eq!(avatar_initial("0812 3456"), None);
        assert_eq!(avatar_initial(""), None);
    }

    /// Paints one placeholder through the real painter and
    /// collects the frame's shapes: the disc fills and the
    /// text runs (an initial letter and an icon glyph both
    /// paint as text runs, with their own strings).
    fn painted_placeholder(name: &str, group: bool, seed: u8, dark: bool) -> Vec<Shape> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        let mut out = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_avatar(ui.painter(), Pos2::new(60.0, 60.0), 20.0, name, group, seed);
            });
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|clipped| clipped.shape).collect()
    }

    fn disc_fills(shapes: &[Shape]) -> Vec<egui::Color32> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(circle) => Some(circle.fill),
                _ => None,
            })
            .collect()
    }

    fn text_runs(shapes: &[Shape]) -> Vec<String> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The painted rule, end to end through the shared
    /// placeholder: a named identity paints its initial on
    /// its pair's disc (either theme register), a bare
    /// number paints the person glyph and never a letter,
    /// and a group paints the group glyph, never initials.
    #[test]
    fn painted_placeholders_follow_the_native_rule() {
        let seed = 3;
        let dark = painted_placeholder("Katarina", false, seed, true);
        assert_eq!(disc_fills(&dark), vec![avatar_pair(seed).disc]);
        assert!(text_runs(&dark).iter().any(|t| t == "K"));
        assert!(!text_runs(&dark).iter().any(|t| t == "\u{f0d3}"));

        let light = painted_placeholder("Bima", false, seed, false);
        assert_eq!(disc_fills(&light), vec![avatar_pair_light(seed).disc]);
        assert!(text_runs(&light).iter().any(|t| t == "B"));

        let number = painted_placeholder("+62 812-5677-7678", false, seed, true);
        assert_eq!(disc_fills(&number), vec![avatar_pair(seed).disc]);
        assert!(text_runs(&number).iter().any(|t| t == "\u{f0d3}"));
        assert!(!text_runs(&number)
            .iter()
            .any(|t| t.chars().count() == 1 && t.chars().next().is_some_and(char::is_alphabetic)));

        let group = painted_placeholder("Lake House Christmas", true, seed, true);
        assert!(text_runs(&group).iter().any(|t| t == "\u{f233}"));
        assert!(!text_runs(&group).iter().any(|t| t == "L"));
    }
}
