//! Download cache maintenance: the on-disk names of downloaded
//! media and the eviction of the video cache. Split out of the
//! crate root so the contract modules stay type-only.

/// The file stem every download of a message's media is saved
/// under in the downloads folder: `<chat user part>-<message
/// id>`, with the id kept filename-safe. This is the one place
/// the naming rule lives: the download path in the WhatsApp
/// backend builds the saved file's name from it, and the
/// removal helpers below match files by it, so a rename here
/// renames both sides of the contract.
pub fn downloaded_media_stem(chat_jid: &str, message_id: &str) -> String {
    let user = chat_jid.split('@').next().unwrap_or(chat_jid);
    let safe: String = message_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{user}-{safe}")
}

/// Removes the downloaded media file of one message, if the
/// user ever saved it.
///
/// A saved download is the decrypted media in plaintext, in a
/// file of its own: deleting, clearing or expiring the message
/// in the archive must take the file with it, or the deletion
/// is only cosmetic. The file is identified
/// by the naming rule in [`downloaded_media_stem`]; the
/// extension is whatever the media carried, so any file whose
/// name is the stem plus an extension goes. Best-effort:
/// returns whether a file was removed, never errors.
pub fn remove_download_for_message(
    data_dir: &std::path::Path,
    chat_jid: &str,
    message_id: &str,
) -> bool {
    let stem = downloaded_media_stem(chat_jid, message_id);
    // The downloads folder and the video cache share the stem
    // contract: a deleted message takes both its saved
    // download and its cached playback file. Both folders are
    // always swept: combining the sweeps with `||` would skip
    // the cache whenever a download existed.
    let prefix = format!("{stem}.");
    remove_downloads_matching(&data_dir.join("downloads"), &prefix, true)
        + remove_downloads_matching(&data_dir.join("video-cache"), &prefix, true)
        > 0
}

/// Removes every downloaded media file belonging to a chat,
/// for when the whole chat is deleted. The
/// chat prefix is the JID's user part plus the separator dash,
/// so a different chat whose user part merely starts with the
/// same digits is not matched. Best-effort: returns how many
/// files were removed.
pub fn remove_downloads_for_chat(data_dir: &std::path::Path, chat_jid: &str) -> usize {
    let user = chat_jid.split('@').next().unwrap_or(chat_jid);
    remove_downloads_matching(&data_dir.join("downloads"), &format!("{user}-"), false)
        + remove_downloads_matching(&data_dir.join("video-cache"), &format!("{user}-"), false)
}

/// The video cache's total size cap: watched videos are
/// plaintext on disk, so the cache is a bounded working set,
/// not an archive. Oldest files (by modification time) are
/// evicted first; the file named `keep` (the one just landed)
/// is never evicted.
pub const VIDEO_CACHE_CAP_BYTES: u64 = 512 * 1024 * 1024;

/// Evicts the oldest files of the video cache directory
/// until its total size is at or under `cap_bytes`. Returns
/// how many files were removed. Best-effort: unreadable
/// entries are skipped, never an error.
pub fn evict_video_cache(dir: &std::path::Path, cap_bytes: u64, keep: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        total += meta.len();
        files.push((entry.path(), meta.len(), mtime));
    }
    if total <= cap_bytes {
        return 0;
    }
    files.sort_by_key(|(_, _, mtime)| *mtime);
    let mut removed = 0;
    for (path, len, _) in files {
        if total <= cap_bytes {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
            removed += 1;
        }
    }
    removed
}

/// Removes files in `dir` whose names start with `prefix`.
/// With `one`, stops after the first removal (a message has at
/// most one saved file; its extension is the only unknown).
fn remove_downloads_matching(dir: &std::path::Path, prefix: &str, one: bool) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(prefix)
            && entry.file_type().is_ok_and(|t| t.is_file())
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
            if one {
                break;
            }
        }
    }
    removed
}
