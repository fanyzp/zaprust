//! Channel admin operations for the channel info dialog:
//! the edit / picture / transfer / demote senders, the
//! dialog's admin section and the application of its picks,
//! and the dialog's read-only facts block. Split out of
//! panels/channels.rs as free functions (the dialog calls
//! in); behavior is the ported feature's, unchanged.

use crate::state::{App, Notice, PanelState, UiConfirm};
use crate::theme::{rgb, SP_1, SP_2, SP_3};
use backend::BackendCommand;
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// What the channel info dialog's admin section recorded
/// during a frame's painting: the dialog applies the picks
/// after the window closes, like it always did with the
/// loose flag variables.
#[derive(Default)]
pub(crate) struct ChannelAdminPicks {
    /// A follower-activity mute change to send.
    pub(crate) follower_mute: Option<bool>,
    /// The edit form's Save was clicked.
    pub(crate) edit_save: bool,
    /// The picture change button was clicked.
    pub(crate) picture_pick: bool,
    /// The picture remove button was clicked.
    pub(crate) picture_remove: bool,
    /// The transfer ownership button was clicked.
    pub(crate) transfer_pick: bool,
    /// The demote admin button was clicked.
    pub(crate) demote_pick: bool,
}

/// Executes the channel confirmations the modal approved
/// (unfollow, ownership transfer, admin demotion, picture
/// removal): true when the confirmation was a channel one
/// and has been dispatched.
pub(crate) fn apply_channel_confirm(app: &mut App, confirm: &UiConfirm) -> bool {
    match confirm {
        UiConfirm::UnfollowChannel { chat_id, .. } => app.unfollow_channel(*chat_id),
        UiConfirm::TransferChannelOwnership { chat_id, user_jid, .. } => {
            transfer_channel_ownership(app, *chat_id, user_jid.clone())
        }
        UiConfirm::DemoteChannelAdmin { chat_id, user_jid, .. } => {
            demote_channel_admin(app, *chat_id, user_jid.clone())
        }
        UiConfirm::RemoveChannelPicture { chat_id, .. } => set_channel_picture(app, *chat_id, None),
        _ => return false,
    }
    true
}

/// Sends the channel edit form: only the fields that
/// actually changed ride along (a field left as it was
/// keeps its value server-side), and a name emptied in
/// the form is a local refusal, like the create form's.
pub(crate) fn update_channel_info(app: &mut App, chat_id: u64) {
    if app.channel_meta_for(chat_id).is_none() {
        return;
    }
    let name = app.panels.channel_edit_name.trim().to_owned();
    if name.is_empty() {
        app.shell.notice = Some(Notice::info(crate::i18n::t("channels.name_required")));
        return;
    }
    let description = app.panels.channel_edit_desc.trim().to_owned();
    // The diff runs against the values the form was
    // seeded with, not the live metadata: a refresh that
    // landed while the dialog sat open must not turn an
    // untouched field into a change that reverts it.
    let name = if name == app.panels.channel_edit_seed_name { None } else { Some(name) };
    let description =
        if description == app.panels.channel_edit_seed_desc { None } else { Some(description) };
    if name.is_none() && description.is_none() {
        return;
    }
    if let Some(jid) = app.live_jid(chat_id) {
        app.send_backend(BackendCommand::UpdateChannelInfo { jid, name, description });
    }
}

/// Sends a channel picture change: `Some` JPEG bytes set
/// the picture, `None` removes it (the confirmed
/// removal lands here from the confirm modal).
pub(crate) fn set_channel_picture(app: &mut App, chat_id: u64, image: Option<Vec<u8>>) {
    if let Some(jid) = app.live_jid(chat_id) {
        app.send_backend(BackendCommand::SetChannelPicture { jid, image });
    }
}

/// Sends the ownership transfer the confirm modal
/// approved: this account gives the channel up and
/// stays on as an admin.
pub(crate) fn transfer_channel_ownership(app: &mut App, chat_id: u64, user_jid: String) {
    if let Some(jid) = app.live_jid(chat_id) {
        app.send_backend(BackendCommand::TransferChannelOwnership { jid, user_jid });
    }
}

/// Sends the admin demotion the confirm modal approved.
pub(crate) fn demote_channel_admin(app: &mut App, chat_id: u64, user_jid: String) {
    if let Some(jid) = app.live_jid(chat_id) {
        app.send_backend(BackendCommand::DemoteChannelAdmin { jid, user_jid });
    }
}

/// Seeds the channel info dialog's edit form from the
/// chat's metadata the first time the dialog opens for
/// it; a later open for the same chat keeps the draft.
pub(crate) fn seed_channel_edit_form(
    app: &mut App,
    chat_id: u64,
    meta: Option<&backend::LiveChannel>,
) {
    if app.panels.channel_edit_seeded_for != Some(chat_id) {
        if let Some(m) = meta {
            app.panels.channel_edit_name = m.name.clone();
            app.panels.channel_edit_desc = m.description.clone();
            app.panels.channel_edit_seed_name = m.name.clone();
            app.panels.channel_edit_seed_desc = m.description.clone();
            app.panels.channel_edit_seeded_for = Some(chat_id);
        }
    }
}

/// The channel info dialog's read-only facts: the
/// follower count, description, role note, invite link
/// and creation day from the metadata, then the admin
/// count and follower sample from the info fetch. Moved
/// out of the dialog; the invite row copies its link
/// and the copied URL is returned to the caller.
pub(crate) fn draw_channel_info_facts(
    ui: &mut egui::Ui,
    t: Tokens,
    meta: Option<&backend::LiveChannel>,
    info: Option<&backend::LiveChannelInfo>,
) -> Option<String> {
    let mut copied: Option<String> = None;
    if let Some(m) = meta {
        ui.label(
            RichText::new(crate::channels::followers_text(m.followers))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        if !m.description.is_empty() {
            ui.add_space(SP_1);
            ui.label(RichText::new(&m.description).size(12.0).color(rgb(t.text_secondary)));
        }
        let role_note = match m.role {
            backend::LiveChannelRole::Owner => Some(crate::i18n::t("channels.role_owner")),
            backend::LiveChannelRole::Admin => Some(crate::i18n::t("channels.role_admin")),
            _ => None,
        };
        if let Some(note) = role_note {
            ui.add_space(SP_1);
            ui.label(RichText::new(note).size(12.0).color(rgb(t.accent)));
        }
        if let Some(code) = &m.invite_code {
            ui.add_space(SP_2);
            let url = format!("https://whatsapp.com/channel/{code}");
            if crate::channels::info_row_copyable(
                ui,
                t,
                &crate::i18n::t("channels.info_invite"),
                &url,
            ) {
                copied = Some(url);
            }
        }
        if m.created_at > 0 {
            crate::channels::info_row(
                ui,
                t,
                &crate::i18n::t("channels.info_created"),
                &crate::live::fmt_day(m.created_at),
            );
        }
    }
    if let Some(info) = info {
        if let Some(admins) = info.admin_count {
            ui.add_space(SP_2);
            crate::channels::info_row(
                ui,
                t,
                &crate::i18n::t("channels.info_admins"),
                &admins.to_string(),
            );
        }
        if !info.follower_names.is_empty() {
            ui.add_space(SP_2);
            ui.label(
                RichText::new(crate::i18n::t("channels.info_followers_sample"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
            for name in &info.follower_names {
                ui.label(RichText::new(name).size(12.0).color(rgb(t.text_primary)));
            }
        }
    }
    copied
}

/// The channel info dialog's admin surface, for the
/// roles the official client gives it to: edit the
/// channel's info and picture, mute follower activity,
/// and (owner only, in the companion section below)
/// demote an admin or transfer ownership. Both
/// destructive actions park in the confirm modal via
/// the picks; nothing here sends them.
pub(crate) fn draw_channel_admin_section(
    ui: &mut egui::Ui,
    t: Tokens,
    panels: &mut PanelState,
    meta: &backend::LiveChannel,
    picks: &mut ChannelAdminPicks,
) {
    if !meta.role.can_post() {
        return;
    }
    ui.add_space(SP_3);
    crate::widgets::soft_separator(ui, t);
    ui.add_space(SP_2);
    let mut follower_muted = meta.follower_muted;
    if ui.checkbox(&mut follower_muted, crate::i18n::t("channels.follower_mute")).changed() {
        picks.follower_mute = Some(follower_muted);
    }
    ui.add_space(SP_2);
    ui.label(
        RichText::new(crate::i18n::t("channels.edit_title"))
            .size(12.0)
            .color(rgb(t.text_secondary)),
    );
    ui.add_space(SP_1);
    let field_w = ui.available_width().max(80.0);
    crate::widgets::text_field(
        ui,
        t,
        &mut panels.channel_edit_name,
        &crate::i18n::t("channels.name_placeholder"),
        field_w,
    );
    ui.add_space(SP_1);
    let field_w = ui.available_width().max(80.0);
    crate::widgets::text_field(
        ui,
        t,
        &mut panels.channel_edit_desc,
        &crate::i18n::t("channels.desc_placeholder"),
        field_w,
    );
    ui.add_space(SP_2);
    ui.horizontal(|ui| {
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("channels.edit_save"),
            crate::widgets::Btn::Primary,
        )
        .clicked()
        {
            picks.edit_save = true;
        }
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("channels.picture_change"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            picks.picture_pick = true;
        }
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("channels.picture_remove"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            picks.picture_remove = true;
        }
    });
    if meta.role == backend::LiveChannelRole::Owner {
        draw_channel_owner_section(ui, t, panels, picks);
    }
}

/// The owner-only part of the admin surface: the admin
/// target field with the demote and transfer actions.
fn draw_channel_owner_section(
    ui: &mut egui::Ui,
    t: Tokens,
    panels: &mut PanelState,
    picks: &mut ChannelAdminPicks,
) {
    ui.add_space(SP_3);
    ui.label(
        RichText::new(crate::i18n::t("channels.admin_title"))
            .size(12.0)
            .color(rgb(t.text_secondary)),
    );
    ui.add_space(SP_1);
    let field_w = ui.available_width().max(80.0);
    crate::widgets::text_field(
        ui,
        t,
        &mut panels.channel_admin_target,
        &crate::i18n::t("channels.admin_target_hint"),
        field_w,
    );
    ui.add_space(SP_2);
    ui.horizontal(|ui| {
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("channels.demote_admin"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            picks.demote_pick = true;
        }
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("channels.transfer_ownership"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            picks.transfer_pick = true;
        }
    });
}

/// Applies the admin section's picks once the info
/// dialog's window has closed for the frame: the follower
/// mute and the edit send at once, the picture pick runs
/// the group picture pick's flow (a blocking OS dialog,
/// then the shared square-JPEG preparation, then the
/// command), and the destructive picks park in the
/// confirm modal.
pub(crate) fn apply_channel_admin_picks(
    app: &mut App,
    chat_id: u64,
    meta: Option<&backend::LiveChannel>,
    picks: &ChannelAdminPicks,
) {
    if let Some(muted) = picks.follower_mute {
        if let Some(jid) = app.live_jid(chat_id) {
            app.send_backend(BackendCommand::SetChannelFollowerMuted { jid, muted });
        }
    }
    if picks.edit_save {
        update_channel_info(app, chat_id);
    }
    if picks.picture_pick {
        // The group picture pick's flow: a blocking OS
        // dialog, then the shared square-JPEG preparation,
        // then the command. An unreadable or non-image
        // file is an honest error before anything is sent.
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
            .pick_file()
        {
            match std::fs::read(&path) {
                Ok(bytes) => match crate::profile::prepare_profile_jpeg(&bytes) {
                    Ok(jpeg) => set_channel_picture(app, chat_id, Some(jpeg)),
                    Err(e) => app.shell.notice = Some(Notice::error(e)),
                },
                Err(e) => {
                    app.shell.notice =
                        Some(Notice::error(format!("Could not read that file: {e}")));
                }
            }
        }
    }
    if picks.picture_remove {
        let name = meta.map(|m| m.name.clone()).unwrap_or_default();
        app.shell.ui_confirm = Some(UiConfirm::RemoveChannelPicture { chat_id, name });
    }
    if picks.demote_pick || picks.transfer_pick {
        match crate::channels::channel_admin_jid(&app.panels.channel_admin_target) {
            Some(user_jid) => {
                let name = user_jid.clone();
                app.shell.ui_confirm = Some(if picks.demote_pick {
                    UiConfirm::DemoteChannelAdmin { chat_id, user_jid, name }
                } else {
                    UiConfirm::TransferChannelOwnership { chat_id, user_jid, name }
                });
            }
            None => {
                app.shell.notice = Some(Notice::info(crate::i18n::t("channels.target_invalid")));
            }
        }
    }
}
