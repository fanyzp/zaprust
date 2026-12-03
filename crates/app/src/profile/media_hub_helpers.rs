//! Pure helpers for the media hub (`media_hub`): search
//! matching, (chat, message) key resolution and the search
//! field's geometry. Split into their own module so the
//! hub file stays inside its module fence; everything here
//! is a free function over plain values.

use crate::profile::media_hub::{HubItem, EMPTY_ILLUSTRATION_BYTES};
use crate::theme::rgb;
use core::model::{Message, MessageKind};
use core::theme::Tokens;
use eframe::egui::{self, Pos2, Rect, RichText, Sense, Vec2};

/// Whether a message matches the hub search query: the
/// sender's name or the caption (an image or video
/// caption, a document's file name, or the body for link
/// carriers), case-insensitively.
pub(crate) fn hub_item_matches(msg: &Message, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let caption = match &msg.kind {
        MessageKind::Image { caption, .. } | MessageKind::Video { caption, .. } => caption.as_str(),
        MessageKind::Document { name, .. } => name.as_str(),
        _ => msg.body.as_str(),
    };
    msg.sender.as_deref().is_some_and(|s| s.to_lowercase().contains(&q))
        || caption.to_lowercase().contains(&q)
        || msg.body.to_lowercase().contains(&q)
}

/// The hub item a (chat, message) pair names: message ids
/// are only unique within a chat, so the pair, never the
/// bare id, decides the match.
pub(crate) fn hub_item_by_key(items: &[HubItem], key: (u64, u64)) -> Option<HubItem> {
    items.iter().find(|i| (i.chat_id, i.msg.id) == key).cloned()
}

/// The search field's rect inside the hub header. On wide
/// panels it keeps its place beside the title block (the
/// fixed 300pt offset); on narrow panels that offset would
/// eat the whole field, so the field instead starts at the
/// title block's own left edge and spans the header (the
/// search state replaces the title block, as in the native
/// hub). The right edge always leaves room for Cancel.
pub(crate) fn search_field_rect(header_rect: Rect, panel_w: f32) -> Rect {
    let left =
        if panel_w >= 640.0 { header_rect.left() + 300.0 } else { header_rect.left() + 20.0 };
    Rect::from_min_max(
        Pos2::new(left, header_rect.top() + 14.0),
        Pos2::new(header_rect.right() - 84.0, header_rect.bottom() - 14.0),
    )
}

/// The search field's inner rect, where the text edit
/// lives: the horizontal inset is clamped to the field's
/// own width, so the usable text width never goes negative
/// on a narrow field.
pub(crate) fn search_field_inner(field_rect: Rect) -> Rect {
    let inset_x = (field_rect.width() / 2.0).clamp(0.0, 38.0);
    field_rect.shrink2(Vec2::new(inset_x, 6.0))
}

/// The empty-state illustration's texture, decoded once
/// and cached in the context's temp data.
pub(crate) fn empty_illustration(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("media_hub_empty_illustration");
    ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let tex = crate::media::decode_photo(ctx, EMPTY_ILLUSTRATION_BYTES);
        if let Some(tex) = &tex {
            ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
        }
        tex
    })
}

/// A plain text button in the hub header ("Cancel" in the
/// search and selection states).
pub(crate) fn header_text_button(ui: &mut egui::Ui, t: Tokens, label: &str) -> bool {
    let resp = ui
        .add(
            egui::Label::new(RichText::new(label).size(14.0).color(rgb(t.text_primary)))
                .sense(Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.clicked()
}
