//! The chat-list header kebab: the native list menu, in
//! the native order, every row with its glyph. Split out
//! of chatlist/mod.rs, which sits at its size fence; the
//! draw returns the pick and the caller performs it (the
//! popup closure cannot reach the app while it draws).

use super::*;

/// What the list kebab's open menu was picked for;
/// `None` while it is closed or dismissed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KebabPick {
    None,
    NewGroup,
    Starred,
    Labels,
    MarkAllRead,
    LockApp,
    LogOut,
}

/// Draws the kebab button and its popup menu. The
/// destinations the menu used to carry keep their own
/// native entries elsewhere: Locked and Labels are list
/// rows above the chats, Settings is the rail's gear.
/// The App lock row exists only while a lock code is
/// set: with no code there is nothing to lock behind,
/// and the row would be dead.
///
/// A business account's native menu carries extra rows
/// above and between these (Business tools, Advertise,
/// Business broadcast, Catalog, Orders, Quick replies,
/// Select chats). None of them has a destination in the
/// app today, so none is drawn: a row that opens
/// nothing is worse than its absence. The one business
/// row with a real destination is Labels, drawn in its
/// native slot (after Starred, before Mark all as read)
/// only while the account is known to be a business
/// account; until the own-profile answer lands the menu
/// is the personal one, so a business row never shows
/// on a guess.
pub(crate) fn list_kebab(
    ui: &mut egui::Ui,
    t: Tokens,
    has_lock_code: bool,
    is_business: bool,
) -> KebabPick {
    let mut pick = KebabPick::None;
    let kebab = crate::widgets::panel_kebab(ui, t, &crate::i18n::t("conversation.more_options"));
    egui::Popup::menu(&kebab)
        .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
        .width(220.0)
        .show(|ui| {
            if crate::widgets::menu_item_icon(
                ui,
                t,
                Some(crate::icons::Icon::GroupAdd),
                &crate::i18n::t("chats.new_group"),
                None,
            )
            .clicked()
            {
                pick = KebabPick::NewGroup;
                ui.close();
            }
            if crate::widgets::menu_item_icon(
                ui,
                t,
                Some(crate::icons::Icon::Star),
                &crate::i18n::t("profile.starred_messages"),
                None,
            )
            .clicked()
            {
                pick = KebabPick::Starred;
                ui.close();
            }
            if is_business
                && crate::widgets::menu_item_icon(
                    ui,
                    t,
                    Some(crate::icons::Icon::Label),
                    &crate::i18n::t("nav.labels"),
                    None,
                )
                .clicked()
            {
                pick = KebabPick::Labels;
                ui.close();
            }
            if crate::widgets::menu_item_icon(
                ui,
                t,
                Some(crate::icons::Icon::DoneAll),
                &crate::i18n::t("chats.mark_all_read"),
                None,
            )
            .clicked()
            {
                pick = KebabPick::MarkAllRead;
                ui.close();
            }
            // The separator above the account group, where
            // the native menu breaks before App lock and
            // Log out.
            ui.add_space(SP_HALF);
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(
                r.x_range(),
                r.center().y,
                egui::Stroke::new(1.0_f32, rgb(t.border)),
            );
            ui.add_space(SP_HALF);
            if has_lock_code
                && crate::widgets::menu_item_icon(
                    ui,
                    t,
                    Some(crate::icons::Icon::Lock),
                    &crate::i18n::t("privacy.app_lock"),
                    None,
                )
                .clicked()
            {
                pick = KebabPick::LockApp;
                ui.close();
            }
            if crate::widgets::menu_item_icon(
                ui,
                t,
                Some(crate::icons::Icon::LogOut),
                &crate::i18n::t("account.log_out"),
                None,
            )
            .clicked()
            {
                pick = KebabPick::LogOut;
                ui.close();
            }
        });
    crate::anim::stock_popup_enter(
        ui.ctx(),
        egui::Popup::default_response_id(&kebab),
        kebab.rect.center(),
    );
    pick
}
