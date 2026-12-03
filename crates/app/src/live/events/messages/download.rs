//! The MediaDownloadFailed settle: what a failed media
//! download ends, and the one ZIP settle it may perform.

use crate::live::{human_error, message_id, ZipKind};
use crate::state::{App, Notice};

/// A media download failed, naming its message: the
/// download's chip stops spinning, and a ZIP export
/// waiting on exactly this document settles from this
/// event alone (the settle itself checks the gather is
/// waiting on this id), the manifest carrying the
/// reason. Any other download failure is the user's own
/// download and surfaces as the error notice. Backend
/// error text can embed server-supplied strings, so it
/// passes through the display scrubber first, the same
/// treatment the generic error arm gives its text.
pub(super) fn apply_failed(app: &mut App, chat_jid: &str, pid: &str, message: String) {
    let mid = message_id(chat_jid, pid);
    app.media.downloads.remove(&mid);
    let message = core::crash::scrub_for_display(&message);
    let claimed = app.session.zip_gather.as_ref().is_some_and(|g| {
        g.waiting == Some(mid)
            && g.items.iter().any(|i| i.msg_id == mid && i.kind == ZipKind::Document)
    });
    if claimed {
        app.zip_collect_missing(mid, Some(ZipKind::Document), message);
    } else {
        tracing::warn!("media download failed: {message}");
        app.shell.notice = Some(Notice::error(human_error(&message)));
    }
}
