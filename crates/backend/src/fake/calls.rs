//! Fake call simulation: fixtures, the ticker, and command
//! handlers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::{
    Backend, BackendCommand, BackendConfig, BackendEvent, EventSink, LiveChannel, LiveChat,
    LiveChatKind, LiveMessage, LiveStatus, OwnProfile, SavedContact,
};

use super::*;

/// One simulated call in the fake's phase machine.
#[derive(Debug)]
pub(super) struct FakeCall {
    pub(super)call_id: String,
    pub(super)chat_jid: String,
    pub(super)outgoing: bool,
    pub(super)video: bool,
    pub(super)phase: crate::CallPhase,
    pub(super)seconds: u32,
    /// Ticks (250 ms) spent in the current phase.
    pub(super)ticks: u32,
    /// A group or call-link call (its roster is scripted).
    pub(super)group: bool,
    /// Joined through a call link.
    pub(super)link: bool,
    /// The scripted roster (group and link calls only).
    pub(super)participants: Vec<FakeParticipant>,
    /// Ticks (250 ms) spent Active; the group script's beats
    /// are scheduled against it.
    pub(super)active_ticks: u64,
    /// Script beats already played (bit flags, see the BEAT_
    /// constants in the ticker).
    pub(super)beats: u32,
    /// The waiting-room guest's JID while they wait (the
    /// waiting-room fixture and hosted link calls).
    pub(super)waiting: Option<String>,
    /// The waiting room currently requires approval.
    pub(super)approval: bool,
    /// An invited participant and the active-tick at which
    /// they connect.
    pub(super)pending_invite: Option<(String, u64)>,
    /// The fixture video stream thread is running for this
    /// call.
    pub(super)video_stream_started: bool,
}

/// Emits the call's roster snapshot, the way the real backend
/// re-sends the whole roster on every change.
pub(super) fn emit_fake_roster(events: &EventSink, call: &FakeCall) {
    events.emit(BackendEvent::CallParticipants {
        participants: call
            .participants
            .iter()
            .map(|p| crate::CallParticipant {
                jid: p.jid.clone(),
                state: p.state.clone(),
                hand_raised: p.hand_raised,
                sharing: p.sharing,
            })
            .collect(),
    });
}

/// The call-video fixture's access units, parsed once from
/// the checked-in stream the generator example produced:
/// records of [u32 LE length][u8 keyframe][AU bytes]. The
/// stream is a real H.264 encode of a test pattern, so the
/// app's real decoder is what renders it.
pub(super) fn fixture_aus() -> &'static [(Vec<u8>, bool)] {
    static AUS: std::sync::OnceLock<Vec<(Vec<u8>, bool)>> = std::sync::OnceLock::new();
    AUS.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../testdata/call-video-fixture.h264");
        let mut out = Vec::new();
        let mut at = 0usize;
        while at + 5 <= bytes.len() {
            let len = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
                as usize;
            let keyframe = bytes[at + 4] != 0;
            let start = at + 5;
            let Some(au) = bytes.get(start..start + len) else { break };
            out.push((au.to_vec(), keyframe));
            at = start + len;
        }
        out
    })
}

/// Streams the fixture's access units into the app for one
/// video call, at the stream's own 15 fps, until the call
/// leaves Active or stops being a video call. In a group call
/// the frames are attributed to the participant currently
/// sharing, or to the first connected participant when nobody
/// shares: attribution is how the app knows whose picture it
/// is painting.
pub(super) fn fake_video_stream(
    state: std::sync::Arc<std::sync::Mutex<FakeCallState>>,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    events: EventSink,
    call_id: String,
) {
    let aus = fixture_aus();
    if aus.is_empty() {
        return;
    }
    let mut index = 0usize;
    while alive.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(66));
        let sender = {
            let guard = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(call) = &guard.current else { return };
            if call.call_id != call_id || call.phase != crate::CallPhase::Active || !call.video {
                return;
            }
            if call.group {
                call.participants
                    .iter()
                    .find(|p| p.sharing)
                    .or_else(|| call.participants.iter().find(|p| p.state == "connected"))
                    .map(|p| p.jid.clone())
            } else {
                None
            }
        };
        let (data, keyframe) = &aus[index % aus.len()];
        index += 1;
        events.try_emit(BackendEvent::CallVideoAu {
            sender,
            data: data.clone(),
            keyframe: *keyframe,
            orientation: 0,
        });
    }
}

/// FakeBackend call state, shared between the command loop and
/// the ticker thread.
#[derive(Debug, Default)]
pub(super) struct FakeCallState {
    pub(super)current: Option<FakeCall>,
    /// Total calls started or received (id source).
    pub(super)counter: u64,
    /// Call-log message ids.
    pub(super)log_counter: u64,
}

/// Script beats for group calls, as bit flags on
/// [`FakeCall::beats`]: each fires once, at its scheduled
/// active-tick.
pub(super) const BEAT_VIDEO_STATE: u32 = 1 << 0;

pub(super) const BEAT_MEMBER2: u32 = 1 << 1;

pub(super) const BEAT_MEMBER3: u32 = 1 << 2;

pub(super) const BEAT_HAND: u32 = 1 << 3;

pub(super) const BEAT_REACT: u32 = 1 << 4;

pub(super) const BEAT_SHARE: u32 = 1 << 5;

pub(super) const BEAT_WAITING: u32 = 1 << 6;

pub(super) const BEAT_LINK_GUEST: u32 = 1 << 7;

/// Walks the fake call phase machine: outgoing calls ring for
/// about a second, connect, go active and tick the duration once
/// a second; accepted incoming calls connect the same way. While
/// a call is Active the scripted beats play: a video call
/// reports its video state and starts the fixture stream; a
/// group call connects its members in sequence, then one
/// raises a hand, one reacts, and one starts sharing; a link
/// call connects its second guest; and under the waiting-room
/// fixture a guest arrives to be admitted or denied.
pub(super) fn fake_call_ticker(
    state: std::sync::Arc<std::sync::Mutex<FakeCallState>>,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    events: EventSink,
) {
    while alive.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let mut emits: Vec<BackendEvent> = Vec::new();
        let mut start_stream: Option<String> = None;
        {
            let mut guard = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(call) = &mut guard.current {
                call.ticks += 1;
                match call.phase {
                    crate::CallPhase::Ringing if call.outgoing && call.ticks >= 4 => {
                        call.phase = crate::CallPhase::Connecting;
                        call.ticks = 0;
                        emits.push(BackendEvent::CallChanged {
                            call_id: call.call_id.clone(),
                            chat_jid: call.chat_jid.clone(),
                            phase: crate::CallPhase::Connecting,
                            seconds: 0,
                            reason: None,
                        });
                    }
                    crate::CallPhase::Connecting if call.ticks >= 3 => {
                        call.phase = crate::CallPhase::Active;
                        call.ticks = 0;
                        emits.push(BackendEvent::CallChanged {
                            call_id: call.call_id.clone(),
                            chat_jid: call.chat_jid.clone(),
                            phase: crate::CallPhase::Active,
                            seconds: 0,
                            reason: None,
                        });
                    }
                    crate::CallPhase::Active => {
                        call.active_ticks += 1;
                        if call.ticks % 4 == 0 {
                            call.seconds += 1;
                            emits.push(BackendEvent::CallChanged {
                                call_id: call.call_id.clone(),
                                chat_jid: call.chat_jid.clone(),
                                phase: crate::CallPhase::Active,
                                seconds: call.seconds,
                                reason: None,
                            });
                        }
                        fake_call_beats(call, &mut emits, &mut start_stream);
                    }
                    _ => {}
                }
            }
        }
        for event in emits {
            events.emit(event);
        }
        if let Some(call_id) = start_stream {
            let stream_state = state.clone();
            let stream_alive = alive.clone();
            let stream_events = events.clone();
            std::thread::Builder::new()
                .name("whatsheaven-fake-video".to_owned())
                .spawn(move || {
                    fake_video_stream(stream_state, stream_alive, stream_events, call_id);
                })
                .ok();
        }
    }
}

/// Plays one tick of the Active-phase script for `call`,
/// appending the events it produces. Roster changes are
/// emitted after this returns by the caller-visible helper
/// pattern: beats that change the roster set `roster_dirty`,
/// handled here by emitting the snapshot directly into
/// `emits` (the events are ordered, so a snapshot computed
/// now is the state at this tick).
pub(super) fn fake_call_beats(
    call: &mut FakeCall,
    emits: &mut Vec<BackendEvent>,
    start_stream: &mut Option<String>,
) {
    let ticks = call.active_ticks;
    let mut roster_dirty = false;
    if call.video && call.beats & BEAT_VIDEO_STATE == 0 {
        call.beats |= BEAT_VIDEO_STATE;
        emits.push(BackendEvent::CallVideoState {
            local_on: true,
            remote_on: true,
            local_note: None,
        });
    }
    if call.video && !call.video_stream_started {
        call.video_stream_started = true;
        *start_stream = Some(call.call_id.clone());
    }
    if call.group && !call.link {
        // Members connect in sequence, then the control
        // script: a raised hand, a reaction, a screen share.
        if ticks >= 8 && call.beats & BEAT_MEMBER2 == 0 {
            call.beats |= BEAT_MEMBER2;
            set_participant_state(call, FAKE_MEMBER2_JID, "connected");
            roster_dirty = true;
        }
        if ticks >= 16 && call.beats & BEAT_MEMBER3 == 0 {
            call.beats |= BEAT_MEMBER3;
            set_participant_state(call, FAKE_MEMBER3_JID, "connected");
            roster_dirty = true;
        }
        if ticks == 1 {
            set_participant_state(call, FAKE_DM_JID, "connected");
            roster_dirty = true;
        }
        if ticks >= 24 && call.beats & BEAT_HAND == 0 {
            call.beats |= BEAT_HAND;
            if let Some(p) = call.participants.iter_mut().find(|p| p.jid == FAKE_MEMBER2_JID) {
                p.hand_raised = true;
            }
            roster_dirty = true;
        }
        if ticks >= 32 && call.beats & BEAT_REACT == 0 {
            call.beats |= BEAT_REACT;
            emits.push(BackendEvent::CallReaction {
                jid: FAKE_MEMBER2_JID.to_owned(),
                emoji: Some("👍".to_owned()),
            });
        }
        if ticks >= 40 && call.beats & BEAT_SHARE == 0 {
            call.beats |= BEAT_SHARE;
            if let Some(p) = call.participants.iter_mut().find(|p| p.jid == FAKE_MEMBER3_JID) {
                p.sharing = true;
            }
            roster_dirty = true;
        }
    }
    if call.link && ticks >= 8 && call.beats & BEAT_LINK_GUEST == 0 {
        call.beats |= BEAT_LINK_GUEST;
        set_participant_state(call, FAKE_MEMBER2_JID, "connected");
        roster_dirty = true;
    }
    if let Some((jid, at)) = &call.pending_invite {
        if ticks >= *at {
            let jid = jid.clone();
            call.pending_invite = None;
            set_participant_state(call, &jid, "connected");
            roster_dirty = true;
        }
    }
    if waiting_fixture_enabled()
        && ticks >= 20
        && call.waiting.is_none()
        && call.beats & BEAT_WAITING == 0
    {
        call.beats |= BEAT_WAITING;
        call.waiting = Some(FAKE_GUEST_JID.to_owned());
        emits.push(BackendEvent::CallWaitingRoom {
            is_admin: true,
            approval_required: call.approval,
            users: vec![crate::CallWaitingUser { jid: FAKE_GUEST_JID.to_owned(), phone: None }],
        });
    }
    if roster_dirty {
        emits.push(BackendEvent::CallParticipants {
            participants: call
                .participants
                .iter()
                .map(|p| crate::CallParticipant {
                    jid: p.jid.clone(),
                    state: p.state.clone(),
                    hand_raised: p.hand_raised,
                    sharing: p.sharing,
                })
                .collect(),
        });
    }
}

/// Sets one scripted participant's roster state word.
pub(super) fn set_participant_state(call: &mut FakeCall, jid: &str, state: &str) {
    if let Some(p) = call.participants.iter_mut().find(|p| p.jid == jid) {
        p.state = state.to_owned();
    }
}

/// Emits the Ended transition plus the call-log entry in the
/// chat, the way a real call leaves a line in the transcript.
pub(super) fn emit_call_end(events: &EventSink, state: &mut FakeCallState, call: &FakeCall, reason: &str) {
    events.emit(BackendEvent::CallChanged {
        call_id: call.call_id.clone(),
        chat_jid: call.chat_jid.clone(),
        phase: crate::CallPhase::Ended,
        seconds: call.seconds,
        reason: Some(reason.to_owned()),
    });
    if call.chat_jid.is_empty() {
        // A call-link call belongs to no chat: there is no
        // transcript to leave its line in.
        return;
    }
    state.log_counter += 1;
    let kind_label = if call.video { "Video call" } else { "Voice call" };
    let body = if call.seconds > 0 || call.phase == crate::CallPhase::Active {
        format!("{kind_label} · {}:{:02}", call.seconds / 60, call.seconds % 60)
    } else if call.outgoing {
        format!("{kind_label} (no answer)")
    } else if reason == "Declined" {
        format!("{kind_label} (declined)")
    } else {
        format!("Missed {}", kind_label.to_lowercase())
    };
    let mut msg = LiveMessage::text(
        format!("fake-call-log-{}", state.log_counter),
        call.chat_jid.clone(),
        if call.outgoing { None } else { Some("Sarah Miller".to_owned()) },
        body,
        1_700_000_400 + i64::try_from(state.log_counter).unwrap_or(0),
        call.outgoing,
    );
    msg.kind = crate::LiveMessageKind::Other("call".to_owned());
    events.emit(BackendEvent::MessageUpsert(msg));
}

pub(super) fn try_handle_calls(ctx: &mut FakeCtx<'_>, cmd: BackendCommand) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::StartCall { chat_jid, video } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("start_call:{chat_jid}:{video}"));
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.current.is_some() {
                ctx.events.emit(BackendEvent::Error {
                    message: "A call is already in progress.".to_owned(),
                });
            } else {
                state.counter += 1;
                let call_id = format!("fake-call-{}", state.counter);
                state.current =
                    Some(FakeCall::plain(call_id.clone(), chat_jid.clone(), true, video));
                ctx.events.emit(BackendEvent::CallChanged {
                    call_id,
                    chat_jid,
                    phase: crate::CallPhase::Ringing,
                    seconds: 0,
                    reason: None,
                });
            }
        }
        BackendCommand::StartGroupCall { chat_jid, video } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("start_group_call:{chat_jid}:{video}"));
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if take_failure(&mut ctx.fail_next, "StartGroupCall") {
                ctx.events.emit(BackendEvent::Error {
                    message: "Starting the group call failed: connection lost".to_owned(),
                });
            } else if state.current.is_some() {
                ctx.events.emit(BackendEvent::Error {
                    message: "A call is already in progress.".to_owned(),
                });
            } else {
                state.counter += 1;
                let call_id = format!("fake-call-{}", state.counter);
                let mut call =
                    FakeCall::plain(call_id.clone(), chat_jid.clone(), true, video);
                call.group = true;
                call.participants = scripted_group_participants();
                state.current = Some(call);
                let current = state.current.as_ref().expect("just stored");
                ctx.events.emit(BackendEvent::CallChanged {
                    call_id,
                    chat_jid,
                    phase: crate::CallPhase::Ringing,
                    seconds: 0,
                    reason: None,
                });
                emit_fake_roster(&ctx.events, current);
            }
        }
        BackendCommand::CreateCallLink { video } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("create_call_link:{video}"));
            }
            if take_failure(&mut ctx.fail_next, "CreateCallLink") {
                ctx.events.emit(BackendEvent::CallLinkFailed {
                    message: "Creating the call link failed: connection lost".to_owned(),
                });
            } else {
                let kind = if video { "video" } else { "audio" };
                ctx.events.emit(BackendEvent::CallLinkCreated {
                    url: format!("https://call.whatsapp.com/{kind}/fake-link-1622"),
                    video,
                });
            }
        }
        BackendCommand::PreviewCallLink { link } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("preview_call_link".to_owned());
            }
            if take_failure(&mut ctx.fail_next, "PreviewCallLink") {
                ctx.events.emit(BackendEvent::CallLinkFailed {
                    message: "That call link could not be read: connection lost".to_owned(),
                });
            } else if link.contains("call.whatsapp.com/") || link.contains("fake-link") {
                ctx.events.emit(BackendEvent::CallLinkPreview {
                    url: if link.starts_with("http") {
                        link.clone()
                    } else {
                        format!("https://call.whatsapp.com/audio/{link}")
                    },
                    creator_jid: FAKE_DM_JID.to_owned(),
                    video: link.contains("/video/"),
                    waiting_room: true,
                });
            } else {
                ctx.events.emit(BackendEvent::CallLinkFailed {
                    message: "That call link could not be read: not a call link".to_owned(),
                });
            }
        }
        BackendCommand::JoinCallLink { link: _, video } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("join_call_link:{video}"));
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.current.is_some() {
                ctx.events.emit(BackendEvent::Error {
                    message: "A call is already in progress.".to_owned(),
                });
            } else {
                state.counter += 1;
                let call_id = format!("fake-call-{}", state.counter);
                // The overlay opens in Connecting first,
                // like the live join; a failure then ends
                // it with the reason.
                ctx.events.emit(BackendEvent::CallChanged {
                    call_id: call_id.clone(),
                    chat_jid: String::new(),
                    phase: crate::CallPhase::Connecting,
                    seconds: 0,
                    reason: None,
                });
                if take_failure(&mut ctx.fail_next, "JoinCallLink") {
                    ctx.events.emit(BackendEvent::CallChanged {
                        call_id,
                        chat_jid: String::new(),
                        phase: crate::CallPhase::Ended,
                        seconds: 0,
                        reason: Some("Joining the call failed: connection lost".to_owned()),
                    });
                } else {
                    let mut call =
                        FakeCall::plain(call_id.clone(), String::new(), true, video);
                    call.group = true;
                    call.link = true;
                    call.phase = crate::CallPhase::Connecting;
                    // The link's creator is already in
                    // their call; one more guest is
                    // still connecting (the ticker
                    // connects them shortly).
                    call.participants = vec![
                        FakeParticipant {
                            jid: FAKE_DM_JID.to_owned(),
                            state: "connected".to_owned(),
                            hand_raised: false,
                            sharing: false,
                        },
                        FakeParticipant {
                            jid: FAKE_MEMBER2_JID.to_owned(),
                            state: "ringing".to_owned(),
                            hand_raised: false,
                            sharing: false,
                        },
                    ];
                    state.current = Some(call);
                }
            }
        }
        BackendCommand::SetCallVideo { on } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_video:{on}"));
            }
            if take_failure(&mut ctx.fail_next, "SetCallVideo") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Video,
                    message: "Starting video failed: connection lost".to_owned(),
                });
            } else {
                let mut state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &mut state.current {
                    Some(call) => {
                        call.video = on;
                        if !on {
                            call.video_stream_started = false;
                        }
                        // The scripted peer side mirrors
                        // the call's kind: on a video
                        // call their video is on.
                        ctx.events.emit(BackendEvent::CallVideoState {
                            local_on: on,
                            remote_on: call.video,
                            local_note: None,
                        });
                    }
                    None => ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Video,
                        message: "No call is in progress.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::SendCallReaction { emoji } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_reaction:{emoji}"));
            }
            if take_failure(&mut ctx.fail_next, "SendCallReaction") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Reaction,
                    message: "Sending the reaction failed: connection lost".to_owned(),
                });
            } else {
                let state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.current.is_none() {
                    ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Reaction,
                        message: "No call is in progress.".to_owned(),
                    });
                }
            }
        }
        BackendCommand::SetCallHandRaised { raised } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_hand:{raised}"));
            }
            if take_failure(&mut ctx.fail_next, "SetCallHandRaised") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Hand,
                    message: "Raising your hand failed: connection lost".to_owned(),
                });
            } else {
                let state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.current.is_none() {
                    ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Hand,
                        message: "No call is in progress.".to_owned(),
                    });
                }
            }
        }
        BackendCommand::InviteCallParticipant { jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_invite:{jid}"));
            }
            if take_failure(&mut ctx.fail_next, "InviteCallParticipant") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Invite,
                    message: "Inviting them failed: connection lost".to_owned(),
                });
            } else {
                let mut state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &mut state.current {
                    Some(call) if call.group => {
                        let at = call.active_ticks + 8;
                        call.pending_invite = Some((jid.clone(), at));
                        call.participants.push(FakeParticipant {
                            jid,
                            state: "ringing".to_owned(),
                            hand_raised: false,
                            sharing: false,
                        });
                        let current = state.current.as_ref().expect("present");
                        emit_fake_roster(&ctx.events, current);
                    }
                    _ => ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Invite,
                        message: "No group call is in progress.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::AdmitWaitingUser { jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_admit:{jid}"));
            }
            if take_failure(&mut ctx.fail_next, "AdmitWaitingUser") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: "Letting them in failed: connection lost".to_owned(),
                });
            } else {
                let mut state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &mut state.current {
                    Some(call) if call.waiting.as_deref() == Some(jid.as_str()) => {
                        call.waiting = None;
                        call.participants.push(FakeParticipant {
                            jid: jid.clone(),
                            state: "connected".to_owned(),
                            hand_raised: false,
                            sharing: false,
                        });
                        let approval = call.approval;
                        let current = state.current.as_ref().expect("present");
                        emit_fake_roster(&ctx.events, current);
                        ctx.events.emit(BackendEvent::CallWaitingRoom {
                            is_admin: true,
                            approval_required: approval,
                            users: Vec::new(),
                        });
                    }
                    _ => ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::WaitingAdmit,
                        message: "That person is not waiting.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::DenyWaitingUser { jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_deny:{jid}"));
            }
            if take_failure(&mut ctx.fail_next, "DenyWaitingUser") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::WaitingAdmit,
                    message: "Refusing them failed: connection lost".to_owned(),
                });
            } else {
                let mut state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &mut state.current {
                    Some(call) if call.waiting.as_deref() == Some(jid.as_str()) => {
                        call.waiting = None;
                        let approval = call.approval;
                        ctx.events.emit(BackendEvent::CallWaitingRoom {
                            is_admin: true,
                            approval_required: approval,
                            users: Vec::new(),
                        });
                    }
                    _ => ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::WaitingAdmit,
                        message: "That person is not waiting.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::SetCallApproval { enabled } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_approval:{enabled}"));
            }
            if take_failure(&mut ctx.fail_next, "SetCallApproval") {
                ctx.events.emit(BackendEvent::CallControlFailed {
                    control: crate::CallControl::Approval,
                    message: "Changing the waiting room failed: connection lost".to_owned(),
                });
            } else {
                let mut state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &mut state.current {
                    Some(call) => {
                        call.approval = enabled;
                        let users: Vec<crate::CallWaitingUser> = call
                            .waiting
                            .iter()
                            .map(|jid| crate::CallWaitingUser {
                                jid: jid.clone(),
                                phone: None,
                            })
                            .collect();
                        ctx.events.emit(BackendEvent::CallWaitingRoom {
                            is_admin: true,
                            approval_required: enabled,
                            users,
                        });
                    }
                    None => ctx.events.emit(BackendEvent::CallControlFailed {
                        control: crate::CallControl::Approval,
                        message: "No call is in progress.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::AcceptCall => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("accept_call".to_owned());
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut state.current {
                Some(call) if !call.outgoing && call.phase == crate::CallPhase::Ringing => {
                    call.phase = crate::CallPhase::Connecting;
                    call.ticks = 0;
                    ctx.events.emit(BackendEvent::CallChanged {
                        call_id: call.call_id.clone(),
                        chat_jid: call.chat_jid.clone(),
                        phase: crate::CallPhase::Connecting,
                        seconds: 0,
                        reason: None,
                    });
                }
                _ => ctx.events.emit(BackendEvent::Error {
                    message: "There is no incoming call to accept.".to_owned(),
                }),
            }
        }
        BackendCommand::RejectCall => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("reject_call".to_owned());
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match state.current.take() {
                Some(call) if !call.outgoing => {
                    emit_call_end(&ctx.events, &mut state, &call, "Declined");
                }
                other => {
                    state.current = other;
                    ctx.events.emit(BackendEvent::Error {
                        message: "There is no incoming call to reject.".to_owned(),
                    });
                }
            }
        }
        BackendCommand::EndCall => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("end_call".to_owned());
            }
            let mut state =
                ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match state.current.take() {
                Some(call) => {
                    let reason = if call.phase == crate::CallPhase::Ringing && call.outgoing
                    {
                        "No answer"
                    } else {
                        "Call ended"
                    };
                    emit_call_end(&ctx.events, &mut state, &call, reason);
                }
                None => ctx.events.emit(BackendEvent::Error {
                    message: "No call is in progress.".to_owned(),
                }),
            }
        }
        BackendCommand::SetCallMuted { muted } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_muted:{muted}"));
            }
            if take_failure(&mut ctx.fail_next, "SetCallMuted") {
                ctx.events.emit(BackendEvent::CallAudioFailed {
                    control: crate::CallAudioControl::Mute,
                    message: "Setting mute failed: connection lost".to_owned(),
                });
            } else {
                let state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.current.is_none() {
                    ctx.events.emit(BackendEvent::CallAudioFailed {
                        control: crate::CallAudioControl::Mute,
                        message: "No call is in progress.".to_owned(),
                    });
                } else {
                    ctx.events.emit(BackendEvent::CallAudioState {
                        muted: Some(muted),
                        speaker: None,
                    });
                }
            }
        }
        BackendCommand::SetCallSpeaker { speaker } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("call_speaker:{speaker}"));
            }
            if take_failure(&mut ctx.fail_next, "SetCallSpeaker") {
                ctx.events.emit(BackendEvent::CallAudioFailed {
                    control: crate::CallAudioControl::Speaker,
                    message: "Setting speaker failed: connection lost".to_owned(),
                });
            } else {
                let state =
                    ctx.call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.current.is_none() {
                    ctx.events.emit(BackendEvent::CallAudioFailed {
                        control: crate::CallAudioControl::Speaker,
                        message: "No call is in progress.".to_owned(),
                    });
                } else {
                    ctx.events.emit(BackendEvent::CallAudioState {
                        muted: None,
                        speaker: Some(speaker),
                    });
                }
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
