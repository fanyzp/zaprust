//! The fake backend's answer to a user-triggered
//! app-state resync: the paired success/failure events,
//! with the command recorded in the command log.

/// Emits the resync outcome for the fake backend: the
/// command is logged like every other command, and the
/// scripted failure (when armed) answers with the paired
/// failure event instead of the success one.
pub(super) fn emit_resync_result(
    events: &crate::EventSink,
    command_log: &Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    failed: bool,
) {
    if let Some(log) = command_log {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push("resync_app_state".to_owned());
    }
    if failed {
        events.emit(crate::BackendEvent::AppStateResyncFailed {
            message: "Resyncing account data failed: connection lost".to_owned(),
        });
    } else {
        events.emit(crate::BackendEvent::AppStateResynced);
    }
}

/// Answers one resync command in the fake backend: the
/// scripted failure is taken from the context's failure
/// queue and the paired event is emitted.
pub(super) fn handle(ctx: &mut super::FakeCtx<'_>) {
    let failed = super::take_failure(&mut ctx.fail_next, "ResyncAppState");
    emit_resync_result(&ctx.events, &ctx.command_log, failed);
}
