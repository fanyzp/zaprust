//! Command dispatch: messages, polls and events.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::store::{SqliteDatabase, SqliteDatabaseConfig};
use whatsapp_rust::wacore::types::events::Event;

use crate::{
    BackendCommand, BackendConfig, BackendEvent, ChatAction, EventSink, LiveChat, LiveChatKind,
    ParticipantOp,
};

#[cfg(feature = "calls")]
use super::super::calls::{
    accept_incoming_call, create_call_link, handle_call_event, join_call_link, offer_call_id,
    preview_call_link, reject_incoming_call, set_call_video, start_group_call, start_outgoing_call,
    CallActive, CallIncoming, CallJoining,
};
use super::super::send::{
    delete_status, outgoing_contact_message, outgoing_location_message, outgoing_text_message,
    post_media_status, post_text_status, send_media, send_with_id, spawn_cache_warm,
    stamp_ephemeral, warm_chat_cache, with_link_preview, OutgoingMedia,
};
use super::super::translate::{
    event_creation_upsert, forward_upsert, participant_name, poll_creation_upsert, privacy_map,
    translate_event, translate_message, translate_special, translate_status,
};
use super::super::util::{
    abort_latest, app_state_error_words, build_message_target, cap_event_secrets, cap_poll_secrets,
    download_proto, error_words, event_response_payload, fetch_photo_by_ref, fetch_photo_bytes,
    fetch_video_file_by_ref, fetch_video_to_file, fetch_voice_by_ref, fetch_voice_bytes,
    lock_cache, parse_address, poll_vote_payload, proto_is_view_once, received_event_secret,
    received_poll_secret, selected_indices, send_failure, spawn_latest, unix_now, EventSecrets,
    LatestTask, PollSecrets, ProtoCache,
};
use super::SessionCtx;

pub(super) async fn try_handle_messages(ctx: &mut super::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::SetDisappearingTimer { chat_jid, duration_secs } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    // Groups take the group IQ path;
                    // direct chats take the protocol
                    // message path (the library rejects
                    // group JIDs there, and vice versa).
                    let result = if chat_jid.ends_with("@g.us") {
                        ctx.client
                            .groups()
                            .set_ephemeral(jid, duration_secs)
                            .await
                            .map_err(|e| error_words(&e).to_string())
                    } else {
                        ctx.client
                            .set_chat_disappearing_timer(jid, duration_secs)
                            .await
                            .map(|_| ())
                            .map_err(|e| error_words(&e).to_string())
                    };
                    match result {
                        Ok(()) => ctx.events.emit(BackendEvent::DisappearingChanged {
                            chat_jid,
                            duration_secs,
                        }),
                        Err(e) => ctx.events.emit(BackendEvent::DisappearingTimerFailed {
                            chat_jid: chat_jid.clone(),
                            message: format!(
                                "Changing disappearing messages failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => {
                    ctx.events.emit(BackendEvent::DisappearingTimerFailed {
                        chat_jid: chat_jid.clone(),
                        message: format!("Invalid chat address: {}", error_words(&e)),
                    });
                }
            }
        }
        BackendCommand::CreatePoll { chat_jid, question, options, multiple } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let selectable = if multiple {
                        u32::try_from(options.len()).unwrap_or(1).max(1)
                    } else {
                        1
                    };
                    match ctx.client
                        .polls()
                        .create(jid.clone(), &question, &options, selectable)
                        .await
                    {
                        Ok(created) => {
                            // Cache the creation secret so
                            // this poll stays votable for
                            // the rest of the session.
                            lock_cache(&ctx.poll_secrets).insert(
                                (
                                    jid.to_string(),
                                    created.send_result().message_id.to_string(),
                                ),
                                (
                                    created.creator().to_string(),
                                    created.secret().as_bytes().to_vec(),
                                    options.clone(),
                                ),
                            );
                            cap_poll_secrets(&ctx.poll_secrets);
                            // The creation upsert: the
                            // only confirmation a poll
                            // send gets, carrying the
                            // secret and creator the
                            // app archives.
                            ctx.events.emit(BackendEvent::MessageUpsert(poll_creation_upsert(
                                &chat_jid,
                                &question,
                                &options,
                                multiple,
                                created.send_result().message_id.as_ref(),
                                created.secret().as_bytes(),
                                &created.creator().to_string(),
                                unix_now(),
                            )));
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Creating the poll failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::RegisterPollSecret {
            chat_jid,
            message_id,
            creator_jid,
            secret,
            options,
        } => {
            // The app kept this poll's creation secret in
            // its archive from an earlier session; putting
            // it in the session cache makes the poll
            // votable and its incoming votes decryptable
            // again. Silent by contract: nothing answers.
            lock_cache(&ctx.poll_secrets)
                .insert((chat_jid, message_id), (creator_jid, secret, options));
            cap_poll_secrets(&ctx.poll_secrets);
        }
        BackendCommand::VotePoll { chat_jid, message_id, options } => {
            // Voting needs the poll's creation secret.
            // It is cached at creation for own polls and
            // on receipt for other people's polls (the
            // secret travels inside the creation message,
            // the secret-extraction tests), and the
            // app re-registers the secrets it archived for
            // polls from earlier sessions. A poll whose
            // secret none of those paths supplied gets an
            // honest error, never a fake vote.
            let cached = lock_cache(&ctx.poll_secrets)
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            // Failures answer with PollVoteFailed, not
            // the generic Error: the app applied the vote
            // optimistically and can only roll it back if
            // the failure names its poll.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::PollVoteFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match (cached, chat_jid.parse::<Jid>()) {
                (Some((creator, secret, names)), Ok(jid)) => {
                    let options: Vec<String> =
                        options.iter().filter_map(|i| names.get(*i).cloned()).collect();
                    match creator.parse::<Jid>() {
                        Ok(creator_jid) => {
                            if let Err(e) = ctx.client
                                .polls()
                                .vote_raw(jid, &message_id, &creator_jid, &secret, &options)
                                .await
                            {
                                fail(format!("Voting failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => {
                            fail(format!(
                                "Invalid poll creator address: {}",
                                error_words(&e)
                            ));
                        }
                    }
                }
                (None, _) => fail(
                    "This poll cannot be voted on from WhatsHeaven: its \
                                  creation secret is not available. The secret \
                                  travels with the poll when it is created or \
                                  received, and WhatsHeaven keeps it with the archived \
                                  poll; this poll's secret never reached this \
                                  device, so the poll predates the archive or the \
                                  sender's client did not include it."
                        .to_owned(),
                ),
                (_, Err(e)) => {
                    fail(format!("Invalid chat address: {}", error_words(&e)));
                }
            }
        }
        BackendCommand::CreateEvent {
            chat_jid,
            name,
            description,
            start_time,
            end_time,
            location,
            join_link,
            scheduled_call,
            extra_guests,
        } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    // The creation upsert below is
                    // answered from the draft's own
                    // fields; the params builder
                    // consumes them, so it keeps its
                    // copies first.
                    let sent_name = name.clone();
                    let sent_description = description.clone();
                    let sent_location = location.clone();
                    let sent_join_link = join_link.clone();
                    // The builder is a typestate builder:
                    // optional fields go through the
                    // `maybe_` setters, which accept the
                    // whole Option and keep one chain.
                    let location_msg = if location.is_empty() {
                        None
                    } else {
                        let mut loc =
                            whatsapp_rust::prelude::wa::message::LocationMessage::default();
                        loc.name = Some(location);
                        Some(loc)
                    };
                    let params = whatsapp_rust::EventCreationParams::builder()
                        .name(name)
                        .maybe_description(if description.is_empty() {
                            None
                        } else {
                            Some(description)
                        })
                        .maybe_start_time(if start_time > 0 {
                            Some(start_time)
                        } else {
                            None
                        })
                        .maybe_end_time(if end_time > 0 { Some(end_time) } else { None })
                        .maybe_location(location_msg)
                        .maybe_join_link(if join_link.is_empty() {
                            None
                        } else {
                            Some(join_link)
                        })
                        .maybe_is_scheduled_call(scheduled_call.then_some(true))
                        .maybe_extra_guests_allowed(extra_guests.then_some(true))
                        .build();
                    match ctx.client.events().create(jid.clone(), params).await {
                        Ok(created) => {
                            // Cache the creation secret so
                            // this event stays answerable
                            // and editable for the rest of
                            // the session.
                            lock_cache(&ctx.event_secrets).insert(
                                (
                                    jid.to_string(),
                                    created.send_result().message_id.to_string(),
                                ),
                                (
                                    created.creator().to_string(),
                                    created.secret().as_bytes().to_vec(),
                                ),
                            );
                            cap_event_secrets(&ctx.event_secrets);
                            // The creation upsert: the
                            // only confirmation an
                            // event send gets, carrying
                            // the secret and creator
                            // the app archives.
                            ctx.events.emit(BackendEvent::MessageUpsert(
                                event_creation_upsert(
                                    &chat_jid,
                                    &sent_name,
                                    &sent_description,
                                    start_time,
                                    end_time,
                                    &sent_location,
                                    &sent_join_link,
                                    scheduled_call,
                                    extra_guests,
                                    created.send_result().message_id.as_ref(),
                                    created.secret().as_bytes(),
                                    &created.creator().to_string(),
                                    unix_now(),
                                ),
                            ));
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Creating the event failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::RegisterEventSecret {
            chat_jid,
            message_id,
            creator_jid,
            secret,
        } => {
            // The app kept this event's creation secret in
            // its archive from an earlier session; putting
            // it in the session cache makes the event
            // answerable and its incoming responses
            // decryptable again. Silent by contract:
            // nothing answers.
            lock_cache(&ctx.event_secrets)
                .insert((chat_jid, message_id), (creator_jid, secret));
            cap_event_secrets(&ctx.event_secrets);
        }
        BackendCommand::RespondEvent {
            chat_jid,
            message_id,
            response,
            extra_guest_count,
        } => {
            // Answering needs the event's creation secret,
            // cached at creation for own events and on
            // receipt for other people's events, and
            // re-registered by the app for events from
            // earlier sessions. An event whose secret none
            // of those paths supplied gets an honest
            // error, never a fake answer.
            let cached = lock_cache(&ctx.event_secrets)
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            // Failures answer with EventRespondFailed, not
            // the generic Error: the app applied the
            // response optimistically and can only roll it
            // back if the failure names its event.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::EventRespondFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            let response_type = match response {
                crate::EventRsvp::Going => whatsapp_rust::EventResponseType::Going,
                crate::EventRsvp::Maybe => whatsapp_rust::EventResponseType::Maybe,
                crate::EventRsvp::NotGoing => whatsapp_rust::EventResponseType::NotGoing,
            };
            match (cached, chat_jid.parse::<Jid>()) {
                (Some((creator, secret)), Ok(jid)) => match creator.parse::<Jid>() {
                    Ok(creator_jid) => {
                        if let Err(e) = ctx.client
                            .events()
                            .respond_raw(
                                jid,
                                &message_id,
                                &creator_jid,
                                &secret,
                                response_type,
                                extra_guest_count,
                            )
                            .await
                        {
                            fail(format!("Answering failed: {}", error_words(&e)));
                        }
                    }
                    Err(e) => {
                        fail(format!("Invalid event creator address: {}", error_words(&e)));
                    }
                },
                (None, _) => fail(
                    "This event cannot be answered from WhatsHeaven: its \
                                  creation secret is not available. The secret \
                                  travels with the event when it is created or \
                                  received, and WhatsHeaven keeps it with the archived \
                                  event; this event's secret never reached this \
                                  device, so the event predates the archive or the \
                                  sender's client did not include it."
                        .to_owned(),
                ),
                (_, Err(e)) => {
                    fail(format!("Invalid chat address: {}", error_words(&e)));
                }
            }
        }
        BackendCommand::EditEvent {
            chat_jid,
            message_id,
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
            // Editing an event replaces the whole payload
            // and is encrypted under the event's creation
            // secret: the library routes secret-carrying
            // replacement content to its encrypted edit
            // kind when the request carries the secret.
            // Failures answer with EventEditFailed, not
            // the generic Error: the app applied the edit
            // optimistically and can only restore the
            // event's previous fields if the failure names
            // its event.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::EventEditFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            let cached = lock_cache(&ctx.event_secrets)
                .get(&(chat_jid.clone(), message_id.clone()))
                .cloned();
            match cached {
                None => fail(
                    "This event cannot be edited from WhatsHeaven: its \
                                  creation secret is not available. The secret \
                                  travels with the event when it is created or \
                                  received, and WhatsHeaven keeps it with the archived \
                                  event; this event's secret never reached this \
                                  device, so the event predates the archive or the \
                                  sender's client did not include it."
                        .to_owned(),
                ),
                Some((creator, secret)) => {
                    // The reference borrows the parsed
                    // parts, so they are destructured and
                    // used in this scope (the same shape
                    // as the plain message edit arm).
                    match (
                        build_message_target(&chat_jid, &message_id, None, true),
                        creator.parse::<Jid>(),
                        whatsapp_rust::MessageSecret::try_from(secret.as_slice()),
                    ) {
                        (Ok((jid, sender, mid)), Ok(creator_jid), Ok(secret)) => {
                            match whatsapp_rust::MessageRef::new(
                                &jid,
                                mid,
                                sender.as_ref(),
                                true,
                            ) {
                                Ok(target) => {
                                    let mut event = whatsapp_rust::prelude::wa::message::EventMessage::default();
                                    event.name = Some(name);
                                    if !description.is_empty() {
                                        event.description = Some(description);
                                    }
                                    if start_time > 0 {
                                        event.start_time = Some(start_time);
                                    }
                                    if end_time > 0 {
                                        event.end_time = Some(end_time);
                                    }
                                    if !location.is_empty() {
                                        let mut loc = whatsapp_rust::prelude::wa::message::LocationMessage::default();
                                        loc.name = Some(location);
                                        event.location =
                                            whatsapp_rust::prelude::MessageField::some(loc);
                                    }
                                    if !join_link.is_empty() {
                                        event.join_link = Some(join_link);
                                    }
                                    if scheduled_call {
                                        event.is_schedule_call = Some(true);
                                    }
                                    if extra_guests {
                                        event.extra_guests_allowed = Some(true);
                                    }
                                    if canceled {
                                        event.is_canceled = Some(true);
                                    }
                                    let mut content =
                                        whatsapp_rust::prelude::wa::Message::default();
                                    content.event_message =
                                        whatsapp_rust::prelude::MessageField::some(event);
                                    let request =
                                        whatsapp_rust::EditRequest::new(target, content)
                                            .with_secret(&creator_jid, &secret);
                                    if let Err(e) = ctx.client.edit_message(request).await {
                                        fail(format!(
                                            "Editing the event failed: {}",
                                            error_words(&e)
                                        ));
                                    }
                                }
                                Err(_) => {
                                    fail("That message reference is invalid.".to_owned());
                                }
                            }
                        }
                        (Err(e), _, _) => fail(e),
                        (_, Err(e), _) => {
                            fail(format!(
                                "Invalid event creator address: {}",
                                error_words(&e)
                            ));
                        }
                        (_, _, Err(_)) => {
                            fail(
                                "The event's archived creation secret is malformed."
                                    .to_owned(),
                            );
                        }
                    }
                }
            }
        }
        BackendCommand::React { chat_jid, message_id, sender_jid, from_me, emoji } => {
            // Failures answer with ReactionFailed, not the
            // generic Error: the app must roll the one
            // optimistic reaction back, and the generic
            // path would also fail pending message echoes
            // that have nothing to do with this reaction.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::ReactionFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                    let id = MessageId::new(message_id.as_str());
                    let target = id.and_then(|id| {
                        whatsapp_rust::MessageRef::new(&jid, id, sender.as_ref(), from_me)
                    });
                    match target {
                        Ok(target) => {
                            if let Err(e) = ctx.client.send_reaction(&target, &emoji).await {
                                fail(format!("Reaction failed: {}", error_words(&e)));
                            }
                        }
                        Err(e) => {
                            fail(format!("Reaction target invalid: {}", error_words(&e)))
                        }
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::MarkAsRead { chat_jid, sender_jid, message_ids } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                    let ids: Vec<&str> = message_ids.iter().map(String::as_str).collect();
                    let _ = ctx.client.mark_as_read(&jid, sender.as_ref(), &ids).await;
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::MarkAsPlayed { chat_jid, sender_jid, message_ids } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                    let ids: Vec<&str> = message_ids.iter().map(String::as_str).collect();
                    // The library applies the played-self
                    // downgrade itself for direct chats
                    // when the account's receipts are off,
                    // so this send is never gated here.
                    let _ = ctx.client.mark_as_played(&jid, sender.as_ref(), &ids).await;
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::SetTyping { chat_jid, typing } => match chat_jid.parse::<Jid>() {
            Ok(jid) => {
                if typing {
                    let _ = ctx.client.chatstate().send_composing(&jid).await;
                } else {
                    let _ = ctx.client.chatstate().send_paused(&jid).await;
                }
            }
            Err(e) => ctx.events.emit(BackendEvent::Error {
                message: format!("Invalid chat address: {}", error_words(&e)),
            }),
        },
        BackendCommand::SetPresenceSubscription { chat_jid, subscribed } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    // The library tracks the subscription
                    // and re-subscribes on its own after a
                    // reconnect; a failed send (mid-reconnect)
                    // is dropped like the typing sends above,
                    // and the app re-asks when the link state
                    // settles.
                    if subscribed {
                        let _ = ctx.client.presence().subscribe(jid).await;
                    } else {
                        let _ = ctx.client.presence().unsubscribe(&jid).await;
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::EditMessage { chat_jid, message_id, new_body } => {
            use whatsapp_rust::wacore::proto_helpers::MessageBuilderExt;
            // EditMessageFailed, not the generic Error,
            // for the same reason as StarFailed: only the
            // app can restore the message's previous body,
            // and only if the failure names its message.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::EditMessageFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, None, true) {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(&jid, mid, sender.as_ref(), true) {
                        Ok(target) => {
                            let request = whatsapp_rust::EditRequest::new(
                                target,
                                whatsapp_rust::prelude::wa::Message::text(new_body),
                            );
                            if let Err(e) = ctx.client.edit_message(request).await {
                                fail(format!("Editing failed: {}", error_words(&e)));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::RevokeMessage { chat_jid, message_id, sender_jid, from_me } => {
            // The target carries the message's author, like
            // star and pin: the library branches on it, a
            // from-me target revoking as the sender and
            // another member's group message revoking as
            // an admin delete (refused by the library when
            // the author is missing, and by the server
            // when the account is not an admin there).
            // Failures answer with RevokeMessageFailed so
            // the app can restore the not-deleted state.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::RevokeMessageFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
            {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(
                        &jid,
                        mid,
                        sender.as_ref(),
                        from_me,
                    ) {
                        Ok(target) => {
                            if let Err(e) = ctx.client.revoke_message(&target).await {
                                fail(format!(
                                    "Deleting for everyone failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::DeleteMessageForMe {
            chat_jid,
            message_id,
            sender_jid,
            from_me,
            delete_media,
            message_timestamp,
        } => {
            // Failures answer with DeleteForMeFailed so
            // the app can restore the message it removed
            // optimistically, archive row included.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::DeleteForMeFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
            {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(
                        &jid,
                        mid,
                        sender.as_ref(),
                        from_me,
                    ) {
                        Ok(target) => {
                            if let Err(e) = ctx.client
                                .chat_actions()
                                .delete_message_for_me(
                                    &target,
                                    delete_media,
                                    message_timestamp,
                                )
                                .await
                            {
                                fail(format!(
                                    "Deleting the message failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::KeepMessage { chat_jid, message_id, sender_jid, from_me, keep } => {
            // KeepFailed, not the generic Error, for the
            // same reason as StarFailed: only the app can
            // roll the optimistic kept state back, and
            // only if the failure names its message.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::KeepFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
            {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(
                        &jid,
                        mid,
                        sender.as_ref(),
                        from_me,
                    ) {
                        Ok(target) => {
                            if let Err(e) = ctx.client.keep_message(&target, keep).await {
                                fail(format!(
                                    "Keeping the message failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::ForwardMessage { from_chat_jid, message_id, to_chat_jid } => {
            let proto = lock_cache(&ctx.proto_cache)
                .0
                .get(&(from_chat_jid.clone(), message_id.clone()))
                .cloned();
            match (proto, to_chat_jid.parse::<Jid>()) {
                (Some(_), Ok(_)) if is_broadcast_list(&to_chat_jid) => {
                    // Forwarding into a broadcast list is
                    // a send like any other, and sends to
                    // broadcast lists are refused on
                    // linked devices.
                    ctx.events.emit(BackendEvent::Error {
                        message: "Sending to a broadcast list is not supported \
                                  on linked devices."
                            .to_owned(),
                    });
                }
                (Some(proto), Ok(_)) if proto_is_view_once(&proto) => {
                    // The app gates this too; the backend
                    // refuses as well so no caller can relay
                    // media the sender marked view-once.
                    ctx.events.emit(BackendEvent::Error {
                        message: "View-once media cannot be forwarded.".to_owned(),
                    });
                }
                (Some(proto), Ok(to)) => {
                    match ctx.client.forward_message(to, &proto).await {
                        Ok(sent) => {
                            // The forward's upsert:
                            // the only confirmation
                            // a forward gets, built
                            // from the send result's
                            // own encoded proto.
                            let book = ctx.identities
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if let Some(msg) = forward_upsert(
                                &to_chat_jid,
                                sent.message_id.as_ref(),
                                &sent.message,
                                &book,
                                &ctx.client
                                    .pn()
                                    .map(|jid| jid.to_non_ad().to_string())
                                    .unwrap_or_default(),
                                unix_now(),
                            ) {
                                ctx.events.emit(BackendEvent::MessageUpsert(msg));
                            }
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!("Forwarding failed: {}", error_words(&e)),
                        }),
                    }
                }
                (None, _) => ctx.events.emit(BackendEvent::Error {
                    message: "Only messages received or sent during this session \
                                  can be forwarded."
                        .to_owned(),
                }),
                (_, Err(e)) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid chat address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::StarMessage { chat_jid, message_id, sender_jid, from_me, star } => {
            // Failures answer with StarFailed, not the
            // generic Error: the app must roll the one
            // optimistic star back, and the generic path
            // would also fail pending message echoes that
            // have nothing to do with this star.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::StarFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
            {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(
                        &jid,
                        mid,
                        sender.as_ref(),
                        from_me,
                    ) {
                        Ok(target) => {
                            let result = if star {
                                ctx.client.chat_actions().star_message(&target).await
                            } else {
                                ctx.client.chat_actions().unstar_message(&target).await
                            };
                            if let Err(e) = result {
                                fail(format!("Starring failed: {}", error_words(&e)));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::PinMessage {
            chat_jid,
            message_id,
            sender_jid,
            from_me,
            pin,
            duration,
        } => {
            // PinFailed, not the generic Error, for the
            // same reason as StarFailed above: only the
            // app can roll the optimistic pin back, and
            // only if the failure names its message.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::PinFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: message_id.clone(),
                    message,
                });
            };
            match build_message_target(&chat_jid, &message_id, sender_jid.as_ref(), from_me)
            {
                Ok((jid, sender, mid)) => {
                    match whatsapp_rust::MessageRef::new(
                        &jid,
                        mid,
                        sender.as_ref(),
                        from_me,
                    ) {
                        Ok(target) => {
                            let result = if pin {
                                let duration = match duration {
                                    crate::PinDuration::Hours24 => {
                                        whatsapp_rust::PinDuration::Hours24
                                    }
                                    crate::PinDuration::Days7 => {
                                        whatsapp_rust::PinDuration::Days7
                                    }
                                    crate::PinDuration::Days30 => {
                                        whatsapp_rust::PinDuration::Days30
                                    }
                                };
                                ctx.client.pin_message(&target, duration).await
                            } else {
                                ctx.client.unpin_message(&target).await
                            };
                            if let Err(e) = result {
                                fail(format!(
                                    "Pinning the message failed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                        Err(_) => {
                            fail("That message reference is invalid.".to_owned());
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        BackendCommand::ChatAction { chat_jid, action } => {
            // Failures answer with ChatActionFailed so
            // the app can roll the chat's state back to
            // its snapshot; the generic Error cannot name
            // the chat or the action.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::ChatActionFailed {
                    chat_jid: chat_jid.clone(),
                    action,
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let actions = ctx.client.chat_actions();
                    let result = match action {
                        ChatAction::Archive => actions.archive_chat(&jid, None).await,
                        ChatAction::Unarchive => actions.unarchive_chat(&jid, None).await,
                        ChatAction::Pin => actions.pin_chat(&jid).await,
                        ChatAction::Unpin => actions.unpin_chat(&jid).await,
                        ChatAction::Mute => actions.mute_chat(&jid).await,
                        ChatAction::MuteUntil(until_ms) => {
                            actions.mute_chat_until(&jid, until_ms).await
                        }
                        ChatAction::Unmute => actions.unmute_chat(&jid).await,
                        ChatAction::Lock => actions.lock_chat(&jid).await,
                        ChatAction::Unlock => actions.unlock_chat(&jid).await,
                    };
                    if let Err(e) = result {
                        fail(format!("That chat action failed: {}", error_words(&e)));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::ClearChat { chat_jid, keep_starred } => {
            // Failures answer with ClearChatFailed: the
            // app destroys nothing locally until the
            // confirming ChatCleared sync event lands, so
            // a failure only needs its notice.
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::ClearChatFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let options = whatsapp_rust::ClearChatOptions::default()
                        .with_starred_messages(if keep_starred {
                            whatsapp_rust::StarredMessages::Keep
                        } else {
                            whatsapp_rust::StarredMessages::Delete
                        })
                        .with_media(whatsapp_rust::MediaDeletion::Delete);
                    if let Err(e) = ctx.client
                        .chat_actions()
                        .clear_chat_with_options(&jid, options, None)
                        .await
                    {
                        fail(format!("Clearing the chat failed: {}", error_words(&e)));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::DeleteChat { chat_jid } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::DeleteChatFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if let Err(e) =
                        ctx.client.chat_actions().delete_chat(&jid, true, None).await
                    {
                        fail(format!("Deleting the chat failed: {}", error_words(&e)));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::MarkChatUnread { chat_jid } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::MarkUnreadFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if let Err(e) =
                        ctx.client.chat_actions().mark_chat_as_read(&jid, false, None).await
                    {
                        fail(format!(
                            "Marking the chat as unread failed: {}",
                            app_state_error_words(&e)
                        ));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::MarkChatRead { chat_jid } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::MarkReadFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if let Err(e) =
                        ctx.client.chat_actions().mark_chat_as_read(&jid, true, None).await
                    {
                        fail(format!(
                            "Marking the chat as read failed: {}",
                            app_state_error_words(&e)
                        ));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::ReportSpam {
            chat_jid,
            message_id,
            sender_jid,
            message_timestamp,
        } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::SpamReportFailed { message });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let sender = sender_jid.and_then(|s| s.parse::<Jid>().ok());
                    let mut request = whatsapp_rust::SpamReportRequest {
                        message_id: message_id.clone(),
                        message_timestamp: u64::try_from(message_timestamp).unwrap_or(0),
                        spam_flow: whatsapp_rust::SpamFlow::MessageMenu,
                        ..Default::default()
                    };
                    if chat_jid.ends_with("@g.us") {
                        request.group_jid = Some(jid.clone());
                        request.participant_jid = sender.clone();
                    } else {
                        request.from_jid = sender.clone().or_else(|| Some(jid.clone()));
                    }
                    match ctx.client.send_spam_report(request).await {
                        Ok(_) => ctx.events.emit(BackendEvent::SpamReported {
                            chat_jid: chat_jid.clone(),
                        }),
                        Err(e) => fail(format!("Reporting failed: {}", error_words(&e))),
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::BlockContact { chat_jid, block } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::BlockFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let result = if block {
                        ctx.client.blocking().block(&jid).await
                    } else {
                        ctx.client.blocking().unblock(&jid).await
                    };
                    if let Err(e) = result {
                        fail(format!("Blocking failed: {}", error_words(&e)));
                    }
                }
                Err(e) => fail(format!("Invalid chat address: {}", error_words(&e))),
            }
        }
        BackendCommand::SetDefaultDisappearingTimer { duration_secs } => {
            if let Err(e) = ctx.client.set_default_disappearing_mode(duration_secs).await {
                ctx.events.emit(BackendEvent::Error {
                    message: format!(
                        "Setting the default timer failed: {}",
                        error_words(&e)
                    ),
                });
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::super::send_queue::is_broadcast_list;
