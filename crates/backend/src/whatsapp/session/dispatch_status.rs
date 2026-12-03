//! Command dispatch: status posting.

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent};

use super::super::send::{delete_status, post_media_status, post_text_status};
use super::super::status_privacy::status_privacy_setting;
use super::super::util::{error_words, unix_now};

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_status(
    ctx: &mut super::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::PostTextStatus { text, recipients, privacy } => {
            // A status post is a sender-key fan-out to
            // its audience, so the command carries the
            // audience JIDs. Unusable entries are dropped;
            // an empty text, or a post with nobody left
            // to receive it, is refused honestly instead
            // of being sent to nobody.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if text.trim().is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That status is empty, nothing was posted.".to_owned(),
                });
            } else if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                match post_text_status(
                    &ctx.client,
                    &text,
                    &audience,
                    status_privacy_setting(&privacy),
                )
                .await
                {
                    Ok(sent) => ctx.events.emit(BackendEvent::StatusPosted {
                        text,
                        message_id: sent.message_id.to_string(),
                    }),
                    Err(e) => ctx.events.emit(BackendEvent::StatusPostFailed {
                        message: format!("Posting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::PostMediaStatus {
            kind,
            data,
            mime: _,
            caption,
            thumbnail,
            seconds,
            recipients,
            privacy,
        } => {
            // The same refusal rules as a text post, plus
            // the payload itself: an empty payload, a kind
            // that cannot be a status, or nobody left to
            // receive it is refused before any upload.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if data.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "That file is empty, nothing was posted.".to_owned(),
                });
            } else if !matches!(kind, crate::MediaKind::Photo | crate::MediaKind::Video) {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Only a photo or a video can be posted as a status.".to_owned(),
                });
            } else if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "There is nobody to post that status to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusPostFailed {
                    message: "Adding status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                let data_len = data.len() as u64;
                match post_media_status_with_deadline(
                    &ctx.client,
                    kind,
                    data,
                    &caption,
                    thumbnail,
                    seconds,
                    &audience,
                    status_privacy_setting(&privacy),
                )
                .await
                {
                    Ok(sent) => {
                        // The adopted post is the
                        // LiveStatus the app files under
                        // My Status: media references are
                        // none (the bytes are the ones
                        // just uploaded; the app keeps
                        // them for the session view).
                        let status = crate::LiveStatus {
                            id: sent.message_id.to_string(),
                            author_jid: ctx.client.pn().map(|j| j.to_string()).unwrap_or_default(),
                            author_name: None,
                            body: caption.clone(),
                            timestamp: unix_now(),
                            from_me: true,
                            kind: crate::LiveMessageKind::Media {
                                media: kind,
                                caption,
                                seconds,
                                size_bytes: data_len,
                            },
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
                        ctx.events
                            .emit(BackendEvent::StatusMediaPosted { status: Box::new(status) });
                    }
                    Err(e) => ctx.events.emit(BackendEvent::StatusPostFailed {
                        message: format!("Posting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::DeleteStatus { message_id, recipients } => {
            // The revoke fans out to the post's audience;
            // with nobody to receive it there is nothing
            // to revoke to, so it is refused honestly.
            let audience: Vec<Jid> =
                recipients.iter().filter_map(|r| r.parse::<Jid>().ok()).collect();
            if audience.is_empty() {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "There is nobody to send that delete to.".to_owned(),
                });
            } else if super::super::business::own_account_is_business(&ctx.client).await {
                ctx.events.emit(BackendEvent::StatusDeleteFailed {
                    message_id,
                    message: "Deleting status is not supported on linked devices for a WhatsApp Business account."
                        .to_owned(),
                });
            } else {
                match delete_status(&ctx.client, &message_id, &audience).await {
                    Ok(_) => ctx.events.emit(BackendEvent::StatusDeleted { message_id }),
                    Err(e) => ctx.events.emit(BackendEvent::StatusDeleteFailed {
                        message_id,
                        message: format!("Deleting the status failed: {e}"),
                    }),
                }
            }
        }
        BackendCommand::SetStatusMute { author_jid, muted } => {
            match author_jid.parse::<Jid>() {
                Ok(jid) => {
                    // The library's app-state action is
                    // the account-level record: it syncs
                    // the mute to the user's other devices.
                    if let Err(e) =
                        ctx.client.chat_actions().set_user_status_mute(&jid, muted).await
                    {
                        ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Changing the status mute failed: {}",
                                error_words(&e)
                            ),
                        });
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

/// Posts one media status under the send path's media
/// deadline: the upload runs inline in the serial command
/// loop, and its HTTP layer bounds only the connect, not
/// the transfer, so without a deadline a stalled upload
/// would block every later command. The outcome is flattened
/// to the posted receipt or a message, the two shapes the
/// caller's arms already speak.
#[allow(clippy::too_many_arguments)]
async fn post_media_status_with_deadline(
    client: &whatsapp_rust::Client,
    kind: crate::MediaKind,
    data: Vec<u8>,
    caption: &str,
    thumbnail: Vec<u8>,
    seconds: u32,
    audience: &[Jid],
    privacy: whatsapp_rust::StatusPrivacySetting,
) -> Result<SendResult, String> {
    match tokio::time::timeout(
        super::SEND_MEDIA_TIMEOUT,
        post_media_status(client, kind, data, caption, thumbnail, seconds, audience, privacy),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err("the upload did not finish in time".to_owned()),
    }
}
