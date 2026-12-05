//! Session and sync event handlers: pairing, connection lifecycle, sync progress and completion, app-state adoption order.

use super::*;
use crate::state::App;

/// Applies one event of this family to the app. Returns the
/// event back when it belongs to another family; the sets are
/// disjoint and together cover every `BackendEvent` variant
/// (see `super::App::apply_event`).
pub(super) fn try_apply(
    app: &mut App,
    _ctx: &egui::Context,
    event: BackendEvent,
) -> Option<BackendEvent> {
    match event {
        BackendEvent::MetaAiOffered { chat_jid } => {
            // The connect-time bot directory answer: the session
            // keeps the offered chat for the rail's Meta AI entry
            // (and a "no bot" answer clears any earlier offer, so
            // a reconnect against a changed directory never leaves
            // a stale entry standing).
            if let Some(session) = &mut app.session.live {
                if let Some(jid) = &chat_jid {
                    session.jids.insert(jid_id(jid), jid.clone());
                }
                session.meta_ai_jid = chat_jid;
            }
        }
        BackendEvent::QrCode { payload, valid_for } => {
            // QR rotation keeps running alongside a pair code flow on the same connection: a rotation
            // updates the QR payload but must not regress a session holding a pair code out of
            // CodeReady, or the QrExpired guard stops applying to the live code. The hold is
            // the held code itself, not the shown latch: the latch is armed at click time, before any
            // code exists, and a rotation landing while a request is still outstanding (after a
            // connection loss, say) must still restore the waiting state.
            if let Some(session) = &mut app.session.live {
                if let Ok(matrix) = backend::qr_matrix(&payload) {
                    session.qr = Some(matrix);
                    session.qr_expires_at = Some(std::time::Instant::now() + valid_for);
                }
                if !session.status.is_linked() && session.pair_code.is_none() {
                    session.status = LinkStatus::WaitingQr;
                }
            }
        }
        BackendEvent::QrExpired => {
            // A pair-code flow is outstanding while the shown latch is armed but no code has landed
            // yet: the waiting panel is a pairing code on
            // screen, and that flow outlives the QR
            // rotation budget just as a held code does.
            let pair_code_outstanding = app.session.pair_code_shown
                && app.session.live.as_ref().is_some_and(|session| session.pair_code.is_none());
            if let Some(session) = &mut app.session.live {
                session.clear_qr();
                // The library issues no further codes for this
                // session. Unless a pairing code is still on
                // screen (that flow outlives the QR rotation
                // budget), the link attempt is over: say so as
                // a failure instead of waiting forever.
                if !session.status.is_linked()
                    && !matches!(session.status, LinkStatus::CodeReady)
                    && !pair_code_outstanding
                {
                    // The shown latch ends with the expiry too
                    // no held code remains for the
                    // per-frame sweep to fire on, so without
                    // this the panel strands on the empty tiles.
                    // The reset follows the guard above (item
                    // 192): while a code is still on screen the
                    // held code and its panel both stay.
                    app.session.pair_code_shown = false;
                    session.status = LinkStatus::Failed(
                        "The QR code expired before it was scanned. \
                             Restart WhatsHeaven to link."
                            .to_owned(),
                    );
                }
            }
        }
        BackendEvent::PairCode { code } => {
            if let Some(session) = &mut app.session.live {
                session.pair_code = Some(code);
                session.pair_code_at = Some(std::time::Instant::now());
                if !session.status.is_linked() {
                    session.status = LinkStatus::CodeReady;
                }
            }
        }
        BackendEvent::PasskeyRequired { request_options_json } => {
            apply_passkey_required(app, request_options_json);
        }
        BackendEvent::PasskeyConfirmation { code, skip_handoff_ux } => {
            apply_passkey_confirmation(app, code, skip_handoff_ux);
        }
        BackendEvent::PasskeyFailed { message, continuation } => {
            crate::live::settle_passkey_failure(app, &message, continuation);
        }
        BackendEvent::Connected { account } => {
            // Chats whose titles are still healable states
            // (a raw or masked identifier, or the formatted
            // phone a DM title advances to once its number
            // is known), collected before the mutable
            // session borrow: they are reported for
            // resolution below. The formatted phone must be
            // reported like the raw forms: it is a healable
            // state, not a resolution (see
            // `is_formatted_phone`), and a chat that reached
            // it in an earlier session is otherwise never
            // re-asked, so a contact name the identity book
            // has since learned could never replace the
            // number on any later launch.
            let healable_titles: Vec<String> = match &app.session.live {
                Some(session) => app
                    .chatlist
                    .chats
                    .iter()
                    .filter(|chat| {
                        is_unresolved_identifier(&chat.title) || is_formatted_phone(&chat.title)
                    })
                    .filter_map(|chat| session.jids.get(&chat.id).cloned())
                    .collect(),
                None => Vec::new(),
            };
            if let Some(session) = &mut app.session.live {
                session.status = LinkStatus::Linked;
                session.account = account;
                // The notification history gate compares
                // message stamps against this moment (see
                // `notify::is_history`): everything stamped
                // earlier is catch-up, on the first connect
                // and on every reconnect alike.
                session.connected_at = Some(i64::try_from(crate::state::now_unix()).unwrap_or(0));
                // Every (re)connect starts a catch-up: the
                // backend reports progress and completion as
                // sync events, and the status row shows the
                // sync until it completes (audit S12). The
                // episode is armed here only when this
                // session has not completed a sync yet: the
                // library can deliver SyncCompleted before
                // the Connected that nominally opens the
                // episode, and re-arming then would resurrect
                // a retired row (and wipe the completion
                // hold) until the 180 s quiet fallback. A
                // genuine later catch-up announces itself
                // through SyncProgress, which arms its own
                // episode and resets the same fields.
                if !session.synced_once {
                    session.syncing = true;
                    session.sync_last_activity = Some(std::time::Instant::now());
                    // A (re)connect starts a new sync episode:
                    // no reported percentage and no completion
                    // hold carry over from the previous one.
                    session.sync_percent = None;
                    session.sync_completed_at = None;
                    session.sync_finishing = false;
                }
                session.clear_qr();
                // A used code must never resurface on the
                // connect screen.
                session.pair_code = None;
                session.pair_code_at = None;
                // A completed link retires any passkey gate
                // stage with it.
                session.passkey = None;
                session.passkey_ceremony.retire();
                session.passkey_ceremony.submitted = false;
                // The shown latch ends with the link too
                // its only other reset is the
                // expiry sweep, which needs a held code, so
                // a completed link stranded every later
                // session's code mode on the empty tiles.
                app.session.pair_code_shown = false;
                // The healable-titled chats collected above
                // are reported for resolution: a later launch
                // gets no fresh history sync to heal from,
                // so the connect itself is the trigger (the
                // backend retries each fetch a bounded
                // number of times).
                if !healable_titles.is_empty() {
                    let _ = session
                        .channels
                        .commands
                        .send(BackendCommand::ResolveTitles { jids: healable_titles });
                }
            }
            if app.shell.screen == crate::state::Screen::Connect {
                app.shell.screen = crate::state::Screen::Chats;
            }
        }
        BackendEvent::LoggedOut => {
            let fake = app.session.live.as_ref().is_some_and(|session| session.fake);
            if let Some(session) = &mut app.session.live {
                session.status = LinkStatus::LoggedOut;
                session.clear_qr();
                // The shown latch ends with the logout
                // a code was on screen for the
                // session that just ended, and the next one
                // must start on the number form.
                app.session.pair_code_shown = false;
            }
            app.shell.notice = Some(Notice::info("The device was logged out.".to_owned()));
            // A logged-out client belongs on the link screen,
            // not on an empty chat list.
            if app.session.live_mode {
                app.shell.screen = crate::state::Screen::Connect;
            }
            if fake {
                // The fake backend answers a disconnect with
                // this event and then keeps running, so the
                // session can end right here: shut the fake
                // down (its supervisor exits with the run) and
                // drop the session. The real backend ends its
                // own run on logout; its session is dropped by
                // `poll_backend` when the event channel closes,
                // after the deregistration failure it reports
                // behind this event has been applied.
                app.send_backend(BackendCommand::Shutdown);
                app.end_live_session();
            }
        }
        BackendEvent::TemporaryBan { code } => apply_temporary_ban(app, code),
        BackendEvent::AccountRestricted { restriction } => {
            apply_account_restricted(app, restriction)
        }
        BackendEvent::ChatUpsert(chat) => app.apply_chat_upsert(&chat),
        BackendEvent::SyncProgress { percent } => {
            // A progress report while not syncing is a new
            // episode's first arrival: the open chat's send
            // caches are warmed once for it below, so a send
            // typed during the sync does not pay the cold
            // preparatory queries the sync is busy with.
            let episode_started = app.session.live.as_ref().is_some_and(|s| !s.syncing);
            if let Some(session) = &mut app.session.live {
                // Progress arriving while not syncing starts
                // a fresh episode: the previous episode's
                // stamps (including a completed 100) must not
                // clamp or leak into it.
                if !session.syncing {
                    session.sync_percent = None;
                    session.sync_finishing = false;
                }
                session.syncing = true;
                session.sync_last_activity = Some(std::time::Instant::now());
                // Fresh progress means a live episode: any
                // completion hold from the previous one ends.
                session.sync_completed_at = None;
                if let Some(reported) = percent {
                    // Honest display rules: show only what
                    // the library reported, keep the strongest
                    // stamp of this episode (the stamps carry
                    // no monotonicity promise), and never let
                    // a mid-sync stamp read as finished: 100
                    // belongs to the completion event alone.
                    let shown = reported.min(99);
                    session.sync_percent =
                        Some(session.sync_percent.map_or(shown, |best| best.max(shown)));
                }
            }
            if episode_started {
                let selected = app.chatlist.selected_chat;
                app.warm_chat_cache(selected);
            }
        }
        BackendEvent::SyncInterrupted => {
            // The drain did not finish: the client is not
            // caught up. The sync row stays up and
            // synced_once is never latched by an interruption
            if let Some(session) = &mut app.session.live {
                // An interruption after a completed episode
                // starts a new one: the completed 100 must
                // not ride into it (100 belongs to completion
                // alone).
                if !session.syncing {
                    session.sync_percent = None;
                }
                session.syncing = true;
                session.sync_last_activity = Some(std::time::Instant::now());
                session.sync_completed_at = None;
                // An interruption ends the finishing phase
                // with the episode it belonged to.
                session.sync_finishing = false;
            }
        }
        BackendEvent::AppStateResynced => {
            if let Some(session) = &mut app.session.live {
                session.app_state_resyncing = false;
            }
            app.shell.notice = Some(Notice::info(crate::i18n::t("notice.app_state_resynced")));
        }
        BackendEvent::AppStateResyncFailed { message } => {
            if let Some(session) = &mut app.session.live {
                session.app_state_resyncing = false;
            }
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("app state resync failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::SyncCompleted => {
            // On a fresh pairing, Connected fired before
            // the history sync delivered the roster, so the
            // connect-time title resolution collected
            // nothing. The first completed sync re-reports
            // the healable titles now that the roster
            // exists, with the same predicate the connect
            // report uses (a formatted phone title is
            // healable, not resolved); later syncs do not
            // repeat it.
            let healable_titles: Vec<String> = match &app.session.live {
                Some(session) if !session.synced_once => app
                    .chatlist
                    .chats
                    .iter()
                    .filter(|chat| {
                        is_unresolved_identifier(&chat.title)
                            || is_formatted_phone(&chat.title)
                            || chat.kind == core::model::ChatKind::Group
                    })
                    .filter_map(|chat| session.jids.get(&chat.id).cloned())
                    .collect::<std::collections::HashSet<_>>()
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            };
            if let Some(session) = &mut app.session.live {
                session.syncing = false;
                session.sync_last_activity = None;
                session.synced_once = true;
                // True completion is the only place 100 is
                // set; the status row holds it briefly via
                // `sync_completed_at`, then clears.
                session.sync_percent = Some(100);
                session.sync_completed_at = Some(std::time::Instant::now());
                // Completion ends the finishing phase too
                session.sync_finishing = false;
                if !healable_titles.is_empty() {
                    let _ = session
                        .channels
                        .commands
                        .send(BackendCommand::ResolveTitles { jids: healable_titles });
                }
            }
            // The episode is over: this batch's flush owes
            // the chat list its final sort regardless of the
            // sync cadence, so the order the list
            // settles into is the fully sorted one.
            if app.session.event_batch.active {
                app.session.event_batch.force_chat_sort = true;
            }
        }
        BackendEvent::ConnectionLost { reason } => {
            if let Some(session) = &mut app.session.live {
                if session.status.is_linked() || session.status == LinkStatus::WaitingQr {
                    session.status = LinkStatus::Lost(reason);
                }
                // The pairing refs behind a held payload belong
                // to the connection that just dropped; a fresh
                // payload arrives with the reconnect.
                session.clear_qr();
            }
            // Presence is only as good as the connection
            // feeding it: while the link is down an "online"
            // kept on screen would be a guess. The reports
            // resume when the watch re-subscribes after the
            // reconnect.
            app.session.live_presence.clear();
        }
        BackendEvent::Crashed { summary, restarted } => {
            if let Some(session) = &mut app.session.live {
                session.status = LinkStatus::Crashed(summary);
                session.clear_qr();
                // The crash ends any pairing code on screen
                // too, like the TemporaryBan arm:
                // clear_qr keeps the held code by design, so
                // clear it explicitly, or the dead code blocks
                // the recovery rotation this arm re-issues
                // below. The shown latch ends with the crash
                // as well, for the same reason as
                // in the QrExpired arm.
                session.pair_code = None;
                session.pair_code_at = None;
                app.session.pair_code_shown = false;
            }
            // Sends caught by the crash can never complete; do
            // not leave their echoes spinning.
            app.fail_pending_echoes();
            // The crash restart never traverses
            // end_live_session, so the dead run's whole
            // in-flight state is released here through the
            // same helper that teardown uses: its outcome
            // events can never arrive for any of it.
            app.release_in_flight_state();
            // The dead run's community query latches go with
            // it too: their answers died with the worker, so
            // the new run must be free to ask again.
            crate::community::community_query::reset_query_state(app);
            // The crash killed the call with its worker: the
            // call's handle is gone, so no event can ever
            // settle or end it, and a surviving card would
            // block every later call. Its history entry is
            // written first, from its tracked state: this
            // boundary is the only end the call will get. A
            // call that was only waiting behind it died
            // unpresented with the same worker; it leaves no
            // entry (it was never presented, and its end
            // cannot be told from a crash artifact).
            app.record_active_call_at_boundary();
            app.calls.active = None;
            app.calls.pending_incoming = None;
            app.calls.media = crate::call_ui::CallMediaState::default();
            app.calls.invite_open = false;
            if restarted {
                // Documented supervisor contract: re-issue Connect.
                app.send_backend(BackendCommand::ConnectQr);
            }
        }
        BackendEvent::Error { message } => {
            // A failure ends any in-flight create (P2-31):
            // the error replaces the Busy notice below, and
            // no stale pending flag may let a later unrelated
            // group upsert claim the outcome.
            app.panels.groups.create_pending = false;
            // Backend error text is largely library error
            // Display output and can embed server-supplied
            // strings and identifiers. Everything below
            // displays it (the notice banner via human_error,
            // the pre-link status line), so it passes through
            // the crash display scrubber first, the same
            // treatment the Crashed summary gets (privacy
            // audit C6). App-authored strings contain no
            // secret or phone shapes and pass unchanged.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("backend error: {message}");
            // A generic error settles nothing typed: a ZIP
            // export waiting on a document download is
            // settled only by the MediaDownloadFailed event
            // carrying that document's message id, never by
            // an error that merely arrived while it waited.
            // An error while a call action is unconfirmed almost
            // always belongs to it; release the buttons (F18).
            if let Some(call) = &mut app.calls.active {
                call.action_pending = false;
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
            // A download that failed reports through this
            // arm; its chip stops spinning either way.
            app.media.downloads.clear();
            // This arm carries every remaining backend
            // error, and none of them is a chat send outcome:
            // send failures arrive typed as
            // MessageSendFailed and mark their own chat's
            // echo there. An error here (a rename, a lookup)
            // says nothing about an in-flight send, so no
            // echo is marked from it.
            if let Some(session) = &mut app.session.live {
                // A refused pair-code request lands here
                // the shown latch resets with
                // the failure, so the panel returns to the
                // phone-number form.
                session.pair_code = None;
                session.pair_code_at = None;
                app.session.pair_code_shown = false;
                if !session.status.is_linked() {
                    session.status = LinkStatus::Failed(message);
                    session.clear_qr();
                }
            }
        }
        BackendEvent::JoinRequestPending => {
            app.shell.notice = Some(Notice::info(
                "Join request sent. The group appears here once an admin approves it.".to_owned(),
            ));
        }
        event => return Some(event),
    }
    None
}

/// The server gated this link behind a passkey check: the
/// stage replaces the connect card's content (see the
/// `PasskeyRequired` arm in `try_apply`).
fn apply_passkey_required(app: &mut crate::state::App, request_options_json: String) {
    // The server gated this link behind a passkey
    // check. The stage replaces the connect card's
    // content; the QR/code state underneath is left
    // untouched (the gate rides on the pairing that
    // is already open).
    if let Some(session) = &mut app.session.live {
        // A new request stage retires whatever ceremony
        // the previous stage left behind: the ceremony
        // poll keys off the stage variant and the
        // submitted flag only, so a stale ceremony could
        // otherwise answer this new request.
        session.passkey_ceremony.retire();
        session.passkey_ceremony.submitted = false;
        session.passkey =
            Some(crate::passkey::PasskeyStage::AwaitingAssertion { request_options_json });
        if !session.status.is_linked() {
            session.status = LinkStatus::PasskeyRequired;
        }
    }
}

/// The passkey link reached the verification stage (see
/// the `PasskeyConfirmation` arm in `try_apply`).
fn apply_passkey_confirmation(app: &mut crate::state::App, code: String, skip_handoff_ux: bool) {
    if let Some(session) = &mut app.session.live {
        if skip_handoff_ux {
            // Continuity was already proven by the
            // handoff proof, so the code is never
            // shown; but the flow is driven manually,
            // so the confirmation command is still
            // owed. Send it now and stay on the
            // assertion stage's waiting state until
            // the link completes or fails.
            let _ = session.channels.commands.send(BackendCommand::ConfirmPasskeyLink);
        } else {
            // The confirmation stage replaces the
            // assertion stage, so the ceremony that
            // served it retires with the stage.
            session.passkey_ceremony.retire();
            session.passkey_ceremony.submitted = false;
            session.passkey = Some(crate::passkey::PasskeyStage::AwaitingConfirmation { code });
            if !session.status.is_linked() {
                session.status = LinkStatus::PasskeyConfirm;
            }
        }
    }
}

/// Applies a temporary ban to the live session: the ban
/// ends any pairing code on screen and resets the shown
/// latch so the dead code stops painting as live.
fn apply_temporary_ban(app: &mut App, code: u32) {
    if let Some(session) = &mut app.session.live {
        session.status = LinkStatus::Banned(code);
        session.clear_qr();
        // The ban ends any pairing code on screen
        // clear_qr keeps the held code by
        // design, so clear it explicitly like the
        // connect path does, and reset the shown latch
        // so the dead code stops painting as live.
        session.pair_code = None;
        session.pair_code_at = None;
        app.session.pair_code_shown = false;
    }
}
