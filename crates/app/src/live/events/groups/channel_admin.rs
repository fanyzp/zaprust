//! Channel event handlers split out of the group family's
//! try_apply: the channel admin and metadata answers (info
//! edits, picture changes, ownership transfers, admin
//! demotions, follower-activity mutes) and the channel mute
//! pair. The group try_apply consults these first; an event
//! neither handler claims comes back for the group's own
//! match, exactly as before.

use super::*;
use crate::state::App;

/// Applies one channel admin or metadata event. Returns
/// the event back when it belongs to another family.
pub(super) fn try_apply(app: &mut App, event: BackendEvent) -> Option<BackendEvent> {
    match event {
        BackendEvent::ChannelInfoUpdated { channel } => {
            let chat_id = jid_id(&channel.jid);
            let mut renamed = false;
            if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                renamed = chat.title != channel.name;
                chat.title = channel.name.clone();
            }
            if renamed {
                if let Some(session) = &mut app.session.live {
                    session.note_roster_change();
                }
            }
            // The edit form re-seeds from the confirmed
            // metadata, so what the dialog shows is the
            // server's new state, not the draft; a field
            // the user has edited since seeding keeps
            // their text, and the seed advances to the
            // confirmed values either way.
            if app.panels.channel_info_for == Some(chat_id) {
                if app.panels.channel_edit_name == app.panels.channel_edit_seed_name {
                    app.panels.channel_edit_name = channel.name.clone();
                }
                if app.panels.channel_edit_desc == app.panels.channel_edit_seed_desc {
                    app.panels.channel_edit_desc = channel.description.clone();
                }
                app.panels.channel_edit_seed_name = channel.name.clone();
                app.panels.channel_edit_seed_desc = channel.description.clone();
            }
            if let Some(session) = &mut app.session.live {
                session.channel_meta.insert(channel.jid.clone(), channel);
            }
            app.shell.notice = Some(Notice::info(crate::i18n::t("channels.updated")));
        }
        BackendEvent::ChannelInfoUpdateFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel edit failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelPictureChanged { jid } => {
            // Reconcile through the avatar pipeline, like
            // a group's picture change: never paint the
            // picked bytes as server state.
            app.drop_avatar(&jid);
            app.shell.notice = Some(Notice::info(crate::i18n::t("channels.picture_updated")));
        }
        BackendEvent::ChannelPictureFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel picture failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelOwnershipTransferred { jid, .. } => {
            // This account stays on as an admin; the info
            // refetch confirms the server's view of the
            // new roles.
            if let Some(session) = &mut app.session.live {
                if let Some(meta) = session.channel_meta.get_mut(&jid) {
                    meta.role = backend::LiveChannelRole::Admin;
                }
            }
            app.send_backend(BackendCommand::FetchChannelInfo { jid });
            app.shell.notice = Some(Notice::info(crate::i18n::t("channels.transferred")));
        }
        BackendEvent::ChannelOwnershipTransferFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel transfer failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelAdminDemoted { jid, .. } => {
            app.send_backend(BackendCommand::FetchChannelInfo { jid });
            app.shell.notice = Some(Notice::info(crate::i18n::t("channels.demoted")));
        }
        BackendEvent::ChannelAdminDemoteFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel admin demote failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelFollowerMuteSet { jid, muted } => {
            if let Some(session) = &mut app.session.live {
                if let Some(meta) = session.channel_meta.get_mut(&jid) {
                    meta.follower_muted = muted;
                }
            }
        }
        BackendEvent::ChannelFollowerMuteFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel follower mute failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        other => return Some(other),
    }
    None
}

/// Applies one channel mute answer event. Returns the
/// event back when it belongs to another family.
pub(super) fn try_apply_mute(app: &mut App, event: BackendEvent) -> Option<BackendEvent> {
    match event {
        BackendEvent::ChannelMuteSet { jid, muted } => {
            let chat_id = jid_id(&jid);
            if let Some(session) = &mut app.session.live {
                if let Some(meta) = session.channel_meta.get_mut(&jid) {
                    meta.muted = muted;
                }
            }
            if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.muted = muted;
            }
        }
        BackendEvent::ChannelMuteFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel mute failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        other => return Some(other),
    }
    None
}

/// The channel fixture the follower-sample routing test
/// paints the info dialog from: an owned channel with no
/// invite code and no description.
#[cfg(test)]
pub(crate) fn follower_sample_channel(jid: &str, name: &str) -> backend::LiveChannel {
    backend::LiveChannel {
        jid: jid.to_owned(),
        name: name.to_owned(),
        description: String::new(),
        followers: 42,
        verified: false,
        role: backend::LiveChannelRole::Owner,
        muted: false,
        follower_muted: false,
        invite_code: None,
        created_at: 0,
    }
}
