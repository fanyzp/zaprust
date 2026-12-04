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

/// Records a link-previews change reported by app-state
/// sync (set on another device) into the send gate: the
/// wire flag is previews-disabled, the gate stores the
/// enabled form. This is the only writer besides the
/// SetLinkPreviews command, so a remote change gates the
/// next send exactly like a local one.
pub(super) fn note_remote_link_previews(
    gate: &std::sync::atomic::AtomicBool,
    previews_disabled: bool,
) {
    gate.store(!previews_disabled, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_changes_land_in_the_gate_inverted() {
        let gate = std::sync::atomic::AtomicBool::new(true);
        super::note_remote_link_previews(&gate, true);
        assert!(!gate.load(std::sync::atomic::Ordering::Relaxed));
        super::note_remote_link_previews(&gate, false);
        assert!(gate.load(std::sync::atomic::Ordering::Relaxed));
    }
}
