//! Incoming translation: library events and messages become the
//! crate's own `LiveChat` / `LiveMessage` values, so nothing from
//! the library crosses the backend boundary.

pub(super) use super::util;

mod calls;
mod groups;
mod messages;
mod preview;
mod profile;

use calls::call_record_of;
pub(super) use groups::participant_name;
pub(super) use messages::*;
use messages::{now_millis, translate_history_conversation};
pub(super) use profile::*;

use crate::{BackendEvent, EventSink, LiveChatKind, ReceiptKind};

use whatsapp_rust::wacore::types::events::Event;

/// Chats whose titles translation could not resolve, reported
/// so the session can heal them from the client's own stores:
/// (chat JID, chat kind) pairs.
pub(super) type TitleHeals = Vec<(String, LiveChatKind)>;

/// LID-to-phone mappings one event taught the identity book for the first time, as (LID JID, phone JID) pairs: the
/// session re-runs title healing for these and feeds them to the library's own cache.
pub(super) type LearnedMappings = Vec<(String, String)>;

/// Media messages translation saw, reported so the session can
/// record where each can be re-addressed for the media-retry
/// flow: (chat JID, message ID, mark) triples.
pub(super) type RetryMarks = Vec<(String, String, super::util::RetryMark)>;

/// Maps a library event the typed handlers do not cover. `own_jids` are this account's own JIDs (phone number and
/// LID, non-AD spellings): the disappearing-mode notification uses the same event for per-chat timers and for the
/// account-wide default, told apart only by whose JID the change came from.
/// The user-facing wording for a pairing-code failure, by category: the library's structured rejection decides what
/// the user should do next (wait out a throttle, fall back to the QR code, fix the connection), and the raw error text
/// never reaches the banner.
pub(super) fn pairing_error_message(
    err: &whatsapp_rust::wacore::types::events::PairingCodeError,
) -> String {
    use whatsapp_rust::wacore::pair_code::PairCodeRejection;
    match &err.rejection {
        Some(PairCodeRejection::FeatureNotAvailable) => {
            "Pairing by code is not available for this account. Use the QR code instead.".to_owned()
        }
        Some(rejection) if rejection.is_throttled() => {
            let wait = err
                .backoff
                .map(|d| format!(" Wait about {} seconds before trying again.", d.as_secs()))
                .unwrap_or_default();
            format!("WhatsApp is limiting pairing attempts for this number right now.{wait}")
        }
        Some(PairCodeRejection::InternalServerError) => {
            "WhatsApp's server could not complete the pairing. Try again in a little while."
                .to_owned()
        }
        Some(_) => {
            "WhatsApp refused the pairing code. Request a new code and try again.".to_owned()
        }
        None => "The pairing code request did not complete. Check your connection and try again."
            .to_owned(),
    }
}

/// Replay provenance for one library event, read from the
/// event itself: a record a full sync replayed carries
/// `from_full_sync`, a live mutation does not. Half of the
/// manual-resync test (see [`is_manual_resync_replay`]):
/// on its own it cannot tell the user-triggered repair
/// from the library's automatic full syncs, which set the
/// same flag for the initial bootstrap and for snapshot
/// recoveries.
pub(super) fn event_from_full_sync(event: &Event) -> bool {
    match event {
        Event::DeleteChatUpdate(update) => update.from_full_sync,
        Event::ClearChatUpdate(update) => update.from_full_sync,
        Event::DeleteMessageForMeUpdate(update) => update.from_full_sync,
        _ => false,
    }
}

/// Whether one library event is a deletion replayed by the
/// user-triggered resync repair, and so must be suppressed
/// instead of applied: both halves have to hold. The event's
/// own `from_full_sync` says it came from a full-sync replay,
/// but the library also sets that flag for the automatic
/// initial full sync and for snapshot recoveries, whose
/// server deletions the app must still apply; `resync_running`
/// says a repair run the user asked for is in flight, read by
/// the session at the moment the event reaches its callback.
/// A live record during a resync reads false on the first
/// half, an automatic replay outside a resync reads false
/// on the second, so neither is ever suppressed. An
/// automatic replay that arrives while a repair run is in
/// flight reads true on both halves; that overlap is a
/// short window after connect, and provenance alone
/// suppressed every automatic replay always.
pub(super) fn is_manual_resync_replay(event: &Event, resync_running: bool) -> bool {
    event_from_full_sync(event) && resync_running
}

pub(super) fn translate_event(
    event: &Event,
    sink: &EventSink,
    own_jids: &[String],
    book: &mut IdentityBook,
    from_snapshot_replay: bool,
) -> (TitleHeals, RetryMarks, LearnedMappings) {
    let mut unresolved_titles: TitleHeals = Vec::new();
    let mut retry_marks: RetryMarks = Vec::new();
    let mut learned_mappings: LearnedMappings = Vec::new();
    match event {
        Event::Receipt(receipt) => {
            use whatsapp_rust::wacore::types::presence::ReceiptType;
            let kind = match receipt.r#type {
                ReceiptType::Delivered => Some(ReceiptKind::Delivered),
                ReceiptType::Sent => Some(ReceiptKind::Sent),
                ReceiptType::Read => Some(ReceiptKind::Read),
                ReceiptType::ReadSelf => Some(ReceiptKind::ReadSelf),
                ReceiptType::Played => Some(ReceiptKind::Played),
                ReceiptType::PlayedSelf => Some(ReceiptKind::PlayedSelf),
                _ => None,
            };
            if let Some(kind) = kind {
                sink.emit(BackendEvent::Receipt {
                    chat_jid: receipt.source.chat.to_string(),
                    message_ids: receipt.message_ids.iter().map(ToString::to_string).collect(),
                    kind,
                    at: receipt.timestamp.timestamp(),
                    actor: Some(receipt.source.sender.to_string()),
                });
            }
        }
        Event::DisappearingModeChanged(change) => {
            // Group timer changes arrive as notifications (direct chats come through the protocol-message path in
            // translate_special instead). The same notification carries the account-wide default timer when it comes
            // from our own JID (an account_sync change made on another device, the phone included); that is not a
            // per-chat change and must not land on a chat keyed by our own JID.
            let from = change.from.to_string();
            if own_jids.iter().any(|own| own == &from) {
                sink.emit(BackendEvent::DefaultDisappearingTimerChanged {
                    duration_secs: change.duration,
                });
            } else {
                sink.emit(BackendEvent::DisappearingChanged {
                    chat_jid: from,
                    duration_secs: change.duration,
                });
            }
        }
        Event::DisableLinkPreviewsUpdate(update) => {
            // App-state sync reporting the account's link preview preference: previews disabled on another
            // device, or the state as a full sync delivers it.
            // The library resolves the flag before dispatching, so the inversion here is exact. This is the only
            // wire path that knows the setting; a change set from this client goes out as a command and applies
            // locally at once.
            sink.emit(BackendEvent::LinkPreviewsChanged { enabled: !update.previews_disabled });
        }
        Event::MuteUpdate(update) => {
            // App-state sync reporting the account's mute state for one chat: a mute or unmute from another device,
            // or the state as a full sync delivers it. This is the only wire path that knows mute; message arrivals
            // do not carry it.
            sink.emit(BackendEvent::MuteChanged {
                chat_jid: update.jid.to_string(),
                muted: mute_action_state(&update.action, now_millis()),
                mute_until: mute_action_until(&update.action),
            });
        }
        Event::UserStatusMuteUpdate(update) => {
            // App-state sync reporting the account's status mute state for one author: a mute or unmute from
            // another device, or the state as a full sync delivers it. The library resolves the action's
            // muted flag before dispatching, so the state read is exact. This is the only wire path that knows
            // status mute; a mute set from this client goes out as a command and applies locally at once.
            sink.emit(BackendEvent::StatusMuteChanged {
                author_jid: update.jid.to_string(),
                muted: update.muted,
            });
        }
        Event::PinUpdate(update) => {
            // App-state sync reporting the account's pin state
            // for one chat: a pin or unpin from another device,
            // or the state as a full sync delivers it. This is
            // the only wire path that knows pin; message arrivals
            // do not carry it.
            sink.emit(BackendEvent::PinChanged {
                chat_jid: update.jid.to_string(),
                pinned: pin_action_state(&update.action),
            });
        }
        Event::ArchiveUpdate(update) => {
            // App-state sync reporting the account's archive
            // state for one chat: an archive or unarchive from
            // another device, or the state as a full sync
            // delivers it. This is the only wire path that knows
            // archive; message arrivals do not carry it. The
            // action's message range (which messages the archive
            // spans) is not chat-list state and has no
            // counterpart in the app's model, so only the flag
            // crosses the boundary.
            sink.emit(BackendEvent::ArchiveChanged {
                chat_jid: update.jid.to_string(),
                archived: archive_action_state(&update.action),
            });
        }
        Event::LockChatUpdate(update) => {
            // App-state sync reporting the account's chat-lock
            // state for one chat: a lock or unlock from another
            // device, or the state as a full sync delivers it
            // (the link-time import of the phone's locked set
            // rides this path). This is the only wire path that
            // knows lock; message arrivals do not carry it. The
            // library's dispatcher only fires this event when
            // the action's locked field is present (an omitted
            // field is malformed there, not an unlock), so the
            // state read is exact.
            sink.emit(BackendEvent::LockChanged {
                chat_jid: update.jid.to_string(),
                locked: update.action.locked.unwrap_or(false),
            });
        }
        Event::StarUpdate(update) => {
            // App-state sync reporting the account's star state
            // for one message: a star or unstar from another
            // device, or the state as a full sync delivers it
            // (the link-time import of the phone's pre-existing
            // stars rides this path). History-sync arrivals carry
            // the same state per message (WebMessageInfo.starred,
            // read in history_message); live arrivals do not.
            sink.emit(BackendEvent::StarChanged {
                chat_jid: update.chat_jid.to_string(),
                message_id: update.message_id.clone(),
                starred: star_action_state(&update.action),
            });
        }
        Event::MarkChatAsReadUpdate(update) => {
            // App-state sync reporting the account's read state
            // for one chat: marked read or unread from another
            // device, or the state as a full sync delivers it.
            // The device that made the change already sent its
            // read receipts (this sync action is distinct from
            // the receipt IQ), so the app adopts the state and
            // sends nothing.
            let (read, unread_count) = mark_read_action_state(&update.action);
            sink.emit(BackendEvent::ChatReadChanged {
                chat_jid: update.jid.to_string(),
                read,
                unread_count,
            });
        }
        Event::DeleteChatUpdate(update) => {
            // App-state sync reporting a chat deleted on
            // another device. The action carries only a message
            // range (the messages the deletion spans, on the
            // phone the whole conversation) and the event adds a
            // delete-media flag; neither crosses the boundary.
            // The app has no partial-delete concept (clearing a
            // chat is a separate sync action), so a deletion here
            // removes the chat and its archive whole, and the app
            // does not track downloaded media per chat, so there
            // is nothing for the media flag to delete.
            sink.emit(BackendEvent::ChatDeleted {
                chat_jid: update.jid.to_string(),
                from_snapshot_replay,
            });
        }
        Event::ClearChatUpdate(update) => {
            // App-state sync reporting a chat cleared on
            // another device: the messages go, the chat stays.
            // The starred policy lives in the mutation index,
            // not the action, and the event carries it as a
            // flag. The deletion bound is the action's message
            // range (its last-message timestamp); the range's
            // message list enumerates what the clearing device
            // held and does not narrow the bound further. The
            // delete-media flag does not cross: the app does
            // not track downloaded media per chat, so there is
            // nothing for it to delete (the same call as chat
            // deletion). One wire nuance cannot cross either:
            // the mutation timestamp, which WA Web reads only
            // to spare a message starred after the clear was
            // made; the app keeps no star times, so it cannot
            // tell such a message from one starred before.
            sink.emit(BackendEvent::ChatCleared {
                chat_jid: update.jid.to_string(),
                delete_starred: update.delete_starred,
                last_message_timestamp: clear_chat_bound(&update.action),
                from_snapshot_replay,
            });
        }
        Event::DeleteMessageForMeUpdate(update) => {
            // App-state sync reporting one message deleted
            // for the account on another device. The identity
            // is the (chat, protocol ID) pair every other
            // per-message sync uses; the participant and
            // from-me fields stay behind, as with star. The
            // action's delete-media flag does not cross: the
            // app keeps no per-message media registry to
            // delete from, and its message timestamp is not
            // needed once the message is identified.
            sink.emit(BackendEvent::MessageDeletedForMe {
                chat_jid: update.chat_jid.to_string(),
                message_id: update.message_id.clone(),
                from_snapshot_replay,
            });
        }
        Event::ChatPresence(update) => {
            use whatsapp_rust::wacore::types::presence::ChatActivity;
            sink.emit(BackendEvent::TypingReceived {
                chat_jid: update.source.chat.to_string(),
                typing: !matches!(update.state, ChatActivity::Idle),
            });
        }
        Event::Presence(update) => {
            use whatsapp_rust::wacore::types::presence::PresenceStatus;
            // The library only delivers these for contacts this
            // client subscribed to (plus its own resubscribes
            // after a reconnect), so every report is live data
            // about a watched contact, never a cached guess.
            sink.emit(BackendEvent::PresenceReceived {
                chat_jid: update.from.to_string(),
                online: matches!(update.status, PresenceStatus::Available),
                last_seen: update.last_seen.map(|at| at.timestamp()),
            });
        }
        Event::TemporaryBan(ban) => {
            sink.emit(BackendEvent::TemporaryBan {
                code: u32::try_from(ban.code.code()).unwrap_or(0),
            });
        }
        Event::Disconnected(_) => {
            sink.emit(BackendEvent::ConnectionLost {
                reason: "Connection lost, the client will reconnect.".to_owned(),
            });
        }
        Event::PairingCodeError(err) => {
            sink.emit(BackendEvent::Error { message: pairing_error_message(err) });
        }
        Event::PairingQrCodesExhausted(_) => {
            // The library issues no further codes for this session
            // and (unless a pair-code flow is outstanding) closes
            // the connection: a QR still on screen is dead, and the
            // app must stop presenting it as scannable.
            sink.emit(BackendEvent::QrExpired);
        }
        Event::PairPasskeyRequest(request) => {
            // The server gated this link behind a passkey check:
            // the app must obtain an assertion for these request
            // options and answer with SubmitPasskeyAssertion.
            sink.emit(BackendEvent::PasskeyRequired {
                request_options_json: request.request_options_json.clone(),
            });
        }
        Event::PairPasskeyConfirmation(confirmation) => {
            sink.emit(BackendEvent::PasskeyConfirmation {
                code: confirmation.code.clone(),
                skip_handoff_ux: confirmation.skip_handoff_ux,
            });
        }
        Event::PairPasskeyError(error) => {
            sink.emit(BackendEvent::PasskeyFailed {
                message: error.error.clone(),
                continuation: error.continuation,
            });
        }
        Event::HistorySync(lazy) => {
            // The roster itself: after pairing, the phone sends
            // the account's conversations and their recent
            // messages as history sync chunks. This event is the
            // ONLY channel that carries them; without a handler
            // the list stays empty except for chats a live message
            // happens to create. Progress rides the same event.
            sink.emit(BackendEvent::SyncProgress { percent: lazy.progress() });
            if let Some(sync) = lazy.get() {
                (unresolved_titles, retry_marks) = translate_history_sync(sync, sink, book);
            }
        }
        Event::ContactUpdate(update) => {
            // App-state sync reporting a saved contact's name
            // (set or changed on any device, or delivered by a
            // full sync). The action carries the name plus both
            // of the contact's JID forms, so the resolution is
            // broadcast for both: the host rewrites raw sender
            // labels and a raw chat title wherever they are still
            // stored, and its guards keep resolved names safe.
            let action = &update.action;
            let usable = |n: &String| !n.trim().is_empty() && !is_masked_phone_title(n);
            let name = action
                .full_name
                .clone()
                .filter(|n| usable(n))
                .or_else(|| action.first_name.clone().filter(|n| usable(n)))
                .or_else(|| action.username.clone().filter(|n| usable(n)));
            // The action's JID windows (its own JID plus the
            // lid/pn fields) name the contact's two forms, and
            // the pairing is an identity fact the book resolves
            // through: it is learned whether or not the action
            // carries a name. Only the saved name below stays
            // gated on a name actually being present, so a
            // name-less action teaches the pair and nothing else.
            let mut jids = vec![update.jid.to_string()];
            if let Some(lid) = &action.lid_jid {
                if !jids.contains(lid) {
                    jids.push(lid.clone());
                }
            }
            if let Some(pn) = &action.pn_jid {
                if !jids.contains(pn) {
                    jids.push(pn.clone());
                }
            }
            for pair in jids.windows(2) {
                if let Some(learned) = book.note_mapping(&pair[0], &pair[1]) {
                    learned_mappings.push(learned);
                }
            }
            if let Some(name) = name {
                // The name joins the session identity book as a
                // saved name under every JID form, so live traffic
                // from this contact resolves from here on.
                for jid in &jids {
                    book.note_saved(jid, &name);
                }
                for jid in jids {
                    sink.emit(BackendEvent::SenderNamed {
                        sender_jid: jid.clone(),
                        name: name.clone(),
                    });
                    // A saved name set or changed on a device is
                    // an authoritative rename: it replaces even a
                    // resolved title, it does not only heal a raw
                    // one.
                    sink.emit(BackendEvent::ChatRenamed {
                        chat_jid: jid,
                        title: name.clone(),
                        authoritative: true,
                    });
                }
            }
        }
        Event::ContactRemoved(removed) => {
            // A contact deleted on the phone or another device:
            // the book forgets the saved entries under both of
            // the contact's JID forms, and the report hook at
            // the end of this funnel re-reports the shrunken
            // set, so the app's copy (and with it the status
            // audience) stops including them in this session
            // instead of only at the next restart.
            book.forget_saved(&removed.jid.to_string());
        }
        Event::OfflineSyncPreview(_) => {
            sink.emit(BackendEvent::SyncProgress { percent: None });
        }
        Event::OfflineSyncCompleted(_) => {
            sink.emit(BackendEvent::SyncCompleted);
        }
        Event::OfflineSyncInterrupted(_) => {
            // The library contract is explicit: the drain did
            // not finish and the client is not caught up. This
            // is never a completion.
            sink.emit(BackendEvent::SyncInterrupted);
        }
        Event::PictureUpdate(update) => {
            // A picture was set, changed, or removed: any cached
            // copy for this identity is stale.
            sink.emit(BackendEvent::AvatarChanged { jid: update.jid.to_string() });
        }
        Event::ContactUpdated(update) => {
            // The signal WA Web refreshes the profile picture
            // on (the library's own docs say so).
            sink.emit(BackendEvent::AvatarChanged { jid: update.jid.to_string() });
        }
        Event::GroupUpdate(update) => {
            use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
            let chat_jid = update.group_jid.to_string();
            if let GroupNotificationAction::Subject { subject, .. } = &*update.action {
                if !subject.trim().is_empty() {
                    // A subject change on the wire is an
                    // authoritative rename: the group's current
                    // subject replaces whatever title the chat
                    // carries, resolved ones included.
                    sink.emit(BackendEvent::ChatRenamed {
                        chat_jid: chat_jid.clone(),
                        title: subject.clone(),
                        authoritative: true,
                    });
                }
            }
            // Whatever changed (members, modes, subject), the
            // app's cached member list for this group is stale.
            sink.emit(BackendEvent::GroupChanged { chat_jid });
        }
        Event::CallLogSync(sync) => {
            if let Some(record) = call_record_of(
                &sync.record,
                Some(sync.call_id.clone()),
                Some(sync.from_me),
                Some(sync.call_creator_jid.to_string()),
                sync.record.start_time.filter(|t| *t > 0).or(Some(sync.timestamp.timestamp())),
            ) {
                sink.emit(BackendEvent::CallHistoryRecord { record });
            }
        }
        Event::CallLogHistory(history) => {
            if let Some(record) = call_record_of(
                &history.record,
                None,
                history.from_me,
                history.call_creator_jid.as_ref().map(ToString::to_string),
                history.timestamp.map(|t| t.timestamp()),
            ) {
                sink.emit(BackendEvent::CallHistoryRecord { record });
            }
        }
        Event::FavoritesUpdate(update) => {
            // The phone's favorite chats, complete: the app's
            // favorite set is replaced, not merged.
            let chat_jids = update
                .action
                .favorites
                .iter()
                .filter_map(|entry| entry.id.clone())
                .filter(|id| !id.is_empty())
                .collect();
            sink.emit(BackendEvent::FavoritesSync { chat_jids });
        }
        Event::FavoriteStickerUpdate(update) => {
            // Favorite-sticker sync: the events are public
            // variants on the bus this match already consumes.
            sink.emit(BackendEvent::StickerFavoriteChanged {
                filehash: update.filehash.clone(),
                favorite: update.action.is_favorite.unwrap_or(false),
            });
        }
        Event::RemoveRecentStickerUpdate(update) => {
            sink.emit(BackendEvent::RecentStickerRemoved { filehash: update.filehash.clone() });
        }
        Event::LabelEditUpdate(update) => {
            // Label definitions sync through app state, the
            // pairing-time full sync included: the phone's
            // whole label set replays through this arm, one
            // label per mutation.
            let deleted = update.action.deleted.unwrap_or(false);
            sink.emit(BackendEvent::LabelEdited {
                label_id: update.label_id.clone(),
                name: if deleted { None } else { update.action.name.clone() },
                color: if deleted { None } else { update.action.color },
                predefined_id: update.action.predefined_id,
                deleted,
            });
        }
        Event::LabelAssociationUpdate(update) => {
            sink.emit(BackendEvent::ChatLabelChanged {
                label_id: update.label_id.clone(),
                chat_jid: update.chat_jid.to_string(),
                labeled: update.action.labeled.unwrap_or(false),
            });
        }
        Event::MessageLabelAssociationUpdate(update) => {
            sink.emit(BackendEvent::MessageLabelChanged {
                label_id: update.label_id.clone(),
                chat_jid: update.chat_jid.to_string(),
                message_id: update.message_id.clone(),
                labeled: update.action.labeled.unwrap_or(false),
            });
        }
        Event::QuickReplyUpdate(update) => {
            // Deletion is the same mutation with the deleted
            // flag set, never a separate removal: check the
            // flag rather than assuming a live reply.
            let deleted = update.action.deleted.unwrap_or(false);
            sink.emit(BackendEvent::QuickReplyEdited {
                id: update.id.clone(),
                shortcut: update.action.shortcut.clone().unwrap_or_default(),
                message: update.action.message.clone().unwrap_or_default(),
                keywords: update.action.keywords.clone(),
                count: update.action.count.unwrap_or(0),
                deleted,
            });
        }
        Event::AppStateSyncFailed(failed) => {
            // A fatal collection refusal is the case WA Web
            // treats as grounds to tell the user (the library
            // deliberately keeps the session alive); retryable
            // and skipped collections stay silent.
            if !failed.fatal.is_empty() {
                sink.emit(BackendEvent::Error {
                    message: "Some account data could not sync from your phone. If chats or \
                         settings look out of date, check the WhatsApp app on your phone."
                        .to_owned(),
                });
            }
        }
        Event::NewsletterLiveUpdate(update) => {
            // Channel live updates carry counters only
            // (reactions, poll tallies, forwards), keyed by
            // the update's server ID; post bodies arrive
            // through the message path. Forward each counter
            // set as its own event so the app can settle the
            // one update it names.
            let jid = update.newsletter_jid.to_string();
            for counters in &update.messages {
                sink.emit(BackendEvent::ChannelCountersUpdated {
                    counters: crate::LiveChannelCounters {
                        jid: jid.clone(),
                        server_id: counters.server_id,
                        reactions: counters
                            .reactions
                            .iter()
                            .map(|r| (r.code.clone(), u32::try_from(r.count).unwrap_or(u32::MAX)))
                            .collect(),
                        poll_votes: counters
                            .votes
                            .iter()
                            .map(|v| (v.option_hash, u32::try_from(v.count).unwrap_or(u32::MAX)))
                            .collect(),
                    },
                });
            }
        }
        Event::UndecryptableMessage(failed) => {
            use whatsapp_rust::wacore::types::wire_enums::DecryptFailMode;
            // Only the wire's show mode renders a placeholder;
            // hide mode means the sender's client expects the
            // gap to stay invisible.
            if failed.decrypt_fail_mode == DecryptFailMode::Show {
                let info = &failed.info;
                sink.emit(BackendEvent::MessageUnavailable {
                    chat_jid: info.source.chat.to_string(),
                    message_id: info.id.to_string(),
                    sender_jid: Some(info.source.sender.to_string()),
                    from_me: info.source.is_from_me,
                    timestamp: info.timestamp.timestamp(),
                });
            }
        }
        _ => {}
    }
    // Every book mutation in this funnel that changes what
    // the saved-contacts report carries (a history payload's
    // absorb, a contact update's saved name, a mapping
    // learned for a saved contact) reports the saved contacts
    // whole, so the app's copy is replaced with the backend's
    // current address book.
    book.report_saved_contacts(sink);
    (unresolved_titles, retry_marks, learned_mappings)
}

/// Translates one decoded history sync payload into chat and message upserts: the roster as the phone reported it, with each
/// conversation's carried messages translated by the same classifier and body rules as live traffic, so history and live
/// messages are indistinguishable downstream.
///
/// Every identity source the payload carries is gathered first into an [`IdentityBook`]: the saved contact names from the
/// inline contacts, the push names, and the LID-to-phone-number mappings in both directions. Names resolve against all of
/// them, never just one. The return value lists the chats whose titles still fell back to the raw identifier, so the session
/// can heal them from the client's own stores (group metadata, the learned LID-to-phone cache).
pub(super) fn translate_history_sync(
    sync: &whatsapp_rust::prelude::wa::HistorySync,
    sink: &EventSink,
    book: &mut IdentityBook,
) -> (TitleHeals, RetryMarks) {
    // The payload's own sources join the session book first, so
    // this payload resolves against everything the session has
    // learned so far, and later payloads and live messages
    // resolve against this payload in turn.
    book.absorb(IdentityBook::from_sync(sync));
    let mut resolved_senders: Vec<(String, String)> = Vec::new();
    let mut unresolved: TitleHeals = Vec::new();
    let mut retry_marks: RetryMarks = Vec::new();
    for conv in &sync.conversations {
        if let Some(item) = translate_history_conversation(
            conv,
            book,
            &mut resolved_senders,
            &mut retry_marks,
            sink,
        ) {
            unresolved.push(item);
        }
    }
    // A name learned for a sender in this payload is valid in
    // every chat, including ones other payloads delivered: tell
    // the host, which rewrites any stored labels that still show
    // the raw identifier. Resolved labels are never downgraded
    // (the host's store guards enforce that), so broadcasting is
    // safe.
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (sender_jid, name) in &resolved_senders {
        if seen.insert(sender_jid.as_str()) {
            sink.emit(BackendEvent::SenderNamed {
                sender_jid: sender_jid.clone(),
                name: name.clone(),
            });
        }
    }
    // The payload's inline contacts joined the book above:
    // when they changed the saved set, the new address book is
    // reported whole so the app's copy stays the backend's.
    book.report_saved_contacts(sink);
    (unresolved, retry_marks)
}

/// The identity sources a session has learned, indexed for resolution. A person appears under two JID forms (phone number
/// and LID); sources are keyed by whichever form they used, so every lookup tries the JID itself and its counterpart form.
/// The session owns one book for its whole life: history payloads are absorbed into it, live messages register their sender's
/// push name and counterpart mapping into it, and contact updates land in it as saved names, so the live translation path
/// resolves sender labels, quoted authors and direct-chat titles from the same sources the history path uses, in the same
/// order (saved contact name, push name, formatted phone number).
#[derive(Default)]
pub(super) struct IdentityBook {
    /// Saved contact names (inline contacts: full name, else
    /// first name, else username), by JID in either form.
    saved: std::collections::HashMap<String, String>,
    /// Push names, by JID in either form.
    push: std::collections::HashMap<String, String>,
    /// LID JID to phone-number JID.
    lid_to_pn: std::collections::HashMap<String, String>,
    /// Phone-number JID to LID JID.
    pn_to_lid: std::collections::HashMap<String, String>,
    /// Bumped whenever what the saved-contacts report carries
    /// actually changes: a saved pair added, changed, or
    /// forgotten, or a form mapping learned for a person the
    /// saved map holds (their reported entry gains the other
    /// form, or merges with it). The saved set can then be
    /// reported whole exactly when it moved.
    saved_revision: u64,
    /// The revision the last saved-contacts report carried.
    saved_reported: u64,
}

/// What one pair learning did to an [`IdentityBook`], so the
/// learning paths can keep the saved revision truthful: the
/// revision moves when what the saved-contacts report carries
/// changed, and only then.
#[derive(Default)]
struct PairLearning {
    /// The pairing maps or the saved map moved: the asserted
    /// pair was not already recorded exactly as asserted.
    changed: bool,
    /// A saved entry moved to the new number (or was dropped
    /// because the new number already held one) as part of a
    /// re-point, so the report's entries changed, not just an
    /// entry's alternate form.
    saved_moved: bool,
    /// The forms this learning unlinked: the LID's previous
    /// phone number and the number's previous LID.
    retired: Vec<String>,
}

impl IdentityBook {
    pub(super) fn from_sync(sync: &whatsapp_rust::prelude::wa::HistorySync) -> Self {
        let mut book = Self::default();
        for contact in &sync.inline_contacts {
            // A contact record carrying both JID forms is
            // itself the evidence that the forms are one
            // person, the same evidence a contact update's
            // JID pair carries: record the pairing, or the
            // two forms stand as two people downstream (the
            // saved set reports both, the audience counts
            // both, an exception naming one form misses the
            // other). The pairing is an identity fact, so it
            // is learned whether or not the record carries a
            // name; only the saved name below is name-gated.
            // Keys are stored bare: a history record
            // may carry a device-suffixed JID, and lookups
            // normalize the query, not the stored key, so a
            // suffixed key would be unreachable and would leak
            // verbatim through saved_contacts().
            if let (Some(pn), Some(lid)) = (&contact.pn_jid, &contact.lid_jid) {
                book.learn_pair(&bare_jid(lid), &bare_jid(pn));
            }
            let usable = |n: &String| !n.trim().is_empty() && !is_masked_phone_title(n);
            let name = contact
                .full_name
                .clone()
                .filter(|n| usable(n))
                .or_else(|| contact.first_name.clone().filter(|n| usable(n)))
                .or_else(|| contact.username.clone().filter(|n| usable(n)));
            if let Some(name) = name {
                if let Some(pn) = &contact.pn_jid {
                    book.saved.insert(bare_jid(pn), name.clone());
                }
                if let Some(lid) = &contact.lid_jid {
                    book.saved.insert(bare_jid(lid), name);
                }
            }
        }
        book.push = sync
            .pushnames
            .iter()
            .filter_map(|p| Some((bare_jid(p.id.as_deref()?), p.pushname.clone()?)))
            .filter(|(_, name)| !name.trim().is_empty() && !is_masked_phone_title(name))
            .collect();
        for mapping in &sync.phone_number_to_lid_mappings {
            if let (Some(pn), Some(lid)) = (&mapping.pn_jid, &mapping.lid_jid) {
                book.learn_pair(&bare_jid(lid), &bare_jid(pn));
            }
        }
        book
    }

    /// Merges another book (one history payload's sources) into
    /// this one. Later sources win within their own map; the
    /// resolution order keeps the maps apart, so a push name can
    /// never downgrade a saved name no matter the merge order.
    fn absorb(&mut self, other: IdentityBook) {
        // The saved revision moves only when an incoming pair
        // is new or changes a stored value: a replayed payload
        // must not re-report an unchanged address book.
        let saved_changed = other.saved.iter().any(|(jid, name)| self.saved.get(jid) != Some(name));
        // A mapping this payload teaches for a person the
        // address book holds (already, or in this same payload)
        // changes what the report carries for them the same
        // way: their entry gains the other form, or two
        // entries merge into one. The revision moves for those
        // too, so the set is re-reported with current forms.
        // A mapping for anyone outside the book changes
        // nothing the report carries and must not move it.
        // The comparison runs in both directions and over the
        // forms a re-point retires (the LID's previous number,
        // the number's previous LID): a payload that moves a
        // held contact to a new number changes their reported
        // entry even when neither asserted form is itself a
        // saved key, because the retired number's entry is
        // what moves.
        let mapping_touches_saved = other.lid_to_pn.iter().any(|(lid, pn)| {
            let differs = self.lid_to_pn.get(lid).map(String::as_str) != Some(pn.as_str())
                || self.pn_to_lid.get(pn).map(String::as_str) != Some(lid.as_str());
            if !differs {
                return false;
            }
            let mut involved: Vec<&str> = vec![lid.as_str(), pn.as_str()];
            if let Some(old_pn) = self.lid_to_pn.get(lid) {
                involved.push(old_pn.as_str());
            }
            if let Some(old_lid) = self.pn_to_lid.get(pn) {
                involved.push(old_lid.as_str());
            }
            involved
                .iter()
                .copied()
                .any(|form| self.saved.contains_key(form) || other.saved.contains_key(form))
        });
        self.saved.extend(other.saved);
        if saved_changed || mapping_touches_saved {
            self.saved_revision += 1;
        }
        self.push.extend(other.push.into_iter().filter(|(_, name)| !is_masked_phone_title(name)));
        // The payload's pairings join through the one learning
        // path, so a pair this payload re-points retires the
        // stale edges it replaces here too, and a saved entry
        // held under a retired number follows the person.
        for (lid, pn) in &other.lid_to_pn {
            self.learn_pair(lid, pn);
        }
    }

    /// Records a saved contact name for a JID (a contact update,
    /// or a history payload's inline contact).
    pub(super) fn note_saved(&mut self, jid: &str, name: &str) {
        let jid = &bare_jid(jid);
        if !name.trim().is_empty()
            && !is_masked_phone_title(name)
            && self.saved.get(jid).map(String::as_str) != Some(name)
        {
            self.saved.insert(jid.to_owned(), name.to_owned());
            self.saved_revision += 1;
        }
    }

    /// Forgets a saved contact (a contact removal synced from
    /// another device): the saved entries under the JID and
    /// its counterpart form both go, and the saved revision
    /// moves only when an entry actually went, so an unchanged
    /// book reports nothing. Push names and the form mappings
    /// stay: they are identity facts, not address-book facts,
    /// and name resolution simply falls back to them the way
    /// it does for anyone who was never a contact.
    pub(super) fn forget_saved(&mut self, jid: &str) {
        let mut removed = self.saved.remove(jid).is_some();
        if let Some(other) = self.counterpart(jid).map(str::to_owned) {
            removed |= self.saved.remove(&other).is_some();
        }
        if removed {
            self.saved_revision += 1;
        }
    }

    /// The canonical key [`Self::saved_contacts`] reports for
    /// the person a JID names, in whichever form the JID
    /// arrives: a LID whose phone-number counterpart is saved
    /// stands under that phone-number JID; a phone-number JID
    /// that is not itself saved but whose LID counterpart is
    /// stands under the LID; anything else stands as itself.
    /// Lists recorded against the account (the status privacy
    /// list is the standing example) are rewritten through
    /// this, so an entry recorded under one form still names
    /// the person under the form the saved set uses.
    pub(super) fn canonical_key(&self, jid: &str) -> String {
        if let Some(pn) = self.lid_to_pn.get(jid) {
            if self.saved.contains_key(pn) {
                return pn.clone();
            }
        }
        if let Some(lid) = self.pn_to_lid.get(jid) {
            if !self.saved.contains_key(jid) && self.saved.contains_key(lid) {
                return lid.clone();
            }
        }
        jid.to_owned()
    }

    /// The saved contacts as one entry per person: a LID entry
    /// whose phone-number counterpart (through the learned
    /// mappings) is also saved is represented by that
    /// phone-number entry; phone-number entries and LIDs with
    /// no known counterpart stand for themselves. Each entry
    /// carries the person's other known JID form alongside, so
    /// a consumer holding a JID in either form can resolve it
    /// to the entry's canonical key. Sorted by JID, so the
    /// report is deterministic.
    pub(super) fn saved_contacts(&self) -> Vec<crate::SavedContact> {
        let mut out: Vec<crate::SavedContact> = Vec::new();
        for (jid, name) in &self.saved {
            if let Some(pn) = self.lid_to_pn.get(jid) {
                if self.saved.contains_key(pn) {
                    continue;
                }
            }
            let alt_jids = match self.counterpart(jid) {
                Some(other) => vec![other.to_owned()],
                None => Vec::new(),
            };
            out.push(crate::SavedContact { jid: jid.clone(), name: name.clone(), alt_jids });
        }
        out.sort_by(|a, b| a.jid.cmp(&b.jid));
        out
    }

    /// Reports the saved contacts whole on `sink` when they
    /// changed since the last report, and marks them reported.
    /// Every growth path (history payloads absorbed into the
    /// book, contact updates noted into it, mappings learned
    /// for people it holds) funnels through the callers of
    /// this helper, so one check covers them all.
    pub(super) fn report_saved_contacts(&mut self, sink: &EventSink) {
        if self.saved_revision != self.saved_reported {
            self.saved_reported = self.saved_revision;
            sink.emit(BackendEvent::SavedContacts { contacts: self.saved_contacts() });
        }
    }

    /// Records a push name for a JID (a live message carries its
    /// sender's current push name).
    pub(super) fn note_push(&mut self, jid: &str, name: &str) {
        if !name.trim().is_empty() && !is_masked_phone_title(name) {
            self.push.insert(bare_jid(jid), name.to_owned());
        }
    }

    /// Records one (LID, phone number) pairing, keeping the
    /// two pairing maps exact inverses of each other. Every
    /// pairing source (a history contact record, the payload
    /// mappings table, an absorbed payload book, a contact
    /// update, a live message's alternate address) learns
    /// through here, so the invariant lives in one place.
    ///
    /// A pairing is revised, not just learned: when the LID
    /// was paired with a different number (the contact changed
    /// numbers; the LID is the stable identity), the old
    /// number's reverse edge is retired, and symmetrically for
    /// a number whose LID changed. Without the retirement the
    /// maps stop being inverses, `counterpart` turns
    /// direction-dependent, and one person stands in the saved
    /// set as two entries (the old number's entry keeps the
    /// LID as its alternate alongside the new number's entry).
    ///
    /// A saved entry held under the retired number follows
    /// the person to the new number: the old number's entry is
    /// the ghost the re-point would otherwise leave behind,
    /// and a recycled number would inherit the person's name.
    /// (The symmetric case, a number whose LID changed, means
    /// the number changed hands; the old LID's saved entry is
    /// that person's own and stays, it only loses the edge.)
    ///
    /// A self-pair (a corrupt record naming one JID as both
    /// forms) teaches nothing. The saved revision is the
    /// callers' business; this reports what moved.
    fn learn_pair(&mut self, lid: &str, pn: &str) -> PairLearning {
        if lid == pn {
            return PairLearning::default();
        }
        let prev_pn = self.lid_to_pn.get(lid).cloned();
        let prev_lid = self.pn_to_lid.get(pn).cloned();
        if prev_pn.as_deref() == Some(pn) && prev_lid.as_deref() == Some(lid) {
            return PairLearning::default();
        }
        let mut retired = Vec::new();
        if let Some(old_pn) = &prev_pn {
            if old_pn != pn {
                if self.pn_to_lid.get(old_pn).map(String::as_str) == Some(lid) {
                    self.pn_to_lid.remove(old_pn);
                }
                retired.push(old_pn.clone());
            }
        }
        if let Some(old_lid) = &prev_lid {
            if old_lid != lid {
                if self.lid_to_pn.get(old_lid).map(String::as_str) == Some(pn) {
                    self.lid_to_pn.remove(old_lid);
                }
                retired.push(old_lid.clone());
            }
        }
        self.lid_to_pn.insert(lid.to_owned(), pn.to_owned());
        self.pn_to_lid.insert(pn.to_owned(), lid.to_owned());
        let saved_moved = self.move_displaced_saved(lid, pn, &prev_pn, &prev_lid);
        PairLearning { changed: true, saved_moved, retired }
    }

    /// Records that two JIDs are the same person's two forms
    /// (phone number and LID), from whichever source learned it:
    /// a payload mapping, a contact update's JID pair, or a live
    /// message's alternate sender address. Returns the
    /// (LID, phone) JID pair when this call changed the pairing
    /// (a first learning, or a re-point to a new form), so the
    /// caller can re-run the healing the mapping unlocks; a pair
    /// the book already knew reports nothing.
    pub(super) fn note_mapping(&mut self, a: &str, b: &str) -> Option<(String, String)> {
        let a = &bare_jid(a);
        let b = &bare_jid(b);
        if a == b {
            return None;
        }
        let (lid, pn) = if a.ends_with("@lid") && b.ends_with("@s.whatsapp.net") {
            (a, b)
        } else if b.ends_with("@lid") && a.ends_with("@s.whatsapp.net") {
            (b, a)
        } else {
            return None;
        };
        let learned = self.learn_pair(lid, pn);
        if !learned.changed {
            return None;
        }
        // A mapping learned for a person the address book
        // holds changes what the saved-contacts report
        // carries for them (their entry gains the other form,
        // merges with it, or moves to their new number), so
        // the saved revision moves with it and the next report
        // hook re-reports the set with current forms. A
        // mapping for anyone else changes nothing the report
        // carries and leaves the revision alone, so report
        // volume stays bounded by actual changes to the book's
        // saved persons. A re-point counts the forms it
        // retired as held: the entry that stood under the old
        // number is the one that moved.
        if learned.saved_moved
            || self.saved.contains_key(lid)
            || self.saved.contains_key(pn)
            || learned.retired.iter().any(|form| self.saved.contains_key(form))
        {
            self.saved_revision += 1;
        }
        Some((lid.to_owned(), pn.to_owned()))
    }

    /// The same person's other JID form, when the payload's
    /// mappings know it.
    pub(super) fn counterpart(&self, jid: &str) -> Option<&str> {
        self.lid_to_pn.get(jid).or_else(|| self.pn_to_lid.get(jid)).map(String::as_str)
    }

    /// The best display name the payload knows for a JID: a saved
    /// contact name first, then a push name, each tried under the
    /// JID itself and under its counterpart form. A candidate in
    /// the server-masked phone shape is not a name (see
    /// [`is_masked_phone_title`]): it is skipped, so resolution
    /// falls through to the next source instead of settling on
    /// the mask.
    pub(super) fn name_for(&self, jid: &str) -> Option<String> {
        self.saved_name_for(jid).or_else(|| self.push_name_for(jid))
    }

    /// The display label for a live message's sender: the book's
    /// best name (saved contact name first), then the push name
    /// this message itself carries, then the formatted phone
    /// number, and the masked identifier only when nothing
    /// better exists in any source: the raw digits are never a
    /// display name.
    pub(super) fn sender_label(&self, sender_jid: &str, own_push: &str) -> String {
        if let Some(name) = self.name_for(sender_jid) {
            return name;
        }
        if !own_push.trim().is_empty() && !is_masked_phone_title(own_push) {
            return own_push.to_owned();
        }
        if let Some(phone) = self.phone_for(sender_jid) {
            return phone;
        }
        masked_user_part(sender_jid)
    }

    /// The display label for an author named only by JID (a
    /// quoted message's author, a reaction's actor): the book's
    /// best name, then the formatted phone number, then the
    /// masked identifier.
    pub(super) fn author_label(&self, author_jid: &str) -> String {
        self.name_for(author_jid)
            .or_else(|| self.phone_for(author_jid))
            .unwrap_or_else(|| masked_user_part(author_jid))
    }

    /// The title a live arrival gives its direct chat: the book's
    /// name for the chat itself first (a name recorded under the
    /// counterpart JID form counts), then the sender's label,
    /// then the chat's formatted phone number, then the masked
    /// identifier.
    pub(super) fn dm_title(&self, chat_jid: &str, sender_label: Option<&str>) -> String {
        self.name_for(chat_jid)
            .or_else(|| sender_label.filter(|n| !is_masked_phone_title(n)).map(ToOwned::to_owned))
            .or_else(|| self.phone_for(chat_jid))
            .unwrap_or_else(|| masked_user_part(chat_jid))
    }

    /// The person's phone number, formatted for display, when the
    /// payload's mappings (or the JID itself, when it already is
    /// a phone-number JID) provide one.
    fn phone_for(&self, jid: &str) -> Option<String> {
        let bare = bare_jid(jid);
        let pn = if bare.ends_with("@lid") {
            self.lid_to_pn.get(&bare)?
        } else if bare.ends_with("@s.whatsapp.net") {
            &bare
        } else {
            return None;
        };
        Some(format!("+{}", user_part(pn)))
    }
}

#[cfg(test)]
#[path = "tests/bot_reply_tests.rs"]
mod bot_reply_tests;
#[cfg(test)]
#[path = "tests/clear_chat_action_tests.rs"]
mod clear_chat_action_tests;
#[cfg(test)]
#[path = "tests/creation_upsert_tests.rs"]
mod creation_upsert_tests;
#[cfg(test)]
#[path = "tests/embedded_link_preview_tests.rs"]
mod embedded_link_preview_tests;
#[cfg(test)]
#[path = "tests/link_previews_translate_tests.rs"]
mod link_previews_translate_tests;
#[cfg(test)]
#[path = "tests/live_pairing_fix_tests.rs"]
mod live_pairing_fix_tests;
#[cfg(test)]
#[path = "tests/mute_action_tests.rs"]
mod mute_action_tests;
#[cfg(test)]
#[path = "tests/mute_until_tests.rs"]
mod mute_until_tests;
#[cfg(test)]
#[path = "tests/notice_translate_tests.rs"]
mod notice_translate_tests;
#[cfg(test)]
#[path = "tests/passkey_translate_tests.rs"]
mod passkey_translate_tests;
#[cfg(test)]
#[path = "tests/pin_archive_action_tests.rs"]
mod pin_archive_action_tests;
#[cfg(test)]
#[path = "tests/presence_translate_tests.rs"]
mod presence_translate_tests;
#[cfg(test)]
#[path = "tests/qr_expiry_translate_tests.rs"]
mod qr_expiry_translate_tests;
#[cfg(test)]
#[path = "tests/receipt_translate_tests.rs"]
mod receipt_translate_tests;
#[cfg(test)]
#[path = "tests/resync_replay_tests.rs"]
mod resync_replay_tests;
#[cfg(test)]
#[path = "tests/saved_contacts_translate_tests.rs"]
mod saved_contacts_translate_tests;
#[cfg(test)]
#[path = "tests/star_mark_read_action_tests.rs"]
mod star_mark_read_action_tests;
#[cfg(test)]
#[path = "tests/status_mute_translate_tests.rs"]
mod status_mute_translate_tests;
#[cfg(test)]
#[path = "tests/sticker_sync_translate_tests.rs"]
mod sticker_sync_translate_tests;
