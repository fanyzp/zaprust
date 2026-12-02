//! Command dispatch: media fetches.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::store::{SqliteDatabase, SqliteDatabaseConfig};
use whatsapp_rust::wacore::types::events::Event;

use crate::{
    BackendCommand, BackendConfig, BackendEvent, ChatAction, EventSink, LiveChat, LiveChatKind,
    ParticipantOp,
};

#[cfg(feature = "calls")]
use super::super::calls::{
    accept_incoming_call, create_call_link, handle_call_event, join_call_link, offer_call_id,
    preview_call_link, reject_incoming_call, set_call_video, start_group_call, start_outgoing_call,
    CallActive, CallIncoming, CallJoining,
};
use super::super::send::{
    delete_status, outgoing_contact_message, outgoing_location_message, outgoing_text_message,
    post_media_status, post_text_status, send_media, send_with_id, spawn_cache_warm,
    stamp_ephemeral, warm_chat_cache, with_link_preview, OutgoingMedia,
};
use super::super::translate::{
    event_creation_upsert, forward_upsert, participant_name, poll_creation_upsert, privacy_map,
    translate_event, translate_message, translate_special, translate_status,
};
use super::super::util::{
    abort_latest, app_state_error_words, build_message_target, cap_event_secrets, cap_poll_secrets,
    download_proto, error_words, event_response_payload, fetch_photo_by_ref, fetch_photo_bytes,
    fetch_video_file_by_ref, fetch_video_to_file, fetch_voice_by_ref, fetch_voice_bytes,
    lock_cache, parse_address, poll_vote_payload, proto_is_view_once, received_event_secret,
    received_poll_secret, selected_indices, send_failure, spawn_latest, unix_now, EventSecrets,
    LatestTask, PollSecrets, ProtoCache,
};
use super::{
    SessionCtx, HISTORY_FETCH_TIMEOUT, HISTORY_PAGE_SIZE, SEND_MEDIA_TIMEOUT,
    VIEW_ONCE_UNAVAILABLE,
};
use super::super::reupload::{media_retry_path, retry_download_file, retry_fetch_bytes};

pub(super) async fn try_handle_media(ctx: &mut super::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::DownloadMedia { chat_jid, message_id, document_ref } => {
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            // View-once content is never downloaded on
            // a linked device (see
            // VIEW_ONCE_UNAVAILABLE): the app refuses
            // the gesture already, and the backend
            // refuses as well so no caller can save
            // media the sender sealed.
            let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
            if sealed {
                ctx.events.emit(BackendEvent::Error {
                    message: "View-once media cannot be downloaded.".to_owned(),
                });
            }
            // A document received before this session is
            // no longer in the protocol cache; its
            // archived reference still downloads it, the
            // same fallback the display fetches use.
            let handled_by_ref = !sealed && proto.is_none() && document_ref.is_some();
            if !sealed && proto.is_none() {
                if let Some(reference) = document_ref {
                    let client = ctx.client.clone();
                    let events = ctx.events.clone();
                    let targets = ctx.retry_targets.clone();
                    let dir = ctx.config.data_dir.join("downloads");
                    let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                    let chat_jid = chat_jid.clone();
                    let message_id = message_id.clone();
                    tokio::spawn(async move {
                        let saved = super::super::util::download_document_by_ref(
                            &ctx.client, &reference, &dir, &stem,
                        )
                        .await;
                        let saved = match saved {
                            Ok(path) => Ok(path),
                            Err(message) => {
                                let fields = super::super::util::document_fields(&reference);
                                retry_download_file(
                                    &ctx.client,
                                    &ctx.events,
                                    &targets,
                                    &chat_jid,
                                    &message_id,
                                    &fields,
                                    &dir,
                                    &stem,
                                    "bin",
                                )
                                .await
                                .ok_or(message)
                            }
                        };
                        match saved {
                            Ok(path) => ctx.events.emit(BackendEvent::MediaSaved {
                                chat_jid,
                                message_id,
                                path: path.to_string_lossy().into_owned(),
                            }),
                            Err(e) => {
                                ctx.events.emit(BackendEvent::Error { message: e });
                            }
                        }
                    });
                }
            }
            if !sealed && !handled_by_ref {
                match proto {
                    Some(proto) => {
                        // The download runs as its own task: a
                        // transfer takes as long as the network
                        // takes, and the dispatch loop (Shutdown
                        // included) must not wait behind it. The
                        // outcome arrives as the same MediaSaved
                        // / Error events as before.
                        let client = ctx.client.clone();
                        let events = ctx.events.clone();
                        let targets = ctx.retry_targets.clone();
                        let dir = ctx.config.data_dir.join("downloads");
                        // The stem is the naming contract the
                        // app's deletion paths match downloads
                        // by (see `downloaded_media_stem`).
                        let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                        tokio::spawn(async move {
                            let saved = download_proto(&ctx.client, &proto, &dir, &stem).await;
                            // One media-retry recovery on
                            // failure, same as the display
                            // fetches: an expired CDN object
                            // is re-uploaded by the author's
                            // device and saved under the same
                            // file name.
                            let saved = match saved {
                                Ok(path) => Ok(path),
                                Err(message) => {
                                    let fields = super::super::util::media_fields_of(&proto);
                                    match fields {
                                        Some(fields) => {
                                            let ext = match fields.media_type {
                                                whatsapp_rust::download::MediaType::Image => {
                                                    "jpg"
                                                }
                                                whatsapp_rust::download::MediaType::Video => {
                                                    "mp4"
                                                }
                                                whatsapp_rust::download::MediaType::Audio => {
                                                    "ogg"
                                                }
                                                whatsapp_rust::download::MediaType::Sticker => {
                                                    "webp"
                                                }
                                                _ => "bin",
                                            };
                                            retry_download_file(
                                                &ctx.client,
                                                &ctx.events,
                                                &targets,
                                                &chat_jid,
                                                &message_id,
                                                &fields,
                                                &dir,
                                                &stem,
                                                ext,
                                            )
                                            .await
                                            .ok_or(message)
                                        }
                                        None => Err(message),
                                    }
                                }
                            };
                            match saved {
                                Ok(path) => ctx.events.emit(BackendEvent::MediaSaved {
                                    chat_jid,
                                    message_id,
                                    path: path.to_string_lossy().into_owned(),
                                }),
                                Err(e) => {
                                    ctx.events.emit(BackendEvent::Error { message: e });
                                }
                            }
                        });
                    }
                    None => ctx.events.emit(BackendEvent::Error {
                        message: "That media is not available: it was received \
                                      before this session and has no stored \
                                      download reference."
                            .to_owned(),
                    }),
                }
            }
        }
        BackendCommand::FetchPhoto { chat_jid, message_id, photo_ref } => {
            // Display fetch, in memory only (see the
            // command's docs). Resolution order: the
            // session's protocol payload first (it is the
            // message as received, wrappers and all), then
            // the archived reference the caller archived
            // with the message. Like the download, the
            // transfer runs as its own task so the dispatch
            // loop never waits behind the network.
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            let targets = ctx.retry_targets.clone();
            tokio::spawn(async move {
                // View-once content is never served on a
                // linked device (see
                // VIEW_ONCE_UNAVAILABLE): the refusal
                // replaces the fetch and its media-retry
                // recovery alike, because the retry would
                // re-request the sealed bytes from the
                // author's device.
                let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                let fetched = if sealed {
                    Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                } else {
                    let fetched = match (&proto, &photo_ref) {
                        (Some(proto), _) => fetch_photo_bytes(&ctx.client, proto).await,
                        (None, Some(reference)) => {
                            fetch_photo_by_ref(&ctx.client, reference).await
                        }
                        (None, None) => {
                            Err("That photo is not available: it was received \
                                             before this session and has no stored \
                                             download reference."
                                .to_owned())
                        }
                    };
                    // A failed download gets one media-retry
                    // recovery: WhatsApp media objects expire
                    // from the CDN, history photos above all,
                    // and the author's device can re-upload.
                    match fetched {
                        Ok(bytes) => Ok(bytes),
                        Err(message) => {
                            let fields = proto
                                .as_ref()
                                .and_then(|p| super::super::util::media_fields_of(p))
                                .or_else(|| {
                                    photo_ref.as_ref().map(super::super::util::photo_fields)
                                });
                            match fields {
                                Some(fields) => retry_fetch_bytes(
                                    &ctx.client,
                                    &ctx.events,
                                    &targets,
                                    &chat_jid,
                                    &message_id,
                                    &fields,
                                )
                                .await
                                .ok_or(message),
                                None => Err(message),
                            }
                        }
                    }
                };
                match fetched {
                    Ok(bytes) => ctx.events.emit(BackendEvent::PhotoBytes {
                        chat_jid,
                        message_id,
                        bytes,
                    }),
                    Err(message) => ctx.events.emit(BackendEvent::PhotoFetchFailed {
                        chat_jid,
                        message_id,
                        message,
                    }),
                }
            });
        }
        BackendCommand::FetchVoice { chat_jid, message_id, voice_ref } => {
            // Playback fetch, in memory only (see the
            // command's docs). Resolution order mirrors
            // FetchPhoto: the session's protocol payload
            // first, then the archived reference. The
            // transfer runs as its own task so the dispatch
            // loop never waits behind the network.
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            let targets = ctx.retry_targets.clone();
            tokio::spawn(async move {
                // View-once content is never served on a
                // linked device (see
                // VIEW_ONCE_UNAVAILABLE): the refusal
                // replaces the fetch and its media-retry
                // recovery alike.
                let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                let fetched = if sealed {
                    Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                } else {
                    let fetched = match (&proto, &voice_ref) {
                        (Some(proto), _) => fetch_voice_bytes(&ctx.client, proto).await,
                        (None, Some(reference)) => {
                            fetch_voice_by_ref(&ctx.client, reference).await
                        }
                        (None, None) => {
                            Err("That voice note is not available: it was received \
                                             before this session and has no stored \
                                             download reference."
                                .to_owned())
                        }
                    };
                    // One media-retry recovery on failure,
                    // same as FetchPhoto.
                    match fetched {
                        Ok(bytes) => Ok(bytes),
                        Err(message) => {
                            let fields = proto
                                .as_ref()
                                .and_then(|p| super::super::util::media_fields_of(p))
                                .or_else(|| {
                                    voice_ref.as_ref().map(super::super::util::voice_fields)
                                });
                            match fields {
                                Some(fields) => retry_fetch_bytes(
                                    &ctx.client,
                                    &ctx.events,
                                    &targets,
                                    &chat_jid,
                                    &message_id,
                                    &fields,
                                )
                                .await
                                .ok_or(message),
                                None => Err(message),
                            }
                        }
                    }
                };
                match fetched {
                    Ok(bytes) => ctx.events.emit(BackendEvent::VoiceBytes {
                        chat_jid,
                        message_id,
                        bytes,
                    }),
                    Err(message) => ctx.events.emit(BackendEvent::VoiceFetchFailed {
                        chat_jid,
                        message_id,
                        message,
                    }),
                }
            });
        }
        BackendCommand::FetchVideo { chat_jid, message_id, video_ref, view_once } => {
            // Playback fetch (see the command's docs).
            // Resolution order mirrors FetchPhoto: the
            // session's protocol payload first, then the
            // archived reference, streaming into the video
            // cache folder. The transfer runs as its own
            // task so the dispatch loop never waits behind
            // the network. View-once videos are refused
            // before any of that: whether the caller
            // states the flag or the cached payload
            // carries it, no byte of view-once content
            // moves on a linked device, in memory or into
            // the cache folder alike (see
            // VIEW_ONCE_UNAVAILABLE).
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            let sealed = view_once || proto.as_ref().is_some_and(|p| proto_is_view_once(p));
            if sealed {
                ctx.events.emit(BackendEvent::VideoFetchFailed {
                    chat_jid,
                    message_id,
                    message: VIEW_ONCE_UNAVAILABLE.to_owned(),
                });
            } else {
                let client = ctx.client.clone();
                let events = ctx.events.clone();
                let targets = ctx.retry_targets.clone();
                let dir = ctx.config.data_dir.join("video-cache");
                // The stem follows the same naming contract
                // as media downloads (see FetchPhoto's sibling
                // DownloadMedia arm), so the app's bookkeeping
                // can name the cached file without a second
                // scheme.
                let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                tokio::spawn(async move {
                    let fetched = match (&proto, &video_ref) {
                        (Some(proto), _) => {
                            fetch_video_to_file(&ctx.client, proto, &dir, &stem).await
                        }
                        (None, Some(reference)) => {
                            fetch_video_file_by_ref(&ctx.client, reference, &dir, &stem).await
                        }
                        (None, None) => {
                            Err("That video is not available: it was received \
                                             before this session and has no stored \
                                             download reference."
                                .to_owned())
                        }
                    };
                    // One media-retry recovery on failure,
                    // same as FetchPhoto, streaming into
                    // the same cache file name.
                    let fetched = match fetched {
                        Ok(path) => Ok(path),
                        Err(message) => {
                            let fields = proto
                                .as_ref()
                                .and_then(|p| super::super::util::media_fields_of(p))
                                .or_else(|| {
                                    video_ref.as_ref().map(super::super::util::video_fields)
                                });
                            match fields {
                                Some(fields) => retry_download_file(
                                    &ctx.client,
                                    &ctx.events,
                                    &targets,
                                    &chat_jid,
                                    &message_id,
                                    &fields,
                                    &dir,
                                    &stem,
                                    "mp4",
                                )
                                .await
                                .ok_or(message),
                                None => Err(message),
                            }
                        }
                    };
                    match fetched {
                        Ok(path) => {
                            // The cache is a bounded
                            // working set: landing a new
                            // video evicts the oldest
                            // ones past the cap.
                            crate::evict_video_cache(
                                &dir,
                                crate::VIDEO_CACHE_CAP_BYTES,
                                &path,
                            );
                            ctx.events.emit(BackendEvent::VideoReady {
                                chat_jid,
                                message_id,
                                path: path.to_string_lossy().into_owned(),
                            });
                        }
                        Err(message) => ctx.events.emit(BackendEvent::VideoFetchFailed {
                            chat_jid,
                            message_id,
                            message,
                        }),
                    }
                });
            }
        }
        BackendCommand::FetchVideoPoster { chat_jid, message_id, poster_ref } => {
            // Display fetch, in memory only, mirroring
            // FetchPhoto: the session's protocol payload
            // first, then the archived reference. Unlike
            // the media fetches there is no media-retry
            // recovery: the re-upload flow is addressed
            // by the message's own media key and answers
            // for the media object, and the poster is a
            // separate object whose digest pair would
            // reject the video's bytes anyway, so a retry
            // could only spend a request to stand still.
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let fetched = match (&proto, &poster_ref) {
                    // A view-once video's poster is a
                    // frame of the sealed content: never
                    // served on a linked device (see
                    // VIEW_ONCE_UNAVAILABLE).
                    _ if proto.as_ref().is_some_and(|p| proto_is_view_once(p)) => {
                        Err(VIEW_ONCE_UNAVAILABLE.to_owned())
                    }
                    (Some(proto), _) => {
                        super::super::util::fetch_poster_bytes(&ctx.client, proto).await
                    }
                    (None, Some(reference)) => {
                        super::super::util::fetch_poster_by_ref(&ctx.client, reference).await
                    }
                    (None, None) => Err("That video's poster is not available: it was \
                                         received before this session and has no stored \
                                         poster reference."
                        .to_owned()),
                };
                match fetched {
                    Ok(bytes) => ctx.events.emit(BackendEvent::VideoPosterBytes {
                        chat_jid,
                        message_id,
                        bytes,
                    }),
                    Err(message) => ctx.events.emit(BackendEvent::VideoPosterFetchFailed {
                        chat_jid,
                        message_id,
                        message,
                    }),
                }
            });
        }
        BackendCommand::FetchSticker { chat_jid, message_id, sticker_ref } => {
            // Display fetch, in memory only, mirroring
            // FetchPhoto: the session's protocol payload
            // first, then the archived reference, with
            // one media-retry recovery on failure.
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            let targets = ctx.retry_targets.clone();
            tokio::spawn(async move {
                // A view-once sticker's bytes are sealed
                // content: never served on a linked
                // device, and the media-retry recovery
                // below must not re-request them either
                // (see VIEW_ONCE_UNAVAILABLE).
                let sealed = proto.as_ref().is_some_and(|p| proto_is_view_once(p));
                let fetched = match (&proto, &sticker_ref) {
                    _ if sealed => Err(String::new()),
                    (Some(proto), _) => {
                        super::super::util::fetch_sticker_bytes(&ctx.client, proto).await
                    }
                    (None, Some(reference)) => {
                        super::super::util::fetch_sticker_by_ref(&ctx.client, reference).await
                    }
                    (None, None) => Err("That sticker is not available: it was received \
                                         before this session and has no stored \
                                         download reference."
                        .to_owned()),
                };
                let fetched = match fetched {
                    Ok(bytes) => Ok(bytes),
                    Err(message) if sealed => Err(message),
                    Err(message) => {
                        let fields = proto
                            .as_ref()
                            .and_then(|p| super::super::util::media_fields_of(p))
                            .or_else(|| {
                                sticker_ref.as_ref().map(super::super::util::sticker_fields)
                            });
                        match fields {
                            Some(fields) => retry_fetch_bytes(
                                &ctx.client,
                                &ctx.events,
                                &targets,
                                &chat_jid,
                                &message_id,
                                &fields,
                            )
                            .await
                            .ok_or(message),
                            None => Err(message),
                        }
                    }
                };
                match fetched {
                    Ok(bytes) => ctx.events.emit(BackendEvent::StickerBytes {
                        chat_jid,
                        message_id,
                        bytes,
                    }),
                    Err(_) => ctx.events
                        .emit(BackendEvent::StickerFetchFailed { chat_jid, message_id }),
                }
            });
        }
        BackendCommand::FetchStickerByRef { filehash, sticker_ref } => {
            // By-reference display fetch for the
            // picker's synced stickers: the archived
            // reference is the complete download
            // material, so the fetch is the plain CDN
            // download. The media-retry recovery does
            // not apply here: it re-requests an upload
            // for a message, and this command names no
            // message.
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                match super::super::util::fetch_sticker_by_ref(&ctx.client, &sticker_ref).await {
                    Ok(bytes) => {
                        ctx.events.emit(BackendEvent::StickerRefBytes { filehash, bytes });
                    }
                    Err(_) => {
                        ctx.events.emit(BackendEvent::StickerRefFetchFailed { filehash });
                    }
                }
            });
        }
        BackendCommand::FetchAvatar { jid, community } => {
            // Profile picture lookup (see the command's
            // docs). Runs as its own task: the lookup and
            // the CDN download take network time, and the
            // dispatch loop must not wait behind them.
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                use super::super::profile::AvatarOutcome;
                match super::super::profile::fetch_avatar(&ctx.client, &jid, community).await {
                    AvatarOutcome::Bytes { picture_id, bytes } => {
                        ctx.events.emit(BackendEvent::AvatarBytes { jid, picture_id, bytes });
                    }
                    AvatarOutcome::Missing => {
                        ctx.events.emit(BackendEvent::AvatarMissing { jid });
                    }
                    AvatarOutcome::Unavailable => {
                        ctx.events.emit(BackendEvent::AvatarUnavailable { jid });
                    }
                }
            });
        }
        _ => return Err(cmd),
    }
    Ok(())
}
