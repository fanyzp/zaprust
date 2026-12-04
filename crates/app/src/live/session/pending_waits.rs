//! The clear, delete and contact-removal waits a session
//! end releases, split out of
//! `release_in_flight_state` in `session.rs` so that
//! function stays within its fence.

use crate::state::App;

/// The clear and delete waits are in-flight markers of
/// the same family: their confirming reports belonged to
/// the ended run, and a surviving entry would let the
/// next run's first matching report settle (and clear
/// the busy notice for) a wait it never began. A contact
/// removal in flight belonged to the ended run too: its
/// outcome will never arrive, and a surviving record
/// could let a later removal's outcome be mistaken for
/// it. The removal is not replayed (it may have landed;
/// the next saved-contacts report settles what stands).
pub(super) fn clear_pending_chat_waits(app: &mut App) {
    app.conversation.pending_clears.clear();
    app.conversation.pending_chat_deletes.clear();
    app.conversation.pending_contact_remove = None;
}
