//! Per-frame drain plumbing for the backend event channel
//! and the batch flush: the capped intake that tops the
//! event queue up from the channel, and the chat-row flush
//! whose store failures are logged, never swallowed. Split
//! out of `events/mod.rs` under the module fences'
//! successor-swap pattern (see MODULES.md).

use super::*;

/// Tops the event queue up from the backend channel,
/// bounded per frame: a backend producing events faster
/// than the UI drains them must not starve the frame, the
/// same reasoning as MAX_EVENTS_PER_FRAME's namesake cap
/// on the archive apply slices. Returns true when the
/// channel has disconnected.
pub(super) fn top_up_event_queue(
    live: &LiveSession,
    queue: &mut std::collections::VecDeque<BackendEvent>,
) -> bool {
    let mut taken = 0usize;
    loop {
        if taken >= MAX_EVENTS_PER_FRAME {
            return false;
        }
        match live.channels.events.try_recv() {
            Ok(event) => {
                queue.push_back(event);
                taken += 1;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return true,
        }
    }
}

/// Flushes chat rows to the archive, logging a store
/// failure instead of swallowing it: a silently dropped
/// flush loses roster state (names, pins, mutes) with no
/// trace anywhere.
pub(super) fn upsert_chats_logged(store: &store::Store, rows: &[LiveChat]) {
    if let Err(e) = store.upsert_chats(rows) {
        tracing::warn!("chat row flush failed for {} rows: {e}", rows.len());
    }
}
