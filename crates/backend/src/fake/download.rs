//! Fake DownloadMedia handling: the demo download.

use super::*;

/// The fake's answer to a DownloadMedia command, split
/// out of the message handler: in the demo script the
/// fixture bytes for the message's kind are written under
/// the downloads folder with the shared stem rule and
/// answered with MediaSaved, exactly as the real backend
/// answers; a view-once message refuses, an unknown
/// message and a non-demo run answer with the typed
/// failure, and every failure names its message.
pub(super) fn handle_download(ctx: &FakeCtx<'_>, chat_jid: String, message_id: String) {
    if !ctx.demo_script {
        ctx.events.emit(BackendEvent::MediaDownloadFailed {
            chat_jid,
            message_id,
            message: "That file is not available in the demo.".to_owned(),
        });
    } else {
        // The demo download: the fixture
        // bytes for the message's kind, written
        // under the downloads folder with the
        // shared stem rule, answered with
        // MediaSaved exactly as the real backend
        // answers. A view-once message refuses,
        // as the real one does; an unknown
        // message keeps the honest demo error.
        let scripted = ctx
            .message_state
            .get(&(chat_jid.clone(), message_id.clone()))
            .map(|m| (m.kind.clone(), m.view_once))
            .or_else(|| {
                scripted_statuses()
                    .into_iter()
                    .find(|s| s.id == message_id)
                    .map(|s| (s.kind, false))
            });
        match scripted {
            Some((_, true)) => {
                ctx.events.emit(BackendEvent::MediaDownloadFailed {
                    chat_jid,
                    message_id,
                    message: "View-once media cannot be saved.".to_owned(),
                });
            }
            Some((kind, false)) => {
                let (bytes, ext) = match kind {
                    crate::LiveMessageKind::Media { media: crate::MediaKind::Video, .. } => {
                        (FIXTURE_MP4.to_vec(), "mp4")
                    }
                    crate::LiveMessageKind::Media {
                        media: crate::MediaKind::Voice | crate::MediaKind::Audio,
                        ..
                    } => (FIXTURE_VOICE_OPUS.to_vec(), "opus"),
                    _ => (fixture_png(&message_id), "png"),
                };
                let dir = ctx.config.data_dir.join("downloads");
                let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                let path = dir.join(format!("{stem}.{ext}"));
                let saved =
                    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &bytes));
                match saved {
                    Ok(()) => ctx.events.emit(BackendEvent::MediaSaved {
                        chat_jid,
                        message_id,
                        path: path.to_string_lossy().into_owned(),
                    }),
                    Err(_) => ctx.events.emit(BackendEvent::MediaDownloadFailed {
                        chat_jid,
                        message_id,
                        message: "Saving that file failed.".to_owned(),
                    }),
                }
            }
            None => {
                ctx.events.emit(BackendEvent::MediaDownloadFailed {
                    chat_jid,
                    message_id,
                    message: "That file is not available in the demo.".to_owned(),
                });
            }
        }
    }
}
