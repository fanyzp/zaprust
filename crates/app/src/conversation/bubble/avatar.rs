//! The group sender avatar under a run's last bubble: the
//! sender's photo when one resolved, otherwise the painted
//! placeholder in the sender's own tint pair.

use egui::{Painter, Pos2};

use super::sender_seed;

/// Paints the sender avatar disc at `center`: the photo
/// clipped to the disc when the sender has one, the sender's
/// initial in their tint pair when only a name is known, and
/// the unnamed fallback when neither is.
pub(super) fn paint_sender_avatar(
    painter: &Painter,
    center: Pos2,
    sender: Option<&str>,
    photo: Option<egui::TextureId>,
) {
    match (sender, photo) {
        (Some(_), Some(tex)) => crate::widgets::paint_photo_avatar(painter, center, 13.0, tex),
        (Some(name), None) => {
            crate::widgets::paint_person_avatar(painter, center, 13.0, name, sender_seed(name))
        }
        (None, _) => crate::widgets::paint_avatar_unnamed(painter, center, 13.0, false, 0),
    }
}
