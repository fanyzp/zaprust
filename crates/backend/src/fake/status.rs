//! Fake status fixtures and command handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;

/// The scripted status feed: one text, one photo and one video
/// post from scripted people, plus one earlier post of the
/// account's own, so the Updates screen's feed, viewer and My
/// Status delete flow are all exercisable in test mode. Media
/// references are `None`, the same convention as the scripted
/// chat media: the demo fetch path serves fixture bytes by
/// message ID, and the waiting fake fails honestly.
#[must_use]
pub fn scripted_statuses() -> Vec<LiveStatus> {
    let base = LiveStatus {
        id: String::new(),
        author_jid: String::new(),
        author_name: None,
        body: String::new(),
        timestamp: 0,
        from_me: false,
        kind: crate::LiveMessageKind::Text,
        background_argb: None,
        reactions: Vec::new(),
        my_reaction: None,
        photo_ref: None,
        photo_thumbnail: None,
        video_ref: None,
        video_thumbnail: None,
        poster_ref: None,
        video_width: None,
        video_height: None,
    };
    vec![
        LiveStatus {
            id: "fake-status-sarah-1".to_owned(),
            author_jid: FAKE_DM_JID.to_owned(),
            author_name: Some("Sarah Miller".to_owned()),
            body: "At the lake house this weekend".to_owned(),
            timestamp: 1_700_000_240,
            background_argb: Some(0xFF7A_4A21),
            ..base.clone()
        },
        LiveStatus {
            id: "fake-status-emma-1".to_owned(),
            author_jid: "10000000007@s.whatsapp.net".to_owned(),
            author_name: Some("Emma Wilson".to_owned()),
            body: "Morning run, done".to_owned(),
            timestamp: 1_700_000_180,
            kind: crate::LiveMessageKind::Media {
                media: crate::MediaKind::Photo,
                caption: "Morning run, done".to_owned(),
                seconds: 0,
                size_bytes: 144_000,
            },
            ..base.clone()
        },
        LiveStatus {
            id: "fake-status-mike-1".to_owned(),
            author_jid: "10000000004@s.whatsapp.net".to_owned(),
            author_name: Some("Mike Johnson".to_owned()),
            body: "Trail cam from yesterday".to_owned(),
            timestamp: 1_700_000_120,
            kind: crate::LiveMessageKind::Media {
                media: crate::MediaKind::Video,
                caption: "Trail cam from yesterday".to_owned(),
                seconds: 12,
                size_bytes: 2_400_000,
            },
            video_thumbnail: Some(fixture_png("fake-status-mike-1")),
            video_width: Some(128),
            video_height: Some(96),
            ..base.clone()
        },
        LiveStatus {
            id: "fake-status-mine-1".to_owned(),
            author_jid: FAKE_OWN_JID.to_owned(),
            body: "Shipping day".to_owned(),
            timestamp: 1_700_000_060,
            from_me: true,
            background_argb: Some(0xFF00_A884),
            ..base
        },
    ]
}

pub(super) fn try_handle_status(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::PostTextStatus { text, recipients, privacy } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!("post_text_status:{text}:{}:{privacy}", recipients.len()),
                );
            }
            // The recorded success is deterministic, but
            // the refusals are the real backend's too: an
            // empty text or an empty audience never posts.
            if ctx.own_business_state.is_some() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else if text.trim().is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That status is empty, nothing was posted.".to_owned(),
                });
            } else if recipients.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if take_failure(&mut ctx.fail_next, "PostTextStatus") {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Posting the status failed: connection lost".to_owned(),
                });
            } else {
                ctx.status_counter += 1;
                let message_id = format!("fake-status-post-{}", ctx.status_counter);
                ctx.events.emit(BackendEvent::StatusPosted {
                    text: text.clone(),
                    message_id: message_id.clone(),
                });
                // The post is delivered back like a real
                // one: the account's own status arrives
                // under the broadcast too.
                ctx.events.emit(BackendEvent::StatusReceived {
                    status: Box::new(LiveStatus {
                        id: message_id,
                        author_jid: FAKE_OWN_JID.to_owned(),
                        author_name: None,
                        body: text,
                        timestamp: 1_700_000_400
                            + i64::try_from(ctx.status_counter).unwrap_or(0),
                        from_me: true,
                        kind: crate::LiveMessageKind::Text,
                        background_argb: Some(0xFF00_A884),
                        reactions: Vec::new(),
                        my_reaction: None,
                        photo_ref: None,
                        photo_thumbnail: None,
                        video_ref: None,
                        video_thumbnail: None,
                        poster_ref: None,
                        video_width: None,
                        video_height: None,
                    }),
                });
            }
        }
        BackendCommand::PostMediaStatus {
            kind,
            data,
            caption,
            thumbnail,
            seconds,
            recipients,
            ..
        } => {
            if let Some(log) = &ctx.command_log {
                log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(
                    format!(
                        "post_media_status:{kind:?}:{}:{}",
                        data.len(),
                        recipients.len()
                    ),
                );
            }
            // The real backend's refusal rules, in its
            // order: empty payload, unpostable kind,
            // empty audience.
            if ctx.own_business_state.is_some() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else if data.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That file is empty, nothing was posted.".to_owned(),
                });
            } else if !matches!(kind, crate::MediaKind::Photo | crate::MediaKind::Video) {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Only a photo or a video can be posted as a status."
                        .to_owned(),
                });
            } else if recipients.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if take_failure(&mut ctx.fail_next, "PostMediaStatus") {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Posting the status failed: connection lost".to_owned(),
                });
            } else {
                ctx.status_counter += 1;
                let status = LiveStatus {
                    id: format!("fake-status-post-{}", ctx.status_counter),
                    author_jid: FAKE_OWN_JID.to_owned(),
                    author_name: None,
                    body: caption.clone(),
                    timestamp: 1_700_000_400 + i64::try_from(ctx.status_counter).unwrap_or(0),
                    from_me: true,
                    kind: crate::LiveMessageKind::Media {
                        media: kind,
                        caption,
                        seconds,
                        size_bytes: data.len() as u64,
                    },
                    background_argb: None,
                    reactions: Vec::new(),
                    my_reaction: None,
                    photo_ref: None,
                    photo_thumbnail: if matches!(kind, crate::MediaKind::Photo)
                        && !thumbnail.is_empty()
                    {
                        Some(thumbnail.clone())
                    } else {
                        None
                    },
                    video_ref: None,
                    video_thumbnail: if matches!(kind, crate::MediaKind::Video)
                        && !thumbnail.is_empty()
                    {
                        Some(thumbnail)
                    } else {
                        None
                    },
                    poster_ref: None,
                    video_width: None,
                    video_height: None,
                };
                ctx.events.emit(BackendEvent::StatusMediaPosted {
                    status: Box::new(status.clone()),
                });
                ctx.events.emit(BackendEvent::StatusReceived { status: Box::new(status) });
            }
        }
        BackendCommand::DeleteStatus { message_id, recipients } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("delete_status:{message_id}:{}", recipients.len()));
            }
            if ctx.own_business_state.is_some() {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "Deleting status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else if recipients.is_empty() {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "There is nobody to send that delete to.".to_owned(),
                });
            } else if take_failure(&mut ctx.fail_next, "DeleteStatus") {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "Deleting the status failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::StatusDeleted { message_id: message_id.clone() });
                // The revoke is delivered back like a
                // real one: a protocol revoke addressed
                // to the broadcast.
                ctx.events.emit(BackendEvent::MessageRevoked {
                    chat_jid: "status@broadcast".to_owned(),
                    message_id,
                });
            }
        }
        BackendCommand::SetStatusMute { author_jid, muted } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("status_mute:{author_jid}:{muted}"));
            }
        }
        BackendCommand::SetStatusPrivacy { mode, jids } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("status_privacy:{mode}:{}", jids.len()));
            }
            // The fake carries the audience in the same
            // map keys the real backend's merged
            // PrivacyState uses, so the app's adoption
            // path is exercised identically.
            ctx.privacy_state.insert("statusprivacy".to_owned(), mode);
            ctx.privacy_state.insert("statusprivacy_list".to_owned(), jids.join(","));
            ctx.events.emit(BackendEvent::PrivacyState(ctx.privacy_state.clone()));
        }
        BackendCommand::FetchStatusPrivacy => {
            ctx.events.emit(BackendEvent::PrivacyState(ctx.privacy_state.clone()));
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
