//! Landing handlers for fetched media files: what happens
//! when a download or a video fetch delivers its file, and
//! the deletion guard both landings share.

use crate::live::{jid_id, ZipKind};
use crate::state::{App, Notice};

/// Whether a chat still exists anywhere the app keeps one:
/// the roster, the detached conversation slot, or the live
/// session's per-chat maps.
fn chat_still_exists(app: &App, chat_id: u64) -> bool {
    app.chatlist.chats.iter().any(|c| c.id == chat_id)
        || app.conversation.detached_chat.as_ref().is_some_and(|c| c.id == chat_id)
        || app
            .session
            .live
            .as_ref()
            .is_some_and(|s| s.jids.contains_key(&chat_id) || s.messages.contains_key(&chat_id))
}

/// Re-runs the deletion's per-message file removal when a
/// fetch lands for a chat that no longer exists, and
/// reports whether it did. A video fetch or a media
/// download is a detached task the chat deletion could not
/// stop: the deletion swept the downloads folder and the
/// video cache once, and a fetch landing afterwards would
/// recreate the deleted chat's plaintext there until size
/// eviction happened to reach it. The landing handlers call
/// this first; a true answer means nothing else settles for
/// the event (no Saved notice, no export item, no playable
/// file).
pub(super) fn sweep_if_chat_deleted(app: &App, chat_jid: &str, message_id: &str) -> bool {
    if chat_still_exists(app, jid_id(chat_jid)) {
        return false;
    }
    backend::remove_download_for_message(&backend::data_dir(), chat_jid, message_id);
    true
}

/// Settles a landed download for a chat that still exists:
/// a ZIP export gathering this document settles its item
/// with the saved file; its notice is the export's own,
/// not a per-file Saved line.
pub(super) fn settle_media_saved(app: &mut App, mid: u64, path: String) {
    let for_export = app.session.zip_gather.as_ref().is_some_and(|g| g.waiting == Some(mid));
    if for_export {
        app.zip_collect_file(mid, ZipKind::Document, std::path::PathBuf::from(&path));
    } else {
        app.shell.notice = Some(Notice::info(format!("Saved to {path}")));
    }
}

/// Settles a landed video for a chat that still exists: a
/// ZIP export waiting on this video settles with the cache
/// file, whatever the display fetch state says, and a
/// display fetch still in flight takes the path as the
/// player's file.
pub(super) fn settle_video_ready(app: &mut App, mid: u64, path: String) {
    app.zip_collect_file(mid, ZipKind::Video, std::path::PathBuf::from(&path));
    if app.media.video_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
        app.media.video_fetch.remove(&mid);
        app.media.video_files.insert(mid, path);
    }
}
