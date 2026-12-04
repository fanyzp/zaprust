use super::super::chat_state_routing_tests::{drain_all, live_app};
use super::super::*;

/// Points the backend's data dir at a throwaway home for
/// the duration of a test: the adoption path persists the
/// settings document, and that write must never land in
/// the developer's real profile (the shell fixtures'
/// hermetic-home pattern).
fn hermetic_data_home() {
    let temp_home = std::env::temp_dir().join("whatsheaven-link-previews-test-home");
    let _ = std::fs::create_dir_all(&temp_home);
    backend::set_data_dir_override(Some(temp_home));
}

/// The link-previews preference round-trips through the
/// settings document: the Privacy page toggle's value is
/// what persist_settings writes, and the load path brings
/// it back, in both directions.
#[test]
fn link_previews_setting_round_trips_through_the_settings_document() {
    hermetic_data_home();
    let (mut app, _tx, _ctx, _cmd_rx) = live_app();
    for enabled in [false, true] {
        app.settings.link_previews = enabled;
        let doc = app.settings_json();
        assert_eq!(
            doc["link_previews"],
            serde_json::json!(enabled),
            "the toggle value must reach the settings document"
        );
        let (mut fresh, _tx2, _ctx2, _rx2) = live_app();
        fresh.settings.link_previews = !enabled;
        fresh.apply_settings_document(&doc);
        assert_eq!(fresh.settings.link_previews, enabled, "the stored value loads back");
    }
}

/// A link-previews preference pushed by app-state sync is
/// adopted into the local toggle and persisted, the same
/// server-wins rule as the default timer, and adopting it
/// sends nothing back: the synced marker already carries
/// the adopted value, so the per-frame handover stays quiet.
#[test]
fn server_link_previews_change_is_adopted() {
    hermetic_data_home();
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.settings.link_previews = true;
    app.settings.link_previews_synced = Some(true);
    tx.send(BackendEvent::LinkPreviewsChanged { enabled: false }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.settings.link_previews, "the synced value drives the toggle");
    assert_eq!(
        app.settings_json()["link_previews"],
        serde_json::json!(false),
        "the adopted value is what persist_settings writes"
    );
    assert_eq!(app.settings.link_previews_synced, Some(false));
    assert!(cmd_rx.try_recv().is_err(), "adopting a pushed value sends nothing back");
}
