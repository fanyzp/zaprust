//! Reaction store-write coalescing for the message event
//! handlers: how one reaction change's write lands at the
//! archive, inside a batch and outside one. Split out of
//! `messages.rs` under the module fences' successor-swap
//! pattern (see MODULES.md).

use super::*;
use crate::state::App;

/// Lands one reaction summary at the archive: inside a batch
/// the write coalesces into the message's queued row when one
/// exists (retiring any older deferred reaction write for the
/// message, which would otherwise land after the row at the
/// flush and overwrite the newest summary with its stale
/// copy), or into the deferred write for the message (updated
/// in place on a second change); outside a batch it lands
/// directly.
pub(super) fn record_reaction_write(
    app: &mut App,
    chat_jid: &str,
    pid: &str,
    counts: Vec<(String, u32)>,
    mine: Option<String>,
) {
    let chat_jid = chat_jid.to_owned();
    let pid = pid.to_owned();
    if app.session.event_batch.active {
        let mut queued = false;
        for write in &mut app.session.event_batch.store_writes {
            if write.chat_jid == chat_jid && write.id == pid {
                write.reactions = counts.clone();
                write.my_reaction = mine.clone();
                queued = true;
            }
        }
        if queued {
            // The queued row now carries the newest
            // summary; an older deferred reaction
            // write for the same message must not
            // survive to land after it at the flush
            // and overwrite it with its stale copy.
            app.session.event_batch.deferred_writes.retain(|w| {
                !matches!(
                    w,
                    DeferredStoreWrite::SetMessageReactions {
                        chat_jid: c,
                        message_id: m,
                        ..
                    } if *c == chat_jid && *m == pid
                )
            });
        } else {
            // No queued row: the deferred write IS
            // the pending summary, so a second
            // change in the same batch updates it in
            // place instead of queueing a second,
            // older write behind it.
            let mut deferred = false;
            for write in &mut app.session.event_batch.deferred_writes {
                if let DeferredStoreWrite::SetMessageReactions {
                    chat_jid: c,
                    message_id: m,
                    reactions,
                    my_reaction,
                } = write
                {
                    if *c == chat_jid && *m == pid {
                        *reactions = counts.clone();
                        *my_reaction = mine.clone();
                        deferred = true;
                    }
                }
            }
            if !deferred {
                app.session.event_batch.deferred_writes.push(
                    DeferredStoreWrite::SetMessageReactions {
                        chat_jid: chat_jid.clone(),
                        message_id: pid.clone(),
                        reactions: counts,
                        my_reaction: mine,
                    },
                );
            }
        }
    } else if let Some(store) = app.session.live.as_ref().and_then(|s| s.store.as_ref()) {
        let _ = store.set_message_reactions(&chat_jid, &pid, &counts, mine.as_deref());
    }
}
