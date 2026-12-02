//! On-demand history pages: the outcome of a history sync
//! answer and the older-messages command.


use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent};

#[cfg(feature = "calls")]
use super::util::error_words;

/// What one landed on-demand history page means for its chat:
/// how many messages it carried for the chat, and whether the
/// phone's history for the chat is exhausted. Exhaustion is
/// the payload's own completion marker, or an empty page: the
/// library codifies no empty-page rule, but an on-demand
/// answer carrying nothing for the chat means the phone had
/// nothing older to give, and reading it as "maybe more"
/// would re-request the same anchor forever.
pub(super) fn history_page_outcome(
    sync: &whatsapp_rust::prelude::wa::HistorySync,
    chat_jid: &str,
) -> (u32, bool) {
    use whatsapp_rust::prelude::wa::conversation::EndOfHistoryTransferType;
    let Some(conv) = sync.conversations.iter().find(|c| c.id == chat_jid) else {
        return (0, true);
    };
    let added = u32::try_from(conv.messages.len()).unwrap_or(0);
    let marked_complete = matches!(
        conv.end_of_history_transfer_type,
        Some(EndOfHistoryTransferType::CompleteAndNoMoreMessageRemainOnPrimary)
    );
    (added, marked_complete || added == 0)
}

pub(super) async fn try_handle_history_page(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::FetchOlderMessages {
            chat_jid,
            oldest_message_id,
            oldest_from_me,
            oldest_timestamp_ms,
        } => {
            // On-demand history (see the command's docs).
            // Runs as its own task: the send and the
            // watchdog take time, and the dispatch loop
            // must not wait behind them. The pending
            // entry is recorded BEFORE the request goes
            // out, because the phone's answer can arrive
            // before the send completes.
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let request_id = ctx.client.generate_message_id();
                    let session_id = request_id.as_str().to_owned();
                    ctx.pending_history
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(session_id.clone(), chat_jid.clone());
                    let client = ctx.client.clone();
                    let events = ctx.events.clone();
                    let pending = ctx.pending_history.clone();
                    tokio::spawn(async move {
                        let sent = client
                            .fetch_message_history_with_id(
                                &jid,
                                &oldest_message_id,
                                oldest_from_me,
                                oldest_timestamp_ms,
                                HISTORY_PAGE_SIZE,
                                &request_id,
                            )
                            .await;
                        if let Err(e) = sent {
                            pending
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .remove(&session_id);
                            events.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: format!(
                                    "Asking the phone for older messages failed: {e}"
                                ),
                            });
                            return;
                        }
                        // The watchdog: the library's
                        // fetch has no timeout, so a phone
                        // that never answers is closed
                        // here as failed, never left
                        // latched. A late answer still
                        // files its messages through the
                        // normal path; it just finds no
                        // pending entry to complete.
                        tokio::time::sleep(HISTORY_FETCH_TIMEOUT).await;
                        let unanswered = pending
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .remove(&session_id)
                            .is_some();
                        if unanswered {
                            events.emit(BackendEvent::HistoryFetchFailed {
                                chat_jid,
                                message: "The phone did not answer the request \
                                          for older messages."
                                    .to_owned(),
                            });
                        }
                    });
                }
                Err(e) => ctx.events.emit(BackendEvent::HistoryFetchFailed {
                    chat_jid,
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::session::{HISTORY_FETCH_TIMEOUT, HISTORY_PAGE_SIZE};

use super::util::error_words;
