//! Session teardown helpers: the per-account mirrors an
//! ended session takes with it. Split out of `session.rs`
//! under the module fences' successor-swap pattern (see
//! MODULES.md).

/// The status feed is a live data mirror like the chats:
/// what the ended account received, posted, viewed and
/// muted is not the next account's to see, and the viewer
/// walking it goes with it. Statuses are receive-driven,
/// so a fresh link's feed is whatever its own sync
/// redelivers.
pub(super) fn clear_status_mirror(app: &mut crate::state::App) {
    app.panels.updates.feed.clear();
    app.panels.updates.mine.clear();
    app.panels.updates.viewed.clear();
    app.panels.updates.status_muted.clear();
    app.panels.updates.reaction_actors.clear();
    app.panels.updates.status_viewers.clear();
    app.panels.updates.viewer = None;
}
