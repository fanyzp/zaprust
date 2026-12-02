//! Media reupload retries: asking the author's device to
//! re-upload media a download failed on.


use whatsapp_rust::prelude::*;

use crate::{BackendEvent, EventSink};

#[cfg(feature = "calls")]
use super::util::lock_cache;

/// One media-retry recovery for a media fetch or download
/// that already failed: asks the message author's device to
/// re-upload the media (the protocol's media-retry flow),
/// reports the fresh CDN path so the app can persist it with
/// the archived reference, and returns it for the caller's
/// second attempt. `None` when the recovery is unavailable
/// (the message's addressing is unknown this session, or the
/// flow did not answer with a fresh path): the original
/// failure stands either way.
pub(super) async fn media_retry_path(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<String> {
    let mark = lock_cache(targets).0.get(&(chat_jid.to_owned(), message_id.to_owned())).cloned()?;
    let direct_path =
        super::util::request_media_reupload(client, chat_jid, message_id, &mark, &fields.media_key)
            .await?;
    events.emit(BackendEvent::MediaRefreshed {
        chat_jid: chat_jid.to_owned(),
        message_id: message_id.to_owned(),
        direct_path: direct_path.clone(),
    });
    Some(direct_path)
}

/// The in-memory second attempt after [`media_retry_path`].
pub(super) async fn retry_fetch_bytes(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<Vec<u8>> {
    let direct_path =
        media_retry_path(client, events, targets, chat_jid, message_id, fields).await?;
    super::util::fetch_media_by_fields(client, &fields.with_direct_path(direct_path)).await.ok()
}

/// The to-file second attempt after [`media_retry_path`].
#[allow(clippy::too_many_arguments)]
pub(super) async fn retry_download_file(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
    dir: &std::path::Path,
    stem: &str,
    ext: &str,
) -> Option<std::path::PathBuf> {
    let direct_path =
        media_retry_path(client, events, targets, chat_jid, message_id, fields).await?;
    super::util::download_fields_to_file(
        client,
        &fields.with_direct_path(direct_path),
        dir,
        stem,
        ext,
    )
    .await
    .ok()
}
