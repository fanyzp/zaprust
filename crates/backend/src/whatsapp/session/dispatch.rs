//! Command dispatch: the router and the core commands.

use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent};

use super::super::send::warm_chat_cache;
use super::super::util::error_words;
use super::SessionCtx;

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_core(
    ctx: &mut super::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::ConnectQr => {
            // The bot emits QR payloads on its own while
            // unpaired, and Connected when already linked;
            // there is nothing extra to request.
        }
        BackendCommand::ConnectPairCode { phone } => {
            let options = PairCodeOptions { phone_number: phone, ..Default::default() };
            if let Err(e) = ctx.client.pair_with_code(options).await {
                ctx.events.emit(BackendEvent::Error {
                    message: format!("Pairing code request failed: {}", error_words(&e)),
                });
            }
        }
        cmd @ (BackendCommand::SubmitPasskeyAssertion { .. }
        | BackendCommand::ConfirmPasskeyLink) => {
            super::dispatch_passkey::handle_passkey(ctx, cmd).await;
        }
        BackendCommand::SetLinkPreviews { enabled } => {
            super::super::link_previews::sync_link_previews(
                &ctx.link_previews_enabled,
                &ctx.client,
                &ctx.events,
                enabled,
            )
            .await;
        }
        BackendCommand::ResyncAppState => {
            super::super::app_state_resync::dispatch_resync(
                &ctx.client,
                &ctx.events,
                &ctx.app_state_resyncing,
                &ctx.events_translated,
                &ctx.events_in_flight,
            );
        }
        BackendCommand::SendText { .. }
        | BackendCommand::SendMedia { .. }
        | BackendCommand::SendLocation { .. }
        | BackendCommand::SendContact { .. }
        | BackendCommand::SendComment { .. }
        | BackendCommand::SendInteractiveResponse { .. } => {
            // Chat sends never reach the handler: the
            // dispatch loop intercepts them and runs them
            // on their chat's own send queue (see
            // `execute_chat_send`), so one chat's slow
            // send cannot stall another chat's.
            unreachable!("chat sends run on the per-chat send queues")
        }
        BackendCommand::WarmChatCache { chat_jid } => {
            // Fire-and-forget by contract: the warm runs
            // in the background so this serial dispatch
            // loop never waits on its queries, and no
            // event answers it. An unusable address is
            // dropped silently, like every warm failure.
            if let Ok(jid) = chat_jid.parse::<Jid>() {
                let client = ctx.client.clone();
                tokio::spawn(async move {
                    warm_chat_cache(&client, &jid).await;
                });
            }
        }
        BackendCommand::Disconnect => {
            // The local teardown always happens inside logout; what can silently fail is the
            // deregistration reaching the server. Surface
            // that, or the user believes they logged out
            // while the phone still lists this device as
            // linked. The loop's own ending is unchanged:
            // termination still arrives via the run loop's
            // outcome, as it does for a clean logout.
            let report = ctx.client.logout().await;
            // This device is unlinked from this side,
            // whatever the server answered (an offline
            // logout is reported below, but the user's
            // intent and the local teardown stand): the
            // caller wipes the account directory once the
            // session has fully ended.
            ctx.logged_out.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(problem) = logout_problem(&report.deregistration) {
                ctx.events.emit(BackendEvent::Error { message: problem });
            }
        }
        // Shutdown never reaches the handler: the
        // dispatch loop intercepts it while obtaining the
        // command, and `await_handler` intercepts it while
        // a handler runs. If that invariant ever breaks,
        // failing loudly (the supervisor contains the
        // panic and restarts) beats silently ignoring a
        // shutdown request.
        BackendCommand::Shutdown => {
            unreachable!("Shutdown is intercepted before dispatch")
        }
        _ => return Err(cmd),
    }
    Ok(())
}

/// Routes one command to the per-domain handlers, in turn;
/// every command is claimed by exactly one of them.
pub(super) async fn dispatch_command(ctx: &mut SessionCtx<'_>, cmd: BackendCommand) {
    let cmd = match super::dispatch_messages::try_handle_messages(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_media::try_handle_media(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_calls::try_handle_calls(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::dispatch_status::try_handle_status(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::channels::try_handle_channels(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::groups::try_handle_groups(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::community::try_handle_community(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::business::try_handle_business(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::profile::try_handle_profile(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::privacy::try_handle_privacy(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::status_privacy::try_handle_status_privacy(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match super::super::history_page::try_handle_history_page(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let cmd = match try_handle_core(ctx, cmd).await {
        Ok(()) => return,
        Err(c) => c,
    };
    let _ = cmd;
    unreachable!("a command reached the end of dispatch unclaimed");
}

use super::super::session_helpers::logout_problem;
