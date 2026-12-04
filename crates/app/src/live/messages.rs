//! Message-level mirror work: upserts, polls, reactions,
//! receipt pruning, message flags, view-once, revokes and
//! typing indicators.

use super::*;
use crate::chat_list::preview_sender_for_label;

impl crate::state::App {
    /// Copies a poll's aggregated state from the session mirror into the open conversation's copy of the message. The
    /// mirror is where apply_poll_vote aggregates; the conversation is a separate rendering copy, and a rollback
    /// must move both.
    pub(crate) fn sync_poll_from_mirror(&mut self, chat_id: u64, mid: u64) {
        let restored = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.messages.get(&chat_id))
            .and_then(|msgs| msgs.iter().find(|(_, m)| m.id == mid))
            .and_then(|(_, m)| match &m.kind {
                MessageKind::Poll { options, my_votes, .. } => {
                    Some((options.clone(), my_votes.clone()))
                }
                _ => None,
            });
        if let Some((options, my_votes)) = restored {
            for m in self.conversation.conversation.iter_mut().filter(|m| m.id == mid) {
                if let MessageKind::Poll { options: o, my_votes: v, .. } = &mut m.kind {
                    *o = options.clone();
                    *v = my_votes.clone();
                }
            }
        }
    }

    /// Points the chat list row at the mirror's newest surviving message (after a removal, expiry, or an in-place edit: the new
    /// newest becomes the preview, or the preview empties when none survive). Writes the row through to the archive so its stored
    /// preview cannot resurrect a removed or pre-edit body on the next start; the row's timestamp is the session's recorded
    /// one, so the chat keeps its list position.
    pub(crate) fn refresh_preview_from_mirror(&mut self, chat_id: u64) {
        // The newest survivor is judged by stamp, not by position: inside
        // a batch the vec is in arrival order, so last is not newest.
        let last = self.session.live.as_ref().and_then(|s| {
            s.messages
                .get(&chat_id)
                .and_then(|v| v.iter().max_by_key(|(ts, _)| *ts).map(|(ts, m)| (*ts, m.clone())))
        });
        // The selection this refresh just computed is the memoized
        // preview source the upsert judgment reads; the old entry's
        // JID leg names the sender the composed form was built from.
        let composed_sender = self.chatlist.preview_sources.get(&chat_id).and_then(|s| s.2.clone());
        let survivor_sender =
            last.as_ref().and_then(|(_, m)| self.session.sender_jids.get(&m.id).cloned());
        match &last {
            Some((ts, m)) => {
                self.chatlist.preview_sources.insert(chat_id, (*ts, m.id, survivor_sender.clone()));
            }
            None => {
                self.chatlist.preview_sources.remove(&chat_id);
            }
        }
        // The preview is a search input: a recompute that actually
        // moves it (or the row's time) is a roster change, or a
        // search over the removed message's text would match a ghost.
        let mut roster_changed = false;
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            match &last {
                Some((ts, m)) => {
                    // The preview form is one line: every other writer
                    // flattens (the upsert leg and the archive refresh
                    // through glanceable_text, the backend's chat upserts
                    // at emission), so this refresh flattens too
                    let new_preview = core::model::flatten_preview(&m.preview_text());
                    let new_time = fmt_time(*ts);
                    // The snippet anatomy follows the text: the survivor's
                    // ticks and media label, never the removed message's.
                    // A tombstone's preview is the placeholder alone.
                    let new_mine = m.is_mine();
                    let new_delivery = if new_mine { m.delivery } else { None };
                    let new_media =
                        if m.deleted { None } else { core::model::PreviewMedia::of(&m.kind) };
                    // The group prefix names the preview's sender and
                    // follows the survivor; the survivor's bare label
                    // carries no "~" provenance (see the helper).
                    let new_sender = if chat.kind == core::model::ChatKind::Group {
                        preview_sender_for_label(
                            chat.preview_sender.as_deref(),
                            composed_sender.as_deref(),
                            m.sender.clone(),
                            survivor_sender.as_deref(),
                        )
                    } else {
                        chat.preview_sender.clone()
                    };
                    roster_changed = chat.preview != new_preview
                        || chat.time != new_time
                        || chat.preview_mine != new_mine
                        || chat.preview_delivery != new_delivery
                        || chat.preview_media != new_media
                        || chat.preview_sender != new_sender;
                    chat.preview = new_preview;
                    chat.time = new_time;
                    chat.preview_mine = new_mine;
                    chat.preview_delivery = new_delivery;
                    chat.preview_media = new_media;
                    chat.preview_sender = new_sender;
                }
                None => {
                    let sender_clears =
                        chat.kind == core::model::ChatKind::Group && chat.preview_sender.is_some();
                    roster_changed = !chat.preview.is_empty()
                        || chat.preview_mine
                        || chat.preview_delivery.is_some()
                        || chat.preview_media.is_some()
                        || sender_clears;
                    chat.preview = String::new();
                    chat.preview_mine = false;
                    chat.preview_delivery = None;
                    chat.preview_media = None;
                    if sender_clears {
                        chat.preview_sender = None;
                    }
                }
            }
        }
        if roster_changed {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        self.persist_chat_row(chat_id);
    }

    /// Recomputes the chat row's preview from the archive's newest
    /// surviving message: the fallback for chats the mirror holds
    /// no row for, whose messages live beyond the seed window. A
    /// removal, a clear, or an expiry the mirror never saw still
    /// changed the archive, so the row (and its archived copy) must
    /// follow the archive's newest row, not a message that is gone.
    pub(crate) fn refresh_preview_from_archive(&mut self, chat_id: u64) {
        let newest = self.session.live.as_ref().and_then(|session| {
            let store = session.store.as_ref()?;
            let jid = session.jids.get(&chat_id)?;
            store.newest_message(jid).ok().flatten()
        });
        let newest = newest.filter(|(m, _)| m.sender_jid.as_deref() != Some("\u{1}corrupt"));
        // The mirror holds no row for this chat, so it has no
        // preview source to memoize; its JID leg still names its sender.
        let composed_sender = self.chatlist.preview_sources.remove(&chat_id).and_then(|s| s.2);
        let mut roster_changed = false;
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            let (preview, mine, delivery, media) = match &newest {
                Some((live, flags)) => (
                    if flags & store::FLAG_DELETED != 0 {
                        "This message was deleted".to_owned()
                    } else {
                        glanceable_text(live)
                    },
                    live.from_me,
                    if live.from_me {
                        Some(match live.delivery {
                            Some(backend::DeliveryState::Read) => Delivery::Read,
                            Some(backend::DeliveryState::Delivered) => Delivery::Delivered,
                            Some(backend::DeliveryState::Sent) | None => Delivery::Sent,
                            Some(backend::DeliveryState::Sending) => Delivery::Sending,
                            Some(backend::DeliveryState::Failed) => Delivery::Failed,
                        })
                    } else {
                        None
                    },
                    // A tombstone contributes no media label either:
                    // its preview is the placeholder alone.
                    if flags & store::FLAG_DELETED != 0 {
                        None
                    } else {
                        core::model::PreviewMedia::of(&to_kind(&live.kind))
                    },
                ),
                None => (String::new(), false, None, None),
            };
            // The group prefix follows the survivor here too, "~" included.
            let new_sender = if chat.kind == core::model::ChatKind::Group {
                let label = newest.as_ref().and_then(|(live, _)| live.sender.clone());
                let survivor_sender =
                    newest.as_ref().and_then(|(live, _)| live.sender_jid.as_deref());
                preview_sender_for_label(
                    chat.preview_sender.as_deref(),
                    composed_sender.as_deref(),
                    label,
                    survivor_sender,
                )
            } else {
                chat.preview_sender.clone()
            };
            roster_changed = chat.preview != preview
                || chat.preview_mine != mine
                || chat.preview_delivery != delivery
                || chat.preview_media != media
                || chat.preview_sender != new_sender;
            chat.preview = preview;
            if let Some((live, _)) = &newest {
                chat.time = fmt_time(live.timestamp);
            }
            chat.preview_mine = mine;
            chat.preview_delivery = delivery;
            chat.preview_media = media;
            chat.preview_sender = new_sender;
        }
        if roster_changed {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        self.persist_chat_row(chat_id);
    }

    /// Applies one decrypted poll vote: the voter's whole current
    /// selection replaces their previous ballot, so counts move by
    /// the difference only and re-applying the same ballot is a
    /// no-op. The mirror poll is updated first; a poll the mirror
    /// does not hold (its chat was never loaded this session) is
    /// updated straight in the archive. Either way the resulting
    /// tally snapshot is persisted, so the counts and the ballots
    /// they came from survive a restart.
    pub(crate) fn apply_poll_vote(
        &mut self,
        chat_jid: &str,
        poll_id: &str,
        voter: &str,
        from_me: bool,
        selected: &[usize],
    ) {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, poll_id);
        let mut tally: Option<PollTallyWrite> = None;
        if let Some(session) = &mut self.session.live {
            let ballots = session.poll_ballots.get(&mid).cloned().unwrap_or_default();
            if let Some(entry) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = entry.iter_mut().find(|(_, m)| m.id == mid) {
                    if let MessageKind::Poll { options, my_votes, .. } = &mut msg.kind {
                        let core::rich::PollTally {
                            options: new_options,
                            my_votes: new_mine,
                            ballots: new_ballots,
                        } = core::rich::apply_poll_ballot(
                            options, my_votes, &ballots, voter, from_me, selected,
                        );
                        *options = new_options.clone();
                        *my_votes = new_mine.clone();
                        tally = Some(PollTallyWrite {
                            chat_jid: chat_jid.to_owned(),
                            message_id: poll_id.to_owned(),
                            counts: new_options.iter().map(|(_, c)| *c).collect(),
                            my_votes: new_mine,
                            ballots: new_ballots,
                        });
                    }
                }
            }
            if let Some(tally) = &tally {
                if tally.ballots.is_empty() {
                    session.poll_ballots.remove(&mid);
                } else {
                    session.poll_ballots.insert(mid, tally.ballots.clone());
                }
            }
        }
        if tally.is_none() {
            // The mirror never loaded this poll (its chat is not in
            // memory): aggregate against the archived copy and
            // write the tally straight back to the archive.
            if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
                if let Ok(rows) = store.messages(chat_jid) {
                    if let Some((archived, _)) = rows.into_iter().find(|(m, _)| m.id == poll_id) {
                        if let backend::LiveMessageKind::Poll { options, my_votes, .. } =
                            &archived.kind
                        {
                            let core::rich::PollTally {
                                options: new_options,
                                my_votes: new_mine,
                                ballots: new_ballots,
                            } = core::rich::apply_poll_ballot(
                                options,
                                my_votes,
                                &archived.poll_ballots,
                                voter,
                                from_me,
                                selected,
                            );
                            let counts: Vec<u32> = new_options.iter().map(|(_, c)| *c).collect();
                            let _ = store.set_poll_tally(
                                chat_jid,
                                poll_id,
                                &counts,
                                &new_mine,
                                &new_ballots,
                            );
                        }
                    }
                }
            }
            return;
        }
        if let Some(tally) = tally {
            self.persist_poll_tally(tally);
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Brings the open conversation's copy of one event back in
    /// line with the session mirror (the rollback path after a
    /// failed response re-applied the previous answer in the
    /// mirror). The event counterpart of
    /// [`App::sync_poll_from_mirror`].
    pub(crate) fn sync_event_from_mirror(&mut self, chat_id: u64, mid: u64) {
        let restored = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.messages.get(&chat_id))
            .and_then(|msgs| msgs.iter().find(|(_, m)| m.id == mid))
            .and_then(|(_, m)| match &m.kind {
                MessageKind::Event { going, maybe, not_going, my_rsvp, .. } => {
                    Some((*going, *maybe, *not_going, *my_rsvp))
                }
                _ => None,
            });
        if let Some((going, maybe, not_going, my_rsvp)) = restored {
            for m in self.conversation.conversation.iter_mut().filter(|m| m.id == mid) {
                if let MessageKind::Event {
                    going: g,
                    maybe: mb,
                    not_going: ng,
                    my_rsvp: mine,
                    ..
                } = &mut m.kind
                {
                    *g = going;
                    *mb = maybe;
                    *ng = not_going;
                    *mine = my_rsvp;
                }
            }
        }
    }

    /// Applies one decrypted event response: the responder's
    /// whole current answer replaces their previous one, so
    /// re-applying the same answer is a no-op and a changed
    /// mind never counts twice. The mirror event is updated
    /// first; an event the mirror does not hold (its chat was
    /// never loaded this session) is updated straight in the
    /// archive. Either way the resulting tally snapshot is
    /// persisted, so the counts and the ballots they came from
    /// survive a restart. The event counterpart of
    /// [`App::apply_poll_vote`].
    pub(crate) fn apply_event_response(
        &mut self,
        chat_jid: &str,
        event_id: &str,
        responder: &str,
        from_me: bool,
        response: backend::EventRsvp,
    ) {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, event_id);
        let mut tally: Option<EventTallyWrite> = None;
        if let Some(session) = &mut self.session.live {
            let ballots = session.event_ballots.get(&mid).cloned().unwrap_or_default();
            if let Some(entry) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = entry.iter_mut().find(|(_, m)| m.id == mid) {
                    if let MessageKind::Event { going, maybe, not_going, my_rsvp, .. } =
                        &mut msg.kind
                    {
                        let t = core::rich::apply_event_response(
                            *my_rsvp,
                            &ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::to_rsvp(*r)))
                                .collect::<Vec<_>>(),
                            responder,
                            from_me,
                            crate::live::to_rsvp(response),
                        );
                        *going = t.going;
                        *maybe = t.maybe;
                        *not_going = t.not_going;
                        *my_rsvp = t.my_rsvp;
                        tally = Some(EventTallyWrite {
                            chat_jid: chat_jid.to_owned(),
                            message_id: event_id.to_owned(),
                            going: t.going,
                            maybe: t.maybe,
                            not_going: t.not_going,
                            my_rsvp: t.my_rsvp.map(crate::live::rsvp_to_backend),
                            ballots: t
                                .ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::rsvp_to_backend(*r)))
                                .collect(),
                        });
                    }
                }
            }
            if let Some(tally) = &tally {
                if tally.ballots.is_empty() {
                    session.event_ballots.remove(&mid);
                } else {
                    session.event_ballots.insert(mid, tally.ballots.clone());
                }
            }
        }
        if tally.is_none() {
            // The mirror never loaded this event (its chat is not
            // in memory): aggregate against the archived copy and
            // write the tally straight back to the archive.
            if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
                if let Ok(rows) = store.messages(chat_jid) {
                    if let Some((archived, _)) = rows.into_iter().find(|(m, _)| m.id == event_id) {
                        if let backend::LiveMessageKind::Event { my_rsvp: archived_mine, .. } =
                            &archived.kind
                        {
                            let t = core::rich::apply_event_response(
                                archived_mine.map(crate::live::to_rsvp),
                                &archived
                                    .event_ballots
                                    .iter()
                                    .map(|(j, r)| (j.clone(), crate::live::to_rsvp(*r)))
                                    .collect::<Vec<_>>(),
                                responder,
                                from_me,
                                crate::live::to_rsvp(response),
                            );
                            let ballots: Vec<(String, backend::EventRsvp)> = t
                                .ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::rsvp_to_backend(*r)))
                                .collect();
                            let _ = store.set_event_tally(
                                chat_jid,
                                event_id,
                                t.going,
                                t.maybe,
                                t.not_going,
                                t.my_rsvp.map(crate::live::rsvp_to_backend),
                                &ballots,
                            );
                        }
                    }
                }
            }
            return;
        }
        if let Some(tally) = tally {
            self.persist_event_tally(tally);
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Retracts my own response on one event (the rollback for
    /// a failed first answer: there is no previous answer to
    /// re-apply, so mine is cleared and the tallies recomputed
    /// from the remaining ballots). Mirror first, archive
    /// fallback, persisted either way, exactly like
    /// [`App::apply_event_response`].
    pub(crate) fn apply_event_retraction(&mut self, chat_jid: &str, event_id: &str) {
        let chat_id = jid_id(chat_jid);
        let mid = message_id(chat_jid, event_id);
        let mut tally: Option<EventTallyWrite> = None;
        if let Some(session) = &mut self.session.live {
            let ballots = session.event_ballots.get(&mid).cloned().unwrap_or_default();
            if let Some(entry) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = entry.iter_mut().find(|(_, m)| m.id == mid) {
                    if let MessageKind::Event { going, maybe, not_going, my_rsvp, .. } =
                        &mut msg.kind
                    {
                        let t = core::rich::retract_event_response(
                            &ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::to_rsvp(*r)))
                                .collect::<Vec<_>>(),
                        );
                        *going = t.going;
                        *maybe = t.maybe;
                        *not_going = t.not_going;
                        *my_rsvp = None;
                        tally = Some(EventTallyWrite {
                            chat_jid: chat_jid.to_owned(),
                            message_id: event_id.to_owned(),
                            going: t.going,
                            maybe: t.maybe,
                            not_going: t.not_going,
                            my_rsvp: None,
                            ballots: t
                                .ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::rsvp_to_backend(*r)))
                                .collect(),
                        });
                    }
                }
            }
            if let Some(tally) = &tally {
                if tally.ballots.is_empty() {
                    session.event_ballots.remove(&mid);
                } else {
                    session.event_ballots.insert(mid, tally.ballots.clone());
                }
            }
        }
        if tally.is_none() {
            if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
                if let Ok(rows) = store.messages(chat_jid) {
                    if let Some((archived, _)) = rows.into_iter().find(|(m, _)| m.id == event_id) {
                        if let backend::LiveMessageKind::Event { .. } = &archived.kind {
                            let t = core::rich::retract_event_response(
                                &archived
                                    .event_ballots
                                    .iter()
                                    .map(|(j, r)| (j.clone(), crate::live::to_rsvp(*r)))
                                    .collect::<Vec<_>>(),
                            );
                            let ballots: Vec<(String, backend::EventRsvp)> = t
                                .ballots
                                .iter()
                                .map(|(j, r)| (j.clone(), crate::live::rsvp_to_backend(*r)))
                                .collect();
                            let _ = store.set_event_tally(
                                chat_jid,
                                event_id,
                                t.going,
                                t.maybe,
                                t.not_going,
                                None,
                                &ballots,
                            );
                        }
                    }
                }
            }
            return;
        }
        if let Some(tally) = tally {
            self.persist_event_tally(tally);
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Applies one event edit (mine confirmed, a peer's edit
    /// arriving from the wire, or the rollback restoring the
    /// previous fields): the descriptive fields of `new_kind`
    /// replace the event's, while its tallies and my response
    /// are preserved. The mirror, the open conversation copy
    /// and the archive row all move together.
    pub(crate) fn apply_event_edit(
        &mut self,
        chat_jid: &str,
        event_id: &str,
        chat_id: u64,
        mid: u64,
        new_kind: core::model::MessageKind,
    ) {
        let core::model::MessageKind::Event {
            name,
            description,
            start_time,
            end_time,
            location,
            join_link,
            scheduled_call,
            extra_guests,
            canceled,
            ..
        } = &new_kind
        else {
            return;
        };
        let (name, description, location, join_link) =
            (name.clone(), description.clone(), location.clone(), join_link.clone());
        let (start_time, end_time, scheduled_call, extra_guests, canceled) =
            (*start_time, *end_time, *scheduled_call, *extra_guests, *canceled);
        // An event message's body is its preview text, under
        // the backend's body rule for events (the name, or the
        // cancellation label when canceled): the edit moves
        // the body with the kind fields, the way a text edit
        // moves its body, or every preview derived
        // from the body keeps the pre-edit name.
        let new_body = if canceled {
            "Event canceled".to_owned()
        } else if name.is_empty() {
            "Event".to_owned()
        } else {
            name.clone()
        };
        let merge = |kind: &mut core::model::MessageKind| {
            if let core::model::MessageKind::Event {
                name: n,
                description: d,
                start_time: s,
                end_time: e,
                location: l,
                join_link: j,
                scheduled_call: sc,
                extra_guests: eg,
                canceled: c,
                ..
            } = kind
            {
                *n = name.clone();
                *d = description.clone();
                *s = start_time;
                *e = end_time;
                *l = location.clone();
                *j = join_link.clone();
                *sc = scheduled_call;
                *eg = extra_guests;
                *c = canceled;
            }
        };
        let mut mirrored = false;
        if let Some(entry) = self.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in entry.iter_mut().filter(|(_, m)| m.id == mid) {
                merge(&mut m.kind);
                m.body = new_body.clone();
                mirrored = true;
            }
        }
        for m in self.conversation.conversation.iter_mut().filter(|m| m.id == mid) {
            merge(&mut m.kind);
            m.body = new_body.clone();
        }
        if self.session.event_batch.active {
            // Same deferral as the other message-row UPDATEs:
            // the event message's own upsert may still be
            // queued in this batch.
            self.session.event_batch.deferred_writes.push(DeferredStoreWrite::SetEventFields {
                chat_jid: chat_jid.to_owned(),
                message_id: event_id.to_owned(),
                name: name.clone(),
                description: description.clone(),
                start_time,
                end_time,
                location: location.clone(),
                join_link: join_link.clone(),
                scheduled_call,
                extra_guests,
                canceled,
                body: new_body.clone(),
            });
        } else if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
            let _ = store.set_event_fields(
                chat_jid,
                event_id,
                &name,
                &description,
                start_time,
                end_time,
                &location,
                &join_link,
                scheduled_call,
                extra_guests,
                canceled,
                &new_body,
            );
        }
        // The chat row's preview follows the edited body,
        // with the MessageEdited path's discipline: from the
        // mirror when it holds the message, from the archive
        // when the mirror holds no row for the chat.
        if mirrored {
            self.refresh_preview_from_mirror(chat_id);
        } else if !self.session.event_batch.active {
            let mirror_empty = self
                .session
                .live
                .as_ref()
                .and_then(|s| s.messages.get(&chat_id))
                .is_none_or(|msgs| msgs.is_empty());
            if mirror_empty {
                self.refresh_preview_from_archive(chat_id);
            }
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Routes one event tally snapshot to the archive, with the
    /// same batching contract as [`App::persist_poll_tally`].
    pub(super) fn persist_event_tally(&mut self, tally: EventTallyWrite) {
        if self.session.event_batch.active {
            self.session.event_batch.event_tally_writes.push(tally);
            return;
        }
        if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
            let _ = store.set_event_tally(
                &tally.chat_jid,
                &tally.message_id,
                tally.going,
                tally.maybe,
                tally.not_going,
                tally.my_rsvp,
                &tally.ballots,
            );
        }
    }

    /// Routes one poll tally snapshot to the archive: queued into
    /// the running event batch when there is one (its flush writes
    /// tallies after the batch's upserts), written immediately
    /// otherwise.
    pub(super) fn persist_poll_tally(&mut self, tally: PollTallyWrite) {
        if self.session.event_batch.active {
            self.session.event_batch.poll_tally_writes.push(tally);
            return;
        }
        if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
            let _ = store.set_poll_tally(
                &tally.chat_jid,
                &tally.message_id,
                &tally.counts,
                &tally.my_votes,
                &tally.ballots,
            );
        }
    }

    /// Keeps the preview memo honest when a collapse removes its
    /// source row: the entry retargets to the surviving row the
    /// cold selection would pick (greatest stamp, last among
    /// ties), or goes when none survives. Without this the entry
    /// keeps naming the removed echo, and the confirmed row's
    /// later edits validate against a row that no longer exists.
    pub(super) fn retarget_preview_source(
        preview_sources: &mut std::collections::HashMap<u64, (i64, u64, Option<String>)>,
        sender_jids: &std::collections::HashMap<u64, String>,
        chat_id: u64,
        removed_id: u64,
        rows: Option<&Vec<(i64, Message)>>,
    ) {
        if preview_sources.get(&chat_id).map(|(_, id, _)| *id) != Some(removed_id) {
            return;
        }
        match rows.and_then(|rows| rows.iter().max_by_key(|(ts, _)| *ts)) {
            Some((ts, msg)) => {
                preview_sources.insert(chat_id, (*ts, msg.id, sender_jids.get(&msg.id).cloned()));
            }
            None => {
                preview_sources.remove(&chat_id);
            }
        }
    }

    /// Removes a Failed echo that a confirmed row has superseded:
    /// the echo's send was reported failed (unconfirmed), then
    /// the message turned out to have landed, and its confirmed
    /// row was filed under the protocol ID (`keep_id`) while the
    /// echo still sits under a synthetic ID bound to the same
    /// protocol ID in `protocol_ids`. Keeping both would show
    /// the message twice, once as failed and once as sent. The
    /// removal rebuilds the chat's position index from the final
    /// vec, so the index and the completeness mark stay truthful
    /// about every remaining row. Returns whether a row went.
    pub(super) fn collapse_failed_echo(
        &mut self,
        chat_id: u64,
        proto_id: &str,
        keep_id: u64,
    ) -> bool {
        let Some(session) = &mut self.session.live else {
            return false;
        };
        // The confirmed row must actually be there: without it
        // the echo is the only copy of the message, and removing
        // it would delete the message, not deduplicate it. This
        // check comes first because it is the common case (a
        // receipt for a message with no Failed echo anywhere)
        // and it bounds everything below by this chat's rows.
        let confirmed_present = session
            .messages
            .get(&chat_id)
            .is_some_and(|rows| rows.iter().any(|(_, m)| m.id == keep_id));
        if !confirmed_present {
            return false;
        }
        // Only this chat's Failed own echoes can be the bound
        // echo, so walk those rows (bounded by the retention
        // window) and check each one's binding, instead of
        // scanning the whole binding map per receipt ID: the
        // map holds an entry per filed message, so a map
        // scan would make a receipt burst quadratic in the
        // map's size. The first matching row in row order is
        // the row a map scan would find.
        let found = session.messages.get(&chat_id).and_then(|entry| {
            entry.iter().position(|(_, m)| {
                m.id != keep_id
                    && m.delivery == Some(Delivery::Failed)
                    && m.is_mine()
                    && self.session.protocol_ids.get(&m.id).is_some_and(|p| p == proto_id)
            })
        });
        let Some(pos) = found else {
            return false;
        };
        let removed = session.messages.get_mut(&chat_id).map(|entry| entry.remove(pos));
        let Some((_, removed_msg)) = removed else {
            return false;
        };
        session.note_ephemeral(chat_id, removed_msg.id, removed_msg.expires_at, 0);
        // The removal shifted every later row: the index is
        // rebuilt from the final vec rather than patched, so no
        // entry can name a stale position.
        session.rebuild_msg_index(chat_id);
        Self::retarget_preview_source(
            &mut self.chatlist.preview_sources,
            &self.session.sender_jids,
            chat_id,
            removed_msg.id,
            session.messages.get(&chat_id),
        );
        true
    }

    /// Applies one backend message upsert. Returns true only when
    /// the upsert pushed a genuinely new incoming message (not an
    /// echo replacement and not a re-upsert of a known id).
    pub(crate) fn apply_message_upsert(&mut self, live: &LiveMessage) -> bool {
        if live.chat_jid == "status@broadcast" {
            // A status post is not a message in a conversation
            // (the backend drops these at translation; this is
            // the same rule at the app boundary, so no source
            // can file one as a fake DM): no mirror row, no
            // archive write, no unread, no notification. The
            // Updates feed round owns received statuses.
            return false;
        }
        if live.chat_jid.ends_with("@broadcast") {
            // A broadcast list message is not a conversation
            // message either (the backend drops these at
            // translation; the same rule at the app boundary):
            // broadcast lists are not openable conversations
            // on a linked device, so nothing files, archives,
            // or notifies for one.
            return false;
        }
        let chat_id = jid_id(&live.chat_jid);
        // The chat's activity stamp before this upsert records
        // the message's own: the chat list sorts on the stamp,
        // so an upsert that moves it can reorder the list even
        // when the row's display fields end up unchanged, which
        // makes it a roster change. Read now, before
        // the session block below overwrites it.
        let prev_activity = self.session.live.as_ref().and_then(|s| s.times.get(&chat_id).copied());
        // Set inside the session block when this upsert pushes a
        // genuinely new incoming message (not an echo replacement,
        // not a re-upsert of a known id): the OS notification queue
        // below consumes it, so notifications can never double-fire
        // on edits, stars or receipt-driven re-upserts.
        let mut new_incoming = false;
        // Set inside the session block when the archive write
        // for this upsert fails: the notice that reports it
        // needs `self`, which the session borrow holds, so the
        // surfacing happens after the block closes (below).
        let mut archive_write_error = None;
        // Whether this message's unread state is already counted
        // by its chat's history seed (see the badge increment
        // below): a history-marked message in a seeded chat.
        let counted_in_seed = live.from_history
            && self.session.live.as_ref().is_some_and(|s| s.seeded_unread.contains(&chat_id));
        // Whether the placed row is a tombstone, carried out
        // of the placement block for the preview legs below
        let mut placed_deleted = false;
        if let Some(session) = &mut self.session.live {
            let msg_id = message_id(&live.chat_jid, &live.id);
            if let Some(server_id) = live.server_id {
                session.server_ids.insert((chat_id, server_id), msg_id);
            }
            if let Some(reference) = &live.photo_ref {
                session.photo_refs.insert(msg_id, reference.clone());
            }
            if let Some(reference) = &live.voice_ref {
                session.voice_refs.insert(msg_id, reference.clone());
            }
            if let Some(reference) = &live.video_ref {
                session.video_refs.insert(msg_id, reference.clone());
            }
            if let Some(thumb) = &live.video_thumbnail {
                session.put_video_thumb(msg_id, thumb.clone());
            }
            if let Some(reference) = &live.poster_ref {
                session.poster_refs.insert(msg_id, reference.clone());
            }
            if let (Some(w), Some(h)) = (live.video_width, live.video_height) {
                session.video_dims.insert(msg_id, (w, h));
            }
            if let Some(reference) = &live.sticker_ref {
                session.sticker_refs.insert(msg_id, reference.clone());
            }
            if let Some(thumb) = &live.photo_thumbnail {
                session.put_photo_thumb(msg_id, thumb.clone());
            }
            if let Some(reference) = &live.document_ref {
                session.document_refs.insert(msg_id, reference.clone());
            }
            if let Some(thumb) = &live.document_thumbnail {
                session.document_thumbs.insert(msg_id, thumb.clone());
            }
            if live.gif_playback {
                session.gif_videos.insert(msg_id);
            }
            if live.sticker_animated || live.sticker_lottie {
                session.sticker_anim.insert(msg_id, (live.sticker_animated, live.sticker_lottie));
            }
            if let Some(thumb) = &live.sticker_thumbnail {
                session.sticker_thumbs.insert(msg_id, thumb.clone());
            }
            if let Some(thumb) = &live.location_thumbnail {
                session.location_thumbs.insert(msg_id, thumb.clone());
            }
            if let Some(thumb) = live.link_preview.as_ref().and_then(|p| p.thumbnail.as_ref()) {
                session.preview_thumbs.insert(msg_id, thumb.clone());
            }
            if live.view_once {
                session.view_once_ids.insert(msg_id);
            }
            if let (Some(jid), Some(name)) = (&live.sender_jid, &live.sender_verified_name) {
                session.verified_names.insert(jid.clone(), name.clone());
                session.verified_checked.insert(jid.clone());
            }
            if let (Some(jid), Some(level)) = (&live.sender_jid, &live.sender_verified_level) {
                session.verified_levels.insert(jid.clone(), level.clone());
            }
            if !live.mentions.is_empty() {
                session.message_mentions.insert(msg_id, live.mentions.clone());
            }
            // The sender's resolved name joins the name
            // directory under the sender's JID and under every
            // counterpart form the session knows for them,
            // so a mention of this sender
            // resolves under whichever form it carries.
            if let (Some(jid), Some(name)) = (&live.sender_jid, &live.sender) {
                if !name.is_empty() && !is_unresolved_identifier(name) {
                    session.insert_name_all_forms(jid, name);
                }
            }
            let mut flags = session.flags.get(&msg_id).copied().unwrap_or(0);
            if live.starred {
                flags |= store::FLAG_STARRED;
            }
            if live.pinned {
                flags |= store::FLAG_PINNED_MESSAGE;
            }
            // Keep state lives only in the archive's flag
            // word: a backend copy never carries it, so when
            // the resolved word lacks the keep bit (the
            // session map has no entry for this message, or
            // only a partial one: a server star or pin report
            // for an unmirrored message creates an entry
            // holding just that bit), a re-upsert of a kept
            // disappearing message would place it as unkept
            // with its own past expiry and the expiry tick
            // would delete the archive row the store's own
            // expiry pass exempts (items 101/103). Fold the
            // stored keep bit in.
            if flags & store::FLAG_KEPT == 0 && live.expires_at != 0 {
                if let Some(store) = &session.store {
                    if let Ok(stored) = store.message_flags(&live.chat_jid, &live.id) {
                        flags |= stored & store::FLAG_KEPT;
                    }
                }
            }
            // The deleted bit folds the same way:
            // a message revoked in a previous session carries
            // its tombstone only in the archive's flag word,
            // so a re-upsert whose session entry is absent or
            // partial would otherwise place the row live and
            // quote its body in the preview again.
            if flags & store::FLAG_DELETED == 0 {
                if let Some(store) = &session.store {
                    if let Ok(stored) = store.message_flags(&live.chat_jid, &live.id) {
                        flags |= stored & store::FLAG_DELETED;
                    }
                }
            }
            // A server copy already carrying the state a pending
            // star or pin change was aiming at settles that
            // change: the backend accepted it, so a failure
            // report arriving later for it must not roll anything
            // back. A copy showing neither state settles nothing
            // (it may predate the change). No event reports a
            // message pin adopted elsewhere, so this adoption is
            // the pin's only confirmation path.
            if live.starred && self.conversation.pending_stars.get(&msg_id) == Some(&false) {
                self.conversation.pending_stars.remove(&msg_id);
            }
            if live.pinned && self.conversation.pending_pins.get(&msg_id) == Some(&false) {
                self.conversation.pending_pins.remove(&msg_id);
            }
            if flags != session.flags.get(&msg_id).copied().unwrap_or(0) {
                if flags == 0 {
                    // Same rule as `set_live_flag`: the flag map
                    // holds only messages that carry flags.
                    session.flags.remove(&msg_id);
                } else {
                    session.flags.insert(msg_id, flags);
                }
            }
            if session.store.is_some() {
                if self.session.event_batch.active {
                    // Deferred to the batch flush, which writes
                    // every queued upsert in one transaction; the
                    // flags are resolved there, not captured here.
                    // A message the flush's own trim drains before
                    // the write step resolves from the trim's
                    // flag snapshot instead.
                    self.session.event_batch.store_writes.push(live.clone());
                } else if let Some(store) = &session.store {
                    if let Err(error) = store.upsert_message(live, flags) {
                        archive_write_error = Some(error);
                    }
                }
            }
            session.jids.entry(chat_id).or_insert_with(|| live.chat_jid.clone());
            // Monotonic, like the archive's stamp and the
            // chat upsert's (see apply_chat_upsert): filing
            // an older message must not move the stamp back.
            let stamp = prev_activity.map_or(live.timestamp, |prev| prev.max(live.timestamp));
            session.times.insert(chat_id, stamp);
            // One position lookup serves the poll merge, the
            // delivery merge and the placement below: scanning
            // the chat's vec separately for each would make
            // filing a history burst quadratic per chat. Nothing
            // mutates the vec between here and the
            // placement, so the position stays valid.
            let mut existing_pos = session.message_position(chat_id, msg_id);
            // The synthetic ID of a Failed echo bound to this
            // upsert's protocol ID, when one exists: the send
            // was reported failed (unconfirmed) and this upsert
            // is the evidence it landed after all, so the echo
            // reconciles with this row instead of duplicating
            // it. Found by walking this chat's rows (bounded by
            // the retention window) and checking the rare Failed
            // rows against the binding map: the map itself holds
            // an entry per filed message, so scanning IT per
            // outgoing upsert made filing a burst quadratic in
            // the map's size.
            let failed_bound_id: Option<u64> = if live.from_me {
                session.messages.get(&chat_id).and_then(|rows| {
                    rows.iter()
                        .filter(|(_, m)| m.delivery == Some(Delivery::Failed) && m.is_mine())
                        .find(|(_, m)| {
                            self.session.protocol_ids.get(&m.id).is_some_and(|p| p == &live.id)
                        })
                        .map(|(_, m)| m.id)
                })
            } else {
                None
            };
            // Duplicate collapse: the confirmed row for this
            // protocol ID is already filed (existing_pos), and a
            // Failed echo bound to the same ID still sits under
            // its synthetic ID. The echo is the same message in
            // an unconfirmed state, so it goes; the index is
            // rebuilt over the final vec and the confirmed row's
            // position is looked up again on the rebuilt index.
            if existing_pos.is_some() {
                if let Some(bound_id) = failed_bound_id.filter(|bound_id| *bound_id != msg_id) {
                    let dup_pos = session.messages.get(&chat_id).and_then(|rows| {
                        rows.iter().position(|(_, m)| {
                            m.id == bound_id && m.delivery == Some(Delivery::Failed) && m.is_mine()
                        })
                    });
                    if let Some(dup_pos) = dup_pos {
                        let removed =
                            session.messages.get_mut(&chat_id).map(|rows| rows.remove(dup_pos));
                        if let Some((_, removed_msg)) = removed {
                            session.note_ephemeral(
                                chat_id,
                                removed_msg.id,
                                removed_msg.expires_at,
                                0,
                            );
                            session.rebuild_msg_index(chat_id);
                            Self::retarget_preview_source(
                                &mut self.chatlist.preview_sources,
                                &self.session.sender_jids,
                                chat_id,
                                removed_msg.id,
                                session.messages.get(&chat_id),
                            );
                            existing_pos = session.message_position(chat_id, msg_id);
                        }
                    }
                }
            }
            let entry = session.messages.entry(chat_id).or_default();
            let mut converted = to_message_with_flags(live, flags);
            placed_deleted = converted.deleted;
            // A poll creation re-delivered (history sync, a
            // receipt-driven re-upsert) carries zero counts and no
            // ballots: keep the tallies the mirror has already
            // aggregated, the same merge the archive write applies.
            if let MessageKind::Poll { options: new_options, my_votes: new_mine, .. } =
                &mut converted.kind
            {
                if let Some((_, old)) = existing_pos.and_then(|pos| entry.get(pos)) {
                    if let MessageKind::Poll { options: old_options, my_votes: old_mine, .. } =
                        &old.kind
                    {
                        if old_options.len() == new_options.len() {
                            for (new, old_count) in new_options.iter_mut().zip(old_options.iter()) {
                                new.1 = old_count.1;
                            }
                            *new_mine = old_mine.clone();
                        }
                    }
                }
            }
            // Reactions merge like polls: a re-delivered
            // creation (history sync, a receipt-driven
            // re-upsert) carries no reactions, because
            // reactions arrive as their own updates, so letting
            // its empty summary replace the row would erase
            // every reaction the mirror has collected. A copy
            // that states a summary (a channel aggregate) wins;
            // silence keeps the known counts.
            if converted.reactions.is_empty() {
                if let Some((_, old)) = existing_pos.and_then(|pos| entry.get(pos)) {
                    if !old.reactions.is_empty() {
                        converted.reactions = old.reactions.clone();
                    }
                }
            }
            // Delivery merges monotonically across re-upserts,
            // the same discipline as the poll tallies above: a
            // re-delivered copy carries at best the state its
            // payload states, and a Read the receipts already
            // proved must never fall back to a lesser tick.
            if converted.delivery.is_some() {
                if let Some((_, old)) = existing_pos.and_then(|pos| entry.get(pos)) {
                    let rank = |d: Delivery| match d {
                        Delivery::Failed | Delivery::Sending => 0,
                        Delivery::Sent => 1,
                        Delivery::Delivered => 2,
                        Delivery::Read => 3,
                    };
                    if let (Some(new_d), Some(old_d)) = (converted.delivery, old.delivery) {
                        if rank(old_d) > rank(new_d) {
                            converted.delivery = Some(old_d);
                        }
                    }
                }
            }
            // Replace a pending local echo of this outgoing message.
            // Text echoes match on body; media echoes match on kind,
            // because their display bodies legitimately differ
            // between the echo and the backend upsert (a sticker
            // echoes as "Sticker" but upserts as "[sticker]", so
            // body matching could never retire it).
            // Oldest-first, so quick repeats retire in send order.
            let echo_pos = if live.from_me {
                entry.iter().position(|(_, m)| {
                    // A Sending echo retires by content, as
                    // before. A Failed echo retires only when it
                    // is the echo bound to THIS protocol ID: its
                    // failure was unconfirmed, and this upsert is
                    // the confirmation, so the upsert takes its
                    // slot instead of filing a second row.
                    (m.delivery == Some(Delivery::Sending)
                        || (Some(m.id) == failed_bound_id && m.delivery == Some(Delivery::Failed)))
                        && (m.body == live.body
                            || (!matches!(converted.kind, MessageKind::Text)
                                && std::mem::discriminant(&m.kind)
                                    == std::mem::discriminant(&converted.kind)))
                })
            } else {
                None
            };
            // The delivery state the placement is about to put
            // in the mirror (after the merges above): the batch
            // overlay records it so the flush writes the merged
            // state, not the upsert's rawer copy.
            let placed_delivery = converted.delivery;
            // The expiry the placement is about to put in the
            // mirror, and the one it replaces (the echo's or
            // the previous copy's): the ephemeral index entry
            // follows the swap below.
            let placed_expires = converted.expires_at;
            // The replaced row's expiry (an echo's or a
            // previous copy's), and the echo's own ID when an
            // echo is retired: the index notes are applied
            // after the placement chain, when the entry borrow
            // has ended.
            // The memoized preview source, maintained across the
            // placement below: an absent entry is computed once.
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.chatlist.preview_sources.entry(chat_id)
            {
                if let Some((ts, m)) = entry.iter().max_by_key(|(ts, _)| *ts) {
                    slot.insert((*ts, m.id, self.session.sender_jids.get(&m.id).cloned()));
                }
            }
            // Rows also arrive by direct append (echoes and system
            // rows via push_message), which no placement maintains
            // the memo for: an appended row stamped at or past the
            // memo's stamp is the selection (last among ties), so
            // adopt it before the judgment below reads the memo.
            let prev_source = match self.chatlist.preview_sources.get(&chat_id).cloned() {
                Some((cts, cid, cjid)) => match entry.last() {
                    Some((lts, lm)) if *lts > cts || (*lts == cts && lm.id != cid) => {
                        Some((*lts, lm.id, self.session.sender_jids.get(&lm.id).cloned()))
                    }
                    _ => Some((cts, cid, cjid)),
                },
                None => None,
            };
            let mut replaced_expires = 0;
            let mut retired_echo: Option<(u64, u64)> = None;
            let mut is_new_push = false;
            if let Some(pos) = existing_pos {
                // The exact-ID row is authoritative: since
                // echoes are filed under the send's protocol
                // ID, the confirming upsert lands here, and a
                // content-matched echo of a different send
                // must not be retired in its place.
                replaced_expires = entry[pos].1.expires_at;
                entry[pos] = (live.timestamp, converted);
            } else if let Some(pos) = echo_pos {
                // The echo's local ID gives its slot to the real
                // message: the index follows the swap, so the
                // slot keeps exactly one faithful entry.
                let echo_msg_id = entry[pos].1.id;
                let echo_expires = entry[pos].1.expires_at;
                entry[pos] = (live.timestamp, converted);
                retired_echo = Some((echo_msg_id, echo_expires));
                if let Some(index) = session.msg_index.get_mut(&chat_id) {
                    index.remove(&echo_msg_id);
                    index.insert(msg_id, pos);
                }
            } else {
                entry.push((live.timestamp, converted));
                is_new_push = true;
                // The push appends without moving any other
                // row, so the new row's position can join the
                // index at once: the next upsert for this chat
                // (a receipt, a redelivery) finds it in O(1)
                // instead of scanning.
                session.msg_index.entry(chat_id).or_default().insert(msg_id, entry.len() - 1);
            }

            new_incoming = is_new_push && !live.from_me;
            if self.session.event_batch.active {
                // Sorted once when the batch finishes. In-batch
                // readers of this vec look messages up by ID or
                // by minimum timestamp, never by position, so the
                // deferral cannot change what they find.
                self.session.event_batch.unsorted_chats.insert(chat_id);
                if let Some(d) = placed_delivery {
                    self.session.event_batch.record_delivery(msg_id, backend_delivery(d));
                }
            } else {
                entry.sort_by_key(|(ts, _)| *ts);
                // The sort may have moved rows: rebuild the
                // chat's position index from the final order
                // (the entry borrow ends here, before the
                // rebuild takes the session again).
                session.rebuild_msg_index(chat_id);
                // The placement may have grown the vec past
                // the retention window: trim after
                // the sort, so the rows that leave are the
                // oldest by position, not by arrival.
                session.trim_chat_window(chat_id, None);
            }
            // The ephemeral index follows the placement: a retired
            // echo's entry goes, the placed message's names its expiry.
            if let Some((echo_msg_id, echo_expires)) = retired_echo {
                session.note_ephemeral(chat_id, echo_msg_id, echo_expires, 0);
            }
            session.note_ephemeral(chat_id, msg_id, replaced_expires, placed_expires);
            // The placed row is the preview's source exactly when
            // it is the row the shared selection names after this
            // placement: a newer stamp, or a tied stamp when the
            // row landed after the old source (a fresh push appends
            // last; a re-upsert of the source, or the retirement
            // of the echo that was the source, keeps the slot).
            let source_after = match prev_source {
                None => (live.timestamp, msg_id, live.sender_jid.clone()),
                Some((cts, cid, cjid)) => {
                    if live.timestamp > cts
                        || (live.timestamp == cts
                            && (is_new_push
                                || cid == msg_id
                                || retired_echo.is_some_and(|(echo_id, _)| echo_id == cid)))
                    {
                        (live.timestamp, msg_id, live.sender_jid.clone())
                    } else if retired_echo.is_some_and(|(echo_id, _)| echo_id == cid) {
                        // The retired echo was the source and the
                        // confirmed row stamps lower: the memo must
                        // name a living row, so it follows the shared
                        // selection instead of keeping the dead entry.
                        // The selection is read here, from the
                        // post-placement mirror, only on this leg:
                        // computing it for every placement made each
                        // upsert scan the chat's whole retained vec,
                        // and a paged chat retains without bound. The
                        // stable sort keeps tied rows in placement
                        // order and the trim drains the oldest.
                        session
                            .messages
                            .get(&chat_id)
                            .and_then(|rows| {
                                rows.iter()
                                    .max_by_key(|(ts, _)| *ts)
                                    .map(|(ts, m)| (*ts, m.id, None))
                            })
                            .unwrap_or((live.timestamp, msg_id, live.sender_jid.clone()))
                    } else {
                        (cts, cid, cjid)
                    }
                }
            };
            self.chatlist.preview_sources.insert(chat_id, source_after);
        }
        // "Keep chats archived" OFF: a new incoming message brings
        // an archived chat back to the main list (WhatsApp's rule).
        if !live.from_me && !self.chatlist.keep_archived {
            let was_archived =
                self.chatlist.chats.iter().find(|c| c.id == chat_id).is_some_and(|c| c.archived);
            if was_archived {
                if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                    c.archived = false;
                }
                if self.session.event_batch.active {
                    // The flush writes the row from the mirror,
                    // which already carries the unarchive above.
                    self.session.event_batch.chat_rows_dirty.insert(chat_id);
                } else {
                    let snapshot = self.session.live.as_ref().and_then(|session| {
                        let jid = session.jids.get(&chat_id)?.clone();
                        let ts = session.times.get(&chat_id).copied().unwrap_or(0);
                        let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id)?.clone();
                        Some((chat, jid, ts))
                    });
                    if let (Some((chat, jid, ts)), Some(session)) = (snapshot, &self.session.live) {
                        if let Some(store) = &session.store {
                            let _ = store.upsert_chat(&self.chat_row_to_live(&chat, &jid, ts));
                        }
                    }
                }
            }
        }
        // Keep the chat list preview in step even without a ChatUpsert.
        if !self.chatlist.chats.iter().any(|c| c.id == chat_id) {
            self.apply_chat_upsert(&LiveChat {
                jid: live.chat_jid.clone(),
                title: live.sender.clone().unwrap_or_else(|| "Live chat".to_owned()),
                kind: if live.chat_jid.ends_with("@g.us") {
                    LiveChatKind::Group
                } else if live.chat_jid.ends_with("@newsletter") {
                    LiveChatKind::Channel
                } else {
                    LiveChatKind::Dm
                },
                preview: if placed_deleted {
                    "This message was deleted".to_owned()
                } else {
                    glanceable_text(live)
                },
                preview_sender: if live.chat_jid.ends_with("@g.us") && !live.from_me {
                    live.sender.clone()
                } else {
                    None
                },
                timestamp: live.timestamp,
                unread: 0,
                unread_reported: false,
                archived: false,
                locked: false,
                pinned: false,
                ephemeral_secs: 0,
                muted: false,
                mute_until: 0,
                parent_jid: None,
                is_parent: false,
                from_history: false,
            });
        }
        if let Some(error) = &archive_write_error {
            self.surface_archive_write_failure(error);
        }
        // Protocol-id bookkeeping (receipts, reactions, read marks).
        // Read-by-action: a new incoming message queues for a read
        // receipt even when its chat is the one on screen. Arrival
        // alone never sends the receipt; the queue drains only
        // after a real user action (see `note_read_engagement`).
        let app_msg_id = message_id(&live.chat_jid, &live.id);
        self.session.protocol_ids.insert(app_msg_id, live.id.clone());
        if let Some(jid) = &live.sender_jid {
            self.note_sender_jid(app_msg_id, jid);
        }
        if new_incoming {
            self.session.unread_live.entry(chat_id).or_default().push(live.id.clone());
        }
        // Queue the OS notification for a genuinely new incoming
        // message; the per-frame drain applies the user's settings
        // (toggles, mute, preview, focus) before firing. History
        // never queues: a message stamped before this connection
        // came up is first-sync or offline catch-up, and a popup
        // for it would be noise about the past. The fake backend
        // is exempt: its clock is scripted, so the stamp
        // comparison is meaningless there and the demo keeps its
        // previous behavior.
        let history =
            self.session.live.as_ref().is_some_and(|s| {
                !s.fake && crate::notify::is_history(live.timestamp, s.connected_at)
            });
        if new_incoming && !history {
            if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == chat_id) {
                // Blocked state gates the popup like mute does:
                // the chat itself for a direct chat with a
                // blocked contact, the message's sender inside a
                // group. The server stops delivering a blocked
                // contact's messages, but anything already in
                // flight or synced can still land here.
                let blocked = self.session.blocked_chats.contains(&chat_id)
                    || live
                        .sender_jid
                        .as_deref()
                        .is_some_and(|j| self.session.blocked_chats.contains(&jid_id(j)));
                // Whether the message mentions the account
                // holder: the wire's mentioned JIDs against the
                // account's own JIDs, device parts aside. It is
                // the one exception WhatsApp keeps to its rule
                // that archived chats do not notify, so the
                // planner needs it beside the archived flag
                // (the keep-archived step above has already run,
                // so the flag read here is the settled one).
                let own_jids = self.own_jids();
                let mentions_me = !own_jids.is_empty()
                    && live.mentions.iter().any(|mentioned| {
                        own_jids.iter().any(|own| {
                            crate::chat_list::strip_device_part(own)
                                == crate::chat_list::strip_device_part(mentioned)
                        })
                    });
                self.session.pending_notifications.push(crate::notify::NotifyRequest {
                    chat_id,
                    title: chat.title.clone(),
                    kind: chat.kind,
                    muted: chat.muted,
                    blocked,
                    locked: chat.locked,
                    archived: chat.archived,
                    mentions_me,
                    sender: live.sender.clone(),
                    // The queued body is the only text the popup
                    // planner can ever show, so a view-once
                    // message queues its placeholder here: its
                    // caption cannot reach a popup (or the lock
                    // screen) whatever the preview toggle says.
                    body: glanceable_text(live),
                });
            }
        }
        // Whether this upsert moved a field the chat filter
        // reads (the preview for search, the unread count for
        // the Unread filter) or the activity stamp the list
        // order reads: any of those is a roster change,
        // so the filtered views recompute instead of
        // serving positions computed from the old row.
        let mut roster_changed = prev_activity.is_some_and(|prev| prev != live.timestamp);
        let mut preview_moved = false;
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            // The preview names the chat's newest message, the
            // same rule the archive's write enforces through
            // its stamp gate: an older message filing late (a
            // replayed history chunk, an on-demand page) must
            // not move it, because the write-through below is
            // stamped with the chat's current activity stamp
            // and would otherwise cement the old preview into
            // the archive past that gate. Newest is judged
            // against the messages the mirror still holds,
            // not against the session's activity stamp: the
            // stamp is monotonic and keeps naming a message
            // a delete has since removed, so an edit of the
            // surviving newest message would never move the
            // preview again. The upsert is the preview's
            // source only when it is the row the removal
            // refresh's own selection would name, the last
            // row among those tied for the newest stamp: an
            // edit of a tied message the preview does not
            // name must not steal the preview from the tied
            // message it does name. The selection is the
            // memoized preview source (maintained at placement
            // and at every removal refresh), so the judgment
            // is O(1) even for paged chats whose mirror holds
            // the whole history; the scan below is only the
            // cold path for a chat whose entry was never set.
            let preview_fresh = match self
                .session
                .live
                .as_ref()
                .and_then(|s| s.messages.get(&chat_id))
            {
                Some(msgs) if !msgs.is_empty() => {
                    let source = match self.chatlist.preview_sources.get(&chat_id) {
                        Some(s) => s.clone(),
                        None => {
                            let s = msgs
                                .iter()
                                .max_by_key(|(ts, _)| *ts)
                                .map(|(ts, m)| (*ts, m.id, None))
                                .unwrap_or((live.timestamp, app_msg_id, live.sender_jid.clone()));
                            self.chatlist.preview_sources.insert(chat_id, s.clone());
                            s
                        }
                    };
                    source.0 == live.timestamp && source.1 == app_msg_id
                }
                _ => prev_activity.is_none_or(|prev| live.timestamp >= prev),
            };
            if preview_fresh {
                preview_moved = true;
                // A tombstone's preview is the placeholder
                // alone, as in both refresh helpers (items
                // 38/56): a re-upsert of a revoked message
                // must not resurrect its body here.
                let new_preview = if placed_deleted {
                    "This message was deleted".to_owned()
                } else {
                    glanceable_text(live)
                };
                let new_time = fmt_time(live.timestamp);
                roster_changed =
                    roster_changed || chat.preview != new_preview || chat.time != new_time;
                chat.preview = new_preview;
                chat.time = new_time;
                // Snippet anatomy for the row: ticks when the
                // latest message is ours, a media label when
                // it is not text.
                chat.preview_mine = live.from_me;
                chat.preview_delivery = if live.from_me {
                    Some(match live.delivery {
                        Some(backend::DeliveryState::Read) => Delivery::Read,
                        Some(backend::DeliveryState::Delivered) => Delivery::Delivered,
                        Some(backend::DeliveryState::Sent) | None => Delivery::Sent,
                        Some(backend::DeliveryState::Sending) => Delivery::Sending,
                        Some(backend::DeliveryState::Failed) => Delivery::Failed,
                    })
                } else {
                    None
                };
                chat.preview_media = if placed_deleted {
                    None
                } else {
                    core::model::PreviewMedia::of(&to_kind(&live.kind))
                };
                // The group prefix follows the placed message
                // like the rest of the anatomy: an
                // upsert with no paired ChatUpsert (an
                // undecryptable placeholder, an own poll, event
                // or forward) otherwise keeps the previous
                // sender's name over the new text, in the row
                // and in the persisted copy.
                if chat.kind == core::model::ChatKind::Group {
                    let new_sender = if live.from_me { None } else { live.sender.clone() };
                    roster_changed = roster_changed || chat.preview_sender != new_sender;
                    chat.preview_sender = new_sender;
                }
            }
            roster_changed = roster_changed || (new_incoming && !counted_in_seed);
            // Only a genuinely new message raises the unread badge;
            // re-upserts (edits, votes, stars) must not. The
            // badge also rises in the currently open chat: under
            // read-by-action the message is not read yet just
            // because it arrived while the screen was open, and it
            // clears when the user acts (see the flush in
            // conversation.rs). A history message in a chat the
            // history payload seeded is already counted by that
            // seed: it files and queues for receipts like any
            // arrival, but the badge must not count it twice
            if new_incoming && !counted_in_seed {
                // Saturating: a history seed can carry the
                // wire's own maximum count, and one more
                // arrival must not wrap the badge back to zero.
                chat.unread = chat.unread.saturating_add(1);
            }
        }
        // The archive row must carry the badge the mirror now
        // shows: the increment above is the only place the count
        // grows, and the arrival upsert's own row write carries
        // the pre-increment count (merged from the known value,
        // see apply_chat_upsert), so without this write a restart
        // would reload a smaller count than the list showed. An
        // own message that moved the preview needs the same
        // write for the preview itself: its message row is
        // archived either way, but nothing else ever writes
        // the chat row for a send, so a restart would reload
        // the preview the chat had before it. A re-upsert of
        // an incoming message that moves the preview (an edit
        // of the newest message) needs it for the same reason:
        // nothing else writes the chat row for an edit either.
        // Inside a batch the write defers to the flush, like the
        // message rows.
        if new_incoming || preview_moved {
            if self.session.event_batch.active {
                self.session.event_batch.chat_rows_dirty.insert(chat_id);
            } else {
                self.persist_chat_row(chat_id);
            }
        }
        self.sort_live_chats();
        if roster_changed {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        if chat_id == self.chatlist.selected_chat {
            self.sync_conversation();
        }
        new_incoming
    }

    /// Sorts the chat list by latest activity. Inside an event
    /// batch the sort is deferred to the end of the batch (see
    /// [`EventBatch`]): a burst would otherwise re-sort the whole
    /// list per event. The list is only ever rendered between
    /// batches, so the deferral is invisible.
    pub(super) fn sort_live_chats(&mut self) {
        if self.session.event_batch.active {
            self.session.event_batch.chats_dirty = true;
            return;
        }
        self.sort_live_chats_now();
    }

    /// The immediate chat-list sort behind [`App::sort_live_chats`].
    pub(super) fn sort_live_chats_now(&mut self) {
        if let Some(session) = &self.session.live {
            let times = &session.times;
            self.chatlist.chats.sort_by(|a, b| {
                times.get(&b.id).copied().unwrap_or(0).cmp(&times.get(&a.id).copied().unwrap_or(0))
            });
        }
    }

    /// Writes my own reaction into the actor map and derives
    /// the message's counts from it, the exact bookkeeping the
    /// ReactionUpdate handler runs when the server reports a
    /// reaction. The optimistic send path and the failure
    /// rollback both go through here so local state has a single
    /// representation: when the server's echo of my change
    /// arrives it re-applies the identical write and nothing
    /// moves, and a rollback is the same write with the older
    /// value. `mine` is my current emoji, or None for no
    /// reaction.
    pub(crate) fn apply_my_reaction_to_actors(
        &mut self,
        chat_id: u64,
        msg_id: u64,
        mine: Option<&str>,
    ) {
        let key = format!("{chat_id}:{msg_id}");
        let counts = {
            let actors = self.conversation.reaction_actors.entry(key.clone()).or_default();
            match mine {
                Some(emoji) => {
                    actors.insert("Me".to_owned(), emoji.to_owned());
                }
                None => {
                    actors.remove("Me");
                }
            }
            count_reactions(actors)
        };
        if let Some(entry) = self.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in entry.iter_mut() {
                if m.id == msg_id {
                    m.reactions = counts.clone();
                }
            }
        }
        if counts.is_empty() {
            self.conversation.reaction_actors.remove(&key);
        }
        if self.chatlist.selected_chat == chat_id {
            if let Some(msg) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
                msg.reactions = counts;
            }
        }
    }

    /// Sets a message's reaction counts outright, in the
    /// session mirror and the open conversation. Channel
    /// updates carry aggregate counts with no actor list
    /// behind them, so their optimistic writes and rollbacks
    /// set the counts directly instead of deriving them from
    /// the actor map the way chat reactions do.
    pub(crate) fn set_message_reactions(
        &mut self,
        chat_id: u64,
        msg_id: u64,
        counts: Vec<(String, u32)>,
    ) {
        if let Some(entry) = self.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in entry.iter_mut() {
                if m.id == msg_id {
                    m.reactions = counts.clone();
                }
            }
        }
        if self.chatlist.selected_chat == chat_id {
            if let Some(msg) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
                msg.reactions = counts;
            }
        }
    }

    /// The receipt log's size cap: at most 4,096 message
    /// histories are kept. Past the cap the OLDEST histories
    /// drop, in first-insertion order, and the recent ones
    /// stay. Clearing wholesale at the cap would silently
    /// empty the Message info history of every message at
    /// once. Keys already forgotten leave
    /// a stale slot in the order queue; the prune skips them.
    pub(crate) fn prune_receipt_log(&mut self) {
        const RECEIPT_LOG_CAP: usize = 4096;
        while self.session.receipt_log.len() > RECEIPT_LOG_CAP {
            let Some(oldest) = self.session.receipt_log_order.pop_front() else { break };
            self.session.receipt_log.remove(&oldest);
        }
    }

    /// Drops every per-message helper entry kept for one live
    /// message: its protocol ID, sender JID, receipt log,
    /// reaction state, archive flags, and any pending read
    /// receipt. Called when a message leaves the session mirror
    /// (today: a disappearing message whose timer ran out), so
    /// the helper maps stay scoped to the messages the mirror
    /// actually holds instead of gaining an entry for every
    /// message ever seen. Nothing here is consulted for a
    /// message that is no longer rendered, so lookups for the
    /// messages that remain are unaffected.
    pub(crate) fn forget_live_message(
        &mut self,
        chat_id: u64,
        msg_id: u64,
        protocol_id: Option<&str>,
    ) {
        self.session.protocol_ids.remove(&msg_id);
        self.session.interactive_answers.remove(&msg_id);
        if let Some(session) = &mut self.session.live {
            session.photo_refs.remove(&msg_id);
            // Every per-message map goes: media refs
            // and thumbnails of every kind, mentions, poll
            // ballots. A forgotten message that leaves refs
            // behind keeps dead bytes and stale state the next
            // message with a recycled id would inherit.
            session.voice_refs.remove(&msg_id);
            session.video_refs.remove(&msg_id);
            session.remove_video_thumb(msg_id);
            session.poster_refs.remove(&msg_id);
            session.video_dims.remove(&msg_id);
            session.sticker_refs.remove(&msg_id);
            session.sticker_anim.remove(&msg_id);
            session.sticker_thumbs.remove(&msg_id);
            session.document_refs.remove(&msg_id);
            session.document_thumbs.remove(&msg_id);
            session.location_thumbs.remove(&msg_id);
            session.preview_thumbs.remove(&msg_id);
            session.remove_photo_thumb(msg_id);
            session.message_mentions.remove(&msg_id);
            session.poll_ballots.remove(&msg_id);
            // The ephemeral index entry goes too:
            // every removal path funnels through here, so this
            // one drop keeps the index scoped to the messages
            // the mirror holds.
            session.drop_ephemeral(chat_id, msg_id);
        }
        self.media.photo_fetch.remove(&msg_id);
        self.media.voice_fetch.remove(&msg_id);
        self.media.video_fetch.remove(&msg_id);
        self.media.poster_fetch.remove(&msg_id);
        self.media.sticker_fetch.remove(&msg_id);
        self.media.video_files.remove(&msg_id);
        self.media.video_bytes.remove(&msg_id);
        self.media.textures.remove(&msg_id);
        self.drop_sender_jid(msg_id);
        self.session.receipt_log.remove(&msg_id);
        self.session.receipt_log_order.retain(|id| *id != msg_id);
        self.conversation.my_reactions.remove(&msg_id);
        self.conversation.pending_reactions.remove(&msg_id);
        self.conversation.pending_channel_reactions.remove(&msg_id);
        // Pending action state for the forgotten message:
        // a star/pin/keep/vote outcome arriving later must
        // not resurrect bookkeeping for a message that is gone.
        self.conversation.pending_stars.remove(&msg_id);
        self.conversation.pending_pins.remove(&msg_id);
        self.conversation.pending_keeps.remove(&msg_id);
        self.conversation.pending_poll_votes.remove(&msg_id);
        self.conversation.pending_edits.remove(&msg_id);
        self.conversation.pending_revokes.remove(&msg_id);
        self.conversation.reaction_actors.remove(&format!("{chat_id}:{msg_id}"));
        if let Some(pid) = protocol_id {
            let mut drained = false;
            if let Some(pending) = self.session.unread_live.get_mut(&chat_id) {
                pending.retain(|p| p != pid);
                drained = pending.is_empty();
            }
            if drained {
                self.session.unread_live.remove(&chat_id);
            }
        }
        if let Some(session) = &mut self.session.live {
            session.flags.remove(&msg_id);
        }
    }

    /// Sets (or clears with `flags = 0`) archive flags for one
    /// message and persists them when a store row exists.
    pub(crate) fn set_live_flag(&mut self, chat_id: u64, msg_id: u64, bit: i64, on: bool) {
        let protocol_id = self.session.protocol_ids.get(&msg_id).cloned();
        if let Some(session) = &mut self.session.live {
            let flags = {
                let entry = session.flags.entry(msg_id).or_insert(0);
                if on {
                    *entry |= bit;
                } else {
                    *entry &= !bit;
                }
                *entry
            };
            if flags == 0 {
                // Absence and zero mean the same to every reader
                // (all read with `unwrap_or(0)`); keep the map
                // scoped to messages that actually carry flags.
                // The store write below still persists the zero.
                session.flags.remove(&msg_id);
            }
            // A flag change landing after the retention trim
            // drained this row writes through to the batch's
            // drain snapshot as well: the deferred
            // flush resolves a drained row's word from that
            // snapshot, so a change recorded only in the live
            // map (whose store write above matches no row
            // while the write is still queued) would be lost
            // or resurrected from the frozen word.
            if let Some(snapshot) = self.session.event_batch.trimmed_flags.get_mut(&msg_id) {
                if on {
                    *snapshot |= bit;
                } else {
                    *snapshot &= !bit;
                }
            }
            // Persist through a targeted flags-only UPDATE.
            // Rebuilding the whole row from the UI model would
            // zero the timestamp and erase quote, preview and
            // view-once data on every star/pin/revoke. The write changes
            // the one bit in the stored word rather than replacing
            // the word with the session map's: the map holds no
            // entry for a message the mirror no longer retains
            // (the trim removes it), so a word derived from the
            // map would start from zero and drop every other bit
            // the archive row carries.
            if let (Some(store), Some(jid), Some(pid)) =
                (&session.store, session.jids.get(&chat_id), protocol_id)
            {
                let _ = store.update_message_flag(jid, &pid, bit, on);
            }
            // A starred or deleted bit is one the Starred
            // panel renders from the archive. The bump is
            // unconditional for those two bits: for a message
            // the mirror no longer retains, the map above ends
            // byte-identical whether or not the archive row
            // carried the bit (an unstar from another device
            // creates the entry at zero, clears nothing, and
            // removes it again), while the store write still
            // cleared the bit in the archive, so the map cannot
            // witness whether the panel's source moved.
            // The other bits (pin, keep, view-once)
            // are not inputs of the panel's query or rows.
            if bit & (store::FLAG_STARRED | store::FLAG_DELETED) != 0 {
                session.note_archive_starred_change();
            }
        }
    }

    /// Marks a view-once message opened, in memory and in the
    /// archive. The in-memory set drives the bubble's opened
    /// presentation for this session; the stored flag
    /// ([`store::FLAG_VIEW_ONCE_OPENED`]) is what start_live
    /// seeds that set from after a restart, so an opened
    /// view-once message never presents as unopened again:
    /// once opened, it stays opened.
    pub(crate) fn mark_view_once_opened(&mut self, msg_id: u64) {
        if !self.media.opened_view_once.insert(msg_id) {
            return;
        }
        let chat_id = self.session.live.as_ref().and_then(|session| {
            session
                .messages
                .iter()
                .find(|(_, msgs)| msgs.iter().any(|(_, m)| m.id == msg_id))
                .map(|(chat_id, _)| *chat_id)
        });
        if let Some(chat_id) = chat_id {
            self.set_live_flag(chat_id, msg_id, store::FLAG_VIEW_ONCE_OPENED, true);
        }
    }

    /// Handles a delete-for-everyone for one message: the native
    /// behaviour, the message is replaced by the placeholder.
    pub(crate) fn apply_revoke(
        &mut self,
        chat_id: u64,
        chat_jid: &str,
        msg_id: u64,
        protocol_id: &str,
    ) {
        // The protocol-id bookkeeping an upsert would have done,
        // so the flag write-through below finds the archive row
        // even for a message this session has not re-upserted.
        // The seed creates entries only for the rows it seeds,
        // so without this insert a message beyond the seed
        // window had no entry at all: the write-through and the
        // file removal both resolved through the map and
        // silently did nothing for exactly that population.
        // The sibling settled verbs (star, pin, keep)
        // record the ID the same way; delete-for-me keys its
        // work by it directly.
        self.session.protocol_ids.insert(msg_id, protocol_id.to_owned());
        let mut mirrored = false;
        if let Some(entry) = self.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id)) {
            for (_, m) in entry.iter_mut() {
                if m.id == msg_id {
                    m.deleted = true;
                    m.body = "This message was deleted".to_owned();
                    m.reactions.clear();
                    mirrored = true;
                }
            }
        }
        self.set_live_flag(chat_id, msg_id, store::FLAG_DELETED, true);
        // The message's saved download and cached playback file
        // go with the revoke: every other
        // deletion verb takes the plaintext file with the row,
        // and a revoked message in a chat without a timer never
        // becomes expiry-due, so no later pass could reach the
        // file. This runs at the settled-event site only: a
        // revoke the server rejected restores the message
        // without ever landing here, so its files stay. The
        // removal keys by the event's own JID and protocol ID,
        // as delete-for-me keys its work, so it reaches a
        // message the mirror no longer retains and one the
        // seed never created an entry for alike.
        backend::remove_download_for_message(&backend::data_dir(), chat_jid, protocol_id);
        // The revoked message's own preview text is now the
        // placeholder: a revoke of the newest message moves
        // the chat row's preview to it, or the list keeps
        // showing the revoked text.
        if mirrored {
            self.refresh_preview_from_mirror(chat_id);
        }
        if !mirrored {
            // A revoke for a message beyond the mirror, in a
            // chat the mirror holds no row for at all, still
            // moves the preview: the archive recompute renders
            // the placeholder for the tombstoned row instead
            // of leaving its text on the row.
            let mirror_empty = self
                .session
                .live
                .as_ref()
                .and_then(|s| s.messages.get(&chat_id))
                .is_none_or(|msgs| msgs.is_empty());
            if mirror_empty {
                self.refresh_preview_from_archive(chat_id);
            }
        }
        if self.chatlist.selected_chat == chat_id {
            self.sync_conversation();
        }
    }

    /// Sends a composing/paused chat-state for the selected live
    /// chat, only in live mode and only when the state actually
    /// changed (no per-keystroke spam). Tracked per
    /// chat: switching chats mid-composing pauses the old chat
    /// instead of orphaning its indicator.
    pub(crate) fn set_typing(&mut self, typing: bool) {
        if !self.session.live_mode {
            return;
        }
        let chat_id = self.chatlist.selected_chat;
        if typing {
            if self.conversation.typing_sent_for == Some(chat_id) {
                return;
            }
            if let Some(old) = self.conversation.typing_sent_for.take() {
                self.send_typing_to(old, false);
            }
            self.conversation.typing_sent_for = Some(chat_id);
            self.send_typing_to(chat_id, true);
        } else if let Some(old) = self.conversation.typing_sent_for.take() {
            self.send_typing_to(old, false);
        }
    }

    pub(super) fn send_typing_to(&mut self, chat_id: u64, typing: bool) {
        if let Some(jid) = self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned()) {
            self.send_backend(BackendCommand::SetTyping { chat_jid: jid, typing });
        }
    }
}

#[cfg(test)]
mod mirror_pruning_tests {
    use super::*;
    use crate::state::{App, Args};

    const CHAT_JID: &str = "6281234567890@s.whatsapp.net";

    /// The same live-mode harness as the burst tests: an app
    /// whose backend channels the test feeds and reads by hand,
    /// with an in-memory archive attached.
    pub(super) fn live_app() -> (
        App,
        std::sync::mpsc::Sender<BackendEvent>,
        egui::Context,
        std::sync::mpsc::Receiver<BackendCommand>,
    ) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
        let (evt_tx, evt_rx) = std::sync::mpsc::channel::<BackendEvent>();
        app.session.live = Some(LiveSession {
            saved_contacts: std::collections::HashMap::new(),
            saved_contact_forms: std::collections::HashMap::new(),
            retired_contact_forms: std::collections::HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            sync_finishing: false,
            chat_positions: std::collections::HashMap::new(),
            roster_generation: 0,
            archive_starred_generation: 0,
            pending_archive: None,
            channels: BackendChannels { commands: cmd_tx, events: evt_rx },
            status: LinkStatus::Linked,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            passkey: None,
            passkey_ceremony: Default::default(),
            account: "Test account".to_owned(),
            connected_at: None,
            syncing: false,
            sync_last_activity: None,
            synced_once: false,
            sync_percent: None,
            sync_completed_at: None,
            seeded_unread: std::collections::HashSet::new(),
            msg_index: HashMap::new(),
            msg_index_complete: std::collections::HashSet::new(),
            ephemeral_index: std::collections::BTreeMap::new(),
            store: Some(store::Store::open_in_memory().unwrap()),
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake: true,
            logout_requested: false,
            flags: HashMap::new(),
            engaged_chats: std::collections::HashSet::new(),
            photo_refs: HashMap::new(),
            voice_refs: HashMap::new(),
            video_refs: HashMap::new(),
            video_thumbs: HashMap::new(),
            poster_refs: HashMap::new(),
            video_dims: HashMap::new(),
            document_refs: HashMap::new(),
            gif_videos: std::collections::HashSet::new(),
            sticker_anim: HashMap::new(),
            sticker_thumbs: HashMap::new(),
            document_thumbs: HashMap::new(),
            location_thumbs: HashMap::new(),
            preview_thumbs: HashMap::new(),
            view_once_ids: std::collections::HashSet::new(),
            verified_names: HashMap::new(),
            verified_levels: HashMap::new(),
            verified_checked: std::collections::HashSet::new(),
            sticker_refs: HashMap::new(),
            photo_thumbs: HashMap::new(),
            message_mentions: HashMap::new(),
            names: HashMap::new(),
            avatar_bytes: HashMap::new(),
            media_thumb_budget: crate::live::ByteBudget::default(),
            avatar_byte_budget: crate::live::ByteBudget::default(),
            avatar_missing: HashMap::new(),
            avatar_requested: std::collections::HashSet::new(),
            history: HashMap::new(),
            channel_meta: HashMap::new(),
            channel_infos: HashMap::new(),
            server_ids: HashMap::new(),
            channel_history: HashMap::new(),
            pending_channel_votes: HashMap::new(),
            channels_list_requested: false,
            channel_info_requested: std::collections::HashSet::new(),
            history_armed: std::collections::HashSet::new(),
            paged_chats: std::collections::HashSet::new(),
            paged_to_start: std::collections::HashSet::new(),
            poll_ballots: HashMap::new(),
            event_ballots: HashMap::new(),
        });
        app.session.live_mode = true;
        (app, evt_tx, ctx, cmd_rx)
    }

    pub(super) fn drain_all(app: &mut App, ctx: &egui::Context) {
        for _ in 0..512 {
            app.poll_backend(ctx);
            if app.session.event_queue.is_empty() && !app.session.event_batch.flush_pending {
                return;
            }
            // Yield between polls: the deferred archive load
            // settles on a worker thread, and a tight spin can
            // starve it past the iteration cap on a slow or
            // throttled machine.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the event queue did not drain");
    }

    /// The one path that removes messages from the live mirror
    /// (a disappearing message expiring) must take the message's
    /// helper entries with it, and only that message's: every
    /// per-message map is seeded for an expiring and a surviving
    /// message, and after the pass the survivor's entries must
    /// still resolve while the expired one's are all gone.
    #[test]
    pub(super) fn expiry_prunes_helper_entries_of_the_expired_message_only() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let old_mid = message_id(CHAT_JID, "old-pid");
        let new_mid = message_id(CHAT_JID, "new-pid");
        let old = Message { expires_at: 100, ..Message::mine(old_mid, "about to vanish", "09:00") };
        let new = Message { expires_at: 0, ..Message::mine(new_mid, "stays", "09:01") };
        {
            let session = app.session.live.as_mut().unwrap();
            session.jids.insert(chat_id, CHAT_JID.to_owned());
            session.messages.insert(chat_id, vec![(1_000, old), (1_060, new)]);
            session.flags.insert(old_mid, store::FLAG_STARRED);
            session.flags.insert(new_mid, store::FLAG_STARRED);
        }
        for mid in [old_mid, new_mid] {
            let pid = if mid == old_mid { "old-pid" } else { "new-pid" };
            app.session.protocol_ids.insert(mid, pid.to_owned());
            app.session.sender_jids.insert(mid, "6281234567890@s.whatsapp.net".to_owned());
            app.session.receipt_log.insert(mid, vec![(ReceiptKind::Read, "09:05".to_owned())]);
            app.conversation.my_reactions.insert(mid, "thumbs-up".to_owned());
            app.conversation.reaction_actors.insert(
                format!("{chat_id}:{mid}"),
                HashMap::from([("Alice".to_owned(), "thumbs-up".to_owned())]),
            );
        }
        app.session.unread_live.insert(chat_id, vec!["old-pid".to_owned()]);

        app.expire_disappearing_messages(200);

        let session = app.session.live.as_ref().unwrap();
        let mirror = session.messages.get(&chat_id).unwrap();
        assert_eq!(mirror.len(), 1, "only the expired message leaves the mirror");
        assert_eq!(mirror[0].1.id, new_mid);
        assert!(!session.flags.contains_key(&old_mid), "expired flags are pruned");
        assert!(session.flags.contains_key(&new_mid), "surviving flags stay");
        for (map, mid) in
            [("protocol", old_mid), ("sender", old_mid), ("receipt", old_mid), ("mine", old_mid)]
        {
            let present = match map {
                "protocol" => app.session.protocol_ids.contains_key(&mid),
                "sender" => app.session.sender_jids.contains_key(&mid),
                "receipt" => app.session.receipt_log.contains_key(&mid),
                _ => app.conversation.my_reactions.contains_key(&mid),
            };
            assert!(!present, "the expired message's {map} entry is pruned");
        }
        assert!(
            !app.conversation.reaction_actors.contains_key(&format!("{chat_id}:{old_mid}")),
            "the expired message's reaction entry is pruned"
        );
        assert!(
            !app.session.unread_live.contains_key(&chat_id),
            "the expired message's pending read receipt is pruned with it"
        );

        // Lookups for the retained message still resolve, through
        // the same paths the UI uses: the protocol map itself,
        // the flag path that reads it to persist, and the quote
        // resolution for a reply aimed at the survivor.
        assert_eq!(app.session.protocol_ids.get(&new_mid).map(String::as_str), Some("new-pid"));
        assert_eq!(
            app.session.sender_jids.get(&new_mid).map(String::as_str),
            Some("6281234567890@s.whatsapp.net")
        );
        assert!(app.session.receipt_log.contains_key(&new_mid));
        assert!(app.conversation.my_reactions.contains_key(&new_mid));
        assert!(app.conversation.reaction_actors.contains_key(&format!("{chat_id}:{new_mid}")));
        app.set_live_flag(chat_id, new_mid, store::FLAG_PINNED_MESSAGE, true);
        assert_eq!(
            app.session.live.as_ref().unwrap().flags.get(&new_mid).copied().unwrap_or(0),
            store::FLAG_STARRED | store::FLAG_PINNED_MESSAGE,
            "the flag path still finds the survivor's protocol id"
        );
        app.chatlist.selected_chat = chat_id;
        app.sync_conversation();
        app.conversation.composer.reply_to =
            Some((new_mid, "Sender".to_owned(), "stays".to_owned()));
        let quote = app.live_quote_for_reply().expect("a reply to the survivor still resolves");
        assert_eq!(quote.message_id, "new-pid");
        app.conversation.composer.reply_to =
            Some((old_mid, "Sender".to_owned(), "gone".to_owned()));
        assert!(
            app.live_quote_for_reply().is_none(),
            "a reply to the expired message resolves to nothing, as before"
        );
    }

    /// The expiry pass writes the refreshed preview through to
    /// the archive chat row, not just the in-memory list: after
    /// the newest message expires, the stored preview is the
    /// newest survivor's body (a restart must not resurrect the
    /// expired body), and when the last message expires the
    /// stored preview empties with the mirror's.
    #[test]
    pub(super) fn expiry_writes_the_refreshed_preview_through_to_the_archive() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let older_mid = message_id(CHAT_JID, "older-pid");
        let newer_mid = message_id(CHAT_JID, "newer-pid");
        let older = Message {
            expires_at: 300,
            ..Message::mine(older_mid, "older, expires later", "09:00")
        };
        let newer = Message {
            expires_at: 100,
            ..Message::mine(newer_mid, "newest, expires first", "09:01")
        };
        // The list row and the archive row both still preview
        // the newest message, as they did before the pass runs.
        let live_row = LiveChat {
            jid: CHAT_JID.to_owned(),
            title: "Sender".to_owned(),
            kind: LiveChatKind::Dm,
            preview: "newest, expires first".to_owned(),
            preview_sender: None,
            timestamp: 1_060,
            unread: 0,
            unread_reported: false,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: None,
            is_parent: false,
            from_history: false,
        };
        app.chatlist.chats.push(to_chat(&live_row));
        {
            let session = app.session.live.as_mut().unwrap();
            session.jids.insert(chat_id, CHAT_JID.to_owned());
            session.times.insert(chat_id, 1_060);
            session.messages.insert(chat_id, vec![(1_000, older), (1_060, newer)]);
            session.store.as_ref().unwrap().upsert_chat(&live_row).unwrap();
        }
        app.session.protocol_ids.insert(older_mid, "older-pid".to_owned());
        app.session.protocol_ids.insert(newer_mid, "newer-pid".to_owned());

        let mirror_preview = |app: &App| {
            app.chatlist.chats.iter().find(|c| c.id == chat_id).unwrap().preview.clone()
        };
        let stored_preview = |app: &App| {
            app.session
                .live
                .as_ref()
                .unwrap()
                .store
                .as_ref()
                .unwrap()
                .chats()
                .unwrap()
                .into_iter()
                .find(|c| c.jid == CHAT_JID)
                .expect("the archive chat row stays")
                .preview
        };

        app.expire_disappearing_messages(200);
        assert_eq!(mirror_preview(&app), "older, expires later");
        assert_eq!(
            stored_preview(&app),
            "older, expires later",
            "the stored preview follows the newest survivor, not the expired message"
        );

        app.expire_disappearing_messages(400);
        assert_eq!(mirror_preview(&app), "");
        assert_eq!(stored_preview(&app), "", "with no survivors the stored preview empties too");
    }

    /// When the last actor removes their reaction, the
    /// per-message actor entry itself is dropped, so the map
    /// holds only messages with live reactions.
    #[test]
    pub(super) fn removing_the_last_reaction_drops_the_actor_entry() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let mid = message_id(CHAT_JID, "r1");
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            "r1",
            CHAT_JID,
            Some("Alice".to_owned()),
            "react to me",
            1_700_000_000,
            false,
        )))
        .unwrap();
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: CHAT_JID.to_owned(),
            message_id: "r1".to_owned(),
            actor: "Alice".to_owned(),
            emoji: "thumbs-up".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        let key = format!("{chat_id}:{mid}");
        assert!(
            app.conversation.reaction_actors.contains_key(&key),
            "the reaction registers its entry"
        );
        let mirror = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        assert_eq!(mirror[0].1.reactions, vec![("thumbs-up".to_owned(), 1)]);

        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: CHAT_JID.to_owned(),
            message_id: "r1".to_owned(),
            actor: "Alice".to_owned(),
            emoji: String::new(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(
            !app.conversation.reaction_actors.contains_key(&key),
            "the emptied entry is dropped"
        );
        let mirror = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        assert!(mirror[0].1.reactions.is_empty(), "the mirror count still clears");
    }

    /// Toggling a flag off removes the in-memory entry (absence
    /// and zero are the same to every reader) while the zero
    /// itself is still persisted to the archive row.
    #[test]
    pub(super) fn clearing_the_last_flag_removes_the_entry_but_persists_zero() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(CHAT_JID);
        let mid = message_id(CHAT_JID, "f1");
        tx.send(BackendEvent::MessageUpsert(LiveMessage::text(
            "f1",
            CHAT_JID,
            Some("Sender".to_owned()),
            "star me",
            1_700_000_000,
            false,
        )))
        .unwrap();
        drain_all(&mut app, &ctx);

        app.set_live_flag(chat_id, mid, store::FLAG_STARRED, true);
        assert_eq!(
            app.session.live.as_ref().unwrap().flags.get(&mid).copied().unwrap_or(0),
            store::FLAG_STARRED
        );
        app.set_live_flag(chat_id, mid, store::FLAG_STARRED, false);
        assert!(
            !app.session.live.as_ref().unwrap().flags.contains_key(&mid),
            "a zeroed flag entry leaves the map"
        );
        let archived =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
        let row = archived.iter().find(|(m, _)| m.id == "f1").expect("the row is archived");
        assert_eq!(row.1, 0, "the archive row still records the cleared flag");
    }

    /// A poll creation as the backend delivers it in this
    /// harness: three options, zero counts, and the creation
    /// secret plus creator the translation layer extracted.
    pub(super) fn poll_upsert(id: &str) -> LiveMessage {
        let mut msg = LiveMessage::text(
            id,
            CHAT_JID,
            Some("Alice".to_owned()),
            "Lunch?",
            1_700_000_000,
            false,
        );
        msg.kind = backend::LiveMessageKind::Poll {
            question: "Lunch?".to_owned(),
            options: vec![
                ("Deli".to_owned(), 0),
                ("Sushi".to_owned(), 0),
                ("Delivery".to_owned(), 0),
            ],
            multiple: true,
            my_votes: Vec::new(),
            correct: None,
        };
        msg.poll_secret = Some(vec![7u8; 32]);
        msg.poll_creator = Some(CHAT_JID.to_owned());
        msg
    }

    pub(super) fn poll_vote(
        id: &str,
        voter: &str,
        from_me: bool,
        selected: &[usize],
    ) -> BackendEvent {
        BackendEvent::PollVote {
            chat_jid: CHAT_JID.to_owned(),
            message_id: id.to_owned(),
            voter_jid: voter.to_owned(),
            from_me,
            selected: selected.to_vec(),
        }
    }

    /// (counts, my_votes) of the poll in the mirror.
    pub(super) fn mirror_poll(app: &App) -> (Vec<u32>, Vec<usize>) {
        let msg = app
            .session
            .live
            .as_ref()
            .unwrap()
            .messages
            .get(&jid_id(CHAT_JID))
            .expect("the chat has messages")
            .iter()
            .map(|(_, m)| m)
            .find(|m| matches!(m.kind, MessageKind::Poll { .. }))
            .expect("the poll is in the mirror");
        match &msg.kind {
            MessageKind::Poll { options, my_votes, .. } => {
                (options.iter().map(|(_, v)| *v).collect(), my_votes.clone())
            }
            _ => unreachable!(),
        }
    }

    /// (counts, my_votes, ballots) of one poll, read from the archive.
    type ArchivedPoll = (Vec<u32>, Vec<usize>, Vec<(String, Vec<usize>)>);

    pub(super) fn archived_poll(app: &App) -> ArchivedPoll {
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
        let (msg, _) = rows
            .iter()
            .find(|(m, _)| matches!(m.kind, backend::LiveMessageKind::Poll { .. }))
            .expect("the poll is in the archive");
        match &msg.kind {
            backend::LiveMessageKind::Poll { options, my_votes, .. } => (
                options.iter().map(|(_, v)| *v).collect(),
                my_votes.clone(),
                msg.poll_ballots.clone(),
            ),
            _ => unreachable!(),
        }
    }

    /// incoming votes aggregate onto the poll, in the
    /// mirror and in the archive. A voter changing their
    /// selection replaces their ballot (counts move, they do not
    /// stack), and an empty selection retracts it.
    #[test]
    pub(super) fn poll_votes_aggregate_with_replacement_and_clear() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app).0, vec![0, 0, 0]);

        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app).0, vec![1, 0, 0]);

        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0, 2])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app).0, vec![1, 0, 1], "a changed vote replaces, not stacks");

        tx.send(poll_vote("poll-1", "10000000008@s.whatsapp.net", false, &[0])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app).0, vec![2, 0, 1]);

        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app).0, vec![1, 0, 0], "an empty selection retracts the ballot");

        let (counts, _mine, ballots) = archived_poll(&app);
        assert_eq!(counts, vec![1, 0, 0], "the archive carries the same tally");
        assert_eq!(
            ballots,
            vec![("10000000008@s.whatsapp.net".to_owned(), vec![0])],
            "and the one surviving ballot it was derived from"
        );
    }

    /// my vote is applied optimistically when I cast it
    /// (what `vote_poll` does after sending the command); the
    /// server's echo of the same ballot must not count it twice.
    #[test]
    pub(super) fn my_poll_vote_applies_once_when_the_echo_repeats_it() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
        drain_all(&mut app, &ctx);

        app.apply_poll_vote(CHAT_JID, "poll-1", "", true, &[1]);
        assert_eq!(mirror_poll(&app), (vec![0, 1, 0], vec![1]));

        tx.send(poll_vote("poll-1", "10000000000@s.whatsapp.net", true, &[1])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_poll(&app), (vec![0, 1, 0], vec![1]), "the echo changes nothing");
        let (counts, mine, _) = archived_poll(&app);
        assert_eq!((counts, mine), (vec![0, 1, 0], vec![1]), "and the archive agrees");
    }

    /// a vote for a poll whose chat is not loaded in
    /// the mirror still lands, straight on the archived copy.
    #[test]
    pub(super) fn poll_vote_for_an_unloaded_chat_updates_the_archive() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
        drain_all(&mut app, &ctx);
        app.session.live.as_mut().unwrap().messages.remove(&jid_id(CHAT_JID));

        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[2])).unwrap();
        drain_all(&mut app, &ctx);
        let (counts, _mine, ballots) = archived_poll(&app);
        assert_eq!(counts, vec![0, 0, 1]);
        assert_eq!(ballots, vec![("10000000007@s.whatsapp.net".to_owned(), vec![2])]);
    }

    /// the ballots seeded from the archive at session
    /// start (the load start_live performs) make the next vote
    /// from the same voter replace their pre-restart ballot
    /// instead of stacking on top of it.
    #[test]
    pub(super) fn seeded_ballots_make_the_next_vote_replace() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[0])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(archived_poll(&app).0, vec![1, 0, 0]);

        // The restart load, performed the way start_live performs
        // it: mirror rebuilt from the archive rows, ballot map
        // seeded from the archived ballots.
        {
            let session = app.session.live.as_mut().unwrap();
            let rows = session.store.as_ref().unwrap().messages(CHAT_JID).unwrap();
            session.poll_ballots.clear();
            for (m, _) in &rows {
                if !m.poll_ballots.is_empty() {
                    session
                        .poll_ballots
                        .insert(message_id(&m.chat_jid, &m.id), m.poll_ballots.clone());
                }
            }
            session.messages.insert(
                jid_id(CHAT_JID),
                rows.iter()
                    .map(|(m, flags)| (m.timestamp, to_message_with_flags(m, *flags)))
                    .collect(),
            );
        }

        tx.send(poll_vote("poll-1", "10000000007@s.whatsapp.net", false, &[2])).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            mirror_poll(&app).0,
            vec![0, 0, 1],
            "the pre-restart ballot is replaced, not stacked"
        );
        assert_eq!(archived_poll(&app).0, vec![0, 0, 1]);
    }

    /// an archived poll that kept its creation secret
    /// builds the registration command the next session sends to
    /// the backend; anything without a kept secret builds none.
    #[test]
    pub(super) fn archived_poll_secret_builds_a_registration_command() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        tx.send(BackendEvent::MessageUpsert(poll_upsert("poll-1"))).unwrap();
        drain_all(&mut app, &ctx);

        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(CHAT_JID).unwrap();
        let (msg, _) = rows.iter().find(|(m, _)| m.id == "poll-1").unwrap();
        let cmd = poll_secret_registration(msg).expect("the archived poll carries its secret");
        let BackendCommand::RegisterPollSecret {
            chat_jid,
            message_id,
            creator_jid,
            secret,
            options,
        } = cmd
        else {
            panic!("the registration is a RegisterPollSecret command");
        };
        assert_eq!(chat_jid, CHAT_JID);
        assert_eq!(message_id, "poll-1");
        assert_eq!(creator_jid, CHAT_JID);
        assert_eq!(secret, vec![7u8; 32]);
        assert_eq!(options, vec!["Deli".to_owned(), "Sushi".to_owned(), "Delivery".to_owned()]);

        let plain = LiveMessage::text("t-1", CHAT_JID, None, "hi", 1_700_000_000, false);
        assert!(poll_secret_registration(&plain).is_none(), "no secret, no registration");
    }
}

#[cfg(test)]
mod reaction_tests {
    use super::*;
    use crate::state::{App, Args};

    const GROUP_JID: &str = "120363001234567890@g.us";
    const DM_JID: &str = "6281234567890@s.whatsapp.net";
    const ALICE_JID: &str = "6281111111111@s.whatsapp.net";

    /// An app in live mode on a hand-fed backend channel, the
    /// same harness shape as the other live test modules.
    pub(super) fn live_app() -> (
        App,
        std::sync::mpsc::Sender<BackendEvent>,
        egui::Context,
        std::sync::mpsc::Receiver<BackendCommand>,
    ) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::new(Args::parse(), &ctx);
        app.session.live_start_error = None;
        app.session.logged_out = false;
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<BackendCommand>();
        let (evt_tx, evt_rx) = std::sync::mpsc::channel::<BackendEvent>();
        app.session.live = Some(LiveSession {
            saved_contacts: std::collections::HashMap::new(),
            saved_contact_forms: std::collections::HashMap::new(),
            retired_contact_forms: std::collections::HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            sync_finishing: false,
            chat_positions: std::collections::HashMap::new(),
            roster_generation: 0,
            archive_starred_generation: 0,
            pending_archive: None,
            channels: BackendChannels { commands: cmd_tx, events: evt_rx },
            status: LinkStatus::Linked,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            passkey: None,
            passkey_ceremony: Default::default(),
            account: "Test account".to_owned(),
            connected_at: None,
            syncing: false,
            sync_last_activity: None,
            synced_once: false,
            sync_percent: None,
            sync_completed_at: None,
            seeded_unread: std::collections::HashSet::new(),
            msg_index: HashMap::new(),
            msg_index_complete: std::collections::HashSet::new(),
            ephemeral_index: std::collections::BTreeMap::new(),
            store: Some(store::Store::open_in_memory().unwrap()),
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake: true,
            logout_requested: false,
            flags: HashMap::new(),
            engaged_chats: std::collections::HashSet::new(),
            poll_ballots: HashMap::new(),
            event_ballots: HashMap::new(),
            photo_refs: HashMap::new(),
            voice_refs: HashMap::new(),
            video_refs: HashMap::new(),
            video_thumbs: HashMap::new(),
            poster_refs: HashMap::new(),
            video_dims: HashMap::new(),
            document_refs: HashMap::new(),
            gif_videos: std::collections::HashSet::new(),
            sticker_anim: HashMap::new(),
            sticker_thumbs: HashMap::new(),
            document_thumbs: HashMap::new(),
            location_thumbs: HashMap::new(),
            preview_thumbs: HashMap::new(),
            view_once_ids: std::collections::HashSet::new(),
            verified_names: HashMap::new(),
            verified_levels: HashMap::new(),
            verified_checked: std::collections::HashSet::new(),
            sticker_refs: HashMap::new(),
            photo_thumbs: HashMap::new(),
            message_mentions: HashMap::new(),
            names: HashMap::new(),
            avatar_bytes: HashMap::new(),
            media_thumb_budget: crate::live::ByteBudget::default(),
            avatar_byte_budget: crate::live::ByteBudget::default(),
            avatar_missing: HashMap::new(),
            avatar_requested: std::collections::HashSet::new(),
            history: HashMap::new(),
            channel_meta: HashMap::new(),
            channel_infos: HashMap::new(),
            server_ids: HashMap::new(),
            channel_history: HashMap::new(),
            pending_channel_votes: HashMap::new(),
            channels_list_requested: false,
            channel_info_requested: std::collections::HashSet::new(),
            history_armed: std::collections::HashSet::new(),
            paged_chats: std::collections::HashSet::new(),
            paged_to_start: std::collections::HashSet::new(),
        });
        app.session.live_mode = true;
        (app, evt_tx, ctx, cmd_rx)
    }

    pub(super) fn drain_all(app: &mut App, ctx: &egui::Context) {
        for _ in 0..512 {
            app.poll_backend(ctx);
            if app.session.event_queue.is_empty() && !app.session.event_batch.flush_pending {
                return;
            }
            // Yield between polls: the deferred archive load
            // settles on a worker thread, and a tight spin can
            // starve it past the iteration cap on a slow or
            // throttled machine.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the event queue did not drain");
    }

    pub(super) fn sent_commands(
        cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// Feeds one message into the live mirror and opens its
    /// chat, returning the app message ID.
    pub(super) fn open_message(
        app: &mut App,
        tx: &std::sync::mpsc::Sender<BackendEvent>,
        ctx: &egui::Context,
        msg: LiveMessage,
    ) -> u64 {
        let chat_jid = msg.chat_jid.clone();
        let proto = msg.id.clone();
        tx.send(BackendEvent::MessageUpsert(msg)).unwrap();
        drain_all(app, ctx);
        app.chatlist.selected_chat = jid_id(&chat_jid);
        app.sync_conversation();
        message_id(&chat_jid, &proto)
    }

    pub(super) fn alice_group_message() -> LiveMessage {
        let mut msg = LiveMessage::text(
            "g1",
            GROUP_JID,
            Some("Alice".to_owned()),
            "hello group",
            1_700_000_000,
            false,
        );
        msg.sender_jid = Some(ALICE_JID.to_owned());
        msg
    }

    pub(super) fn mirror_reactions(app: &App, chat_id: u64, mid: u64) -> Vec<(String, u32)> {
        let mirror = app.session.live.as_ref().unwrap().messages.get(&chat_id).unwrap();
        mirror.iter().find(|(_, m)| m.id == mid).unwrap().1.reactions.clone()
    }

    pub(super) fn react_command(
        cmd_rx: &std::sync::mpsc::Receiver<BackendCommand>,
    ) -> (String, String, Option<String>, bool, String) {
        let sent = sent_commands(cmd_rx);
        let found = sent.iter().find_map(|c| match c {
            BackendCommand::React { chat_jid, message_id, sender_jid, from_me, emoji } => Some((
                chat_jid.clone(),
                message_id.clone(),
                sender_jid.clone(),
                *from_me,
                emoji.clone(),
            )),
            _ => None,
        });
        found.expect("a reaction command is sent")
    }

    /// A group reaction names the participant who authored the
    /// target message: the JID recorded for the message when it
    /// arrived is what the command carries, not None.
    #[test]
    pub(super) fn group_reaction_names_the_message_author() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        app.apply_reaction(mid, "👍");
        let (chat_jid, message_id, sender_jid, from_me, emoji) = react_command(&cmd_rx);
        assert_eq!(chat_jid, GROUP_JID);
        assert_eq!(message_id, "g1");
        assert_eq!(sender_jid.as_deref(), Some(ALICE_JID), "the author is named");
        assert!(!from_me);
        assert_eq!(emoji, "👍");
    }

    /// A history-sync redelivery of a message that already
    /// carries reactions must not erase them: a message payload
    /// never carries the reactions (they arrive as their own
    /// updates), so the redelivered copy's empty reaction list
    /// is silence, not a removal. The mirror and the archive
    /// both keep the counts the reaction updates established.
    #[test]
    pub(super) fn sync_redelivery_keeps_reactions() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        let chat_id = jid_id(GROUP_JID);
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Alice".to_owned(),
            emoji: "👍".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("👍".to_owned(), 1)]);
        let mut again = alice_group_message();
        again.from_history = true;
        tx.send(BackendEvent::MessageUpsert(again)).unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            mirror_reactions(&app, chat_id, mid),
            vec![("👍".to_owned(), 1)],
            "the mirror keeps the reactions across a sync redelivery"
        );
        let stored =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(GROUP_JID).unwrap();
        let row = stored.iter().find(|(m, _)| m.id == "g1").expect("the message is archived");
        assert_eq!(
            row.0.reactions,
            vec![("👍".to_owned(), 1)],
            "the archive keeps the reactions across a sync redelivery"
        );
    }

    /// Reacting to my own group message needs no sender: the
    /// library resolves my group identity itself, and a sender
    /// in my name could even be the wrong one (PN vs LID
    /// addressing is the library's call).
    #[test]
    pub(super) fn own_group_reaction_omits_the_sender() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let msg = LiveMessage::text("g2", GROUP_JID, None, "my own", 1_700_000_000, true);
        let mid = open_message(&mut app, &tx, &ctx, msg);
        app.apply_reaction(mid, "👍");
        let (_, _, sender_jid, from_me, _) = react_command(&cmd_rx);
        assert_eq!(sender_jid, None);
        assert!(from_me);
    }

    /// Direct-chat reactions are unchanged: no sender is
    /// attached even though the partner's JID is on record,
    /// because a DM key carries no participant.
    #[test]
    pub(super) fn dm_reaction_carries_no_sender() {
        let (mut app, tx, ctx, cmd_rx) = live_app();
        let mut msg =
            LiveMessage::text("d1", DM_JID, Some("Partner".to_owned()), "hi", 1_700_000_000, false);
        msg.sender_jid = Some(DM_JID.to_owned());
        let mid = open_message(&mut app, &tx, &ctx, msg);
        app.apply_reaction(mid, "👍");
        let (chat_jid, _, sender_jid, from_me, _) = react_command(&cmd_rx);
        assert_eq!(chat_jid, DM_JID);
        assert_eq!(sender_jid, None);
        assert!(!from_me);
    }

    /// The optimistic write and the server's echo of my own
    /// reaction are the same write into the actor map: the echo
    /// confirms the pending change and the count does not move.
    #[test]
    pub(super) fn my_reaction_echo_confirms_without_double_counting() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(GROUP_JID);
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Alice".to_owned(),
            emoji: "👍".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("👍".to_owned(), 1)]);

        app.apply_reaction(mid, "👍");
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("👍".to_owned(), 2)]);
        assert_eq!(app.conversation.my_reactions.get(&mid).map(String::as_str), Some("👍"));
        assert!(
            app.conversation.pending_reactions.contains_key(&mid),
            "the change awaits settlement"
        );

        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Me".to_owned(),
            emoji: "👍".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            mirror_reactions(&app, chat_id, mid),
            vec![("👍".to_owned(), 2)],
            "the echo does not count me twice"
        );
        assert!(
            !app.conversation.pending_reactions.contains_key(&mid),
            "the echo confirms the change"
        );
        assert_eq!(app.conversation.my_reactions.get(&mid).map(String::as_str), Some("👍"));
    }

    /// My reaction disappearing server-side (removed from
    /// another device) converges the local state to the
    /// server's set: my picker state clears and my count goes.
    #[test]
    pub(super) fn server_removal_of_my_reaction_converges() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(GROUP_JID);
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        app.apply_reaction(mid, "❤️");
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Me".to_owned(),
            emoji: "❤️".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("❤️".to_owned(), 1)]);

        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Me".to_owned(),
            emoji: String::new(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert!(mirror_reactions(&app, chat_id, mid).is_empty(), "my count is gone");
        assert!(!app.conversation.my_reactions.contains_key(&mid), "my picker state clears");
        assert!(
            !app.conversation.reaction_actors.contains_key(&format!("{chat_id}:{mid}")),
            "the emptied actor entry is dropped"
        );
    }

    /// A reaction the backend reports as failed rolls the
    /// optimistic state back to what the server last confirmed,
    /// and the failure reaches the notice banner.
    #[test]
    pub(super) fn failed_group_reaction_rolls_back() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(GROUP_JID);
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Alice".to_owned(),
            emoji: "👍".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);

        app.apply_reaction(mid, "❤️");
        let mut optimistic = mirror_reactions(&app, chat_id, mid);
        optimistic.sort();
        assert_eq!(optimistic, vec![("❤️".to_owned(), 1), ("👍".to_owned(), 1)]);
        assert_eq!(app.conversation.my_reactions.get(&mid).map(String::as_str), Some("❤️"));

        tx.send(BackendEvent::ReactionFailed {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            message: "Reaction failed: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(
            mirror_reactions(&app, chat_id, mid),
            vec![("👍".to_owned(), 1)],
            "only Alice's confirmed reaction remains"
        );
        assert!(
            !app.conversation.my_reactions.contains_key(&mid),
            "my optimistic reaction is undone"
        );
        assert!(!app.conversation.pending_reactions.contains_key(&mid), "nothing stays pending");
        let view = app.conversation.conversation.iter().find(|m| m.id == mid).unwrap();
        assert_eq!(view.reactions, vec![("👍".to_owned(), 1)], "the open view rolls back too");
        let notice = app.notice_str().unwrap_or_default().to_owned();
        assert!(notice.contains("Reaction failed"), "the failure is surfaced: {notice}");
    }

    /// Rolling back a *change* of reaction restores the emoji
    /// the server had confirmed before, not an empty state.
    #[test]
    pub(super) fn failed_reaction_change_restores_the_previous_emoji() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(GROUP_JID);
        let mid = open_message(&mut app, &tx, &ctx, alice_group_message());
        app.apply_reaction(mid, "👍");
        tx.send(BackendEvent::ReactionUpdate {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            actor: "Me".to_owned(),
            emoji: "👍".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("👍".to_owned(), 1)]);

        app.apply_reaction(mid, "❤️");
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("❤️".to_owned(), 1)]);

        tx.send(BackendEvent::ReactionFailed {
            chat_jid: GROUP_JID.to_owned(),
            message_id: "g1".to_owned(),
            message: "Reaction failed: connection lost".to_owned(),
        })
        .unwrap();
        drain_all(&mut app, &ctx);
        assert_eq!(mirror_reactions(&app, chat_id, mid), vec![("👍".to_owned(), 1)]);
        assert_eq!(app.conversation.my_reactions.get(&mid).map(String::as_str), Some("👍"));
    }

    /// A sent sticker's echo is a Sending sticker bubble, the
    /// shape the picker's send files; the backend's own upsert
    /// of the same sticker (also a sticker kind, under the
    /// backend's own body wording) retires it by kind, leaving
    /// one row under the protocol id. When the echo was filed
    /// as a photo, the kinds differed and the bodies differed,
    /// so the echo could never retire and the sticker showed
    /// twice.
    #[test]
    fn sent_sticker_echo_retires_when_the_upsert_lands() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        let mut echo = Message::mine(9_000_001, "Sticker", "…");
        echo.kind = core::model::MessageKind::Sticker;
        echo.delivery = Some(Delivery::Sending);
        app.session.live.as_mut().unwrap().push_message(chat_id, 1_700_000_000, echo, None);
        let mut upsert = LiveMessage::text("stk-1", DM_JID, None, "[sticker]", 1_700_000_001, true);
        upsert.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Sticker,
            caption: String::new(),
            seconds: 0,
            size_bytes: 10,
        };
        tx.send(BackendEvent::MessageUpsert(upsert)).unwrap();
        drain_all(&mut app, &ctx);
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror.len(), 1, "the echo retired into the upsert");
        let row = &mirror[0].1;
        assert_eq!(row.id, message_id(DM_JID, "stk-1"));
        assert!(matches!(row.kind, core::model::MessageKind::Sticker), "got {:?}", row.kind);
    }

    /// When only the send confirmation arrives, with no
    /// upsert, it binds the sticker echo in place: the row
    /// takes the protocol id and the Sent state and stays a
    /// sticker, so no second row and no kind change follow.
    #[test]
    fn message_sent_binds_the_sticker_echo_in_place() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        let mut echo = Message::mine(9_000_001, "Sticker", "…");
        echo.kind = core::model::MessageKind::Sticker;
        echo.delivery = Some(Delivery::Sending);
        app.session.live.as_mut().unwrap().push_message(chat_id, 1_700_000_000, echo, None);
        app.apply_message_sent(DM_JID, "stk-1");
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror.len(), 1);
        let row = &mirror[0].1;
        assert_eq!(row.id, message_id(DM_JID, "stk-1"));
        assert!(matches!(row.kind, core::model::MessageKind::Sticker), "got {:?}", row.kind);
        assert_eq!(row.delivery, Some(Delivery::Sent));
    }

    /// A media send is archived under its compose-time
    /// protocol ID from the echo on, the way a text send is:
    /// the confirmation only advances the archived row's
    /// delivery, so a quit before the confirming upsert lands
    /// cannot lose a send the server already accepted.
    #[test]
    fn a_media_send_is_archived_under_its_protocol_id_from_the_echo() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Image { caption: String::new(), view_once: false },
            "photo.jpg",
            "proto-media-1",
        );
        // The echo alone already archives the row as Sending.
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 1, "the media echo left no archive row");
        assert_eq!(rows[0].0.id, "proto-media-1");
        assert_eq!(rows[0].0.delivery, Some(backend::DeliveryState::Sending));
        // The mirror row is filed under the same identity.
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror.len(), 1);
        assert_eq!(mirror[0].1.id, message_id(DM_JID, "proto-media-1"));
        // The confirmation advances the archived row to Sent.
        app.apply_message_sent(DM_JID, "proto-media-1");
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror[0].1.delivery, Some(Delivery::Sent));
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.delivery, Some(backend::DeliveryState::Sent));
    }

    /// A confirming upsert retires its own echo: with two
    /// photo sends pending, the second send's upsert must
    /// land on the second echo's slot (the exact-ID row),
    /// never on the first echo, which a content scan takes
    /// because it is the oldest Sending photo.
    #[test]
    fn a_confirming_upsert_retires_its_own_echo_not_an_older_one() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Image { caption: String::new(), view_once: false },
            "first.jpg",
            "proto-a",
        );
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Image { caption: String::new(), view_once: false },
            "second.jpg",
            "proto-b",
        );
        let mut upsert =
            LiveMessage::text("proto-b", DM_JID, None, "second.jpg", 1_900_000_000, true);
        upsert.kind = backend::LiveMessageKind::Media {
            media: backend::MediaKind::Photo,
            caption: String::new(),
            seconds: 0,
            size_bytes: 10,
        };
        tx.send(BackendEvent::MessageUpsert(upsert)).unwrap();
        drain_all(&mut app, &ctx);
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror.len(), 2, "each send keeps exactly one row");
        let a_rows: Vec<&(i64, Message)> =
            mirror.iter().filter(|(_, m)| m.id == message_id(DM_JID, "proto-a")).collect();
        assert_eq!(a_rows.len(), 1, "the first send's echo survives the second send's upsert");
        assert_eq!(
            a_rows[0].1.delivery,
            Some(Delivery::Sending),
            "the first send is still pending"
        );
        let b_count = mirror.iter().filter(|(_, m)| m.id == message_id(DM_JID, "proto-b")).count();
        assert_eq!(b_count, 1, "the second send has exactly one row");
    }

    /// A backend crash fails every pending echo in the
    /// archive as well as the mirror: the compose-time rows
    /// must not reload as Sending on the next start, or the
    /// resend path, which requires Failed, refuses them.
    #[test]
    fn a_crash_fails_pending_echoes_in_the_archive_too() {
        let (mut app, tx, ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Image { caption: String::new(), view_once: false },
            "photo.jpg",
            "proto-crash-1",
        );
        tx.send(BackendEvent::Crashed { summary: "boom".to_owned(), restarted: false }).unwrap();
        drain_all(&mut app, &ctx);
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror[0].1.delivery, Some(Delivery::Failed));
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].0.delivery,
            Some(backend::DeliveryState::Failed),
            "the archived row must reload as Failed, not Sending"
        );
    }

    /// A media echo that completes after the user switched
    /// chats still files in the target chat: the send finishing
    /// late must not cost the archive row, or a quit before the
    /// confirming upsert loses a send the server already
    /// accepted.
    #[test]
    fn a_media_echo_after_a_chat_switch_is_archived() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let other_id = jid_id(GROUP_JID);
        app.chatlist.selected_chat = jid_id(DM_JID);
        app.session.live.as_mut().unwrap().jids.insert(other_id, GROUP_JID.to_owned());
        app.echo_live_media(
            other_id,
            core::model::MessageKind::Video {
                caption: "party".to_owned(),
                view_once: false,
                secs: 3,
            },
            "party",
            "proto-media-1",
        );
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(GROUP_JID).unwrap();
        assert_eq!(rows.len(), 1, "the late-completing media echo left no archive row");
        assert_eq!(rows[0].0.delivery, Some(backend::DeliveryState::Sending));
    }

    /// The location echo takes the same archived path, with
    /// the location kind preserved in the stored row.
    #[test]
    fn a_location_send_is_archived_under_its_protocol_id() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Location {
                name: "Office".to_owned(),
                latitude: -1.2,
                longitude: 116.8,
            },
            "Location",
            "proto-loc-1",
        );
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 1, "the location echo left no archive row");
        assert_eq!(rows[0].0.id, "proto-loc-1");
        assert!(
            matches!(rows[0].0.kind, backend::LiveMessageKind::Location { .. }),
            "got {:?}",
            rows[0].0.kind
        );
    }

    /// Control for the media pair: the text send path
    /// archives its pending echo at compose time.
    /// a send whose backend
    /// dispatch fails files no Sending echo: the echo is
    /// born Failed, in the mirror and in the archive, so
    /// it can be resent instead of spinning forever.
    #[test]
    fn a_send_whose_dispatch_fails_files_no_sending_echo() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        drop(cmd_rx);
        app.send_live_text("hello", None);
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert!(
            mirror.iter().all(|(_, m)| m.delivery != Some(Delivery::Sending)),
            "no Sending echo may be filed when the dispatch failed"
        );
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert!(
            rows.iter().all(|(m, _)| m.delivery != Some(backend::DeliveryState::Sending)),
            "no Sending row may be archived when the dispatch failed"
        );
    }

    /// a resend whose own dispatch fails leaves the
    /// echo Failed in the mirror and in the archive, so it
    /// stays resendable instead of stranding at Sending.
    #[test]
    fn a_resend_whose_dispatch_fails_keeps_the_echo_failed() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        drop(cmd_rx);
        app.send_live_text("hello", None);
        let echo_id = app.session.live.as_ref().unwrap().messages[&chat_id]
            .last()
            .map(|(_, m)| m.id)
            .expect("the failed send filed its echo");
        assert!(app.resend_failed_message(echo_id), "the failed echo is resendable");
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert!(
            mirror.iter().all(|(_, m)| m.delivery == Some(Delivery::Failed)),
            "the echo stays Failed in the mirror when the resend dispatch fails"
        );
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert!(
            rows.iter().all(|(m, _)| m.delivery == Some(backend::DeliveryState::Failed)),
            "the archived row stays Failed when the resend dispatch fails"
        );
    }

    /// a poll creation whose dispatch fails keeps
    /// the error notice the outcome path set (never the
    /// creating-poll Busy notice no event can clear) and
    /// gives the draft back.
    #[test]
    fn a_poll_creation_whose_dispatch_fails_restores_the_draft() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.conversation.composer.poll_draft = Some(crate::state::PollDraft {
            question: "Lunch?".to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
            multiple: false,
        });
        drop(cmd_rx);
        app.send_poll_draft();
        let draft = app.conversation.composer.poll_draft.as_ref().expect("the draft is restored");
        assert_eq!(draft.question, "Lunch?");
        assert_eq!(draft.options.len(), 2);
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_ne!(notice.kind, crate::state::NoticeKind::Busy, "the Busy notice must not stand");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a contact send whose dispatch fails must
    /// leave the dispatch-failure error standing, not the
    /// sending-contact Busy notice no event can clear.
    #[test]
    fn a_contact_send_whose_dispatch_fails_keeps_the_error_notice() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        drop(cmd_rx);
        app.send_contact_card(chat_id, "Ada", "+62000");
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_ne!(notice.kind, crate::state::NoticeKind::Busy, "the Busy notice must not stand");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a status post whose dispatch fails must
    /// not strand the posting flag: it clears only in the
    /// backend's answer handlers, and no answer can arrive
    /// for a command that never left.
    #[test]
    fn a_status_post_whose_dispatch_fails_does_not_strand_the_posting_flag() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.panels.updates.draft = "hello".to_owned();
        app.panels.updates.status_privacy_mode = "share_with".to_owned();
        app.panels.updates.status_privacy_list = vec![DM_JID.to_owned()];
        drop(cmd_rx);
        app.post_my_status();
        assert!(!app.panels.updates.posting, "the composer must not stay disabled");
    }

    /// a status reply whose dispatch fails must
    /// not be announced as sent: the dispatch error stands
    /// instead of the reply-sent success notice.
    #[test]
    fn a_status_reply_whose_dispatch_fails_is_not_announced_as_sent() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.apply_status_received(backend::LiveStatus {
            id: "s1".to_owned(),
            author_jid: DM_JID.to_owned(),
            author_name: Some("Ada".to_owned()),
            body: "morning".to_owned(),
            timestamp: 1_000,
            from_me: false,
            kind: backend::LiveMessageKind::Text,
            background_argb: None,
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
        });
        app.open_status_viewer(Some(DM_JID.to_owned()), false, 0);
        app.panels.updates.viewer.as_mut().unwrap().reply = "hi".to_owned();
        drop(cmd_rx);
        app.send_status_reply();
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a group creation whose dispatch fails
    /// keeps its form, arms no pending flag and leaves the
    /// dispatch error standing, so no later unrelated
    /// group upsert can falsely claim the creation.
    #[test]
    fn a_group_creation_whose_dispatch_fails_keeps_its_form() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.panels.groups.create_name = "Study".to_owned();
        app.panels.groups.create_members = "+62000".to_owned();
        drop(cmd_rx);
        assert!(!app.do_create_group(), "the dialog stays open on a dispatch failure");
        assert!(!app.panels.groups.create_pending);
        assert_eq!(app.panels.groups.create_name, "Study");
        assert_eq!(app.panels.groups.create_members, "+62000");
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a community creation whose dispatch fails
    /// keeps its form and the error; the dialog stays open.
    #[test]
    fn a_community_creation_whose_dispatch_fails_keeps_its_form() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.panels.community_create_name = "Study".to_owned();
        drop(cmd_rx);
        assert!(!app.do_create_community(), "the dialog stays open on a dispatch failure");
        assert_eq!(app.panels.community_create_name, "Study");
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a subgroup creation whose dispatch fails
    /// keeps its name and the error.
    #[test]
    fn a_subgroup_creation_whose_dispatch_fails_keeps_its_name() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let parent_id = jid_id("120363000000000001@g.us");
        app.session
            .live
            .as_mut()
            .unwrap()
            .jids
            .insert(parent_id, "120363000000000001@g.us".to_owned());
        app.panels.community_subgroup_name = "Announcements".to_owned();
        drop(cmd_rx);
        app.create_community_subgroup(parent_id);
        assert_eq!(app.panels.community_subgroup_name, "Announcements");
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// the community link, unlink, remove-member
    /// and deactivate arms keep the dispatch error standing
    /// instead of overwriting it with their Busy notice.
    #[test]
    fn community_admin_arms_keep_the_error_on_dispatch_failure() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let parent_id = jid_id("120363000000000001@g.us");
        let group_id = jid_id("120363000000000002@g.us");
        {
            let s = app.session.live.as_mut().unwrap();
            s.jids.insert(parent_id, "120363000000000001@g.us".to_owned());
            s.jids.insert(group_id, "120363000000000002@g.us".to_owned());
        }
        drop(cmd_rx);
        app.link_community_group(parent_id, group_id);
        assert_eq!(
            app.shell.notice.as_ref().expect("a notice stands").text,
            crate::i18n::t("notice.dispatch_failed"),
            "link leg"
        );
        app.unlink_community_group(parent_id, group_id);
        assert_eq!(
            app.shell.notice.as_ref().expect("a notice stands").text,
            crate::i18n::t("notice.dispatch_failed"),
            "unlink leg"
        );
        app.remove_community_member(parent_id, "+62000".to_owned());
        assert_eq!(
            app.shell.notice.as_ref().expect("a notice stands").text,
            crate::i18n::t("notice.dispatch_failed"),
            "remove leg"
        );
        app.deactivate_community(parent_id);
        assert_eq!(
            app.shell.notice.as_ref().expect("a notice stands").text,
            crate::i18n::t("notice.dispatch_failed"),
            "deactivate leg"
        );
    }

    /// a call-link creation or preview whose
    /// dispatch fails arms no busy flag: the flag clears
    /// only in the CallLinkCreated, CallLinkPreview and
    /// CallLinkFailed event arms, which a command that
    /// never left cannot produce.
    #[test]
    fn a_call_link_dispatch_failure_arms_no_busy_flag() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        drop(cmd_rx);
        app.start_call_link_create();
        assert!(!app.calls.link_busy, "the create dialog must not strand busy");
        app.start_call_link_preview();
        assert!(!app.calls.link_busy, "the join dialog must not strand busy");
    }

    /// a new-chat lookup whose dispatch fails
    /// releases its checking flag, so a later lookup can
    /// still run.
    #[test]
    fn a_new_chat_lookup_whose_dispatch_fails_releases_checking() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.panels.new_chat.phone = "+62000".to_owned();
        drop(cmd_rx);
        app.start_new_chat_lookup();
        assert_eq!(app.panels.new_chat.checking, None, "the lookup must not strand");
    }

    /// a join-by-link whose dispatch fails keeps
    /// the link and the dialog.
    #[test]
    fn a_join_whose_dispatch_fails_keeps_the_link_and_dialog() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.panels.groups.join_link_input = "https://chat.whatsapp.com/abc".to_owned();
        drop(cmd_rx);
        assert!(!app.do_join_group(), "the dialog stays open on a dispatch failure");
        assert_eq!(app.panels.groups.join_link_input, "https://chat.whatsapp.com/abc");
    }

    /// a participant add whose dispatch fails
    /// arms no awaiting entry and keeps the dispatch error.
    #[test]
    fn a_participant_add_whose_dispatch_fails_arms_nothing() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id("120363000000000002@g.us");
        app.session
            .live
            .as_mut()
            .unwrap()
            .jids
            .insert(chat_id, "120363000000000002@g.us".to_owned());
        app.panels.groups.share_history = false;
        drop(cmd_rx);
        app.group_participant_op(chat_id, Some("+62000".to_owned()), backend::ParticipantOp::Add);
        assert_eq!(app.panels.groups.participant_add_awaiting, None);
        let notice = app.shell.notice.as_ref().expect("a notice stands");
        assert_eq!(notice.text, crate::i18n::t("notice.dispatch_failed"));
    }

    /// a status delete whose dispatch fails
    /// releases the viewer's deleting flag.
    #[test]
    fn a_status_delete_whose_dispatch_fails_releases_the_viewer() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        app.apply_status_received(backend::LiveStatus {
            id: "m1".to_owned(),
            author_jid: String::new(),
            author_name: None,
            body: "mine".to_owned(),
            timestamp: 1_000,
            from_me: true,
            kind: backend::LiveMessageKind::Text,
            background_argb: None,
            reactions: Vec::new(),
            my_reaction: None,
            photo_ref: None,
            photo_thumbnail: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
        });
        app.open_status_viewer(None, true, 0);
        app.panels.updates.last_audience = vec!["123@s.whatsapp.net".to_owned()];
        drop(cmd_rx);
        app.delete_my_status("m1");
        assert!(
            !app.panels.updates.viewer.as_ref().unwrap().deleting,
            "the viewer must not strand in its Deleting state"
        );
    }

    #[test]
    fn a_text_send_archives_its_pending_echo() {
        let (mut app, _tx, _ctx, _cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.send_live_text("hello", None);
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 1, "the text send's pending echo is archived");
        assert_eq!(rows[0].0.delivery, Some(backend::DeliveryState::Sending));
    }

    /// A contact send mints its protocol ID at compose time
    /// and files its own echo, so its confirmation binds the
    /// card and cannot steal another send's pending echo
    /// through the oldest-pending fallback: a photo still
    /// uploading in the same chat stays Sending under its
    /// own ID, in mirror and archive, until its own
    /// confirmation lands.
    #[test]
    fn a_contact_confirmation_cannot_steal_a_pending_media_echo() {
        let (mut app, _tx, _ctx, cmd_rx) = live_app();
        let chat_id = jid_id(DM_JID);
        app.chatlist.selected_chat = chat_id;
        app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
        app.echo_live_media(
            chat_id,
            core::model::MessageKind::Image { caption: String::new(), view_once: false },
            "photo.jpg",
            "proto-media-1",
        );
        app.send_contact_card(chat_id, "Ada", "628111");
        // The command carries the ID minted at compose time.
        let mut contact_id = None;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let backend::BackendCommand::SendContact { send_id, .. } = cmd {
                contact_id = send_id;
            }
        }
        let contact_id = contact_id.expect("the contact send carries a minted id");
        assert_ne!(contact_id, "proto-media-1");
        // Both echoes are filed, and both sends are archived
        // from their echoes.
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        assert_eq!(mirror.len(), 2);
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        assert_eq!(rows.len(), 2, "both sends are archived from their echoes");
        // The contact's confirmation binds the card alone.
        app.apply_message_sent(DM_JID, &contact_id);
        let mirror = &app.session.live.as_ref().unwrap().messages[&chat_id];
        let media =
            mirror.iter().find(|row| row.1.id == message_id(DM_JID, "proto-media-1")).unwrap();
        assert_eq!(media.1.delivery, Some(Delivery::Sending), "the media echo was stolen");
        let contact =
            mirror.iter().find(|row| row.1.id == message_id(DM_JID, &contact_id)).unwrap();
        assert_eq!(contact.1.delivery, Some(Delivery::Sent));
        let rows =
            app.session.live.as_ref().unwrap().store.as_ref().unwrap().messages(DM_JID).unwrap();
        let media_row = rows.iter().find(|row| row.0.id == "proto-media-1").unwrap();
        assert_eq!(media_row.0.delivery, Some(backend::DeliveryState::Sending));
        let contact_row = rows.iter().find(|row| row.0.id == contact_id).unwrap();
        assert_eq!(contact_row.0.delivery, Some(backend::DeliveryState::Sent));
    }
}
