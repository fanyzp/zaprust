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

/// Whether any rail still tracks this landing's fetch as
/// in flight: the shared download set, the video fetch
/// state, or a ZIP gather waiting on the message. Deleting
/// a chat untracks its downloads (see
/// [`untrack_downloads_for_chat`]) and forgets its messages,
/// which drops their fetch entries, so a landing still
/// tracked by a rail the app issued cannot be told apart
/// from one for a chat the mirror simply does not hold (an
/// archive only chat, or one whose upsert has not landed
/// yet); it settles the pre-existing way.
fn landing_still_tracked(app: &App, mid: u64) -> bool {
    app.media.downloads.contains(&mid)
        || app.media.video_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading)
        || app.session.zip_gather.as_ref().is_some_and(|g| g.waiting == Some(mid))
}

/// Drops the in-flight download entries of every message
/// the mirror holds for a chat, run when the chat is
/// deleted. The entries are the landing sweep's evidence
/// that a download is still a live request; a deleted
/// chat's downloads are not, so their landings must read
/// as untracked and take the sweep below instead of
/// settling with a Saved notice for a chat that is gone.
pub(super) fn untrack_downloads_for_chat(app: &mut App, chat_id: u64) {
    let mids: Vec<u64> = app
        .session
        .live
        .as_ref()
        .and_then(|s| s.messages.get(&chat_id))
        .map(|msgs| msgs.iter().map(|(_, m)| m.id).collect())
        .unwrap_or_default();
    for mid in mids {
        app.media.downloads.remove(&mid);
    }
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
/// file). Absence from the roster alone does not prove a
/// deletion, so a landing still tracked as in flight (see
/// [`landing_still_tracked`]) settles as usual.
pub(super) fn sweep_if_chat_deleted(app: &App, chat_jid: &str, message_id: &str, mid: u64) -> bool {
    if chat_still_exists(app, jid_id(chat_jid)) || landing_still_tracked(app, mid) {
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
