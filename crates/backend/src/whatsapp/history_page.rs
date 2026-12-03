//! On-demand history pages: the outcome of a history sync
//! answer and the older-messages command.

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent};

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
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
) -> (u32, bool) {
    use whatsapp_rust::prelude::wa::conversation::EndOfHistoryTransferType;
    // The answering conversation is matched by person, not
    // by exact spelling: a DM's answer can carry the person's
    // LID form while the request named their phone-number
    // JID (or the reverse), and an exact match would read
    // that answer as end-of-history for messages that exist.
    // The identity book resolves the two forms (its pairing
    // maps are exact inverses, so one direction settles it;
    // both are tried so a half-learned pairing still counts);
    // with no mapping known the match is the exact one alone.
    let book = identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(conv) = sync.conversations.iter().find(|c| {
        c.id == chat_jid
            || book.counterpart(&c.id) == Some(chat_jid)
            || book.counterpart(chat_jid) == Some(c.id.as_str())
    }) else {
        return (0, true);
    };
    let added = u32::try_from(conv.messages.len()).unwrap_or(0);
    let marked_complete = matches!(
        conv.end_of_history_transfer_type,
        Some(EndOfHistoryTransferType::CompleteAndNoMoreMessageRemainOnPrimary)
    );
    (added, marked_complete || added == 0)
}

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_history_page(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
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
                                message: format!("Asking the phone for older messages failed: {e}"),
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

#[cfg(test)]
mod tests {
    use super::super::translate::IdentityBook;
    use super::*;

    fn book_knowing_the_pair() -> IdentityBook {
        // The mapping reaches the book the way it does in a
        // session: a payload whose inline contact carries
        // both of the person's forms.
        let mut contact = whatsapp_rust::prelude::wa::InlineContact::default();
        contact.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        contact.lid_jid = Some("57243458396358@lid".to_owned());
        let mut sync = whatsapp_rust::prelude::wa::HistorySync::default();
        sync.inline_contacts = vec![contact];
        IdentityBook::from_sync(&sync)
    }

    fn lid_sync() -> whatsapp_rust::prelude::wa::HistorySync {
        let mut conv = whatsapp_rust::prelude::wa::Conversation::default();
        conv.id = "57243458396358@lid".to_owned();
        conv.messages = vec![whatsapp_rust::prelude::wa::HistorySyncMsg::default()];
        let mut sync = whatsapp_rust::prelude::wa::HistorySync::default();
        sync.conversations = vec![conv];
        sync
    }

    /// Regression (PR #146 N12): an on-demand history answer
    /// whose conversation carries the person's LID form must
    /// count for a request made under their phone-number JID:
    /// the two forms are one person, and reading the answer as
    /// a miss reports end-of-history for messages that exist.
    #[test]
    fn lid_answer_counts_for_a_phone_number_request() {
        let sync = lid_sync();
        let book = std::sync::Mutex::new(book_knowing_the_pair());
        assert_eq!(history_page_outcome(&sync, "6281234567890@s.whatsapp.net", &book), (1, false));
        // The reverse direction resolves the same way, and
        // the exact spelling still matches on its own.
        assert_eq!(history_page_outcome(&sync, "57243458396358@lid", &book), (1, false));
        // With no mapping known the LID answer stays a miss:
        // the fallback is the exact match, never a guess.
        assert_eq!(
            history_page_outcome(
                &sync,
                "6281234567890@s.whatsapp.net",
                &std::sync::Mutex::new(IdentityBook::default())
            ),
            (0, true)
        );
    }
}
