//! Call event handlers: signaling, call state, links, and history records.

use super::*;
use crate::state::App;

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
        BackendEvent::CallHistoryRecord { record } => {
            // The phone's own call history: the store keeps
            // the first record per call ID, so replays of a
            // history chunk are harmless. The panel list is
            // then reloaded from the archive, the same load
            // a session start performs.
            if let Some(session) = &app.session.live {
                if let Some(store) = &session.store {
                    let _ = store.record_call(&record);
                }
            }
            load_call_history(app);
        }
        BackendEvent::IncomingCall { call_id, chat_jid, video, group_jid } => {
            let chat_id = jid_id(&chat_jid);
            app.on_incoming_call(&call_id, chat_id, video, group_jid.is_some());
            // When the window is not in front of the user,
            // the ring needs an OS popup like a message gets:
            // the overlay alone rings to an empty room. The
            // popup follows the message discipline (the
            // per-kind toggles, the mute and block gates, the
            // preview privacy) and fires only when the
            // overlay actually took this call.
            let adopted = app.calls.active.as_ref().is_some_and(|call| {
                call.call_id == call_id && call.phase == crate::call_ui::CallUiPhase::Incoming
            });
            if adopted {
                let title =
                    app.calls.active.as_ref().map(|call| call.title.clone()).unwrap_or_default();
                let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id);
                let settings = crate::notify::NotifySettings {
                    messages: app.settings.notify_messages,
                    groups: app.settings.notify_groups,
                    sound: app.settings.notify_sound,
                    preview: app.settings.notify_preview,
                };
                let req = crate::notify::NotifyRequest {
                    chat_id,
                    title: title.clone(),
                    kind: chat.map(|c| c.kind).unwrap_or(core::model::ChatKind::Dm),
                    muted: chat.map(|c| c.muted).unwrap_or(false),
                    blocked: app.session.blocked_chats.contains(&chat_id),
                    sender: None,
                    body: String::new(),
                    locked: chat.map(|c| c.locked).unwrap_or(false),
                    // The archived silence is a message rule
                    // (it lives in the popup planner); a call
                    // from an archived chat still rings, so
                    // the flag is recorded but gates nothing
                    // on this path.
                    archived: chat.map(|c| c.archived).unwrap_or(false),
                    mentions_me: false,
                };
                // For a call, a focused window IS looking at
                // it: the overlay covers the window while it
                // rings, so focus alone is the suppression.
                let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
                if crate::notify::should_notify(settings, &req, focused) {
                    // A locked chat rings without identifying
                    // itself, exactly like its message
                    // notifications (see notify::compose): the
                    // popup must not leak the chat's title.
                    let (summary, body) = if req.locked {
                        (
                            "WhatsHeaven".to_owned(),
                            if video {
                                "Incoming video call".to_owned()
                            } else {
                                "Incoming voice call".to_owned()
                            },
                        )
                    } else if settings.preview {
                        (
                            title,
                            if video {
                                "Incoming video call".to_owned()
                            } else {
                                "Incoming voice call".to_owned()
                            },
                        )
                    } else {
                        ("WhatsHeaven".to_owned(), "Incoming call".to_owned())
                    };
                    crate::notify::fire_os_notification(summary, body, settings.sound);
                }
            }
        }
        BackendEvent::CallAudioState { muted, speaker } => {
            // Confirmation for an optimistic in-call toggle
            // (P2-33): each carried field is authoritative
            // and settles its audio kind; the pair backup
            // releases once both kinds have settled.
            app.on_call_audio_state(muted, speaker);
        }
        BackendEvent::CallAudioFailed { control, message } => {
            // A failed in-call audio toggle (P2-33): the
            // named toggle's flip goes back to its backup.
            // The revert hangs on this typed event, never on
            // the generic error: an unrelated failure used
            // to trip it and flap a toggle that had actually
            // landed. Same display treatment as the
            // generic error path: scrubbed, then user words.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("call audio toggle failed: {message}");
            app.on_call_audio_failed(control);
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::CallChanged { call_id, chat_jid, phase, seconds, reason } => {
            let chat_id = jid_id(&chat_jid);
            let ended = phase == backend::CallPhase::Ended;
            app.on_call_changed(&call_id, chat_id, phase, seconds, reason);
            if ended {
                // A call-link call has no chat behind it:
                // it leaves no chat-bound history record.
                let link_call = app.calls.active.as_ref().is_some_and(|call| call.link);
                if !link_call {
                    record_ended_call(app, &call_id, &chat_jid, seconds);
                }
                // An end for the call that waited behind
                // the card settles it as missed.
                settle_pending_incoming(app, &call_id, &chat_jid);
            }
        }
        BackendEvent::CallParticipants { participants } => {
            app.on_call_participants(participants);
            // Roster names resolve through the group's
            // member list; fetch it once for a group call
            // instead of waiting for the invite picker.
            if app.calls.active.as_ref().is_some_and(|c| c.group) {
                app.ensure_call_members();
            }
        }
        BackendEvent::CallReaction { jid, emoji } => {
            app.on_call_reaction(&jid, emoji);
        }
        BackendEvent::CallWaitingRoom { is_admin, approval_required, users } => {
            app.on_call_waiting_room(crate::call_ui::WaitingRoomUi {
                is_admin,
                approval_required,
                users,
            });
        }
        BackendEvent::CallVideoState { local_on, remote_on, local_note } => {
            app.on_call_video_state(local_on, remote_on, local_note);
        }
        BackendEvent::CallVideoAu { sender, data, keyframe, orientation: _ } => {
            // Frame orientation is not applied when
            // painting: desktop peers send orientation 0,
            // and rotating a decoded frame needs a texture
            // pass this stage does not have yet (recorded
            // on parity row 91).
            app.on_call_video_au(ctx, sender, &data, keyframe);
        }
        BackendEvent::CallVideoFrame { rgba, width, height } => {
            app.on_call_video_frame(ctx, rgba, width, height);
        }
        BackendEvent::CallLinkCreated { url, video } => {
            app.calls.link_busy = false;
            app.calls.link_created = Some((url, video));
        }
        BackendEvent::CallLinkPreview { url, creator_jid, video, waiting_room } => {
            app.calls.link_busy = false;
            app.calls.link_preview =
                Some(crate::call_ui::LinkPreviewUi { url, creator_jid, video, waiting_room });
        }
        BackendEvent::CallLinkFailed { message } => {
            app.calls.link_busy = false;
            let message = core::crash::scrub_for_display(&message);
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::CallControlFailed { control, message } => {
            // Same discipline as CallAudioFailed: the
            // optimistic flips revert on this typed event,
            // never on the generic error path.
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("call control failed: {message}");
            app.on_call_control_failed(control);
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::CallMissed { call_id, chat_jid, at } => {
            record_missed_call(app, &call_id, &chat_jid, at);
            // This event only fires for calls that never rang
            // on this device (the offer could not be shown, or
            // it rang while the device was away and replayed
            // on reconnect), so the Calls list was the only
            // place it existed. Name it in a notice too: the
            // caller resolves through the roster, like every
            // other surface.
            let title = app
                .chatlist
                .chats
                .iter()
                .find(|c| c.id == jid_id(&chat_jid))
                .map(|c| c.title.as_str())
                .filter(|title| !title.is_empty());
            app.shell.notice = Some(Notice::info(match title {
                Some(title) => format!("Missed call from {title}"),
                None => "Missed call".to_owned(),
            }));
        }
        BackendEvent::CallEndedElsewhere { call_id, chat_jid, answered, at } => {
            record_elsewhere_call(app, &call_id, &chat_jid, answered, at);
        }
        event => return Some(event),
    }
    None
}

/// Loads the archive's persisted call history into the Calls
/// panel's live list. Called when a live session starts, the
/// same point the archived chats load; the loaded call IDs
/// seed the recorded set, so a call the archive already holds
/// (a missed call replayed again on a later reconnect) is
/// never entered twice.
pub(super) fn load_call_history(app: &mut App) {
    let records = app
        .session
        .live
        .as_ref()
        .and_then(|session| session.store.as_ref())
        .and_then(|store| store.call_history().ok());
    if let Some(records) = records {
        for record in &records {
            app.calls.recorded_ids.insert(record.call_id.clone());
        }
        app.calls.live_entries = records.iter().map(to_call_entry).collect();
    }
}

/// Records the tracked call that just ended: the record is
/// built from the call's own tracked state (direction,
/// whether it connected, whether the user declined it) and
/// the Ended event's final duration.
pub(super) fn record_ended_call(app: &mut App, call_id: &str, chat_jid: &str, seconds: u32) {
    let record = {
        let Some(call) = &app.calls.active else {
            return;
        };
        if call.call_id != call_id {
            return;
        }
        call.history_record(chat_jid, seconds)
    };
    record_call(app, record);
}

/// Records a call that ended on another of the account's
/// devices (see [`BackendEvent::CallEndedElsewhere`]). When
/// the app is showing that call ringing, the overlay ends
/// with the elsewhere outcome and the entry is built from
/// the call's tracked state; a call this device never
/// showed (another call held the line, or it rang and
/// ended while this device was away) is recorded directly.
/// Either way the entry is an incoming call that is not
/// missed: it was answered or declined on the other
/// device, and no talk time accrued here.
pub(super) fn record_elsewhere_call(
    app: &mut App,
    call_id: &str,
    chat_jid: &str,
    answered: bool,
    at: i64,
) {
    // A call that waited behind the active one is resolved
    // by this outcome too: it stops waiting here (no end
    // event follows an elsewhere outcome for it), and the
    // record below is its history entry.
    if app.calls.pending_incoming.as_ref().is_some_and(|p| p.call_id == call_id) {
        app.calls.pending_incoming = None;
    }
    if app.on_call_ended_elsewhere(call_id, answered) {
        record_ended_call(app, call_id, chat_jid, 0);
    } else if !app.calls.active.as_ref().is_some_and(|c| c.call_id == call_id) {
        // Not the call on screen (or none is): a call that
        // never rang here still belongs in the history. A
        // call that IS on screen but already left the
        // ringing phase is left alone instead: its own end
        // event records it, with its real duration.
        record_call(
            app,
            backend::CallRecord {
                id: 0,
                call_id: call_id.to_owned(),
                chat_jid: chat_jid.to_owned(),
                video: false,
                outgoing: false,
                missed: false,
                duration_secs: 0,
                started_at: at,
            },
        );
    }
}

/// Records a missed call the app never showed ringing (see
/// [`BackendEvent::CallMissed`]): an incoming entry with no
/// duration, stamped when it rang. The signal carries no
/// media kind, so the entry is a voice call.
pub(super) fn record_missed_call(app: &mut App, call_id: &str, chat_jid: &str, at: i64) {
    record_call(
        app,
        backend::CallRecord {
            id: 0,
            call_id: call_id.to_owned(),
            chat_jid: chat_jid.to_owned(),
            video: false,
            outgoing: false,
            missed: true,
            duration_secs: 0,
            started_at: at,
        },
    );
}

/// A call that rang while another call held the card has
/// ended without ever being presented: it goes into the
/// history as missed (it rang here and was not answered
/// here) and stops waiting for a presentation that can no
/// longer be answered. If the call was already recorded
/// (it ended elsewhere first), the write is a no-op and
/// only the waiting ends.
pub(super) fn settle_pending_incoming(app: &mut App, call_id: &str, chat_jid: &str) {
    if !app.calls.pending_incoming.as_ref().is_some_and(|p| p.call_id == call_id) {
        return;
    }
    let pending = app.calls.pending_incoming.take().expect("checked above");
    record_call(
        app,
        backend::CallRecord {
            id: 0,
            call_id: call_id.to_owned(),
            chat_jid: chat_jid.to_owned(),
            video: pending.video,
            outgoing: false,
            missed: true,
            duration_secs: 0,
            started_at: pending.started_at,
        },
    );
}

/// Writes one call record into the history: the archive row
/// (which survives restarts) and the in-memory live list the
/// Calls panel renders, kept newest first in the archive's
/// read-back order. Each call ID is recorded once per run; a
/// repeat report of the same call changes nothing.
pub(super) fn record_call(app: &mut App, mut record: backend::CallRecord) {
    if !app.calls.recorded_ids.insert(record.call_id.clone()) {
        return;
    }
    if let Some(session) = &app.session.live {
        if let Some(store) = &session.store {
            if let Ok(Some(row)) = store.record_call(&record) {
                record.id = row;
            }
        }
    }
    if record.id == 0 {
        // No archive row backs this entry (the archive is
        // unavailable, or it already held this call from an
        // earlier run): the in-memory entry still needs a
        // stable ID of its own.
        record.id = jid_id(&record.call_id);
    }
    let entry = to_call_entry(&record);
    let pos = app
        .calls
        .live_entries
        .iter()
        .position(|e| e.timestamp <= entry.timestamp)
        .unwrap_or(app.calls.live_entries.len());
    app.calls.live_entries.insert(pos, entry);
}
