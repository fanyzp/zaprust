//! Archive snapshot loading for the session: reads the
//! store into the in-memory snapshot the staged apply seeds
//! from, plus the slice arithmetic that bounds one apply
//! slice. Split out of `session.rs` under the module fences'
//! successor-swap pattern (see MODULES.md).

use super::super::ArchiveLoad;

/// How many of a chat's remaining archived messages one apply
/// slice may seed: the rest of the chat, bounded by the
/// per-slice cap minus what this slice has already seeded, so
/// a slice that crosses chat boundaries still seeds at most
/// [`super::ARCHIVE_SLICE_MESSAGE_CAP`] messages in total. Pure, so
/// the boundary arithmetic is unit-testable without a session
/// (see `super::archive_slice_tests`).
pub(crate) fn archive_slice_len(remaining_in_chat: usize, seeded_this_slice: usize) -> usize {
    remaining_in_chat.min(super::ARCHIVE_SLICE_MESSAGE_CAP.saturating_sub(seeded_this_slice))
}

/// Reads the whole archive into an [`ArchiveLoad`] snapshot:
/// the worker half of the deferred startup load. It
/// performs exactly the reads the synchronous
/// load performed, in the same order, collecting failures in
/// the same words; turning the rows into mirror state is the
/// staged apply's job ([`crate::state::App::begin_archive_apply`] and
/// [`crate::state::App::advance_archive_apply`]), on the UI thread, once
/// the snapshot lands. `pub(crate)` so the archive-load
/// replay harness drives the real snapshot build, not a copy.
pub(crate) fn load_archive_snapshot(store: store::Store) -> ArchiveLoad {
    let mut problems: Vec<String> = Vec::new();
    let avatars = match store.avatars() {
        Ok(rows) => rows,
        Err(e) => {
            problems.push(format!("saved profile pictures ({e})"));
            Vec::new()
        }
    };
    let chats = match store.chats() {
        Ok(chats) => chats,
        Err(e) => {
            problems.push(format!("the saved chat list ({e})"));
            Vec::new()
        }
    };
    let mut messages = Vec::with_capacity(chats.len());
    for chat in &chats {
        match store.messages_reporting(&chat.jid) {
            Ok((msgs, skipped)) => {
                if !skipped.is_empty() {
                    problems.push(format!("{} unreadable message(s) in one chat", skipped.len()));
                }
                messages.push(msgs);
            }
            Err(e) => {
                problems.push(format!("one chat's history ({e})"));
                messages.push(Vec::new());
            }
        }
    }
    // The Calls panel's live history rides the same snapshot:
    // it was read from the same archive at the same point as
    // the chats, and its read has always failed silently, so
    // an error here yields an empty list, not a problem entry.
    let call_records = store.call_history().unwrap_or_default();
    ArchiveLoad { store, avatars, chats, messages, call_records, problems }
}
