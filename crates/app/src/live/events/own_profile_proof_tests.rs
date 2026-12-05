//! Proof test for the stale own-profile read. Split out
//! of `chat_state_routing_tests.rs` under the module
//! fences' successor-swap pattern (see MODULES.md); the
//! harness helpers stay there.

use super::chat_state_routing_tests::{drain_all, live_app, own_profile};
use super::*;

/// Proof test (CodeRabbit sweep, stale own-profile read):
/// a FetchOwnProfile started when the editor opened is still
/// in flight while a save runs and fails; when that stale
/// read lands last it must not complete the failed save: the
/// editor stays in the Failed phase with the account values.
#[test]
pub(super) fn stale_own_profile_read_does_not_complete_a_failed_save() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    // Opening the editor starts a fresh fetch; its answer is
    // deliberately withheld until after the save fails.
    app.open_my_profile();
    app.panels.my_profile.name = "Rejected Name".to_owned();
    app.save_my_profile_in_place();
    assert_eq!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Saving);
    tx.send(BackendEvent::OwnProfileSaveFailed {
        message: "Profile change failed: connection lost.".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        matches!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Failed(_)),
        "the failed save stands before the stale read lands"
    );
    // The stale fetch answer lands last.
    tx.send(own_profile("Account Name", "Account about")).unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        matches!(app.panels.my_profile.save_phase, crate::profile::SavePhase::Failed(_)),
        "a stale read must not complete a failed save"
    );
    assert_eq!(app.panels.my_profile.name, "Account Name");
}
