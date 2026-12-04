use super::util::error_words;
use crate::{BackendEvent, EventSink};

/// Applies a link-previews preference change (Settings >
/// Privacy & Security > Link previews) to the running
/// session: the local gate flips first, so sends honor the
/// new value at once, before the account sync below is
/// confirmed. The same choice is the account's app-state
/// setting, written with the flag inverted (the wire
/// carries previews-disabled).
pub(super) async fn sync_link_previews(
    gate: &std::sync::atomic::AtomicBool,
    client: &whatsapp_rust::Client,
    events: &EventSink,
    enabled: bool,
) {
    gate.store(enabled, std::sync::atomic::Ordering::Relaxed);
    if let Err(e) = client.app_state_settings().set_link_previews_disabled(!enabled).await {
        events.emit(BackendEvent::Error {
            message: format!("Setting link previews failed: {}", error_words(&e)),
        });
    }
}
