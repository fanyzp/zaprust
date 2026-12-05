//! The message context menu's Reply and Comment rows.
//! Each row returns whether it was clicked (the menu then
//! closes). The two arming paths are mutually exclusive with
//! each other and with the edit target: arming one clears the
//! others, so a later submit can never act on a stale target
//! left armed behind it.

use super::*;

use core::theme::Tokens;

/// The Reply row: arms the quote for the next send.
pub(crate) fn reply_row(
    app: &mut App,
    ui: &mut egui::Ui,
    t: Tokens,
    msg: &Message,
    in_channel: bool,
) -> bool {
    if !in_channel
        && msg.kind != MessageKind::Unavailable
        && crate::widgets::menu_item_icon(
            ui,
            t,
            Some(crate::icons::Icon::Reply),
            &crate::i18n::t("menu.reply"),
            None,
        )
        .clicked()
    {
        app.conversation.composer.reply_to = Some((
            msg.id,
            msg.sender.clone().unwrap_or_else(|| crate::i18n::t("viewer.you")),
            crate::widgets::truncate_chars(&msg.body, 80),
        ));
        app.conversation.composer.comment_to = None;
        return true;
    }
    false
}

/// The Comment row: arms the comment target for the
/// next send (see the row's own gating notes inside).
pub(crate) fn comment_row(
    app: &mut App,
    ui: &mut egui::Ui,
    t: Tokens,
    msg: &Message,
    in_channel: bool,
) -> bool {
    // Commenting exists only on announcement
    // posts: the official client offers it on a
    // community announcement group's posts to the
    // group's members, and the library's comment
    // send refuses every other origin. A comment
    // itself offers no Comment row (threads are
    // one level deep, as in the official client).
    if !in_channel
        && app.session.live.is_some()
        && crate::live::comment::open_chat_is_announcement(app)
        && msg.comment_parent.is_none()
        && msg.kind != MessageKind::Unavailable
        && crate::widgets::menu_item_icon(
            ui,
            t,
            Some(crate::icons::Icon::Chat),
            &crate::i18n::t("menu.comment"),
            None,
        )
        .clicked()
    {
        app.conversation.composer.comment_to = Some((
            msg.id,
            msg.sender.clone().unwrap_or_else(|| crate::i18n::t("viewer.you")),
            crate::widgets::truncate_chars(&msg.body, 80),
        ));
        app.conversation.composer.reply_to = None;
        return true;
    }
    false
}
