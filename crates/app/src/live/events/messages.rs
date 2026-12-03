//! Message event handlers: upserts, receipts, reactions, edits, revokes, media bytes, history pages, and status posts.

use super::*;
use crate::state::App;

mod landing;

/// Applies one event of this family to the app. Returns the
/// event back when it belongs to another family; the sets are
/// disjoint and together cover every `BackendEvent` variant
/// (see `super::App::apply_event`).
pub(super) fn try_apply(
    app: &mut App,
    ctx: &egui::Context,
    event: BackendEvent,
) -> Option<BackendEvent> {
    match event {
        BackendEvent::MessageUpsert(msg) => {
            // Applying an upsert never triggers a network
            // fetch: a link preview renders only when the
            // sender's client attached one to the message.
            app.apply_message_upsert(&msg);
        }
        BackendEvent::MessageSent { chat_jid, message_id } => {
            app.apply_message_sent(&chat_jid, &message_id);
        }
        BackendEvent::MessageSendFailed { chat_jid, message_id, failure } => {
            // The failure binds to the named chat's echo for
            // the named protocol ID alone (see
            // `fail_chat_sending_echo`); sends in flight to
            // other chats are untouched. A failed TEXT echo
            // also gives its body back to that chat's
            // composer draft, the one place the text still
            // exists once the composer has cleared it, but
            // only into an empty draft. The notice wording
            // is the app's own, built from the structured
            // kind (see `send_failure_message`); the backend
            // sent no text with this event.
            if let Some(failed) = app.fail_chat_sending_echo(&chat_jid, &message_id) {
                if matches!(failed.kind, MessageKind::Text) {
                    app.restore_failed_text_draft(jid_id(&chat_jid), &failed.body);
                }
            }
            app.shell.notice = Some(Notice::error(send_failure_message(failure)));
        }
        BackendEvent::Receipt { chat_jid, message_ids, kind, at, actor }
            if chat_jid == STATUS_BROADCAST_JID =>
        {
            // A receipt addressed to the status broadcast
            // is a status view signal, not a chat receipt:
            // a read names a viewer of one of my statuses,
            // a read-self is my own view from another
            // device. Neither names a chat message, so the
            // generic receipt path (delivery ticks, the
            // receipt log, unread adoption) must not see
            // them; `apply_status_receipt` files both and
            // answers neither.
            app.apply_status_receipt(&message_ids, kind, actor.as_deref(), at);
        }
        BackendEvent::Receipt { chat_jid, message_ids, kind, at, actor } => {
            // An oversized receipt applies in chunks of the
            // per-frame event cap
            // `split_receipt_ids`): the remainder re-queues at
            // the front of the queue as the same receipt
            // continued, so it lands before any newer event
            // and the drain's budget check runs between
            // chunks. Receipt semantics per ID are unchanged;
            // only the scheduling is split.
            let (message_ids, remainder) = split_receipt_ids(message_ids, MAX_EVENTS_PER_FRAME);
            if !remainder.is_empty() {
                app.session.event_queue.push_front(BackendEvent::Receipt {
                    chat_jid: chat_jid.clone(),
                    message_ids: remainder,
                    kind,
                    at,
                    actor: actor.clone(),
                });
            }
            let chat_id = jid_id(&chat_jid);
            // A self receipt reports the account holder
            // reading on another device: its named incoming
            // messages are adopted as read below (the unread
            // adoption), and the group cap does not apply to
            // it, because the actor is the account itself,
            // not one member among many.
            let self_receipt = matches!(kind, ReceiptKind::ReadSelf | ReceiptKind::PlayedSelf);
            for pid in &message_ids {
                let mid = message_id(&chat_jid, pid);
                let mut delivery = match kind {
                    ReceiptKind::Sent => Delivery::Sent,
                    ReceiptKind::Delivered => Delivery::Delivered,
                    ReceiptKind::Read
                    | ReceiptKind::ReadSelf
                    | ReceiptKind::Played
                    | ReceiptKind::PlayedSelf => Delivery::Read,
                };
                // Group correctness: one member's receipt is
                // not everyone's. A named actor's Read in a
                // group advances the ticks to Delivered at
                // most; Read in a group is the aggregate the
                // library reports without a single actor.
                let is_group = app
                    .chatlist
                    .chats
                    .iter()
                    .find(|c| c.id == chat_id)
                    .is_some_and(|c| c.kind == core::model::ChatKind::Group);
                if is_group && !self_receipt && actor.is_some() && delivery == Delivery::Read {
                    delivery = Delivery::Delivered;
                }
                // First sight of this message's history:
                // record the insertion order the size cap
                // prunes by.
                if !app.session.receipt_log.contains_key(&mid) {
                    app.session.receipt_log_order.push_back(mid);
                }
                let log = app.session.receipt_log.entry(mid).or_default();
                log.push((kind, fmt_time(at)));
                // The receipt log only feeds the message-info
                // popover; keep it bounded.
                if log.len() > 32 {
                    log.drain(..log.len() - 32);
                }
                app.prune_receipt_log();
                let mut applied = false;
                // The fallback bind below, when it fires:
                // (position, old local ID) of the echo it
                // bound, so the position index can follow the
                // bind once the vec borrow ends.
                let mut bound_echo: Option<(usize, u64)> = None;
                if let Some(session) = &mut app.session.live {
                    // The receipt names one message: find it
                    // through the position index instead of
                    // scanning the chat's whole vec per ID
                    let pos = session.message_position(chat_id, mid);
                    if let Some(entry) = session.messages.get_mut(&chat_id) {
                        if let Some(pos) = pos {
                            let (_, m) = &mut entry[pos];
                            if m.delivery.is_some() {
                                // Receipts only move forward.
                                let rank = |d: Delivery| match d {
                                    Delivery::Failed | Delivery::Sending => 0,
                                    Delivery::Sent => 1,
                                    Delivery::Delivered => 2,
                                    Delivery::Read => 3,
                                };
                                if m.delivery.is_some_and(|cur| rank(delivery) > rank(cur)) {
                                    m.delivery = Some(delivery);
                                    if app.session.event_batch.active {
                                        app.session
                                            .event_batch
                                            .record_delivery(mid, backend_delivery(delivery));
                                    }
                                }
                                applied = true;
                            }
                        }
                        // The echo bind below is only for a
                        // message this session has never
                        // filed: a protocol ID the session
                        // already knows (every upsert and
                        // archive seed records one) whose row
                        // is absent was filed and later left
                        // the mirror (retention trim, delete,
                        // expiry), and binding a fresh pending
                        // echo to its receipt would move the
                        // echo onto the wrong message.
                        if !applied && !app.session.protocol_ids.contains_key(&mid) {
                            // The library does not always upsert our
                            // own sends back, so the local echo (a
                            // Sending clock with no protocol id) would
                            // stay pending forever. Retire the oldest
                            // pending echo of this chat and bind it to
                            // the protocol id the receipt names.
                            let rank = |d: Delivery| match d {
                                Delivery::Failed | Delivery::Sending => 0,
                                Delivery::Sent => 1,
                                Delivery::Delivered => 2,
                                Delivery::Read => 3,
                            };
                            // Enumerate positions, not just
                            // rows: the index entry has to
                            // follow this bind to the protocol
                            // ID.
                            // The candidate must be accounted
                            // for by time as well: a receipt
                            // cannot confirm a send that had
                            // not happened when the receipt was
                            // issued, so an echo newer than the
                            // receipt is never its target. (A
                            // receipt for a foreign-device send
                            // whose upsert has not landed yet
                            // names a message this session did
                            // not send at that earlier time, and
                            // binding it would move this later
                            // echo onto the wrong message.)
                            let echo_pos = entry
                                .iter()
                                .enumerate()
                                .filter(|(_, row)| {
                                    row.1.delivery == Some(Delivery::Sending)
                                        && row.1.is_mine()
                                        && row.0 <= at
                                })
                                .min_by_key(|(_, row)| row.0)
                                .map(|(pos, _)| pos);
                            if let Some(pos) = echo_pos {
                                let echo = &mut entry[pos].1;
                                let old_id = echo.id;
                                if rank(delivery) > rank(Delivery::Sending) {
                                    echo.delivery = Some(delivery);
                                }
                                if echo.time == "…" {
                                    echo.time = fmt_time(at);
                                }
                                echo.id = mid;
                                bound_echo = Some((pos, old_id));
                                app.session.protocol_ids.insert(mid, pid.clone());
                                if app.session.event_batch.active {
                                    app.session
                                        .event_batch
                                        .record_delivery(mid, backend_delivery(delivery));
                                }
                            }
                        }
                    }
                    if let Some((pos, old_id)) = bound_echo {
                        session.reindex_message_id(chat_id, pos, old_id, mid);
                        if old_id != mid {
                            if let Some((ts, id, jid)) =
                                app.chatlist.preview_sources.get(&chat_id).cloned()
                            {
                                if id == old_id {
                                    app.chatlist.preview_sources.insert(chat_id, (ts, mid, jid));
                                }
                            }
                        }
                    }
                }
                // A receipt is confirmation evidence too: if
                // a Failed echo bound to this ID still sits
                // under a synthetic ID next to the confirmed
                // row this receipt just advanced, the two are
                // one message and the echo collapses into it.
                app.collapse_failed_echo(chat_id, pid, mid);
            }
            // Persist the advanced state: ticks are synced
            // state, and a restart must not lose a Read the
            // receipts already proved. Inside a batch the
            // writes queue and land in one transaction at
            // the flush instead of one commit per ID
            if let Some(session) = &app.session.live {
                if session.store.is_some() {
                    let state = match kind {
                        ReceiptKind::Sent => backend::DeliveryState::Sent,
                        ReceiptKind::Delivered | ReceiptKind::Played | ReceiptKind::PlayedSelf => {
                            backend::DeliveryState::Delivered
                        }
                        ReceiptKind::Read | ReceiptKind::ReadSelf => backend::DeliveryState::Read,
                    };
                    let group_named_actor = !self_receipt
                        && actor.is_some()
                        && app
                            .chatlist
                            .chats
                            .iter()
                            .find(|c| c.id == chat_id)
                            .is_some_and(|c| c.kind == core::model::ChatKind::Group);
                    let state = if group_named_actor && state == backend::DeliveryState::Read {
                        backend::DeliveryState::Delivered
                    } else {
                        state
                    };
                    if app.session.event_batch.active {
                        for pid in &message_ids {
                            app.session.event_batch.delivery_writes.push((
                                chat_jid.clone(),
                                pid.clone(),
                                state,
                            ));
                        }
                    } else if let Some(store) = &session.store {
                        for pid in &message_ids {
                            let _ = store.set_message_delivery(&chat_jid, pid, state);
                        }
                    }
                }
            }
            // The chat row paints its ticks from
            // preview_delivery alone, and no paired
            // upsert follows a receipt: when the receipt
            // advanced the preview's source message, the
            // row's ticks follow the mirror.
            // Cold fill the memo the way the upsert's preview
            // judgment does: an archive refresh removed it and
            // a paging refill restored the mirror row without
            // restoring the memo, so without this it never runs.
            if !app.chatlist.preview_sources.contains_key(&chat_id) {
                let cold = app
                    .session
                    .live
                    .as_ref()
                    .and_then(|session| session.messages.get(&chat_id))
                    .and_then(|rows| {
                        rows.iter().max_by_key(|(ts, _)| *ts).map(|(ts, m)| (*ts, m.id))
                    });
                if let Some((ts, id)) = cold {
                    let jid = app.session.sender_jids.get(&id).cloned();
                    app.chatlist.preview_sources.insert(chat_id, (ts, id, jid));
                }
            }
            if let Some((_, source, _)) = app.chatlist.preview_sources.get(&chat_id).cloned() {
                if message_ids.iter().any(|pid| message_id(&chat_jid, pid) == source) {
                    let delivery = app
                        .session
                        .live
                        .as_ref()
                        .and_then(|session| session.messages.get(&chat_id))
                        .and_then(|rows| rows.iter().find(|(_, m)| m.id == source))
                        .and_then(|(_, m)| m.delivery);
                    let mut changed = false;
                    if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                        if chat.preview_mine && chat.preview_delivery != delivery {
                            chat.preview_delivery = delivery;
                            changed = true;
                        }
                    }
                    if changed {
                        app.persist_chat_row(chat_id);
                    }
                }
            }
            // A self receipt's real payload is the unread
            // adoption: the named incoming messages were
            // read on another device, so they leave the
            // pending receipt queue and the badge. Nothing
            // is sent back (the other device already sent
            // the receipts the sender will ever see).
            if self_receipt {
                app.apply_self_read_receipt(chat_id, &message_ids);
            }
            if app.chatlist.selected_chat == chat_id {
                app.sync_conversation();
            }
        }
        BackendEvent::ReactionUpdate { chat_jid, message_id: pid, actor, emoji } => {
            // A reaction addressed to the status
            // broadcast belongs to a status in the
            // Updates feed, not to a chat message.
            if chat_jid == STATUS_BROADCAST_JID {
                app.apply_status_reaction(&pid, &actor, &emoji);
            } else {
                let chat_id = jid_id(&chat_jid);
                let mid = message_id(&chat_jid, &pid);
                let key = format!("{chat_id}:{mid}");
                if actor == "Me" {
                    // The server has spoken for my reaction: any
                    // optimistic change awaiting settlement is
                    // confirmed by this report, whatever it says.
                    app.conversation.pending_reactions.remove(&mid);
                    if emoji.is_empty() {
                        app.conversation.my_reactions.remove(&mid);
                    } else {
                        app.conversation.my_reactions.insert(mid, emoji.clone());
                    }
                }
                {
                    let actors = app.conversation.reaction_actors.entry(key.clone()).or_default();
                    if emoji.is_empty() {
                        actors.remove(&actor);
                    } else {
                        actors.insert(actor.clone(), emoji.clone());
                    }
                    let counts = count_reactions(actors);
                    if let Some(entry) =
                        app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
                    {
                        for (_, m) in entry.iter_mut() {
                            if m.id == mid {
                                m.reactions = counts.clone();
                            }
                        }
                    }
                    if counts.is_empty() {
                        // The last actor removed their reaction:
                        // the entry itself goes too, so the map
                        // holds only messages with live reactions
                        // instead of an empty set per message ever
                        // reacted to.
                        app.conversation.reaction_actors.remove(&key);
                    }
                }
                // The archive learns the summary too:
                // reactions arrive only as these updates and
                // no message upsert carries them, so without
                // this write a restart reloads the message
                // reaction-free. A copy of the message still
                // queued in the active batch takes the summary
                // so the flush writes it with the row; with no
                // copy queued the write defers to the flush
                // (the message's own upsert may still land in
                // this batch); outside a batch it lands
                // directly.
                let counts = app
                    .conversation
                    .reaction_actors
                    .get(&key)
                    .map(count_reactions)
                    .unwrap_or_default();
                let mine = app.conversation.my_reactions.get(&mid).cloned();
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
                } else if let Some(store) = app.session.live.as_ref().and_then(|s| s.store.as_ref())
                {
                    let _ = store.set_message_reactions(&chat_jid, &pid, &counts, mine.as_deref());
                }
                if app.chatlist.selected_chat == chat_id {
                    app.sync_conversation();
                }
            }
        }
        BackendEvent::ReactionFailed { chat_jid, message_id: pid, message } => {
            // A failed reaction to a status rolls the
            // status's optimistic reaction back, in the
            // viewer, not a chat message's.
            if chat_jid == STATUS_BROADCAST_JID {
                app.apply_status_reaction_failed(&pid, &message);
            } else {
                let chat_id = jid_id(&chat_jid);
                let mid = message_id(&chat_jid, &pid);
                // Same display treatment as the generic error
                // path: backend text can embed server-supplied
                // strings, so it is scrubbed before it can reach
                // the notice banner.
                let message = core::crash::scrub_for_display(&message);
                tracing::warn!("reaction failed: {message}");
                if let Some(previous) = app.conversation.pending_reactions.remove(&mid) {
                    // The change never reached the server: put my
                    // reaction back to what it was before it, in
                    // the picker state and in the actor-derived
                    // counts alike.
                    match &previous {
                        Some(emoji) => {
                            app.conversation.my_reactions.insert(mid, emoji.clone());
                        }
                        None => {
                            app.conversation.my_reactions.remove(&mid);
                        }
                    }
                    app.apply_my_reaction_to_actors(chat_id, mid, previous.as_deref());
                }
                app.shell.notice = Some(Notice::error(human_error(&message)));
            }
        }
        BackendEvent::StarFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // Same display treatment as the generic error
            // path: backend text can embed server-supplied
            // strings, so it is scrubbed before it can reach
            // the notice banner.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("star failed: {message}");
            if let Some(previous) = app.conversation.pending_stars.remove(&mid) {
                // The change never reached the server: put
                // the star back to what it was before it,
                // through the same adoption path a server
                // report takes.
                app.apply_star_changed(chat_id, mid, &pid, previous);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::PinFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // Scrubbed before display, like the star path
            // above and the generic error path.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("pin failed: {message}");
            if let Some(previous) = app.conversation.pending_pins.remove(&mid) {
                // The change never reached the server: put
                // the pin back to what it was before it.
                app.apply_pin_restored(chat_id, mid, &pid, previous);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MessageKept { chat_jid, message_id: pid, kept } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            app.apply_keep_changed(chat_id, mid, &pid, kept);
        }
        BackendEvent::KeepFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // Scrubbed before display, like the star and pin
            // failure paths above.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("keep failed: {message}");
            if let Some(previous) = app.conversation.pending_keeps.remove(&mid) {
                // The change never reached the server: put
                // the kept state back to what it was.
                app.apply_keep_changed(chat_id, mid, &pid, previous);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::PollVoteFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // Scrubbed before display, like the star and pin
            // failure paths above.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("poll vote failed: {message}");
            if let Some(previous) = app.conversation.pending_poll_votes.remove(&mid) {
                // The vote never reached the server: re-apply
                // the selection it replaced as my ballot,
                // which recomputes the tally back in the
                // mirror and the archive alike, then bring
                // the open conversation's copy with it.
                app.apply_poll_vote(&chat_jid, &pid, "", true, &previous);
                app.sync_poll_from_mirror(chat_id, mid);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::EditMessageFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("edit failed: {message}");
            if let Some((body, edited)) = app.conversation.pending_edits.remove(&mid) {
                // The edit never reached the server: the
                // message keeps its previous body, in the
                // session mirror and the open view alike.
                if let Some(entry) =
                    app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
                {
                    for (_, m) in entry.iter_mut() {
                        if m.id == mid {
                            m.body = body.clone();
                            m.edited = edited;
                        }
                    }
                }
                if app.chatlist.selected_chat == chat_id {
                    app.sync_conversation();
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::RevokeMessageFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("revoke failed: {message}");
            if let Some(previous) = app.conversation.pending_revokes.remove(&mid) {
                // The revoke never reached the server: the
                // message is not deleted for anyone, so its
                // deleted flag goes back to what it was.
                if let Some(entry) =
                    app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
                {
                    for (_, m) in entry.iter_mut() {
                        if m.id == mid {
                            m.deleted = previous;
                        }
                    }
                }
                if app.chatlist.selected_chat == chat_id {
                    app.sync_conversation();
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::DeleteForMeFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("delete for me failed: {message}");
            if let Some((snap_chat, row, flags)) =
                app.conversation.pending_delete_for_me.remove(&mid)
            {
                // The delete never reached the server: the
                // message is still the account's, so its
                // archived row goes back and the mirror
                // re-adopts it.
                if snap_chat == chat_id {
                    app.restore_deleted_for_me(chat_id, &row, flags);
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::SpamReported { chat_jid } => {
            let chat_id = jid_id(&chat_jid);
            let name = app
                .chatlist
                .chats
                .iter()
                .find(|c| c.id == chat_id)
                .map(|c| c.title.clone())
                .unwrap_or_default();
            app.shell.notice =
                Some(Notice::info(format!("{} {}", crate::i18n::t("notice.report_sent"), name)));
        }
        BackendEvent::SpamReportFailed { message } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("spam report failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::StatusPosted { text, message_id } => {
            app.apply_status_posted(text, message_id);
        }
        BackendEvent::StatusMediaPosted { status } => {
            app.apply_status_media_posted(*status);
        }
        BackendEvent::StatusPostFailed { message } => {
            app.apply_status_post_failed(message);
        }
        BackendEvent::StatusReceived { status } => {
            app.apply_status_received(*status);
        }
        BackendEvent::StatusDeleted { message_id } => {
            app.apply_status_deleted(&message_id);
        }
        BackendEvent::StatusDeleteFailed { message_id, message } => {
            app.apply_status_delete_failed(&message_id, message);
        }
        BackendEvent::PollVote { chat_jid, message_id: pid, voter_jid, from_me, selected } => {
            if from_me {
                // My own vote reported back settles the
                // pending change it confirms.
                let mid = message_id(&chat_jid, &pid);
                app.conversation.pending_poll_votes.remove(&mid);
            }
            app.apply_poll_vote(&chat_jid, &pid, &voter_jid, from_me, &selected);
        }
        BackendEvent::EventResponse {
            chat_jid,
            message_id: pid,
            responder_jid,
            from_me,
            response,
            ..
        } => {
            if from_me {
                // My own answer reported back settles the
                // pending change it confirms.
                let mid = message_id(&chat_jid, &pid);
                app.conversation.pending_event_rsvps.remove(&mid);
            }
            app.apply_event_response(&chat_jid, &pid, &responder_jid, from_me, response);
        }
        BackendEvent::EventRespondFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // Scrubbed before display, like the poll vote
            // failure path above.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("event response failed: {message}");
            if let Some(previous) = app.conversation.pending_event_rsvps.remove(&mid) {
                // The answer never reached the server: put
                // my previous answer back (or clear mine
                // when there was none), which recomputes
                // the tally in the mirror and the archive
                // alike. With no previous answer there is
                // nothing to re-apply: the optimistic count
                // came from my answer alone, so restore the
                // event from the archive copy instead.
                match previous {
                    Some(prev) => {
                        app.apply_event_response(&chat_jid, &pid, "", true, prev);
                    }
                    None => {
                        app.apply_event_retraction(&chat_jid, &pid);
                    }
                }
                app.sync_event_from_mirror(chat_id, mid);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::EventEdited {
            chat_jid,
            message_id: pid,
            name,
            description,
            start_time,
            end_time,
            location,
            join_link,
            scheduled_call,
            extra_guests,
            canceled,
        } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            // An edit echo for my own event settles the
            // oldest pending edit it confirms; a later
            // edit of the same event still in flight keeps
            // its own snapshot queued behind it.
            let settled_empty = app.conversation.pending_event_edits.get_mut(&mid).map(|queue| {
                queue.pop_front();
                queue.is_empty()
            });
            if settled_empty == Some(true) {
                app.conversation.pending_event_edits.remove(&mid);
            }
            app.apply_event_edit(
                &chat_jid,
                &pid,
                chat_id,
                mid,
                core::model::MessageKind::Event {
                    name,
                    description,
                    start_time,
                    end_time,
                    location,
                    join_link,
                    scheduled_call,
                    extra_guests,
                    canceled,
                    my_rsvp: None,
                    going: 0,
                    maybe: 0,
                    not_going: 0,
                },
            );
        }
        BackendEvent::EventEditFailed { chat_jid, message_id: pid, message } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("event edit failed: {message}");
            // The failure answers the oldest edit still in
            // flight: pop its snapshot. While a newer edit
            // is still queued, this edit's fields never
            // became the settled state, so nothing is
            // re-applied yet: the popped snapshot splices
            // into the next entry, whose own settlement
            // then rolls back to it. Only the last entry's
            // failure re-applies its snapshot.
            let mut rollback = None;
            let mut drained = false;
            if let Some(queue) = app.conversation.pending_event_edits.get_mut(&mid) {
                if let Some(previous) = queue.pop_front() {
                    match queue.front_mut() {
                        Some(next) => *next = previous,
                        None => rollback = Some(previous),
                    }
                }
                drained = queue.is_empty();
            }
            if drained {
                app.conversation.pending_event_edits.remove(&mid);
            }
            if let Some(previous) = rollback {
                // The edit never reached the server: the
                // event keeps its previous fields, in the
                // session mirror and the open view alike.
                app.apply_event_edit(&chat_jid, &pid, chat_id, mid, previous);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MessageEdited { chat_jid, message_id: pid, new_body } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            app.conversation.pending_edits.remove(&mid);
            let mut mirrored = false;
            if let Some(entry) =
                app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
            {
                for (_, m) in entry.iter_mut() {
                    if m.id == mid {
                        m.body = new_body.clone();
                        m.edited = true;
                        if m.kind == core::model::MessageKind::Unavailable {
                            // A decryptable edit is the
                            // message's content arriving at
                            // last: the placeholder heals
                            // into the text message it is.
                            m.kind = core::model::MessageKind::Text;
                        }
                        mirrored = true;
                    }
                }
            }
            // The edit is persisted with the mirror: a
            // copy of the message still queued in the
            // active batch takes the new body so the flush
            // cannot cement the pre-edit snapshot, and an
            // already-archived row is updated in place,
            // or by a deferred write when a batch is
            // active and no copy is queued. Without this
            // the archive keeps the pre-edit body and a
            // restart silently reverts the edit.
            let mut queued = false;
            if app.session.event_batch.active {
                for write in &mut app.session.event_batch.store_writes {
                    if write.chat_jid == chat_jid && write.id == pid {
                        write.body = new_body.clone();
                        write.edited = true;
                        if write.kind == backend::LiveMessageKind::Unavailable {
                            write.kind = backend::LiveMessageKind::Text;
                        }
                        queued = true;
                    }
                }
            }
            if !queued {
                if app.session.event_batch.active {
                    // Same deferral as an event edit's
                    // fields: the message's own upsert may
                    // still be queued in this batch, so the
                    // body write lands at the flush, which
                    // then recomputes the preview from the
                    // archive under the same content rule
                    // as the event path.
                    app.session.event_batch.deferred_writes.push(
                        DeferredStoreWrite::SetMessageBody {
                            chat_jid: chat_jid.clone(),
                            message_id: pid.clone(),
                            body: new_body.clone(),
                        },
                    );
                } else {
                    let mut body_write_error = None;
                    if let Some(store) = app.session.live.as_ref().and_then(|s| s.store.as_ref()) {
                        if let Err(error) = store.set_message_body(&chat_jid, &pid, &new_body) {
                            body_write_error = Some(error);
                        }
                    }
                    if let Some(error) = body_write_error {
                        app.surface_archive_write_failure(&error);
                    }
                }
            }
            // The chat row's preview is the newest
            // message's body: an edit of that message
            // moves the preview in the mirror and the
            // archive, or the list keeps showing the
            // pre-edit text after a restart.
            if mirrored {
                app.refresh_preview_from_mirror(chat_id);
            } else if !queued {
                // An edit for a message beyond the
                // mirror: outside a batch the archive
                // write above already landed, so a chat
                // the mirror holds no row for takes its
                // preview from the archive's newest row,
                // the same fallback removals use. Inside
                // a batch the write is deferred, so the
                // archive still carries the pre-edit
                // body: the flush's recompute, not this
                // refresh, moves the preview.
                let mirror_empty = app
                    .session
                    .live
                    .as_ref()
                    .and_then(|s| s.messages.get(&chat_id))
                    .is_none_or(|msgs| msgs.is_empty());
                if mirror_empty && !app.session.event_batch.active {
                    app.refresh_preview_from_archive(chat_id);
                }
            }
            if app.chatlist.selected_chat == chat_id {
                app.sync_conversation();
            }
        }
        BackendEvent::MessageRevoked { chat_jid, message_id: pid } => {
            if chat_jid == STATUS_BROADCAST_JID {
                // A status revoke (my own delete landing, or
                // an author deleting their post): the status
                // leaves the feed or My Status.
                app.apply_status_revoked(&pid);
            } else {
                let chat_id = jid_id(&chat_jid);
                let mid = message_id(&chat_jid, &pid);
                app.conversation.pending_revokes.remove(&mid);
                app.apply_revoke(chat_id, &chat_jid, mid, &pid);
            }
        }
        // Channels (parity P5): metadata, discovery,
        // membership, history pagination state, live
        // counters, and the typed settle/rollback pairs of
        // design standard section 27. Successes land as
        // state changes the surface already shows; failures
        // surface where the action was attempted (the
        // panel notice, the create form, or the banner).
        BackendEvent::DisappearingChanged { chat_jid, duration_secs } => {
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_timers.remove(&chat_id);
            app.apply_disappearing_changed(chat_id, duration_secs);
        }
        BackendEvent::MessagePinChanged { chat_jid, message_id: pid, pinned } => {
            app.apply_server_pin_changed(&chat_jid, &pid, pinned);
        }
        BackendEvent::DisappearingTimerFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("disappearing timer failed: {message}");
            if let Some(previous) = app.conversation.pending_timers.remove(&chat_id) {
                // The change never reached the server: the
                // previous timer goes back quietly, with no
                // new in-stream announcement (the one the
                // optimistic apply posted was the failure's
                // own; the error notice below is its
                // correction).
                app.set_ephemeral_state(chat_id, previous);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::DefaultDisappearingTimerChanged { duration_secs } => {
            app.apply_default_disappearing_timer(duration_secs);
        }
        BackendEvent::MuteChanged { chat_jid, muted, mute_until } => {
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_chat_actions.remove(&(chat_id, "mute"));
            app.apply_mute_changed(chat_id, muted, mute_until);
            app.note_sync_finishing_patch();
        }
        BackendEvent::StatusMuteChanged { author_jid, muted } => {
            // The account's status mute state for one
            // author, from another device or a full sync:
            // the feed's muted mirror adopts it and nothing
            // is sent back.
            app.apply_status_mute_changed(&author_jid, muted);
        }
        BackendEvent::PinChanged { chat_jid, pinned } => {
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_chat_actions.remove(&(chat_id, "pin"));
            app.apply_pin_changed(chat_id, pinned);
            app.note_sync_finishing_patch();
        }
        BackendEvent::ArchiveChanged { chat_jid, archived } => {
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_chat_actions.remove(&(chat_id, "archive"));
            app.apply_archive_changed(chat_id, archived);
            app.note_sync_finishing_patch();
        }
        BackendEvent::LockChanged { chat_jid, locked } => {
            // The account's lock state for this chat, from
            // the lock action's own echo or from another
            // device: authoritative over the upsert mirror,
            // and the confirming report for a pending lock
            // action of our own (section 27).
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_lock_actions.remove(&chat_id);
            app.apply_lock_changed(chat_id, locked);
        }
        BackendEvent::StarChanged { chat_jid, message_id: pid, starred } => {
            app.stamp_sync_activity();
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            app.apply_star_changed(chat_id, mid, &pid, starred);
            app.note_sync_finishing_patch();
        }
        BackendEvent::ChatReadChanged { chat_jid, read, unread_count } => {
            app.stamp_sync_activity();
            let chat_id = jid_id(&chat_jid);
            app.conversation.pending_unread.remove(&chat_id);
            app.apply_chat_read_changed(chat_id, read, unread_count);
            app.note_sync_finishing_patch();
        }
        BackendEvent::ChatDeleted { chat_jid } => {
            let chat_id = jid_id(&chat_jid);
            if app.conversation.pending_chat_deletes.remove(&chat_id) {
                // My own delete, confirmed: its Busy notice
                // has done its work.
                app.clear_busy_notice();
            }
            // A deletion of a chat the roster actually holds
            // is a roster change; deleting one it
            // never held changes nothing.
            let was_present = app.chatlist.chats.iter().any(|c| c.id == chat_id);
            // The chat's in-flight downloads are untracked
            // with it, so a landing that arrives afterwards
            // reads as the deleted chat's (see landing).
            landing::untrack_downloads_for_chat(app, chat_id);
            app.apply_chat_deleted(chat_id, &chat_jid);
            // The removal shifted every row after the deleted
            // chat: rebuild the position map from the list as
            // it now stands.
            if let Some(session) = &mut app.session.live {
                session.rebuild_chat_positions(&app.chatlist.chats);
                if was_present {
                    session.note_roster_change();
                }
            }
        }
        BackendEvent::ChatCleared { chat_jid, delete_starred, last_message_timestamp } => {
            let chat_id = jid_id(&chat_jid);
            if app.conversation.pending_clears.remove(&chat_id).is_some() {
                app.clear_busy_notice();
            }
            app.apply_chat_cleared(chat_id, &chat_jid, delete_starred, last_message_timestamp);
        }
        BackendEvent::MessageDeletedForMe { chat_jid, message_id: pid } => {
            let chat_id = jid_id(&chat_jid);
            let mid = message_id(&chat_jid, &pid);
            app.conversation.pending_delete_for_me.remove(&mid);
            app.apply_message_deleted_for_me(chat_id, &chat_jid, mid, &pid);
        }
        BackendEvent::ChatActionFailed { chat_jid, action, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("chat action failed: {message}");
            let group = match action {
                backend::ChatAction::Archive | backend::ChatAction::Unarchive => "archive",
                backend::ChatAction::Pin | backend::ChatAction::Unpin => "pin",
                backend::ChatAction::Mute
                | backend::ChatAction::MuteUntil(_)
                | backend::ChatAction::Unmute => "mute",
                backend::ChatAction::Lock | backend::ChatAction::Unlock => "lock",
            };
            if group == "lock" {
                if let Some(was_locked) = app.conversation.pending_lock_actions.remove(&chat_id) {
                    // The lock change never reached the
                    // server: the flag goes back to its
                    // snapshot, in the mirror and the
                    // archive alike.
                    app.restore_lock_action(chat_id, was_locked);
                }
            } else if let Some(snapshot) =
                app.conversation.pending_chat_actions.remove(&(chat_id, group))
            {
                // The action never reached the server: the
                // fields it owns go back to the snapshot, in
                // the mirror and the archive alike.
                app.restore_chat_action(chat_id, group, snapshot);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ClearChatFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("clear chat failed: {message}");
            // Nothing was staged locally for this command,
            // so there is nothing to restore: the pending
            // entry and its Busy notice are all that go.
            app.conversation.pending_clears.remove(&chat_id);
            app.clear_busy_notice();
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::DeleteChatFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("delete chat failed: {message}");
            app.conversation.pending_chat_deletes.remove(&chat_id);
            app.clear_busy_notice();
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MarkReadFailed { message, .. } => {
            // The chat stays read here (the read really
            // happened in this app); only the sync to the
            // account's other devices failed, so there is
            // nothing to roll back, just the notice.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("mark read failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MarkUnreadFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("mark unread failed: {message}");
            if let Some(previous) = app.conversation.pending_unread.remove(&chat_id) {
                // Undo only the unread state the failed mark
                // itself introduced: the mark raised a read
                // chat's count from `previous` to
                // max(previous, 1), and anything above that in
                // the current count arrived while the mark was
                // pending and is not the mark's to roll back.
                let current = app
                    .chatlist
                    .chats
                    .iter()
                    .find(|c| c.id == chat_id)
                    .map_or(0, |c| c.unread);
                let introduced = previous.max(1) - previous;
                let target = current.saturating_sub(introduced);
                if target == 0 {
                    app.apply_chat_read_changed(chat_id, true, 0);
                } else {
                    app.apply_chat_read_changed(chat_id, false, target);
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::BlockFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("block failed: {message}");
            if let Some(previous) = app.conversation.pending_blocks.remove(&chat_id) {
                // The toggle never reached the server: the
                // set (and its persisted copy) goes back.
                if previous {
                    app.session.blocked_chats.insert(chat_id);
                } else {
                    app.session.blocked_chats.remove(&chat_id);
                }
                app.persist_blocked_chats();
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MediaSaved { chat_jid, message_id: pid, path } => {
            let mid = message_id(&chat_jid, &pid);
            // The sweep reads the in-flight set, so it asks
            // before the entry below is removed.
            let deleted = landing::sweep_if_chat_deleted(app, &chat_jid, &pid, mid);
            // The download is done: its chip stops spinning.
            app.media.downloads.remove(&mid);
            if !deleted {
                landing::settle_media_saved(app, mid, path);
            }
        }
        BackendEvent::PhotoBytes { chat_jid, message_id: pid, bytes } => {
            // The fetched bytes become the message's texture:
            // from here on its bubble, album cell and viewer
            // paint the photo itself. Bytes that do not decode
            // are a failed fetch, never a reason to substitute
            // another image.
            let mid = message_id(&chat_jid, &pid);
            // A ZIP export waiting on this photo keeps its
            // own copy of the bytes (section 25).
            app.zip_collect_bytes(mid, ZipKind::Photo, bytes.clone());
            match crate::media::decode_photo(ctx, &bytes) {
                Some(tex) => {
                    app.media.textures.insert(mid, tex);
                    app.media.photo_fetch.remove(&mid);
                }
                None => {
                    app.media.photo_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
                }
            }
        }
        BackendEvent::PhotoFetchFailed { chat_jid, message_id: pid, message } => {
            let mid = message_id(&chat_jid, &pid);
            app.zip_collect_missing(mid, Some(ZipKind::Photo), message);
            // Only a fetch still in flight can fail; a late
            // failure must not clobber a photo that has since
            // landed.
            if app.media.photo_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
                app.media.photo_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
            }
        }
        BackendEvent::StickerBytes { chat_jid, message_id: pid, bytes } => {
            // A sticker's fetched bytes become its texture,
            // the same landing as a photo's.
            let mid = message_id(&chat_jid, &pid);
            app.zip_collect_bytes(mid, ZipKind::Sticker, bytes.clone());
            match crate::media::decode_photo(ctx, &bytes) {
                Some(tex) => {
                    app.media.textures.insert(mid, tex);
                    app.media.sticker_fetch.remove(&mid);
                    // A view-once sticker's view is spent
                    // by its bytes actually landing as a
                    // paintable picture: the opened state is
                    // recorded and the archived reference
                    // dropped, so the sticker cannot be
                    // fetched again after a restart. The
                    // decoded texture stays for this
                    // session's viewing, like a view-once
                    // photo's pixels stay until the viewer
                    // closes.
                    if app.session.live.as_ref().is_some_and(|s| s.view_once_ids.contains(&mid)) {
                        app.mark_view_once_opened(mid);
                        app.drop_sticker_ref(mid);
                    }
                }
                None => {
                    app.media.sticker_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
                }
            }
        }
        BackendEvent::StickerFetchFailed { chat_jid, message_id: pid } => {
            let mid = message_id(&chat_jid, &pid);
            app.zip_collect_missing(
                mid,
                Some(ZipKind::Sticker),
                "the sticker could not be fetched".to_owned(),
            );
            if app.media.sticker_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
                app.media.sticker_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
            }
        }
        BackendEvent::HistoryPageFetched { chat_jid, end_of_history, .. } => {
            // The page's messages already landed through
            // MessageUpsert: the backend reports completion
            // only after translation filed them. Only the
            // fetch state moves here (design standard
            // section 22): exhaustion latches, otherwise the
            // chat returns to idle, and the trigger stays
            // disarmed until the stream scrolls away from
            // the top again.
            let id = jid_id(&chat_jid);
            if let Some(session) = &mut app.session.live {
                if end_of_history {
                    session.history.insert(id, HistoryFetch::Exhausted);
                } else {
                    session.history.remove(&id);
                }
                session.history_armed.remove(&id);
            }
            if app.chatlist.selected_chat == id && app.session.live_mode {
                app.sync_conversation();
            }
        }
        BackendEvent::HistoryFetchFailed { chat_jid, message } => {
            // Back to idle, never latched (section 22): the
            // user can scroll away and back to retry. The
            // failure is surfaced only when the chat is the
            // one on screen; another chat's failed page is
            // not worth a global notice. ACCEPTED as the
            // standing behavior (audit P2-35, signed off in
            // the v1.6.15 round): no per-chat failure marker
            // is kept for unopened chats, by decision, not
            // by omission.
            let id = jid_id(&chat_jid);
            if let Some(session) = &mut app.session.live {
                session.history.remove(&id);
            }
            if app.chatlist.selected_chat == id && app.session.live_mode {
                app.shell.notice = Some(Notice::error(message));
            }
        }
        BackendEvent::MediaRefreshed { chat_jid, message_id: pid, direct_path } => {
            // The media-retry flow re-uploaded this message's
            // media under a fresh CDN path: update the
            // session's references and the archive, so later
            // fetches and later sessions go straight to it.
            let mid = message_id(&chat_jid, &pid);
            if let Some(session) = &mut app.session.live {
                if let Some(reference) = session.photo_refs.get_mut(&mid) {
                    reference.direct_path = direct_path.clone();
                }
                if let Some(reference) = session.voice_refs.get_mut(&mid) {
                    reference.direct_path = direct_path.clone();
                }
                if let Some(reference) = session.video_refs.get_mut(&mid) {
                    reference.direct_path = direct_path.clone();
                }
                if let Some(reference) = session.sticker_refs.get_mut(&mid) {
                    reference.direct_path = direct_path.clone();
                }
                if app.session.event_batch.active {
                    app.session.event_batch.deferred_writes.push(
                        DeferredStoreWrite::MediaDirectPath {
                            chat_jid: chat_jid.clone(),
                            message_id: pid.clone(),
                            direct_path: direct_path.clone(),
                        },
                    );
                } else if let Some(store) = &session.store {
                    let _ = store.update_media_direct_path(&chat_jid, &pid, &direct_path);
                }
            }
        }
        BackendEvent::FavoritesSync { chat_jids } => {
            app.apply_favorites_sync(&chat_jids);
        }
        BackendEvent::StickerFavoriteChanged { filehash, favorite } => {
            app.apply_sticker_favorite_changed(filehash, favorite);
        }
        BackendEvent::RecentStickerRemoved { filehash } => {
            app.apply_recent_sticker_removed(filehash);
        }
        BackendEvent::StickerRefBytes { filehash, bytes } => {
            // A synced picker's sticker landed: the bytes
            // are kept for the send, and the texture
            // decodes from them for the tile.
            app.conversation.picker.synced_sticker_fetching.remove(&filehash);
            if let Some(tex) = crate::media::decode_photo(ctx, &bytes) {
                app.conversation.picker.synced_sticker_textures.insert(filehash.clone(), tex);
            }
            app.conversation.picker.synced_sticker_bytes.insert(filehash, bytes);
        }
        BackendEvent::StickerRefFetchFailed { filehash } => {
            app.conversation.picker.synced_sticker_fetching.remove(&filehash);
            app.conversation.picker.synced_sticker_failed.insert(filehash);
        }
        BackendEvent::MessageUnavailable {
            chat_jid,
            message_id: pid,
            sender_jid,
            from_me,
            timestamp,
        } => {
            app.apply_message_unavailable(&chat_jid, &pid, sender_jid, from_me, timestamp);
        }
        BackendEvent::VoiceBytes { chat_jid, message_id: pid, bytes } => {
            let mid = message_id(&chat_jid, &pid);
            // A ZIP export waiting on this note keeps its
            // own copy: the playback path below drops bytes
            // for any note but the wanted one, and the
            // export's claim on them is independent.
            app.zip_collect_bytes(mid, ZipKind::Voice, bytes.clone());
            // Bytes that land for a note the user has already
            // moved past are dropped, never played over the
            // current one; only the wanted note decodes.
            if app.media.voice_wanted != Some(mid) {
                if app.media.voice_fetch.get(&mid) == Some(&crate::state::VoiceFetchState::Loading)
                {
                    app.media.voice_fetch.remove(&mid);
                }
            } else {
                match crate::player::decode_voice(&bytes) {
                    Ok(pcm) => {
                        let pcm: std::sync::Arc<[i16]> = std::sync::Arc::from(pcm);
                        app.media.voice_pcm = Some((mid, std::sync::Arc::clone(&pcm)));
                        app.media.voice_fetch.remove(&mid);
                        let seek = app.media.voice_pending_seek.remove(&mid);
                        app.start_voice_player(mid, pcm, seek);
                    }
                    Err(message) => {
                        // Bytes that do not decode are a failed
                        // fetch, never silent playback.
                        app.media.voice_fetch.insert(mid, crate::state::VoiceFetchState::Failed);
                        app.media.voice_pending_seek.remove(&mid);
                        app.shell.notice = Some(Notice::error(message));
                    }
                }
            }
        }
        BackendEvent::VoiceFetchFailed { chat_jid, message_id: pid, message } => {
            let mid = message_id(&chat_jid, &pid);
            app.zip_collect_missing(mid, Some(ZipKind::Voice), message.clone());
            // Only a fetch still in flight can fail (see the
            // photo arm); the failure is surfaced only for the
            // note the user is actually trying to hear.
            if app.media.voice_fetch.get(&mid) == Some(&crate::state::VoiceFetchState::Loading) {
                app.media.voice_fetch.remove(&mid);
                if app.media.voice_wanted == Some(mid) {
                    app.media.voice_fetch.insert(mid, crate::state::VoiceFetchState::Failed);
                    app.media.voice_pending_seek.remove(&mid);
                    app.shell.notice = Some(Notice::error(message));
                }
            }
        }
        BackendEvent::VideoBytes { chat_jid, message_id: pid, bytes } => {
            // View-once bytes, memory only. They are kept
            // for the viewer (which starts the player from
            // them); the fetch state clears either way.
            let mid = message_id(&chat_jid, &pid);
            if app.media.video_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
                app.media.video_fetch.remove(&mid);
                app.media.video_bytes.insert(mid, bytes);
            }
        }
        BackendEvent::VideoReady { chat_jid, message_id: pid, path } => {
            // A regular video's bytes are on disk in the
            // video cache; the path is what the player opens.
            let mid = message_id(&chat_jid, &pid);
            if !landing::sweep_if_chat_deleted(app, &chat_jid, &pid, mid) {
                landing::settle_video_ready(app, mid, path);
            }
        }
        BackendEvent::VideoFetchFailed { chat_jid, message_id: pid, message } => {
            let mid = message_id(&chat_jid, &pid);
            app.zip_collect_missing(mid, Some(ZipKind::Video), message.clone());
            // Only a fetch still in flight can fail (see the
            // photo arm). The viewer paints the failed state
            // and offers a retry.
            if app.media.video_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
                app.media.video_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
                app.shell.notice = Some(Notice::error(message));
            }
        }
        BackendEvent::VideoPosterBytes { chat_jid, message_id: pid, bytes } => {
            // The fetched poster becomes the video's
            // thumbnail everywhere a thumbnail lives: the
            // session map the tiles decode from, and the
            // archive row, so later sessions present the
            // frame without fetching again. Bytes that do
            // not decode are a failed fetch, never a reason
            // to substitute another image.
            let mid = message_id(&chat_jid, &pid);
            if app.media.poster_fetch.get(&mid) != Some(&crate::state::PhotoFetchState::Loading) {
                // A poster nobody is waiting for (its fetch
                // was superseded) is dropped, not landed.
            } else if crate::media::decode_photo(ctx, &bytes).is_some() {
                app.media.poster_fetch.remove(&mid);
                if let Some(session) = &mut app.session.live {
                    session.put_video_thumb(mid, bytes.clone());
                    if app.session.event_batch.active {
                        app.session.event_batch.deferred_writes.push(
                            DeferredStoreWrite::VideoThumbnail {
                                chat_jid: chat_jid.clone(),
                                message_id: pid.clone(),
                                bytes: bytes.clone(),
                            },
                        );
                    } else if let Some(store) = &session.store {
                        let _ = store.set_video_thumbnail(&chat_jid, &pid, &bytes);
                    }
                }
            } else {
                app.media.poster_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
            }
        }
        BackendEvent::VideoPosterFetchFailed { chat_jid, message_id: pid, .. } => {
            let mid = message_id(&chat_jid, &pid);
            // Only a fetch still in flight can fail (see
            // the photo arm). A failed poster is quiet: the
            // tile stays neutral and the video itself still
            // fetches on play.
            if app.media.poster_fetch.get(&mid) == Some(&crate::state::PhotoFetchState::Loading) {
                app.media.poster_fetch.insert(mid, crate::state::PhotoFetchState::Failed);
            }
        }
        event => return Some(event),
    }
    None
}
