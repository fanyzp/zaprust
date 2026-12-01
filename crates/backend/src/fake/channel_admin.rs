//! The fake backend's channel admin and metadata operations
//! (edit info, set/remove picture, transfer ownership, demote
//! an admin, follower-activity mute), split out of fake.rs's
//! command loop. The loop consults these handlers before its
//! match; a handler answers true when the command was one of
//! the channel admin kinds, having applied exactly the state
//! changes and events the inline arms used to.

use crate::{BackendCommand, BackendEvent, EventSink, LiveChannel};

pub(super) fn handle_channel_admin_command(
    cmd: &BackendCommand,
    channel_state: &mut [LiveChannel],
    events: &EventSink,
    take_failure: &mut impl FnMut(&'static str) -> bool,
) -> bool {
    match cmd {
        BackendCommand::UpdateChannelInfo { jid, name, description } => {
            if take_failure("UpdateChannelInfo") {
                events.emit(BackendEvent::ChannelInfoUpdateFailed {
                    jid: jid.clone(),
                    message: "Editing the channel failed: connection lost".to_owned(),
                });
            } else if let Some(channel) =
                channel_state.iter_mut().find(|c| c.jid == *jid && c.role.can_post())
            {
                if let Some(name) = name {
                    channel.name = name.clone();
                }
                if let Some(description) = description {
                    channel.description = description.clone();
                }
                let updated = channel.clone();
                events.emit(BackendEvent::ChannelInfoUpdated { channel: updated });
            } else {
                events.emit(BackendEvent::ChannelInfoUpdateFailed {
                    jid: jid.clone(),
                    message: "Only admins can edit that channel.".to_owned(),
                });
            }
        }
        BackendCommand::SetChannelPicture { jid, image } => {
            if take_failure("SetChannelPicture") {
                events.emit(BackendEvent::ChannelPictureFailed {
                    jid: jid.clone(),
                    message: "Changing the channel picture failed: connection lost".to_owned(),
                });
            } else if image.as_ref().is_some_and(|bytes| bytes.is_empty()) {
                events.emit(BackendEvent::ChannelPictureFailed {
                    jid: jid.clone(),
                    message: "That picture file is empty.".to_owned(),
                });
            } else if channel_state.iter().any(|c| c.jid == *jid && c.role.can_post()) {
                events.emit(BackendEvent::ChannelPictureChanged { jid: jid.clone() });
            } else {
                events.emit(BackendEvent::ChannelPictureFailed {
                    jid: jid.clone(),
                    message: "Only admins can change that channel's picture.".to_owned(),
                });
            }
        }
        BackendCommand::TransferChannelOwnership { jid, user_jid } => {
            if take_failure("TransferChannelOwnership") {
                events.emit(BackendEvent::ChannelOwnershipTransferFailed {
                    jid: jid.clone(),
                    message: "Transferring the channel failed: connection lost".to_owned(),
                });
            } else if let Some(channel) = channel_state
                .iter_mut()
                .find(|c| c.jid == *jid && c.role == crate::LiveChannelRole::Owner)
            {
                // The previous owner stays on as an admin.
                channel.role = crate::LiveChannelRole::Admin;
                events.emit(BackendEvent::ChannelOwnershipTransferred {
                    jid: jid.clone(),
                    user_jid: user_jid.clone(),
                });
            } else {
                events.emit(BackendEvent::ChannelOwnershipTransferFailed {
                    jid: jid.clone(),
                    message: "Only the owner can transfer that channel.".to_owned(),
                });
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn handle_channel_admin_command_rest(
    cmd: &BackendCommand,
    channel_state: &mut [LiveChannel],
    events: &EventSink,
    take_failure: &mut impl FnMut(&'static str) -> bool,
) -> bool {
    match cmd {
        BackendCommand::DemoteChannelAdmin { jid, user_jid } => {
            if take_failure("DemoteChannelAdmin") {
                events.emit(BackendEvent::ChannelAdminDemoteFailed {
                    jid: jid.clone(),
                    message: "Demoting the admin failed: connection lost".to_owned(),
                });
            } else if channel_state
                .iter()
                .any(|c| c.jid == *jid && c.role == crate::LiveChannelRole::Owner)
            {
                events.emit(BackendEvent::ChannelAdminDemoted {
                    jid: jid.clone(),
                    user_jid: user_jid.clone(),
                });
            } else {
                events.emit(BackendEvent::ChannelAdminDemoteFailed {
                    jid: jid.clone(),
                    message: "Only the owner can demote that channel's admins.".to_owned(),
                });
            }
        }
        BackendCommand::SetChannelFollowerMuted { jid, muted } => {
            if take_failure("SetChannelFollowerMuted") {
                events.emit(BackendEvent::ChannelFollowerMuteFailed {
                    jid: jid.clone(),
                    message: "Changing the mute setting failed: connection lost".to_owned(),
                });
            } else if let Some(channel) =
                channel_state.iter_mut().find(|c| c.jid == *jid && c.role.can_post())
            {
                channel.follower_muted = *muted;
                events
                    .emit(BackendEvent::ChannelFollowerMuteSet { jid: jid.clone(), muted: *muted });
            } else {
                events.emit(BackendEvent::ChannelFollowerMuteFailed {
                    jid: jid.clone(),
                    message: "Only admins have follower notifications to mute.".to_owned(),
                });
            }
        }
        _ => return false,
    }
    true
}

/// Answers one channel admin command: true when the command
/// was one of the five kinds (see the two handlers above).
pub(super) fn handle_channel_admin_commands(
    cmd: &BackendCommand,
    channel_state: &mut [LiveChannel],
    events: &EventSink,
    take_failure: &mut impl FnMut(&'static str) -> bool,
) -> bool {
    handle_channel_admin_command(cmd, channel_state, events, take_failure)
        || handle_channel_admin_command_rest(cmd, channel_state, events, take_failure)
}
