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
    // The id segment never contains a dash: that is what
    // makes the chat sweep below exact. A dash anywhere
    // after the `{user}-` prefix can then only be part of a
    // longer chat's user part, never of this chat's message
    // id, so the two sides of the boundary stay separable
    // for every id the download path can produce.
    let safe: String = message_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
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
    // Files saved before the dash rule changed carry the
    // legacy stem (dashes in the id kept); both stems are
    // exact for this one message, so both are swept. The
    // downloads folder and the video cache share the stem
    // contract: a deleted message takes both its saved
    // download and its cached playback file. Both folders
    // are always swept: combining the sweeps with `||`
    // would skip the cache whenever a download existed.
    let mut removed = 0;
    for stem in
        [downloaded_media_stem(chat_jid, message_id), legacy_media_stem(chat_jid, message_id)]
    {
        let prefix = format!("{stem}.");
        removed += remove_downloads_matching(&data_dir.join("downloads"), &prefix, true)
            + remove_downloads_matching(&data_dir.join("video-cache"), &prefix, true);
    }
    removed > 0
}

/// The pre-upgrade file stem for a message's media: the
/// same rule as [`downloaded_media_stem`] before dashes in
/// the message id were folded to underscores. Kept only so
/// per-message removal can still find files saved under
/// the old rule; new downloads never use it.
fn legacy_media_stem(chat_jid: &str, message_id: &str) -> String {
    let user = chat_jid.split('@').next().unwrap_or(chat_jid);
    let safe: String = message_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{user}-{safe}")
}

/// Removes every downloaded media file belonging to a chat,
/// for when the whole chat is deleted. The
/// chat prefix is the JID's user part plus the separator dash,
/// so a different chat whose user part merely starts with the
/// same digits is not matched. The match also stops at the
/// full stem boundary: a file belongs to this chat only when
/// the part after the prefix, up to the extension dot, is one
/// message id with no further dash in it. A dash-containing
/// user part (an old-format group JID) belonging to a longer
/// chat name therefore cannot be swept by a shorter chat whose
/// user part is its prefix: that chat's files carry the rest
/// of its user part, dash included, after this chat's prefix.
/// Best-effort: returns how many files were removed.
pub fn remove_downloads_for_chat(data_dir: &std::path::Path, chat_jid: &str) -> usize {
    let user = chat_jid.split('@').next().unwrap_or(chat_jid);
    remove_chat_downloads_in(&data_dir.join("downloads"), user)
        + remove_chat_downloads_in(&data_dir.join("video-cache"), user)
}

/// The chat-scoped sweep behind [`remove_downloads_for_chat`]:
/// files named `{user}-{message id}.{extension}` whose
/// message-id segment contains no dash.
fn remove_chat_downloads_in(dir: &std::path::Path, user: &str) -> usize {
    let prefix = format!("{user}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let id_segment = rest.split('.').next().unwrap_or(rest);
        if id_segment.is_empty() || id_segment.contains('-') {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_file())
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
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

/// One-time migration of the pre-rename data directory: an
/// install from before the rename holds its settings,
/// drafts, downloads and databases under the old product
/// name's directory, and resolving only the new path would
/// orphan all of it. When the new directory does not exist
/// yet and the old one does, the old directory is renamed
/// into place; when the rename cannot run, nothing is moved
/// and the next call retries, so the migration can never
/// destroy either side.
pub(crate) fn migrate_legacy_data_dir(dir: &std::path::Path) {
    let Some(legacy) =
        directories::ProjectDirs::from("", "", "WhatsHaven").map(|d| d.data_dir().to_path_buf())
    else {
        return;
    };
    migrate_legacy_data_dir_from(dir, &legacy);
}

/// The rename rule behind [`migrate_legacy_data_dir`], split
/// out so it is testable without the platform's real
/// directories.
fn migrate_legacy_data_dir_from(dir: &std::path::Path, legacy: &std::path::Path) {
    if legacy == dir || !legacy.exists() {
        return;
    }
    if dir.exists() {
        // A destination that already holds anything is a
        // real install and is never overwritten. An empty
        // destination is not: startup creates the directory
        // for its own writes, and counting that as migrated
        // would strand the legacy directory forever after a
        // single failed rename. Clear the empty shell and
        // fall through to the rename.
        let empty = dir.is_dir()
            && std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
        if !empty || std::fs::remove_dir(dir).is_err() {
            return;
        }
    }
    if let Some(parent) = dir.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::rename(legacy, dir) {
        eprintln!("legacy data directory migration failed, will retry on next resolve: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-downloads-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The pre-rename data directory migrates into the new
    /// path on first resolution, contents intact; an existing
    /// new directory is never overwritten by the old one.
    #[test]
    fn legacy_data_dir_migrates_once_and_never_overwrites() {
        let root = temp_root("legacy-data-dir");
        let legacy = root.join("whatshaven");
        let dir = root.join("whatsheaven");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("settings.json"), b"{}").unwrap();
        migrate_legacy_data_dir_from(&dir, &legacy);
        assert!(!legacy.exists(), "the old directory moved");
        assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), b"{}");
        // A second legacy directory appearing later (a stale
        // backup) must not overwrite the migrated one.
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("settings.json"), b"stale").unwrap();
        migrate_legacy_data_dir_from(&dir, &legacy);
        assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), b"{}");
        assert!(legacy.exists(), "the stale directory is left alone");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An empty destination directory (the shell startup
    /// creates for its own writes after a failed first
    /// rename) does not count as migrated: the legacy
    /// directory still moves into place on the next call.
    #[test]
    fn legacy_data_dir_migrates_past_an_empty_destination() {
        let root = temp_root("legacy-data-dir-empty-dest");
        let legacy = root.join("whatshaven");
        let dir = root.join("whatsheaven");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("settings.json"), b"{}").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        migrate_legacy_data_dir_from(&dir, &legacy);
        assert!(!legacy.exists(), "the old directory moved past the empty shell");
        assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), b"{}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A dash-containing group user part that extends another
    /// chat's user part: deleting the shorter chat must not
    /// sweep the group's files, and deleting the group takes
    /// exactly its own.
    #[test]
    fn download_removal_for_a_chat_respects_dash_containing_user_parts() {
        let root = temp_root("dl-dash-group");
        let dir = root.join("downloads");
        std::fs::create_dir_all(&dir).unwrap();
        // Chat 12025550123's own file, and a group whose user
        // part is 12025550123-998877 with a file of its own.
        std::fs::write(dir.join("12025550123-OWN1.jpg"), b"media").unwrap();
        std::fs::write(dir.join("12025550123-998877-GRP1.jpg"), b"media").unwrap();
        let removed = remove_downloads_for_chat(&root, "12025550123@s.whatsapp.net");
        assert_eq!(removed, 1, "only the chat's own file goes");
        assert!(!dir.join("12025550123-OWN1.jpg").exists());
        assert!(
            dir.join("12025550123-998877-GRP1.jpg").exists(),
            "the dash-group's file survives the shorter chat's sweep"
        );
        let removed = remove_downloads_for_chat(&root, "12025550123-998877@g.us");
        assert_eq!(removed, 1, "the group's own sweep takes its file");
        assert!(!dir.join("12025550123-998877-GRP1.jpg").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A message id containing dashes still lands in its
    /// chat's sweep: the naming rule folds the id's dashes
    /// to underscores, so the file the download path writes
    /// for such an id carries no dash in its id segment and
    /// the sweep can tell it apart from a longer chat's
    /// files.
    #[test]
    fn download_removal_for_a_chat_takes_a_dash_containing_message_id() {
        let root = temp_root("dl-dash-id");
        let dir = root.join("downloads");
        std::fs::create_dir_all(&dir).unwrap();
        let stem = downloaded_media_stem("status@broadcast", "fake-status-mike-1");
        assert_eq!(stem, "status-fake_status_mike_1");
        std::fs::write(dir.join(format!("{stem}.jpg")), b"media").unwrap();
        std::fs::write(dir.join("status-fake-OTHER1.jpg"), b"media").unwrap();
        let removed = remove_downloads_for_chat(&root, "status@broadcast");
        assert_eq!(removed, 1, "the dash-id message's file goes");
        assert!(!dir.join(format!("{stem}.jpg")).exists());
        assert!(
            dir.join("status-fake-OTHER1.jpg").exists(),
            "a longer chat's file is not swept by the shorter prefix"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A file saved before the dash rule changed carries
    /// the legacy stem; deleting its message still removes
    /// it, because the per-message removal knows both stems
    /// exactly.
    #[test]
    fn download_removal_for_a_message_takes_its_legacy_named_file() {
        let root = temp_root("dl-legacy-stem");
        let dir = root.join("downloads");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("status-fake-status-mike-1.jpg"), b"media").unwrap();
        assert!(remove_download_for_message(&root, "status@broadcast", "fake-status-mike-1"));
        assert!(
            !dir.join("status-fake-status-mike-1.jpg").exists(),
            "the legacy-named file is gone"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
