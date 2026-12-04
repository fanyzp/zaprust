//! Call overlay: the incoming-call prompt and the in-call
//! controls, driven by backend call events. One call at a time,
//! matching the backend's contract.
//!
//! The card carries the whole call surface: 1:1 and group
//! calls, video (the remote stage, the local preview, the
//! camera toggle), call-link calls and their waiting room,
//! in-call reactions and hand raising. Every control on it
//! performs a real action against the call's current state;
//! a control the state cannot perform is not drawn (design
//! standard section 19).

use backend::BackendCommand;
use eframe::egui::{self, Align2, Area, Id, Margin, RichText, Sense, Vec2};

use crate::icons::{self, Icon};
use crate::state::{App, Notice};
use crate::theme::{rgb, SP_2, SP_3, SP_SECTION};

/// Phases the overlay renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallUiPhase {
    /// Ringing here, waiting for accept/reject.
    Incoming,
    /// Outgoing, ringing at the peer.
    Ringing,
    /// Accepted, media path being set up.
    Connecting,
    /// Media flowing.
    Active,
    /// Over; shows the reason and dismisses itself.
    Ended,
}

/// How a call ended, from the answer flags on [`CallUi`].
/// `Connected` is the only outcome with a talk duration; the
/// others are the honest words the call-ended summary shows
/// for a call that never connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallOutcome {
    /// The call reached Active: it has a talk duration.
    Connected,
    /// An incoming call this device declined.
    Declined,
    /// Another of the account's devices answered or declined
    /// the call while it rang here.
    AnsweredElsewhere,
    /// An incoming call nobody answered.
    Missed,
    /// An outgoing call the peer never answered.
    NoAnswer,
}

/// A call link's facts as its preview reported them, held by
/// the join dialog.
#[derive(Debug, Clone)]
pub(crate) struct LinkPreviewUi {
    /// The link's canonical URL.
    pub url: String,
    /// JID of the account that created the link.
    pub creator_jid: String,
    /// True for a video link.
    pub video: bool,
    /// Joining waits for the host to admit this device.
    pub waiting_room: bool,
}

/// The call's waiting room as the backend last reported it.
#[derive(Debug, Clone)]
pub(crate) struct WaitingRoomUi {
    /// This device hosts the call and may admit or deny.
    pub is_admin: bool,
    /// Joining currently requires the host's approval.
    pub approval_required: bool,
    /// The people waiting.
    pub users: Vec<backend::CallWaitingUser>,
}

/// One kind of in-call control send that can still be
/// answered by a failure event. The failure events name
/// the command that failed, and the app rolls back only
/// the pending entry of that kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallControlKind {
    Reaction,
    Approval,
    WaitingAdmit,
    VideoHand,
    Invite,
    AudioMute,
    AudioSpeaker,
}

/// What a failed send's pop means for the displayed value:
/// a newer send of the same half still unsettled drops the
/// entry without touching the display (its backup splices
/// into the next entry, whose answer decides); the last
/// unsettled entry restores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CallFailOutcome<T> {
    Dropped,
    Restore(T),
}

/// One half of the shared VideoHand entry: the video and
/// hand toggles register as one kind, but each half carries
/// its own backup queue and settles on its own confirmation,
/// so one half's failure never touches the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallMediaHalf {
    Video,
    Hand,
}

/// An incoming call that rang while another call held the
/// card, waiting to be presented (see
/// [`crate::state::CallState::pending_incoming`]).
#[derive(Debug, Clone)]
pub(crate) struct PendingIncoming {
    pub call_id: String,
    pub chat_id: u64,
    pub video: bool,
    pub group: bool,
    /// Unix second the offer arrived: the presented card's
    /// start time, and the history entry's timestamp if the
    /// call ends unanswered while waiting.
    pub started_at: i64,
}

/// UI state for the one live call.
#[derive(Debug, Clone)]
pub(crate) struct CallUi {
    pub call_id: String,
    pub chat_id: u64,
    pub title: String,
    pub video: bool,
    pub phase: CallUiPhase,
    pub seconds: u32,
    pub muted: bool,
    /// The last mute state the backend itself reported.
    /// A failed send restores this acked state, never a
    /// queued backup: the display above is optimistic and
    /// a confirmation can overwrite it mid-chain.
    pub muted_acked: bool,
    /// One pre-flip muted value per unsettled mute send,
    /// oldest first: the backend answers each send in
    /// order, so a failure or a confirmation accounts for
    /// the oldest entry.
    pub mute_queue: Vec<bool>,
    /// The speaker twin of [`CallUi::mute_queue`].
    pub speaker_queue: Vec<bool>,
    pub speaker: bool,
    /// The speaker twin of [`CallUi::muted_acked`].
    pub speaker_acked: bool,
    pub reason: Option<String>,
    pub ended_at: Option<std::time::Instant>,
    /// True when this device placed the call. Part of the
    /// history record the call leaves behind (see [`CallUi::history_record`]).
    pub outgoing: bool,
    /// Unix second the call started (the offer arrived, or
    /// the outgoing ring was confirmed): the history timestamp.
    pub started_at: i64,
    /// The call reached Active at some point: it connected, so
    /// its history entry carries its talk duration and is never
    /// a missed or unanswered one.
    pub connected: bool,
    /// The user declined this incoming call. Declining is an
    /// answer, so the history entry is a normal incoming call
    /// with no duration, not a missed call.
    pub declined: bool,
    /// Another of the account's devices answered or declined
    /// this call while it rang here. That is an answer too, so
    /// like a local decline the history entry is a normal
    /// incoming call with no duration, not a missed call: the
    /// call did not go unanswered, it was picked up elsewhere.
    pub ended_elsewhere: bool,
    /// An accept/reject/end command was sent and not yet confirmed
    /// by a phase change (or an error). While set, the action
    /// buttons ignore further clicks: a double-click used to send a
    /// second command the backend correctly rejected, surfacing a
    /// scary error during a healthy call.
    pub action_pending: bool,
    /// A group or call-link call: the roster strip and the
    /// group controls (hand, add people) apply.
    pub group: bool,
    /// A call-link call: no chat stands behind it, so it
    /// leaves no chat-bound history record.
    pub link: bool,
    /// The roster, as the backend's snapshots report it.
    pub participants: Vec<backend::CallParticipant>,
    /// Current reactions by participant JID: transient display
    /// state the roster snapshots do not carry.
    pub reactions: std::collections::HashMap<String, String>,
    /// My own current reaction, so its button reads as chosen
    /// and clicking it again clears it.
    pub my_reaction: Option<String>,
    /// One pre-send reaction per unsettled reaction
    /// send, oldest first.
    pub reaction_queue: Vec<Option<String>>,
    /// The waiting room, when the backend reports one for
    /// this call.
    pub waiting: Option<WaitingRoomUi>,
    /// One target JID per unsettled admit/deny send,
    /// oldest first: a failure releases only the oldest
    /// send's user, and a snapshot settles only the
    /// users it accounts for.
    pub waiting_queue: Vec<String>,
    /// My hand is raised.
    pub hand_raised: bool,
    /// One pre-flip video value per unsettled video
    /// send, oldest first.
    pub video_queue: Vec<bool>,
    /// The hand twin of [`CallUi::video_queue`]: only a
    /// roster snapshot carrying the self participant with
    /// the oldest send's target hand state settles it.
    pub hand_queue: Vec<bool>,
    /// The approval value the in-flight approval toggle
    /// sent: a waiting-room snapshot settles the toggle
    /// only when it reports this value.
    pub approval_sent: Option<bool>,
    /// The participant the in-flight invite named: a
    /// roster snapshot carrying them settles the invite.
    pub invite_pending_jid: Option<String>,
    /// The kinds with at least one unsettled send on
    /// this call, oldest first, one entry per kind: a
    /// re-send of a kind moves its entry to the newest
    /// end. The per-kind queues carry one entry per
    /// send; this list only records which kinds are
    /// still in flight, and a kind drops once its queue
    /// empties.
    pub control_pending: Vec<CallControlKind>,
    /// My camera is sending, as CallVideoState last confirmed.
    pub video_local: bool,
    /// The other side's video is on, as CallVideoState last
    /// confirmed.
    pub video_remote: bool,
    /// Why local video cannot run, when the backend said so
    /// (no camera on this machine, the camera would not
    /// open): shown on the card under the status line.
    pub video_note: Option<String>,
    /// JID of the participant whose frames the stage is
    /// showing, in a group call; None on a 1:1 call.
    pub stage_sender: Option<String>,
}

/// How a call sits in the world: who started it, and
/// whether a group or a link stands behind it. Bundled so
/// [`CallUi::fresh`] stays readable.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CallShape {
    /// This device placed the call.
    pub outgoing: bool,
    /// A group or call-link call.
    pub group: bool,
    /// A call-link call (no chat behind it).
    pub link: bool,
}

impl CallUi {
    /// A call in its first phase, with every control at rest.
    fn fresh(
        call_id: &str,
        chat_id: u64,
        title: String,
        video: bool,
        phase: CallUiPhase,
        shape: CallShape,
    ) -> Self {
        Self {
            call_id: call_id.to_owned(),
            chat_id,
            title,
            video,
            phase,
            seconds: 0,
            muted: false,
            muted_acked: false,
            mute_queue: Vec::new(),
            speaker_queue: Vec::new(),
            speaker: false,
            speaker_acked: false,
            reason: None,
            ended_at: None,
            outgoing: shape.outgoing,
            started_at: crate::state::now_unix() as i64,
            connected: false,
            declined: false,
            ended_elsewhere: false,
            action_pending: false,
            group: shape.group,
            participants: Vec::new(),
            reactions: std::collections::HashMap::new(),
            my_reaction: None,
            reaction_queue: Vec::new(),
            waiting: None,
            waiting_queue: Vec::new(),
            hand_raised: false,
            video_queue: Vec::new(),
            hand_queue: Vec::new(),
            approval_sent: None,
            invite_pending_jid: None,
            control_pending: Vec::new(),
            video_local: false,
            video_remote: false,
            video_note: None,
            stage_sender: None,
            link: shape.link,
        }
    }

    /// Records a dispatched control send in the kind
    /// list: a kind that is already pending moves to the
    /// newest end. The send's own entry rides the
    /// per-kind queue its send site pushes.
    pub(crate) fn note_control_send(&mut self, kind: CallControlKind) {
        self.control_pending.retain(|k| *k != kind);
        self.control_pending.push(kind);
    }

    /// Settles one kind without a failure: its entry drops.
    pub(crate) fn settle_control(&mut self, kind: CallControlKind) {
        self.control_pending.retain(|k| *k != kind);
    }

    /// Removes and returns the pending entry of exactly
    /// the given kind, for the kinds that carry no
    /// per-send queue (Approval, Invite): their sends
    /// restore nothing, so the kind entry is the whole
    /// attribution. Queued kinds pop through their own
    /// fail methods below.
    pub(crate) fn pop_tagged_control(&mut self, kind: CallControlKind) -> Option<CallControlKind> {
        let index = self.control_pending.iter().position(|k| *k == kind)?;
        Some(self.control_pending.remove(index))
    }

    /// Drops the shared VideoHand kind entry once both media queues have emptied.
    fn sync_media_pending(&mut self) {
        if self.video_queue.is_empty() && self.hand_queue.is_empty() {
            self.settle_control(CallControlKind::VideoHand);
        }
    }

    /// Pops the oldest unsettled audio send of one half
    /// as failed: the backend answers in send order, so
    /// the failure belongs to that send. A newer send
    /// still unsettled drops the entry and splices this
    /// backup into the next; the last entry restores.
    pub(crate) fn fail_audio_send(
        &mut self,
        kind: CallControlKind,
    ) -> Option<CallFailOutcome<bool>> {
        let queue = match kind {
            CallControlKind::AudioMute => &mut self.mute_queue,
            CallControlKind::AudioSpeaker => &mut self.speaker_queue,
            _ => return None,
        };
        let outcome = fail_bool_send(queue);
        if outcome.is_some() {
            let empty = queue.is_empty();
            if empty {
                self.settle_control(kind);
            }
        }
        outcome
    }

    /// Settles the oldest unsettled audio send of one
    /// half: a confirmation accounts for one send, in
    /// send order. The queue only counts unsettled sends
    /// for the audio halves; a later failure restores
    /// the acked state the caller recorded.
    pub(crate) fn settle_audio_send(&mut self, kind: CallControlKind) {
        let queue = match kind {
            CallControlKind::AudioMute => &mut self.mute_queue,
            CallControlKind::AudioSpeaker => &mut self.speaker_queue,
            _ => return,
        };
        if !queue.is_empty() {
            queue.remove(0);
        }
        let empty = queue.is_empty();
        if empty {
            self.settle_control(kind);
        }
    }

    /// The media twin of [`CallUi::fail_audio_send`].
    pub(crate) fn fail_media_send(&mut self, half: CallMediaHalf) -> Option<CallFailOutcome<bool>> {
        let queue = match half {
            CallMediaHalf::Video => &mut self.video_queue,
            CallMediaHalf::Hand => &mut self.hand_queue,
        };
        let outcome = fail_bool_send(queue);
        if outcome.is_some() {
            self.sync_media_pending();
        }
        outcome
    }

    /// The media twin of [`CallUi::settle_audio_send`].
    pub(crate) fn settle_media_send(&mut self, half: CallMediaHalf) {
        let queue = match half {
            CallMediaHalf::Video => &mut self.video_queue,
            CallMediaHalf::Hand => &mut self.hand_queue,
        };
        if !queue.is_empty() {
            queue.remove(0);
        }
        self.sync_media_pending();
    }

    /// The value the oldest unsettled video send set: a
    /// CallVideoState settles the video half only when it
    /// carries this value.
    pub(crate) fn oldest_video_target(&self) -> Option<bool> {
        self.video_queue.first().map(|backup| !*backup)
    }

    /// The hand twin of [`CallUi::oldest_video_target`]: a
    /// roster snapshot settles the hand half only when its
    /// self participant carries this value.
    pub(crate) fn oldest_hand_target(&self) -> Option<bool> {
        self.hand_queue.first().map(|backup| !*backup)
    }

    /// Pops the oldest unsettled reaction send as
    /// failed, the reaction twin of
    /// [`CallUi::fail_audio_send`]: no event ever
    /// confirms a reaction, so this failure pop is the
    /// only settlement a reaction send gets.
    pub(crate) fn fail_reaction_send(&mut self) -> Option<CallFailOutcome<Option<String>>> {
        if self.reaction_queue.is_empty() {
            return None;
        }
        let backup = self.reaction_queue.remove(0);
        let outcome = if self.reaction_queue.is_empty() {
            CallFailOutcome::Restore(backup)
        } else {
            self.reaction_queue[0] = backup;
            CallFailOutcome::Dropped
        };
        if self.reaction_queue.is_empty() {
            self.settle_control(CallControlKind::Reaction);
        }
        Some(outcome)
    }

    /// Pops the oldest unsettled admit/deny send as
    /// failed and returns its target: only that user's
    /// latch releases, and the kind entry drops once
    /// the queue empties.
    pub(crate) fn pop_waiting_send(&mut self) -> Option<String> {
        if self.waiting_queue.is_empty() {
            return None;
        }
        let jid = self.waiting_queue.remove(0);
        if self.waiting_queue.is_empty() {
            self.settle_control(CallControlKind::WaitingAdmit);
        }
        Some(jid)
    }

    /// Settles one waiting user's admit/deny send: a
    /// snapshot accounts for the user it carries or no
    /// longer lists, whichever send of theirs it
    /// answers.
    pub(crate) fn settle_waiting_user(&mut self, jid: &str) {
        if let Some(index) = self.waiting_queue.iter().position(|queued| same_call_jid(queued, jid))
        {
            self.waiting_queue.remove(index);
            if self.waiting_queue.is_empty() {
                self.settle_control(CallControlKind::WaitingAdmit);
            }
        }
    }

    /// How this call ended, derived from the answer flags.
    /// The one derivation the Calls log record and the
    /// call-ended summary both read, so the two surfaces can
    /// never disagree about what happened.
    pub(crate) fn outcome(&self) -> CallOutcome {
        if self.connected {
            CallOutcome::Connected
        } else if self.declined {
            CallOutcome::Declined
        } else if self.ended_elsewhere {
            CallOutcome::AnsweredElsewhere
        } else if !self.outgoing {
            CallOutcome::Missed
        } else {
            CallOutcome::NoAnswer
        }
    }

    /// The call-history record for this call, built when its
    /// Ended event lands. `chat_jid` is the peer's JID as the
    /// event carried it; `seconds` is the backend's final talk
    /// duration (kept only for a call that connected: a call that
    /// never connected has no talk time to record).
    pub(crate) fn history_record(&self, chat_jid: &str, seconds: u32) -> backend::CallRecord {
        backend::CallRecord {
            id: 0,
            call_id: self.call_id.clone(),
            chat_jid: chat_jid.to_owned(),
            video: self.video,
            outgoing: self.outgoing,
            missed: self.outcome() == CallOutcome::Missed,
            duration_secs: if self.connected { seconds } else { 0 },
            started_at: self.started_at,
        }
    }

    fn status_line(&self) -> String {
        match self.phase {
            CallUiPhase::Incoming => {
                if self.video {
                    crate::i18n::t("call.incoming_video")
                } else if self.group {
                    crate::i18n::t("call.incoming_group")
                } else {
                    crate::i18n::t("call.incoming_voice")
                }
            }
            CallUiPhase::Ringing => crate::i18n::t("call.ringing"),
            CallUiPhase::Connecting => {
                if self.link {
                    crate::i18n::t("call.waiting_for_host")
                } else {
                    crate::i18n::t("connect.status_connecting")
                }
            }
            CallUiPhase::Active => format_duration(self.seconds),
            // The backend's reason is not lost: the Ended
            // summary renders it as its closing line, under the
            // fact rows it explains.
            CallUiPhase::Ended => crate::i18n::t("call.ended"),
        }
    }
}

/// Clamps the floating card's center offset so the card can
/// never be dragged fully off-window: at least a 64 px slice
/// of it stays inside the window on both axes, whatever the
/// drag did and however the window was resized since.
fn clamp_card_offset(offset: Vec2, card: Vec2, window: egui::Rect) -> Vec2 {
    const KEEP: f32 = 64.0;
    let max_x = ((window.width() + card.x) / 2.0 - KEEP).max(0.0);
    let max_y = ((window.height() + card.y) / 2.0 - KEEP).max(0.0);
    Vec2::new(offset.x.clamp(-max_x, max_x), offset.y.clamp(-max_y, max_y))
}

/// The largest rect of aspect `frame_w:frame_h` that fits the
/// available box: the expanded stage shows the whole frame,
/// letterboxed by the card's own ground, never cropped or
/// stretched.
fn fit_stage(frame_w: f32, frame_h: f32, avail_w: f32, avail_h: f32) -> (f32, f32) {
    let scale = (avail_w / frame_w).min(avail_h / frame_h);
    (frame_w * scale, frame_h * scale)
}

/// The height the expanded card's non-stage sections take,
/// estimated from the same layout constants the draw below
/// uses (frame margins, the toggle row, the header strip,
/// roster rows at 30 px, the action rows at the disc column's
/// height). The stage gets whatever height this leaves in
/// the window; the estimate errs on the generous side so the
/// card's foot stays inside the window.
/// The roster and waiting-room sections' natural
/// height: the card's only unbounded part, and the part
/// that scrolls when the window is too short for it.
fn call_sections_height(call: &CallUi) -> f32 {
    let mut h = 0.0;
    // Roster rows.
    if call.group
        && !call.participants.is_empty()
        && call.phase != CallUiPhase::Incoming
        && call.phase != CallUiPhase::Ended
    {
        let shown = call.participants.len().min(6);
        h += SP_SECTION + shown as f32 * 30.0;
        if call.participants.len() > shown {
            h += 16.0;
        }
    }
    // Waiting room: heading, one row per waiting user, and
    // the approval switch row. An ended call has no waiting
    // room to act on.
    if call.phase != CallUiPhase::Ended {
        if let Some(waiting) = &call.waiting {
            if waiting.is_admin {
                if !waiting.users.is_empty() {
                    h += SP_SECTION + 16.0 + waiting.users.len() as f32 * 36.0;
                }
                h += SP_3 + 28.0;
            }
        }
    }
    h
}

fn stage_chrome_height(call: &CallUi, sections_on: bool) -> f32 {
    // Frame margins, the toggle row and its gap, the stage's
    // own trailing gap.
    let mut h = 40.0 + 28.0 + SP_2 + SP_3;
    // Header strip: the avatar (only without sections) plus
    // the title and status lines.
    if !sections_on {
        h += 40.0 + SP_2;
    }
    h += 25.0 + 2.0 + 16.0;
    if call.video_note.is_some() {
        h += 18.0;
    }
    h += call_sections_height(call);
    // Reaction row.
    if call.phase == CallUiPhase::Active {
        h += SP_SECTION + 36.0;
    }
    // The gap above the actions and the action rows
    // themselves (the group row rides second, when it draws).
    h += SP_SECTION + 78.0;
    if call.group && (call.phase == CallUiPhase::Connecting || call.phase == CallUiPhase::Active) {
        h += SP_2 + 78.0;
    }
    h
}

/// The card's expand/shrink control: a 28 px square carrying
/// a corner-bracket glyph painted directly, because the
/// bundled icon font carries no expand glyph and that font is
/// regenerated only by its packaging script. Expand brackets
/// hug the square's corners; shrink brackets sit inset with
/// their arms reaching back out, the reverse gesture.
/// Keyboard reachable in the same grammar as the call
/// actions: the click sense makes it focusable, egui turns
/// Space/Enter into a click, the focus ring is the house
/// 1.5 px accent stroke, and the accessibility label is the
/// control's own caption.
/// The call card's content width. The card frame adds 20 px
/// of margin on each side, so the content width keeps the
/// whole card inside the window: the floating card is 336
/// wide on any window that fits it and shrinks on narrower
/// ones instead of painting past both edges.
fn call_card_width(window_w: f32, expanded: bool) -> f32 {
    let desired = if expanded { (window_w - 88.0).max(336.0) } else { 336.0 };
    desired.min((window_w - 40.0).max(0.0))
}

fn expand_toggle(ui: &mut egui::Ui, expanded: bool, t: core::theme::Tokens) -> bool {
    let label = crate::i18n::t(if expanded { "call.shrink" } else { "call.expand" });
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("call_expand_toggle", expanded), response.hovered());
    if hov > 0.001 {
        ui.painter().rect_filled(
            rect,
            8.0,
            crate::theme::glass_wash(t, t.bg_panel_alt, (hov * 115.0) as u8),
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8.0,
            egui::Stroke::new(1.5, rgb(t.accent)),
            egui::StrokeKind::Inside,
        );
    }
    let stroke = egui::Stroke::new(1.8, rgb(t.text_secondary));
    let (inset, arm) = if expanded { (11.0, -5.0) } else { (6.0, 5.0) };
    for (cx, cy, dx, dy) in [
        (rect.min.x, rect.min.y, 1.0, 1.0),
        (rect.max.x, rect.min.y, -1.0, 1.0),
        (rect.min.x, rect.max.y, 1.0, -1.0),
        (rect.max.x, rect.max.y, -1.0, -1.0),
    ] {
        let anchor = egui::pos2(cx + dx * inset, cy + dy * inset);
        ui.painter().line_segment([anchor, egui::pos2(anchor.x + dx * arm, anchor.y)], stroke);
        ui.painter().line_segment([anchor, egui::pos2(anchor.x, anchor.y + dy * arm)], stroke);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&label).clicked()
}

/// One fact row of the call-ended summary: the label at the
/// left in the faint step, the value at the right in the
/// primary step, on the card's full width.
fn summary_row(ui: &mut egui::Ui, label: &str, value: &str, t: core::theme::Tokens) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).color(rgb(t.text_faint)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(12.0).strong().color(rgb(t.text_primary)));
        });
    });
    ui.add_space(2.0);
}

/// The call-ended summary's fact rows. Duration appears only
/// for a call that connected (a call that never connected has
/// no talk time to state); every other call gets its outcome
/// word from the same derivation the history record uses.
fn ended_summary(ui: &mut egui::Ui, call: &CallUi, t: core::theme::Tokens) {
    let outcome = call.outcome();
    if outcome == CallOutcome::Connected {
        summary_row(
            ui,
            &crate::i18n::t("call.summary_duration"),
            &format_duration(call.seconds),
            t,
        );
    } else {
        let word = match outcome {
            CallOutcome::Connected => unreachable!(),
            CallOutcome::Missed => crate::i18n::t("calls.missed"),
            CallOutcome::Declined => crate::i18n::t("call.declined"),
            CallOutcome::AnsweredElsewhere => crate::i18n::t("call.answered_elsewhere"),
            CallOutcome::NoAnswer => crate::i18n::t("call.no_answer"),
        };
        summary_row(ui, &crate::i18n::t("call.summary_outcome"), &word, t);
    }
    summary_row(
        ui,
        &crate::i18n::t("call.summary_started"),
        &crate::live::fmt_time(call.started_at),
        t,
    );
    let kind = match (call.group, call.video) {
        (true, true) => crate::i18n::t("call.type_group_video"),
        (true, false) => crate::i18n::t("call.type_group_voice"),
        (false, true) => crate::i18n::t("calls.video"),
        (false, false) => crate::i18n::t("calls.voice"),
    };
    summary_row(ui, &crate::i18n::t("call.summary_type"), &kind, t);
}

/// m:ss, or h:mm:ss past an hour.
fn format_duration(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A raw Annex-B H.264 decoder for the call stage: the chat
/// video player's decode session is shaped around demuxed
/// files, so the stage keeps this small one of its own over
/// the same vendored OpenH264.
pub(crate) struct CallDecoder {
    decoder: openh264::decoder::Decoder,
}

impl CallDecoder {
    /// Opens a decoder, when the codec starts on this device.
    pub(crate) fn new() -> Option<Self> {
        openh264::decoder::Decoder::with_api_config(
            openh264::OpenH264API::from_source(),
            openh264::decoder::DecoderConfig::new(),
        )
        .ok()
        .map(|decoder| Self { decoder })
    }

    /// Feeds one access unit; returns the frame it produced as
    /// (RGBA pixels, width, height), when it produced one. A
    /// unit the decoder cannot use yet (a stream's first
    /// non-keyframe units, a damaged unit) produces nothing:
    /// the stage keeps its last good frame and the next
    /// keyframe resyncs.
    pub(crate) fn decode(&mut self, au: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
        use openh264::formats::YUVSource as _;
        match self.decoder.decode(au) {
            Ok(Some(yuv)) => {
                let (width, height) = yuv.dimensions();
                let mut rgba = vec![0u8; width * height * 4];
                yuv.write_rgba8(&mut rgba);
                Some((rgba, width as u32, height as u32))
            }
            _ => None,
        }
    }
}

/// The call card's presentation state: where the floating
/// card has been dragged to, and whether it is expanded to
/// the in-app stage. Held outside the (cloned-per-draw)
/// [`CallUi`] alongside the media state, and reset with it at
/// every call adoption and dismissal, so a new call always
/// starts centered and floating (the screenshot rig stages
/// calls through the same adoption path and inherits the
/// reset).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CallViewState {
    /// Offset from the window center the user dragged the
    /// floating card to; clamped every frame so the card can
    /// never be dragged fully off-window.
    pub offset: Vec2,
    /// The card fills the window's content area and the video
    /// stage takes the available height. In-app only, never
    /// OS fullscreen.
    pub expanded: bool,
}

/// Decoded call video held outside the (cloned-per-draw)
/// [`CallUi`]: the decoder session and the uploaded textures
/// for the stage and the local preview. The card's
/// presentation state rides here too (see [`CallViewState`]):
/// this is the call-scoped state that outlives the per-draw
/// clone and resets with each call.
#[derive(Default)]
pub(crate) struct CallMediaState {
    /// The card's presentation state (drag offset, expanded).
    pub view: CallViewState,
    /// The stage's decoder session.
    pub decoder: Option<CallDecoder>,
    /// The participant the current decoder session belongs
    /// to: a sender change restarts the session, because the
    /// new sender's stream starts from its own config.
    pub decoder_sender: Option<String>,
    /// The stage's current frame texture and its pixel size.
    pub stage_texture: Option<egui::TextureHandle>,
    /// The stage frame's pixel size.
    pub stage_size: (u32, u32),
    /// The local preview's current texture and pixel size.
    pub preview_texture: Option<egui::TextureHandle>,
    /// The preview frame's pixel size.
    pub preview_size: (u32, u32),
}

impl App {
    /// The header phone button: starts a call to the open
    /// chat (live and test mode only). A group chat's button
    /// starts a group call: the call belongs to the group.
    pub(crate) fn start_call_from_header(&mut self) {
        self.start_header_call(false);
    }

    /// The header video button: the video twin of the
    /// header phone button, on the same group detection.
    pub(crate) fn start_video_call_from_header(&mut self) {
        self.start_header_call(true);
    }

    /// The shared header start: a group chat's call
    /// belongs to the group, any other chat's is 1:1.
    fn start_header_call(&mut self, video: bool) {
        let group = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == self.chatlist.selected_chat)
            .is_some_and(|c| c.kind == core::model::ChatKind::Group);
        self.start_call_inner(video, group);
    }

    /// Starts a 1:1 call of the given kind to the open chat.
    /// The one start path every 1:1 entry point shares: the
    /// conversation header, the call log's call-back action and
    /// the new call picker's per-row voice and video actions
    /// all land here, so the kind the user picked is the kind
    /// the backend is asked for.
    pub(crate) fn start_call_kind(&mut self, video: bool) {
        self.start_call_inner(video, false);
    }

    /// Starts a group call of the given kind to the open
    /// group chat.
    pub(crate) fn start_group_call_kind(&mut self, video: bool) {
        self.start_call_inner(video, true);
    }

    /// The shared start path (live and test mode only).
    fn start_call_inner(&mut self, video: bool, group: bool) {
        if !self.session.live_mode {
            self.shell.notice = Some(Notice::info(
                "Calls work in live mode and test mode, not in the offline demo.".to_owned(),
            ));
            return;
        }
        if self.calls.active.is_some() {
            self.shell.notice = Some(Notice::info("A call is already in progress.".to_owned()));
            return;
        }
        match self.live_jid(self.chatlist.selected_chat) {
            Some(jid) => {
                // The flag arms only when the start actually
                // left: adoption reads it, and a
                // dead channel would otherwise paint a later
                // voice call as a video call.
                let cmd = if group {
                    BackendCommand::StartGroupCall { chat_jid: jid, video }
                } else {
                    BackendCommand::StartCall { chat_jid: jid, video }
                };
                if self.send_backend_outcome(cmd) {
                    self.calls.outgoing_video = video;
                }
            }
            None => {
                self.shell.notice =
                    Some(Notice::info("Open a real chat to start a call.".to_owned()));
            }
        }
    }

    /// Joins a call through a call link: the overlay opens in
    /// Connecting from the backend's first phase event, which
    /// the outgoing-link flag lets adoption recognize.
    pub(crate) fn join_call_link(&mut self, url: &str, video: bool) {
        if !self.session.live_mode {
            self.shell.notice = Some(Notice::info(
                "Calls work in live mode and test mode, not in the offline demo.".to_owned(),
            ));
            return;
        }
        if self.calls.active.is_some() {
            self.shell.notice = Some(Notice::info("A call is already in progress.".to_owned()));
            return;
        }
        // The outgoing flags arm only when the join actually
        // left: adoption reads them, and a dead
        // channel would otherwise adopt a later Connecting
        // phase for a real chat as a link call.
        if self.send_backend_outcome(BackendCommand::JoinCallLink { link: url.to_owned(), video }) {
            self.calls.outgoing_link = true;
            self.calls.outgoing_video = video;
        }
    }

    /// Backend reports a ringing incoming call.
    pub(crate) fn on_incoming_call(
        &mut self,
        call_id: &str,
        chat_id: u64,
        video: bool,
        group: bool,
    ) {
        if self.calls.active.is_some() {
            // Another call holds the card: this offer waits.
            // The backend holds it in its ringing slot, so it
            // can still be answered when the current card
            // clears; only the first waiting call is kept, the
            // same rule the backend applies to its own slot.
            if self.calls.pending_incoming.is_none() {
                self.calls.pending_incoming = Some(PendingIncoming {
                    call_id: call_id.to_owned(),
                    chat_id,
                    video,
                    group,
                    started_at: crate::state::now_unix() as i64,
                });
            }
            return;
        }
        self.present_incoming_call(call_id, chat_id, video, group);
    }

    /// Puts an incoming call on screen: the ringing card the
    /// overlay draws.
    fn present_incoming_call(&mut self, call_id: &str, chat_id: u64, video: bool, group: bool) {
        let title = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .map_or_else(|| crate::i18n::t("call.unknown_caller"), |c| c.title.clone());
        self.calls.media = CallMediaState::default();
        self.calls.active = Some(CallUi::fresh(
            call_id,
            chat_id,
            title,
            video,
            CallUiPhase::Incoming,
            CallShape { outgoing: false, group, link: false },
        ));
    }

    /// Clears the call card (the ended summary's Close, and
    /// its auto-dismiss backstop) and presents a call that
    /// rang while the card was up, if one is waiting: its
    /// offer still stands in the backend's ringing slot, so
    /// the ring the user never saw finally lands. The other
    /// ways off the card (Call back, Open chat) start their
    /// own thing and do not promote; a waiting call they leave
    /// behind is settled as missed by its own end event.
    fn dismiss_call_card(&mut self) {
        self.calls.active = None;
        self.calls.media = CallMediaState::default();
        self.calls.invite_open = false;
        if let Some(pending) = self.calls.pending_incoming.take() {
            let started_at = pending.started_at;
            self.present_incoming_call(
                &pending.call_id,
                pending.chat_id,
                pending.video,
                pending.group,
            );
            if let Some(call) = &mut self.calls.active {
                call.started_at = started_at;
            }
        }
    }

    /// The overlay's Accept action: answers the ringing call.
    /// Latched by `action_pending`, so a double click sends one
    /// command (see the field's note).
    pub(crate) fn accept_active_call(&mut self) {
        // The pending latch arms only when the command
        // actually left: it clears only in the
        // call's phase events, which a dead channel can
        // never produce, and while it stands the overlay
        // refuses every action.
        let armed = self.calls.active.as_ref().is_some_and(|call| !call.action_pending)
            && self.send_backend_outcome(BackendCommand::AcceptCall);
        if armed {
            if let Some(call) = &mut self.calls.active {
                call.action_pending = true;
            }
        }
    }

    /// The overlay's Decline action: rejects the ringing call
    /// and marks it declined, so the history entry it leaves is
    /// a declined incoming call rather than a missed one.
    pub(crate) fn reject_active_call(&mut self) {
        let armed = self.calls.active.as_ref().is_some_and(|call| !call.action_pending)
            && self.send_backend_outcome(BackendCommand::RejectCall);
        if armed {
            if let Some(call) = &mut self.calls.active {
                call.action_pending = true;
                call.declined = true;
            }
        }
    }

    /// The overlay's End call action: ends the current call,
    /// ringing or active.
    pub(crate) fn end_active_call(&mut self) {
        let armed = self.calls.active.as_ref().is_some_and(|call| !call.action_pending)
            && self.send_backend_outcome(BackendCommand::EndCall);
        if armed {
            if let Some(call) = &mut self.calls.active {
                call.action_pending = true;
            }
        }
    }

    /// Backend reports a call phase change.
    pub(crate) fn on_call_changed(
        &mut self,
        call_id: &str,
        chat_id: u64,
        phase: backend::CallPhase,
        seconds: u32,
        reason: Option<String>,
    ) {
        use backend::CallPhase;
        // Adopt an outgoing call the backend just confirmed: the
        // UI state is created from its first Ringing event.
        if self.calls.active.is_none() && phase == CallPhase::Ringing {
            let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id).cloned();
            let title =
                chat.as_ref().map_or_else(|| crate::i18n::t("call.unknown"), |c| c.title.clone());
            let group = chat.is_some_and(|c| c.kind == core::model::ChatKind::Group);
            self.calls.media = CallMediaState::default();
            self.calls.active = Some(CallUi::fresh(
                call_id,
                chat_id,
                title,
                self.calls.outgoing_video,
                CallUiPhase::Ringing,
                CallShape { outgoing: true, group, link: false },
            ));
            // The remembered kind has been adopted; the next
            // outgoing call sets it again when it starts.
            self.calls.outgoing_video = false;
            return;
        }
        // Adopt an outgoing call-link join: its first phase
        // event is Connecting with no chat behind it, and the
        // join action's flag is what identifies it.
        if self.calls.active.is_none() && phase == CallPhase::Connecting && self.calls.outgoing_link
        {
            self.calls.outgoing_link = false;
            self.calls.media = CallMediaState::default();
            self.calls.active = Some(CallUi::fresh(
                call_id,
                0,
                crate::i18n::t("call.link_title"),
                self.calls.outgoing_video,
                CallUiPhase::Connecting,
                CallShape { outgoing: true, group: true, link: true },
            ));
            self.calls.outgoing_video = false;
            return;
        }
        let Some(call) = &mut self.calls.active else {
            return;
        };
        if !call.call_id.is_empty() && call.call_id != call_id {
            return;
        }
        if call.chat_id != chat_id && call.phase != CallUiPhase::Incoming && !call.link {
            // An event for a different chat than the live call's:
            // not ours to render.
            return;
        }
        // Any phase report for THIS call confirms the pending
        // action (F18). The clear sits below the identity
        // guards on purpose: a phase report for a different
        // call (a second call ringing behind this one, the
        // previous call's late end) says nothing about this
        // call's action and must not release its latch.
        call.action_pending = false;
        call.call_id = call_id.to_owned();
        call.seconds = seconds;
        match phase {
            CallPhase::Ringing => {
                if call.phase == CallUiPhase::Incoming {
                    // Our own accept is not a phase change.
                } else {
                    call.phase = CallUiPhase::Ringing;
                }
            }
            CallPhase::Connecting => call.phase = CallUiPhase::Connecting,
            CallPhase::Active => {
                call.phase = CallUiPhase::Active;
                call.connected = true;
            }
            CallPhase::Ended => {
                call.phase = CallUiPhase::Ended;
                call.reason = reason;
                if call.ended_at.is_none() {
                    call.ended_at = Some(std::time::Instant::now());
                }
            }
        }
    }

    /// Backend reports the call's roster snapshot: replace,
    /// never merge. A snapshot also settles an optimistic hand
    /// flip (see [`CallUi::hand_queue`]).
    pub(crate) fn on_call_participants(&mut self, participants: Vec<backend::CallParticipant>) {
        let own_jids = self.own_jids();
        if let Some(call) = &mut self.calls.active {
            // A snapshot settles the oldest hand send only
            // when it carries the self participant with the
            // hand state that send set: that is the backend
            // confirming the send, in send order. A snapshot
            // that disagrees, or lacks the self participant,
            // leaves the queue untouched; a backup is never
            // rewritten from optimistic values.
            let confirmed = call.oldest_hand_target().is_some_and(|target| {
                participants
                    .iter()
                    .find(|p| own_jids.iter().any(|own| same_call_jid(own, &p.jid)))
                    .is_some_and(|p| p.hand_raised == target)
            });
            // The snapshot settles only the hand half, and
            // only while a hand flip is unsettled: the hand
            // state it carries says nothing about a pending
            // video flip.
            if confirmed {
                call.settle_media_send(CallMediaHalf::Hand);
            }
            // A snapshot carrying the invited participant
            // settles the invite.
            if let Some(invited) = call.invite_pending_jid.clone() {
                if participants.iter().any(|p| same_call_jid(&invited, &p.jid)) {
                    call.invite_pending_jid = None;
                    call.settle_control(CallControlKind::Invite);
                }
            }
            // A snapshot carrying a queued waiting user as
            // a participant accounts for that user's admit:
            // their entry settles, every other user's
            // stands.
            for pending in call.waiting_queue.clone() {
                if participants.iter().any(|p| same_call_jid(&pending, &p.jid)) {
                    call.settle_waiting_user(&pending);
                }
            }
            call.participants = participants;
        }
    }

    /// Backend reports a participant's reaction change.
    pub(crate) fn on_call_reaction(&mut self, jid: &str, emoji: Option<String>) {
        if let Some(call) = &mut self.calls.active {
            match emoji {
                Some(emoji) => {
                    call.reactions.insert(jid.to_owned(), emoji);
                }
                None => {
                    call.reactions.remove(jid);
                }
            }
        }
    }

    /// Backend reports the call's waiting room.
    pub(crate) fn on_call_waiting_room(&mut self, waiting: WaitingRoomUi) {
        if let Some(call) = &mut self.calls.active {
            // The snapshot settles an admit or deny only
            // when it accounts for the pending user: the
            // user has left the waiting list. A snapshot
            // still listing them answers nothing, so the
            // latch stands and the kind stays unsettled.
            if call.control_pending.contains(&CallControlKind::WaitingAdmit) {
                for pending in call.waiting_queue.clone() {
                    if !waiting.users.iter().any(|u| u.jid == pending) {
                        call.settle_waiting_user(&pending);
                    }
                }
            }
            // The snapshot settles the approval toggle only
            // when it reports the value the toggle sent.
            if let Some(sent) = call.approval_sent {
                if waiting.approval_required == sent {
                    call.approval_sent = None;
                    call.settle_control(CallControlKind::Approval);
                }
            }
            call.waiting = Some(waiting);
        }
    }

    /// Backend confirms the call's video state.
    pub(crate) fn on_call_video_state(
        &mut self,
        local_on: bool,
        remote_on: bool,
        local_note: Option<String>,
    ) {
        if let Some(call) = &mut self.calls.active {
            // A local state that matches the oldest
            // unsettled video send's target confirms that
            // send, in send order: only the video half
            // settles, never a pending hand flip. The
            // assignment below is
            // unconditional either way: the report is the
            // backend's truth, settled or not.
            if call.oldest_video_target() == Some(local_on) {
                call.settle_media_send(CallMediaHalf::Video);
            }
            call.video_local = local_on;
            call.video_remote = remote_on;
            call.video_note = local_note;
            if local_on || remote_on {
                call.video = true;
            }
        }
    }

    /// A control failed: the event names the command, and
    /// the oldest unsettled send of that kind accounts for
    /// it, the same discipline as the audio toggles.
    /// That send restores its backup only when no newer
    /// send of its kind is still unsettled. The
    /// notice itself is the caller's job.
    pub(crate) fn on_call_control_failed(&mut self, control: backend::CallControl) {
        if let Some(call) = &mut self.calls.active {
            // The event names the command that failed: pop
            // the pending entry of that kind only and roll
            // back only that kind (items 199, 200 and
            // 216-220). With that kind not pending the event
            // only surfaces its message, which the caller
            // does.
            match control {
                backend::CallControl::Reaction => {
                    if let Some(CallFailOutcome::Restore(previous)) = call.fail_reaction_send() {
                        call.my_reaction = previous;
                    }
                }
                backend::CallControl::Approval => {
                    if call.pop_tagged_control(CallControlKind::Approval).is_some() {
                        // The approval toggle changes no local
                        // state optimistically (the waiting-room
                        // snapshot carries the value), so its
                        // failure has nothing to restore.
                        call.approval_sent = None;
                    }
                }
                backend::CallControl::WaitingAdmit => {
                    // No waiting-room snapshot follows this
                    // answer, so the oldest send's latch
                    // releases here; a newer user's in-flight
                    // admit keeps its own.
                    let _ = call.pop_waiting_send();
                }
                backend::CallControl::Invite => {
                    if call.pop_tagged_control(CallControlKind::Invite).is_some() {
                        // The invite changes no local state
                        // either: its failure restores nothing
                        // and must not spend another kind's
                        // rollback.
                        call.invite_pending_jid = None;
                    }
                }
                backend::CallControl::Video => {
                    // Only the video half's oldest send
                    // accounts for the failure, and it
                    // restores only when it is the half's
                    // last unsettled send: the hand half
                    // stays armed for its own answer.
                    if let Some(CallFailOutcome::Restore(video_local)) =
                        call.fail_media_send(CallMediaHalf::Video)
                    {
                        call.video_local = video_local;
                    }
                }
                backend::CallControl::Hand => {
                    if let Some(CallFailOutcome::Restore(hand_raised)) =
                        call.fail_media_send(CallMediaHalf::Hand)
                    {
                        call.hand_raised = hand_raised;
                    }
                }
            }
        }
    }

    /// An audio toggle failed: the event names the toggle,
    /// and only that half's oldest unsettled send accounts
    /// for it, restoring only when it is the half's last
    /// unsettled send. The restore lands on the last
    /// backend-acked state, not the queued backup: a
    /// confirmation since the send may have overwritten
    /// the display with a value the backup never chained
    /// from. A confirmed half is never rolled back.
    pub(crate) fn on_call_audio_failed(&mut self, control: backend::CallAudioControl) {
        let Some(call) = &mut self.calls.active else { return };
        let kind = match control {
            backend::CallAudioControl::Mute => CallControlKind::AudioMute,
            backend::CallAudioControl::Speaker => CallControlKind::AudioSpeaker,
        };
        if let Some(CallFailOutcome::Restore(_)) = call.fail_audio_send(kind) {
            match control {
                backend::CallAudioControl::Mute => call.muted = call.muted_acked,
                backend::CallAudioControl::Speaker => call.speaker = call.speaker_acked,
            }
        }
    }

    /// Backend confirms the call's audio state: each carried
    /// field is authoritative, applied as-is, recorded as the
    /// acked state, and settles the oldest unsettled send.
    pub(crate) fn on_call_audio_state(&mut self, muted: Option<bool>, speaker: Option<bool>) {
        if let Some(call) = &mut self.calls.active {
            if let Some(muted) = muted {
                call.muted = muted;
                call.muted_acked = muted;
                call.settle_audio_send(CallControlKind::AudioMute);
            }
            if let Some(speaker) = speaker {
                call.speaker = speaker;
                call.speaker_acked = speaker;
                call.settle_audio_send(CallControlKind::AudioSpeaker);
            }
        }
    }

    /// Backend delivers one remote video frame (an encoded
    /// access unit): decode it and upload the picture as the
    /// stage's texture. Frames from a sender other than the
    /// current one restart the decoder session.
    pub(crate) fn on_call_video_au(
        &mut self,
        ctx: &egui::Context,
        sender: Option<String>,
        data: &[u8],
        keyframe: bool,
    ) {
        if self.calls.active.is_none() {
            return;
        }
        if self.calls.media.decoder_sender != sender {
            self.calls.media.decoder = None;
            self.calls.media.decoder_sender = sender.clone();
        }
        if self.calls.media.decoder.is_none() {
            if !keyframe {
                // A fresh session can only start from a
                // keyframe; earlier units are undecodable.
                return;
            }
            self.calls.media.decoder = CallDecoder::new();
        }
        let Some(decoder) = &mut self.calls.media.decoder else {
            return;
        };
        if let Some((rgba, width, height)) = decoder.decode(data) {
            let image =
                egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
            self.calls.media.stage_texture =
                Some(ctx.load_texture("call_stage", image, egui::TextureOptions::LINEAR));
            self.calls.media.stage_size = (width, height);
            if let Some(call) = &mut self.calls.active {
                call.stage_sender = sender;
            }
        }
    }

    /// Backend delivers the local camera's preview frame:
    /// upload it as the preview tile's texture.
    pub(crate) fn on_call_video_frame(
        &mut self,
        ctx: &egui::Context,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) {
        if self.calls.active.is_none() || width == 0 || height == 0 {
            return;
        }
        let image =
            egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
        self.calls.media.preview_texture =
            Some(ctx.load_texture("call_preview", image, egui::TextureOptions::LINEAR));
        self.calls.media.preview_size = (width, height);
    }

    /// Another of the account's devices answered or declined
    /// the call that is ringing here: the overlay ends with
    /// that reason, and the call is flagged
    /// [`CallUi::ended_elsewhere`] so the history entry it
    /// leaves is not a missed call. Returns true when the call
    /// on screen is this event's call and still ringing, so
    /// the caller records it from the tracked state; false
    /// when the app is not showing this call ringing (it never
    /// rang here, or it already left the ringing phase).
    pub(crate) fn on_call_ended_elsewhere(&mut self, call_id: &str, answered: bool) -> bool {
        let Some(call) = &mut self.calls.active else {
            return false;
        };
        if call.call_id != call_id || call.outgoing || call.phase != CallUiPhase::Incoming {
            return false;
        }
        // The ringing is over either way; a pending accept or
        // decline of ours lost the race to the other device.
        call.action_pending = false;
        call.ended_elsewhere = true;
        call.phase = CallUiPhase::Ended;
        call.reason = Some(if answered {
            crate::i18n::t("call.answered_elsewhere")
        } else {
            crate::i18n::t("call.declined_elsewhere")
        });
        if call.ended_at.is_none() {
            call.ended_at = Some(std::time::Instant::now());
        }
        true
    }

    /// Resolves a call participant's display name: the call
    /// chat's member list first (it carries the group's own
    /// labels), then a DM chat with that JID, then the JID's
    /// user part.
    pub(crate) fn call_participant_name(&self, call: &CallUi, jid: &str) -> String {
        if let Some(members) = self.panels.groups.live_members.get(&call.chat_id) {
            if let Some(member) = members.iter().find(|m| m.address == jid) {
                if !member.label.is_empty() {
                    return member.label.clone();
                }
            }
        }
        if let Some(chat) =
            self.chatlist.chats.iter().find(|c| self.live_jid(c.id).as_deref() == Some(jid))
        {
            if !chat.title.is_empty() {
                return chat.title.clone();
            }
        }
        jid.split('@').next().unwrap_or(jid).to_owned()
    }
}

/// Pops the oldest entry of one half's backup queue as
/// failed: the last entry restores its backup, an entry
/// with a newer send behind it drops and splices its
/// backup into that next entry.
fn fail_bool_send(queue: &mut Vec<bool>) -> Option<CallFailOutcome<bool>> {
    if queue.is_empty() {
        return None;
    }
    let backup = queue.remove(0);
    if queue.is_empty() {
        Some(CallFailOutcome::Restore(backup))
    } else {
        queue[0] = backup;
        Some(CallFailOutcome::Dropped)
    }
}

/// Whether two JIDs name the same account, ignoring a
/// device suffix (`user:21@server` against `user@server`).
fn same_call_jid(a: &str, b: &str) -> bool {
    fn bare(jid: &str) -> String {
        let (user, server) = jid.split_once('@').unwrap_or((jid, ""));
        let user = user.split(':').next().unwrap_or(user);
        format!("{user}@{server}")
    }
    bare(a) == bare(b)
}

/// The reaction set the card offers, WhatsApp's in-call set.
const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

/// Diameter of one call action disc.
const CALL_DISC: f32 = 56.0;

/// One labeled call action: a disc with its caption under it,
/// centered in the cell it is given (one column of the action
/// row). The whole column is the click target, and the caption
/// is always visible: a call action never hides its meaning in
/// a hover tooltip. While an action is latched (the `pending`
/// argument, fed from the call's action_pending flag) the disc,
/// its glyph and its caption paint dimmed, so the latch the
/// click handling enforces is visible instead of silently
/// swallowing further clicks.
fn call_action(
    ui: &mut egui::Ui,
    icon: Icon,
    bg: egui::Color32,
    glyph: egui::Color32,
    label: &str,
    t: core::theme::Tokens,
    pending: bool,
) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        // Disc, a 6 px gap, and room for the 12 px caption.
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(CALL_DISC + 16.0, CALL_DISC + 6.0 + 16.0),
            Sense::click(),
        );
        let dim = |c: egui::Color32| {
            egui::Color32::from_rgba_unmultiplied(
                c.r(),
                c.g(),
                c.b(),
                (f32::from(c.a()) * 0.55) as u8,
            )
        };
        // Hover and press step the disc fill through the shared
        // factors, the same endpoints the dock rows use, so a call
        // action answers the pointer like every other control
        // instead of sitting flat until it is clicked.
        let hov = crate::anim::hover_factor(ui, ("call_action", label), response.hovered());
        let press = crate::anim::press_factor(
            ui,
            ("call_action", label),
            response.is_pointer_button_down_on(),
        );
        let base = core::theme::Rgb(bg.r(), bg.g(), bg.b());
        let stepped = if press > 0.001 {
            core::theme::mix(base, core::theme::pressed_step(base), press)
        } else {
            core::theme::mix(base, core::theme::hover_step(base), hov)
        };
        let bg = egui::Color32::from_rgba_unmultiplied(stepped.0, stepped.1, stepped.2, bg.a());
        let (bg, glyph, label_color) = if pending {
            (dim(bg), dim(glyph), dim(rgb(t.text_secondary)))
        } else {
            (bg, glyph, rgb(t.text_secondary))
        };
        let disc_center = egui::Pos2::new(rect.center().x, rect.top() + CALL_DISC / 2.0);
        ui.painter().circle_filled(disc_center, CALL_DISC / 2.0, bg);
        // The keyboard focus ring, in the house widget idiom
        // (1.5 px accent stroke): the click sense makes the
        // disc tab-focusable and egui turns Space/Enter into a
        // click for the focused widget, so the ring is the one
        // piece the discs had to add to be keyboard reachable.
        // It rings outside the disc, on the card's own ground,
        // so it reads on every disc fill.
        if response.has_focus() {
            ui.painter().circle_stroke(
                disc_center,
                CALL_DISC / 2.0 + 3.0,
                egui::Stroke::new(1.5, rgb(t.accent)),
            );
        }
        icons::draw(ui.painter(), icon, disc_center, crate::icons::SIZE_TAB, glyph, bg);
        ui.painter().text(
            egui::Pos2::new(rect.center().x, rect.top() + CALL_DISC + 6.0),
            Align2::CENTER_TOP,
            label,
            egui::FontId::proportional(12.0),
            label_color,
        );
        // The accessibility label: the caption's own text, so
        // a screen reader names the control exactly as the
        // card prints it.
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !pending, label));
        clicked =
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label).clicked();
    });
    clicked
}

impl App {
    /// The mute toggle: flips optimistically with a backup,
    /// armed only when the command actually left: the
    /// backend's CallAudioState confirms it, an error
    /// reverts it, a dead channel produces neither.
    pub(crate) fn toggle_call_mute(&mut self) {
        let staged =
            self.calls.active.as_ref().map(|call| (!call.muted, (call.muted, call.speaker)));
        if let Some((muted, backup)) = staged {
            if self.send_backend_outcome(BackendCommand::SetCallMuted { muted }) {
                if let Some(call) = &mut self.calls.active {
                    // One backup per send, queued in send
                    // order: the backend answers each send in
                    // order, and a second toggle before any
                    // answer must not overwrite the first
                    // send's rollback.
                    call.mute_queue.push(backup.0);
                    call.muted = muted;
                    call.note_control_send(CallControlKind::AudioMute);
                }
            }
        }
    }

    /// The camera toggle: flips optimistically with a
    /// per-send backup queued, the same discipline as the
    /// audio toggles.
    pub(crate) fn toggle_call_video(&mut self) {
        // The flip and its backup arm only when the command
        // actually left: the flips settle only on
        // backend events, which a dead channel never produces.
        let Some(on) = self.calls.active.as_ref().map(|call| !call.video_local) else {
            return;
        };
        if self.send_backend_outcome(BackendCommand::SetCallVideo { on }) {
            if let Some(call) = &mut self.calls.active {
                call.video_queue.push(call.video_local);
                call.video_local = on;
                call.note_control_send(CallControlKind::VideoHand);
            }
        }
    }

    /// The hand-raise toggle, same optimistic discipline.
    pub(crate) fn toggle_call_hand(&mut self) {
        let Some(raised) = self.calls.active.as_ref().map(|call| !call.hand_raised) else {
            return;
        };
        if self.send_backend_outcome(BackendCommand::SetCallHandRaised { raised }) {
            if let Some(call) = &mut self.calls.active {
                call.hand_queue.push(call.hand_raised);
                call.hand_raised = raised;
                call.note_control_send(CallControlKind::VideoHand);
            }
        }
    }

    /// Sends (or clears) my reaction.
    pub(crate) fn send_call_reaction(&mut self, emoji: &str) {
        // The chosen reaction changes only when the command
        // actually left; the backup taken here is
        // what a CallControlFailed answer restores.
        let Some(next) = self.calls.active.as_ref().map(|call| {
            if call.my_reaction.as_deref() == Some(emoji) {
                None
            } else {
                Some(emoji.to_owned())
            }
        }) else {
            return;
        };
        let sent = next.clone().unwrap_or_default();
        if self.send_backend_outcome(BackendCommand::SendCallReaction { emoji: sent }) {
            if let Some(call) = &mut self.calls.active {
                // Every send queues its own backup, the
                // reaction before this send: no backend
                // event confirms a reaction, so a failure
                // answers the oldest queued send in order
                // and restores only when no newer send is
                // still unsettled.
                call.reaction_queue.push(call.my_reaction.clone());
                call.my_reaction = next;
                call.note_control_send(CallControlKind::Reaction);
            }
        }
    }

    /// Admits one waiting user (the pending latch clears when
    /// the next waiting-room snapshot lands).
    pub(crate) fn admit_waiting_user(&mut self, jid: &str) {
        // The latch arms only when the command actually left:
        // it clears on a waiting-room snapshot or
        // a CallControlFailed answer, and a dead channel
        // produces neither.
        if self.send_backend_outcome(BackendCommand::AdmitWaitingUser { jid: jid.to_owned() }) {
            if let Some(call) = &mut self.calls.active {
                call.waiting_queue.push(jid.to_owned());
                call.note_control_send(CallControlKind::WaitingAdmit);
            }
        }
    }

    /// Denies one waiting user.
    pub(crate) fn deny_waiting_user(&mut self, jid: &str) {
        if self.send_backend_outcome(BackendCommand::DenyWaitingUser { jid: jid.to_owned() }) {
            if let Some(call) = &mut self.calls.active {
                call.waiting_queue.push(jid.to_owned());
                call.note_control_send(CallControlKind::WaitingAdmit);
            }
        }
    }

    /// Flips the call's approval requirement. The flip is
    /// not applied locally: the waiting-room snapshot
    /// carries the new value, so the send only registers
    /// as pending, and its failure restores nothing.
    pub(crate) fn toggle_call_approval(&mut self) {
        let enabled = self
            .calls
            .active
            .as_ref()
            .and_then(|c| c.waiting.as_ref())
            .is_some_and(|w| !w.approval_required);
        if self.send_backend_outcome(BackendCommand::SetCallApproval { enabled }) {
            if let Some(call) = &mut self.calls.active {
                call.approval_sent = Some(enabled);
                call.note_control_send(CallControlKind::Approval);
            }
        }
    }

    /// Invites one group member into the call and closes the
    /// picker, but only once the invite has actually left:
    /// a dead channel keeps the picker open, and the send
    /// registers an attribution-only kind so its backend
    /// rejection is spent on itself.
    pub(crate) fn invite_call_participant(&mut self, jid: &str) {
        let invite = BackendCommand::InviteCallParticipant { jid: jid.to_owned() };
        if self.send_backend_outcome(invite) {
            self.calls.invite_open = false;
            if let Some(call) = &mut self.calls.active {
                call.invite_pending_jid = Some(jid.to_owned());
                call.note_control_send(CallControlKind::Invite);
            }
        }
    }

    /// The call overlay: the call card, floating over the
    /// conversation while a call is ringing or live. The card
    /// follows the call-surface standard (section 19): one
    /// center axis, every action a captioned disc, no control
    /// without a real action.
    ///
    /// Layering, chosen deliberately: the card's Area sits at
    /// `Order::Middle`. The conversation and panels paint at
    /// Background/Middle earlier in the frame, so the card
    /// rides above them; every popup that must outrank a call
    /// (the context menus, the confirm modals, the invite
    /// picker window) paints at `Order::Foreground`, so a menu
    /// or a confirmation always opens over the card, never
    /// under it.
    pub(crate) fn draw_call_overlay(&mut self, ctx: &egui::Context) {
        // The ended card carries an explicit Close control;
        // this auto-dismiss is only the backstop that keeps an
        // unread summary from stranding on screen, set long
        // enough to read the facts and use the actions.
        let dismiss = self.calls.active.as_ref().is_some_and(|call| {
            call.phase == CallUiPhase::Ended
                && call.ended_at.is_some_and(|at| at.elapsed().as_secs() >= 20)
        });
        if dismiss {
            self.dismiss_call_card();
            return;
        }
        let Some(call) = self.calls.active.clone() else {
            return;
        };
        let t = self.shell.tokens;
        let mut action: Option<String> = None;
        let media_stage = self.calls.media.stage_texture.clone();
        let media_preview = self.calls.media.preview_texture.clone();
        let sharing_jid = call.participants.iter().find(|p| p.sharing).map(|p| p.jid.clone());
        let window = ctx.content_rect();
        // The ended summary always floats: the stage exists to
        // watch a live call, and a summary stretched across the
        // window would only scatter its few facts.
        let mut expanded = self.calls.media.view.expanded && call.phase != CallUiPhase::Ended;
        // Escape leaves the stage for the floating card. In
        // floating mode Escape does nothing to the call: ending
        // a call from a stray Escape is a footgun, so the End
        // disc stays the only terminator besides the peer.
        if expanded && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            expanded = false;
            self.calls.media.view.expanded = false;
        }
        let card_offset = if expanded { Vec2::ZERO } else { self.calls.media.view.offset };
        // Drag deltas the header strip reports this frame,
        // applied to the stored offset once the Area closes.
        let mut drag_delta = Vec2::ZERO;
        let area = Area::new(Id::unique("call_overlay"))
            .order(egui::Order::Middle)
            .anchor(Align2::CENTER_CENTER, card_offset)
            .show(ctx, |ui| {
                crate::theme::glass_frame(t, crate::theme::RADIUS_PANEL)
                    .fill(rgb(t.bg_panel))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        if expanded {
                            ui.set_width(call_card_width(window.width(), true));
                            ui.set_min_height((window.height() - 88.0).max(0.0));
                        } else {
                            ui.set_width(call_card_width(window.width(), false));
                        }
                        ui.vertical_centered(|ui| {
                            // The expand/shrink control, at
                            // the card's top-right corner: it
                            // toggles between the floating card
                            // and the in-app stage. The ended
                            // summary has no stage to offer, so
                            // it is not drawn there.
                            if call.phase != CallUiPhase::Ended {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                                    if expand_toggle(ui, expanded, t) {
                                        action = Some("expand_toggle".to_owned());
                                    }
                                });
                                ui.add_space(SP_2);
                            }
                            // The video stage: the remote
                            // picture, with the local preview
                            // in its corner and a caption chip
                            // naming who is on it.
                            let stage_on = call.phase != CallUiPhase::Incoming
                                && call.phase != CallUiPhase::Ended
                                && (call.video
                                    || call.video_remote
                                    || media_stage.is_some()
                                    || media_preview.is_some());
                            // A group card also carries the
                            // roster and the waiting room; the
                            // stage shrinks so the whole card
                            // still fits the window.
                            let sections_on = call.group
                                && (!call.participants.is_empty() || call.waiting.is_some());
                            let mut stage_alloc_h = 0.0;
                            if stage_on {
                                let (sw, sh) = self.calls.media.stage_size;
                                let (width, height) = if expanded {
                                    // The stage takes the height
                                    // the rest of the card leaves
                                    // in the window, at the
                                    // frame's true aspect: fit the
                                    // frame inside the available
                                    // box, never crop or stretch
                                    // it. Before the first frame
                                    // lands there is no aspect to
                                    // honor, so the box itself is
                                    // the placeholder's shape.
                                    let avail_w = ui.available_width();
                                    let avail_h = (window.height()
                                        - stage_chrome_height(&call, sections_on))
                                    .max(0.0);
                                    if sw > 0 && sh > 0 {
                                        fit_stage(sw as f32, sh as f32, avail_w, avail_h)
                                    } else {
                                        (avail_w, avail_h.min(avail_w))
                                    }
                                } else {
                                    let width = ui.available_width();
                                    let height = match media_stage {
                                        Some(ref _tex) => {
                                            if sw > 0 {
                                                let (floor, cap) = if sections_on {
                                                    (80.0, 96.0)
                                                } else {
                                                    (110.0, 224.0)
                                                };
                                                (width * sh as f32 / sw as f32).clamp(floor, cap)
                                            } else {
                                                168.0
                                            }
                                        }
                                        None => {
                                            if sections_on {
                                                96.0
                                            } else {
                                                168.0
                                            }
                                        }
                                    };
                                    // The aspect height is
                                    // capped by what the
                                    // window leaves after the
                                    // card's chrome: a portrait
                                    // frame's natural height
                                    // otherwise spans the card
                                    // past both window edges.
                                    let height = height.min(
                                        (window.height() - stage_chrome_height(&call, sections_on))
                                            .max(0.0),
                                    );
                                    (width, height)
                                };
                                stage_alloc_h = height;
                                // The stage's clicks are call
                                // interactions, never a drag: a
                                // double-click toggles the stage
                                // presentation, and the drag
                                // sense lives only on the header
                                // strip below.
                                let (rect, stage_resp) = ui
                                    .allocate_exact_size(Vec2::new(width, height), Sense::click());
                                if stage_resp.double_clicked() {
                                    action = Some("expand_toggle".to_owned());
                                }
                                ui.painter().rect_filled(rect, 12.0, rgb(t.bg_panel_alt));
                                if let Some(ref tex) = media_stage {
                                    ui.painter().image(
                                        tex.id(),
                                        rect,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                } else if rect.width() >= icons::SIZE_DISPLAY
                                    && rect.height() >= icons::SIZE_DISPLAY
                                {
                                    // The placeholder glyph
                                    // paints only when the
                                    // stage can contain it:
                                    // centered on a stage the
                                    // cap shrank below
                                    // its fixed size, it would
                                    // paint above the stage,
                                    // over the card.
                                    icons::draw(
                                        ui.painter(),
                                        Icon::Videocam,
                                        rect.center(),
                                        icons::SIZE_DISPLAY,
                                        rgb(t.text_faint),
                                        rgb(t.bg_panel_alt),
                                    );
                                }
                                // The local preview tile. It
                                // paints only when the stage
                                // can contain it: the
                                // cap can shrink the stage
                                // below the tile's fixed size,
                                // and an unguarded tile would
                                // paint above the stage, over
                                // the card and window edge.
                                if let Some(ref tex) = media_preview {
                                    if rect.width() >= 96.0 && rect.height() >= 70.0 {
                                        let tile = egui::Rect::from_min_size(
                                            egui::pos2(rect.max.x - 96.0, rect.max.y - 70.0),
                                            Vec2::new(88.0, 62.0),
                                        );
                                        ui.painter().image(
                                            tex.id(),
                                            tile,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                        ui.painter().rect_stroke(
                                            tile,
                                            8.0,
                                            egui::Stroke::new(
                                                1.0,
                                                egui::Color32::from_white_alpha(70),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                }
                                // The stage caption: who is
                                // sharing, or whose picture
                                // this is in a group call.
                                let caption = if let Some(jid) = &sharing_jid {
                                    Some(format!(
                                        "{} {}",
                                        self.call_participant_name(&call, jid),
                                        crate::i18n::t("call.is_sharing_screen"),
                                    ))
                                } else if call.group {
                                    call.stage_sender
                                        .as_ref()
                                        .map(|jid| self.call_participant_name(&call, jid))
                                } else {
                                    None
                                };
                                if let Some(caption) = caption {
                                    let galley = ui.painter().layout_no_wrap(
                                        caption,
                                        egui::FontId::proportional(12.0),
                                        egui::Color32::WHITE,
                                    );
                                    let chip = egui::Rect::from_min_size(
                                        egui::pos2(
                                            rect.min.x + 8.0,
                                            rect.max.y - galley.size().y - 14.0,
                                        ),
                                        galley.size() + Vec2::new(14.0, 6.0),
                                    );
                                    // The chip paints only
                                    // when the stage contains
                                    // it: anchored to the
                                    // stage's bottom, on a
                                    // stage shrunk to zero
                                    // height it would sit
                                    // entirely above the
                                    // stage.
                                    if rect.contains_rect(chip) {
                                        ui.painter().rect_filled(
                                            chip,
                                            8.0,
                                            egui::Color32::from_black_alpha(140),
                                        );
                                        ui.painter().galley(
                                            chip.min + Vec2::new(7.0, 3.0),
                                            galley,
                                            egui::Color32::WHITE,
                                        );
                                    }
                                }
                                ui.add_space(SP_3);
                            }
                            // The peer identity, on the shared
                            // chat avatar dispatch (section
                            // 20): a 1:1 call shows its chat, a
                            // group call its group, a link call
                            // the silhouette. With the roster
                            // sections on, the stage already
                            // carries the picture and the avatar
                            // gives its height back so the card
                            // fits the window.
                            // The header strip (avatar, title,
                            // status) is the card's drag handle:
                            // dragging any of its elements moves
                            // the floating card, so a live call
                            // can be parked in a corner while the
                            // conversation stays usable. In stage
                            // mode the card is pinned to the
                            // window and the strip drags nothing.
                            let radius = if stage_on { 20.0 } else { 32.0 };
                            if !sections_on {
                                let (rect, resp) = ui
                                    .allocate_exact_size(Vec2::splat(radius * 2.0), Sense::drag());
                                if !expanded && resp.dragged() {
                                    drag_delta += resp.drag_delta();
                                }
                                let center = rect.center();
                                match self
                                    .chatlist
                                    .chats
                                    .iter()
                                    .find(|c| c.id == call.chat_id)
                                    .cloned()
                                {
                                    Some(chat) => {
                                        let photo = self.chat_avatar_photo(ui.ctx(), &chat);
                                        crate::widgets::paint_chat_avatar_photo(
                                            ui.painter(),
                                            center,
                                            radius,
                                            &chat,
                                            photo,
                                        );
                                    }
                                    None => crate::widgets::paint_avatar_unnamed(
                                        ui.painter(),
                                        center,
                                        radius,
                                        call.group,
                                        (call.chat_id % 251) as u8,
                                    ),
                                }
                            }
                            ui.add_space(SP_2);
                            let title_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&call.title)
                                        .font(crate::theme::semibold(19.0))
                                        .color(rgb(t.text_primary)),
                                )
                                .sense(Sense::drag()),
                            );
                            if !expanded && title_resp.dragged() {
                                drag_delta += title_resp.drag_delta();
                            }
                            ui.add_space(2.0);
                            let status_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(call.status_line())
                                        .size(12.0)
                                        .color(rgb(t.text_secondary)),
                                )
                                .sense(Sense::drag()),
                            );
                            if !expanded && status_resp.dragged() {
                                drag_delta += status_resp.drag_delta();
                            }
                            if let Some(note) = &call.video_note {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(note).size(12.0).color(rgb(t.text_secondary)),
                                );
                            }
                            // The roster and the waiting
                            // room are the card's only
                            // unbounded sections: they scroll
                            // inside the height the window
                            // leaves after the card's fixed
                            // chrome (the same accounting
                            // the expanded stage sizes by),
                            // so the actions stay on screen
                            // at any window height. At
                            // ordinary heights the budget
                            // exceeds the sections' natural
                            // height and nothing changes.
                            let sections_budget = if call.phase == CallUiPhase::Ended {
                                f32::INFINITY
                            } else {
                                // No floor: a floor spends
                                // height the window may not
                                // have left after the stage
                                // and the fixed chrome, and
                                // the card then paints past
                                // the window's edge.
                                (window.height()
                                    - stage_chrome_height(&call, sections_on)
                                    - stage_alloc_h
                                    + call_sections_height(&call))
                                .max(0.0)
                            };
                            egui::ScrollArea::vertical()
                                .id_salt("call_sections")
                                .max_height(sections_budget)
                                .auto_shrink([true, true])
                                .show(ui, |ui| {
                                    // The roster strip: group
                                    // and link calls past the
                                    // ringing phase.
                                    if call.group
                                        && !call.participants.is_empty()
                                        && call.phase != CallUiPhase::Incoming
                                        && call.phase != CallUiPhase::Ended
                                    {
                                        ui.add_space(SP_SECTION);
                                        let shown = call.participants.len().min(6);
                                        for participant in call.participants.iter().take(shown) {
                                            self.draw_call_participant_row(
                                                ui,
                                                &call,
                                                participant,
                                                t,
                                            );
                                        }
                                        if call.participants.len() > shown {
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "+{} {}",
                                                        call.participants.len() - shown,
                                                        crate::i18n::t("call.more_people"),
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_faint)),
                                                );
                                            });
                                        }
                                    }
                                    // The waiting room, for
                                    // the host, while the call
                                    // is live.
                                    if call.phase != CallUiPhase::Ended {
                                        if let Some(waiting) = &call.waiting {
                                            if waiting.is_admin {
                                                if !waiting.users.is_empty() {
                                                    ui.add_space(SP_SECTION);
                                                    ui.vertical_centered(|ui| {
                                                        ui.label(
                                                            RichText::new(crate::i18n::t(
                                                                "call.waiting_room",
                                                            ))
                                                            .size(12.0)
                                                            .strong()
                                                            .color(rgb(t.text_secondary)),
                                                        );
                                                    });
                                                    for user in &waiting.users {
                                                        let name = user
                                                            .phone
                                                            .clone()
                                                            .unwrap_or_else(|| {
                                                                self.call_participant_name(
                                                                    &call, &user.jid,
                                                                )
                                                            });
                                                        ui.add_space(SP_2);
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(name)
                                                                    .size(12.0)
                                                                    .color(rgb(t.text_primary)),
                                                            );
                                                            let pending = call
                                                                .waiting_queue
                                                                .iter()
                                                                .any(|queued| queued == &user.jid);
                                                            if !pending {
                                                                if crate::widgets::button(
                                                                    ui,
                                                                    t,
                                                                    &crate::i18n::t("call.admit"),
                                                                    crate::widgets::Btn::Primary,
                                                                )
                                                                .clicked()
                                                                {
                                                                    action = Some(format!(
                                                                        "admit:{}",
                                                                        user.jid
                                                                    ));
                                                                }
                                                                if crate::widgets::button(
                                                                    ui,
                                                                    t,
                                                                    &crate::i18n::t("call.deny"),
                                                                    crate::widgets::Btn::Secondary,
                                                                )
                                                                .clicked()
                                                                {
                                                                    action = Some(format!(
                                                                        "deny:{}",
                                                                        user.jid
                                                                    ));
                                                                }
                                                            }
                                                        });
                                                    }
                                                }
                                                // The approval switch:
                                                // hosts decide whether
                                                // joining needs them at
                                                // all.
                                                ui.add_space(SP_3);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(crate::i18n::t(
                                                            "call.require_approval",
                                                        ))
                                                        .size(12.0)
                                                        .color(rgb(t.text_primary)),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            let mut approval =
                                                                waiting.approval_required;
                                                            crate::widgets::switch(
                                                                ui,
                                                                &mut approval,
                                                                t,
                                                            );
                                                            if approval != waiting.approval_required
                                                            {
                                                                action =
                                                                    Some("approval".to_owned());
                                                            }
                                                        },
                                                    );
                                                });
                                            }
                                        }
                                    }
                                });
                            // The area advances the parent
                            // by its height plus the item
                            // spacing; that extra advance is
                            // not part of the card's layout,
                            // so it is handed back
                            // here. (Zeroing the spacing
                            // instead would leak into the
                            // area's own rows.)
                            ui.add_space(-ui.spacing().item_spacing.y);
                            // The reaction row, while the call
                            // is live.
                            if call.phase == CallUiPhase::Active {
                                ui.add_space(SP_SECTION);
                                ui.horizontal(|ui| {
                                    ui.add_space(18.0);
                                    for emoji in REACTIONS {
                                        let mine = call.my_reaction.as_deref() == Some(emoji);
                                        let mut button = egui::Button::new(
                                            RichText::new(emoji).size(crate::theme::TEXT_HEADING),
                                        )
                                        .corner_radius(18.0);
                                        button = if mine {
                                            button.fill(rgb(t.bg_panel_alt))
                                        } else {
                                            button.frame(false)
                                        };
                                        if ui.add(button).clicked() {
                                            action = Some(format!("react:{emoji}"));
                                        }
                                    }
                                });
                            }
                            if call.phase != CallUiPhase::Ended {
                                ui.add_space(SP_SECTION);
                            }
                            // The actions, on the one center
                            // axis: even columns of labeled
                            // discs (section 19). Decline and
                            // End wear the danger fill, Accept
                            // the accent, and a toggle that is
                            // on wears the accent too.
                            match call.phase {
                                CallUiPhase::Incoming => {
                                    ui.columns(2, |cols| {
                                        if call_action(
                                            &mut cols[0],
                                            Icon::CallEnd,
                                            rgb(t.danger),
                                            rgb(t.on_danger()),
                                            &crate::i18n::t("call.decline"),
                                            t,
                                            call.action_pending,
                                        ) {
                                            action = Some("reject".to_owned());
                                        }
                                        if call_action(
                                            &mut cols[1],
                                            Icon::Phone,
                                            rgb(t.accent),
                                            rgb(t.on_accent()),
                                            &crate::i18n::t("call.accept"),
                                            t,
                                            call.action_pending,
                                        ) {
                                            action = Some("accept".to_owned());
                                        }
                                    });
                                }
                                CallUiPhase::Ended => {
                                    // The call-ended summary: the
                                    // facts the call leaves behind,
                                    // read from the same flags the
                                    // history record is built from,
                                    // so the card and the Calls log
                                    // always tell the same story.
                                    ui.add_space(SP_SECTION);
                                    ended_summary(ui, &call, t);
                                    // The backend's reason, when
                                    // it gave one, closes the
                                    // summary: it explains the
                                    // facts above it.
                                    if let Some(reason) = &call.reason {
                                        ui.add_space(SP_3);
                                        ui.label(
                                            RichText::new(reason)
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                    }
                                    ui.add_space(SP_SECTION);
                                    // Call back and Open chat act
                                    // on the call's own chat, so a
                                    // call-link call (no chat
                                    // behind it) offers neither.
                                    if !call.link && call.chat_id != 0 {
                                        if crate::widgets::button(
                                            ui,
                                            t,
                                            &crate::i18n::t("calls.call_back"),
                                            crate::widgets::Btn::Primary,
                                        )
                                        .clicked()
                                        {
                                            action = Some("callback".to_owned());
                                        }
                                        ui.add_space(SP_2);
                                        if crate::widgets::button(
                                            ui,
                                            t,
                                            &crate::i18n::t("call.open_chat"),
                                            crate::widgets::Btn::Secondary,
                                        )
                                        .clicked()
                                        {
                                            action = Some("open_chat".to_owned());
                                        }
                                        ui.add_space(SP_2);
                                    }
                                    if crate::widgets::button(
                                        ui,
                                        t,
                                        &crate::i18n::t("common.close"),
                                        crate::widgets::Btn::Secondary,
                                    )
                                    .clicked()
                                    {
                                        action = Some("close".to_owned());
                                    }
                                }
                                _ => {
                                    // Windows has no camera capture
                                    // (the camera crate is a no-op
                                    // there), so the grid is 3 columns
                                    // and the video toggle is not
                                    // offered; other platforms keep 4.
                                    let ncols = if cfg!(target_os = "windows") { 3 } else { 4 };
                                    let end_col = if cfg!(target_os = "windows") { 2 } else { 3 };
                                    ui.columns(ncols, |cols| {
                                        let mute_icon =
                                            if call.muted { Icon::MicOff } else { Icon::Mic };
                                        if call_action(
                                            &mut cols[0],
                                            mute_icon,
                                            rgb(t.bg_panel_alt),
                                            rgb(t.text_primary),
                                            &crate::i18n::t(if call.muted {
                                                "common.unmute"
                                            } else {
                                                "common.mute"
                                            }),
                                            t,
                                            call.action_pending,
                                        ) {
                                            action = Some("mute".to_owned());
                                        }
                                        // The speaker toggle wears
                                        // the accent while it is on,
                                        // so its state reads at a
                                        // glance, not only from its
                                        // glyph.
                                        let (speaker_bg, speaker_glyph) = if call.speaker {
                                            (rgb(t.accent), rgb(t.on_accent()))
                                        } else {
                                            (rgb(t.bg_panel_alt), rgb(t.text_primary))
                                        };
                                        if call_action(
                                            &mut cols[1],
                                            Icon::VolumeUp,
                                            speaker_bg,
                                            speaker_glyph,
                                            &crate::i18n::t("call.speaker"),
                                            t,
                                            call.action_pending,
                                        ) {
                                            action = Some("speaker".to_owned());
                                        }
                                        // Windows has no camera
                                        // capture, so no video toggle
                                        // is offered: the toggle would
                                        // promise a camera that can
                                        // never open. A video call on
                                        // Windows stays receive-only
                                        // (see the camera note under
                                        // the status line).
                                        #[cfg(not(target_os = "windows"))]
                                        {
                                            let (video_bg, video_glyph) = if call.video_local {
                                                (rgb(t.accent), rgb(t.on_accent()))
                                            } else {
                                                (rgb(t.bg_panel_alt), rgb(t.text_primary))
                                            };
                                            if call_action(
                                                &mut cols[2],
                                                if call.video_local {
                                                    Icon::Videocam
                                                } else {
                                                    Icon::VideocamOff
                                                },
                                                video_bg,
                                                video_glyph,
                                                &crate::i18n::t("call.video"),
                                                t,
                                                call.action_pending,
                                            ) {
                                                action = Some("video".to_owned());
                                            }
                                        }
                                        if call_action(
                                            &mut cols[end_col],
                                            Icon::CallEnd,
                                            rgb(t.danger),
                                            rgb(t.on_danger()),
                                            &crate::i18n::t("call.end"),
                                            t,
                                            call.action_pending,
                                        ) {
                                            action = Some("end".to_owned());
                                        }
                                    });
                                    if call.group
                                        && (call.phase == CallUiPhase::Connecting
                                            || call.phase == CallUiPhase::Active)
                                    {
                                        ui.add_space(SP_2);
                                        ui.columns(2, |cols| {
                                            let (hand_bg, hand_glyph) = if call.hand_raised {
                                                (rgb(t.accent), rgb(t.on_accent()))
                                            } else {
                                                (rgb(t.bg_panel_alt), rgb(t.text_primary))
                                            };
                                            if call_action(
                                                &mut cols[0],
                                                Icon::BackHand,
                                                hand_bg,
                                                hand_glyph,
                                                &crate::i18n::t(if call.hand_raised {
                                                    "call.lower_hand"
                                                } else {
                                                    "call.raise_hand"
                                                }),
                                                t,
                                                call.action_pending,
                                            ) {
                                                action = Some("hand".to_owned());
                                            }
                                            if call_action(
                                                &mut cols[1],
                                                Icon::GroupAdd,
                                                rgb(t.bg_panel_alt),
                                                rgb(t.text_primary),
                                                &crate::i18n::t("call.add_people"),
                                                t,
                                                call.action_pending,
                                            ) {
                                                action = Some("invite".to_owned());
                                            }
                                        });
                                    }
                                }
                            }
                        });
                    });
            });
        // Settle the card's presentation state for the next
        // frame: fold in this frame's header drag, then clamp
        // the offset against the card's real size so no drag
        // (and no window shrink) can park the card fully
        // off-window.
        if !expanded {
            let view = &mut self.calls.media.view;
            view.offset =
                clamp_card_offset(view.offset + drag_delta, area.response.rect.size(), window);
        }
        match action.as_deref() {
            Some("expand_toggle") => {
                self.calls.media.view.expanded = !self.calls.media.view.expanded;
            }
            Some("callback") => {
                // Acting dismisses the summary: clear the ended
                // card first, then start the new call on the
                // chat this call belonged to, with its kind.
                let (chat_id, video, group) = (call.chat_id, call.video, call.group);
                self.calls.active = None;
                self.calls.media = CallMediaState::default();
                self.calls.invite_open = false;
                if chat_id != 0 {
                    self.select_chat_now(chat_id);
                    if group {
                        self.start_group_call_kind(video);
                    } else {
                        self.start_call_kind(video);
                    }
                }
            }
            Some("open_chat") => {
                let chat_id = call.chat_id;
                self.calls.active = None;
                self.calls.media = CallMediaState::default();
                self.calls.invite_open = false;
                if chat_id != 0 {
                    self.select_chat_now(chat_id);
                }
            }
            Some("accept") => self.accept_active_call(),
            Some("reject") => self.reject_active_call(),
            Some("end") => self.end_active_call(),
            Some("mute") => self.toggle_call_mute(),
            Some("speaker") => {
                let staged = self
                    .calls
                    .active
                    .as_ref()
                    .map(|call| (!call.speaker, (call.muted, call.speaker)));
                if let Some((speaker, backup)) = staged {
                    if self.send_backend_outcome(BackendCommand::SetCallSpeaker { speaker }) {
                        if let Some(call) = &mut self.calls.active {
                            call.speaker_queue.push(backup.1);
                            call.speaker = speaker;
                            call.note_control_send(CallControlKind::AudioSpeaker);
                        }
                    }
                }
            }
            Some("close") => self.dismiss_call_card(),
            Some("video") => self.toggle_call_video(),
            Some("hand") => self.toggle_call_hand(),
            Some("invite") => {
                self.calls.invite_open = true;
                self.ensure_call_members();
            }
            Some("approval") => self.toggle_call_approval(),
            Some(other) => {
                if let Some(jid) = other.strip_prefix("admit:") {
                    self.admit_waiting_user(jid);
                } else if let Some(jid) = other.strip_prefix("deny:") {
                    self.deny_waiting_user(jid);
                } else if let Some(emoji) = other.strip_prefix("react:") {
                    let emoji = emoji.to_owned();
                    self.send_call_reaction(&emoji);
                }
            }
            None => {}
        }
    }

    /// One roster row: avatar, name, and the participant's
    /// live marks (reaction, raised hand, screen share, and a
    /// state word while they are not connected yet).
    fn draw_call_participant_row(
        &mut self,
        ui: &mut egui::Ui,
        call: &CallUi,
        participant: &backend::CallParticipant,
        t: core::theme::Tokens,
    ) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            let center = rect.center();
            let participant_name = self.call_participant_name(call, &participant.jid);
            match self
                .chatlist
                .chats
                .iter()
                .find(|c| self.live_jid(c.id).as_deref() == Some(participant.jid.as_str()))
                .cloned()
            {
                Some(chat) => {
                    let photo = self.chat_avatar_photo(ui.ctx(), &chat);
                    crate::widgets::paint_chat_avatar_photo(
                        ui.painter(),
                        center,
                        12.0,
                        &chat,
                        photo,
                    );
                }
                None => crate::widgets::paint_person_avatar(
                    ui.painter(),
                    center,
                    12.0,
                    &participant_name,
                    (crate::live::jid_id(&participant.jid) % 251) as u8,
                ),
            }
            ui.add_space(SP_2);
            ui.label(RichText::new(participant_name).size(15.0).color(rgb(t.text_primary)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if participant.state != "connected" {
                    ui.label(RichText::new(&participant.state).size(12.0).color(rgb(t.text_faint)));
                }
                if participant.sharing {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                    icons::draw(
                        ui.painter(),
                        Icon::ScreenShare,
                        rect.center(),
                        icons::SIZE_BADGE,
                        rgb(t.accent),
                        rgb(t.bg_panel),
                    );
                }
                if participant.hand_raised {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                    icons::draw(
                        ui.painter(),
                        Icon::BackHand,
                        rect.center(),
                        icons::SIZE_BADGE,
                        rgb(t.accent),
                        rgb(t.bg_panel),
                    );
                }
                if let Some(emoji) = call.reactions.get(&participant.jid) {
                    ui.label(RichText::new(emoji).size(crate::theme::TEXT_BODY));
                }
            });
        });
        ui.add_space(2.0);
    }

    /// Fetches the call chat's member list when the invite
    /// picker needs it and it is not on hand, the same
    /// fetch-once discipline as the profile panel.
    pub(crate) fn ensure_call_members(&mut self) {
        let Some(call) = &self.calls.active else {
            return;
        };
        let chat_id = call.chat_id;
        if self.panels.groups.live_members.contains_key(&chat_id)
            || self.panels.groups.members_requested.contains(&chat_id)
        {
            return;
        }
        if let Some(jid) = self.live_jid(chat_id) {
            // The fetch-once mark stands only when the command
            // actually left: a
            // dead channel would otherwise strand the mark and
            // refuse every later retry.
            if self.send_backend_outcome(BackendCommand::FetchGroupMembers { chat_jid: jid }) {
                self.panels.groups.members_requested.insert(chat_id);
            }
        }
    }

    /// The Add people picker: the call group's members who
    /// are not in the call yet. Picking one invites them.
    pub(crate) fn draw_invite_picker(&mut self, ctx: &egui::Context) {
        if !self.calls.invite_open {
            return;
        }
        let Some(call) = self.calls.active.clone() else {
            self.calls.invite_open = false;
            return;
        };
        let t = self.shell.tokens;
        let mut close = false;
        let mut invite: Option<String> = None;
        egui::Window::new(crate::i18n::t("call.add_people"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(320.0, 380.0))
            .frame(crate::theme::popup_frame(t))
            .show(ctx, |ui| {
                // Title row in the converged modal anatomy:
                // title at the body step, shared icon close at
                // the right edge, replacing the old text Close
                // button at the dialog's foot.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("call.add_people"))
                            .font(crate::theme::semibold(15.0))
                            .color(rgb(t.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::icon_button(
                            ui,
                            t,
                            crate::icons::Icon::X,
                            28.0,
                            &crate::i18n::t("common.close"),
                            None,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(SP_2);
                match self.panels.groups.live_members.get(&call.chat_id) {
                    Some(members) => {
                        let in_call: std::collections::HashSet<&str> =
                            call.participants.iter().map(|p| p.jid.as_str()).collect();
                        let rows: Vec<&crate::state::MemberRow> = members
                            .iter()
                            .filter(|m| !in_call.contains(m.address.as_str()))
                            .collect();
                        if rows.is_empty() {
                            ui.label(
                                RichText::new(crate::i18n::t("call.everyone_here"))
                                    .size(12.0)
                                    .color(rgb(t.text_secondary)),
                            );
                        }
                        crate::widgets::show_scroll_area(
                            ui,
                            "call_members",
                            egui::ScrollArea::vertical().max_height(280.0),
                            |ui| {
                                for member in rows {
                                    let (rect, response) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 44.0),
                                        Sense::click(),
                                    );
                                    let hov = crate::anim::hover_factor(
                                        ui,
                                        ("call_invite_row", member.address.as_str()),
                                        response.hovered(),
                                    );
                                    let press = crate::anim::press_factor(
                                        ui,
                                        ("call_invite_row", member.address.as_str()),
                                        response.is_pointer_button_down_on(),
                                    );
                                    if hov > 0.001 {
                                        ui.painter().rect_filled(
                                            rect,
                                            crate::theme::RADIUS_MICRO,
                                            crate::theme::glass_wash(
                                                t,
                                                t.bg_panel_alt,
                                                (hov * 115.0) as u8,
                                            ),
                                        );
                                    }
                                    if press > 0.001 {
                                        ui.painter().rect_filled(
                                            rect,
                                            crate::theme::RADIUS_MICRO,
                                            crate::theme::glass_wash(
                                                t,
                                                t.bg_panel_alt,
                                                (press * 170.0) as u8,
                                            ),
                                        );
                                    }
                                    let center = egui::pos2(rect.min.x + 22.0, rect.center().y);
                                    crate::widgets::paint_person_avatar(
                                        ui.painter(),
                                        center,
                                        14.0,
                                        &member.label,
                                        (crate::live::jid_id(&member.address) % 251) as u8,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 44.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        &member.label,
                                        egui::FontId::proportional(15.0),
                                        rgb(t.text_primary),
                                    );
                                    if response.clicked() {
                                        invite = Some(member.address.clone());
                                    }
                                }
                            },
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new(crate::i18n::t("call.loading_members"))
                                .size(12.0)
                                .color(rgb(t.text_secondary)),
                        );
                    }
                }
            });
        if let Some(jid) = invite {
            self.invite_call_participant(&jid);
        }
        if close {
            self.calls.invite_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        call_card_width, clamp_card_offset, fit_stage, format_duration, CallOutcome, CallShape,
        CallUi, CallUiPhase,
    };
    use eframe::egui::{Pos2, Rect, Vec2};

    #[test]
    fn call_card_width_stays_inside_the_minimum_window() {
        // The frame adds 20 px of margin per side: at the
        // 320-logical minimum window the content keeps 280
        // and the whole card stays on screen in both modes.
        assert_eq!(call_card_width(320.0, false), 280.0);
        assert_eq!(call_card_width(320.0, true), 280.0);
        // Roomy windows keep the established widths exactly.
        assert_eq!(call_card_width(1440.0, false), 336.0);
        assert_eq!(call_card_width(1440.0, true), 1352.0);
    }

    #[test]
    fn durations_format_like_a_call_timer() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3599), "59:59");
        assert_eq!(format_duration(3661), "1:01:01");
    }

    /// A call in its ended state with the given answer flags,
    /// for the outcome-derivation pins.
    fn ended_call(
        outgoing: bool,
        connected: bool,
        declined: bool,
        ended_elsewhere: bool,
    ) -> CallUi {
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Peer".to_owned(),
            false,
            CallUiPhase::Ended,
            CallShape { outgoing, group: false, link: false },
        );
        call.connected = connected;
        call.declined = declined;
        call.ended_elsewhere = ended_elsewhere;
        call
    }

    #[test]
    fn outcome_connected_whenever_the_call_reached_active() {
        // Connected outranks every other flag: a call that was
        // answered elsewhere after connecting here still has a
        // duration, and a declined flag set after an accept
        // (the F18 latch race) cannot rewrite it.
        assert_eq!(ended_call(false, true, false, false).outcome(), CallOutcome::Connected);
        assert_eq!(ended_call(true, true, false, false).outcome(), CallOutcome::Connected);
        assert_eq!(ended_call(false, true, true, true).outcome(), CallOutcome::Connected);
    }

    #[test]
    fn outcome_declined_and_answered_elsewhere_are_answers() {
        assert_eq!(ended_call(false, false, true, false).outcome(), CallOutcome::Declined);
        assert_eq!(ended_call(false, false, false, true).outcome(), CallOutcome::AnsweredElsewhere);
        // A local decline and an elsewhere answer are both
        // answers, never missed calls.
        assert_eq!(ended_call(false, false, true, true).outcome(), CallOutcome::Declined);
    }

    #[test]
    fn outcome_missed_is_incoming_and_unanswered_only() {
        assert_eq!(ended_call(false, false, false, false).outcome(), CallOutcome::Missed);
        assert_eq!(ended_call(true, false, false, false).outcome(), CallOutcome::NoAnswer);
    }

    #[test]
    fn history_record_missed_flag_matches_the_outcome() {
        // The summary and the Calls log read one derivation:
        // the record's missed flag is set exactly for the
        // Missed outcome, across the flag combinations.
        for outgoing in [false, true] {
            for connected in [false, true] {
                for declined in [false, true] {
                    for elsewhere in [false, true] {
                        let call = ended_call(outgoing, connected, declined, elsewhere);
                        let record = call.history_record("peer@s.whatsapp.net", 42);
                        assert_eq!(record.missed, call.outcome() == CallOutcome::Missed);
                        // Duration is kept only for a connected
                        // call, whichever other flags are set.
                        assert_eq!(record.duration_secs, if connected { 42 } else { 0 });
                    }
                }
            }
        }
    }

    #[test]
    fn card_offset_clamp_keeps_a_grabbable_slice_on_screen() {
        let window = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let card = Vec2::new(376.0, 500.0);
        // A modest drag passes through untouched.
        assert_eq!(
            clamp_card_offset(Vec2::new(100.0, -50.0), card, window),
            Vec2::new(100.0, -50.0)
        );
        // A wild drag stops with 64 px of card still inside on
        // the axis it was dragged along.
        let clamped = clamp_card_offset(Vec2::new(5000.0, -5000.0), card, window);
        assert_eq!(clamped, Vec2::new(724.0, -586.0));
    }

    #[test]
    fn stage_fit_keeps_the_frame_whole_at_its_aspect() {
        // A landscape frame in a tall box is width-bound.
        assert_eq!(fit_stage(1280.0, 720.0, 800.0, 600.0), (800.0, 450.0));
        // A portrait frame in a wide box is height-bound.
        let (w, h) = fit_stage(720.0, 1280.0, 1200.0, 500.0);
        assert!((h - 500.0).abs() < 0.01 && (w - 281.25).abs() < 0.01);
    }

    /// Paints a staged group call (Active, voice, the
    /// roster at its six-row cap) at the given window
    /// size and returns the frame's lowest painted point
    /// and the action discs' centers.
    fn paint_group_call(width: f32, height: f32) -> (f32, Vec<(f32, f32)>, f32) {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            false,
            CallUiPhase::Active,
            CallShape { outgoing: true, group: true, link: false },
        );
        call.participants = (0..6)
            .map(|i| backend::CallParticipant {
                jid: format!("100{i}@s.whatsapp.net"),
                state: "connected".to_owned(),
                hand_raised: false,
                sharing: false,
            })
            .collect();
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(width, height),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            // No renderer will ever apply this frame's
            // texture deltas; clear them so dropping the
            // output is quiet.
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut max_bottom = 0.0_f32;
        let mut text_bottom = 0.0_f32;
        let mut discs = Vec::new();
        for clipped in &out.shapes {
            if let eframe::egui::Shape::Text(_) = &clipped.shape {
                text_bottom = text_bottom.max(clipped.shape.visual_bounding_rect().bottom());
            }
            // What reaches the screen is the shape cut by
            // its clip rect: the overlay's backdrop bleeds
            // past the window on purpose and is clipped back
            // to it, so the unclipped bounds would charge
            // the card for paint that never lands.
            let painted = clipped.shape.visual_bounding_rect().intersect(clipped.clip_rect);
            max_bottom = max_bottom.max(painted.bottom());
            if let eframe::egui::Shape::Circle(circle) = &clipped.shape {
                if (circle.radius - 28.0).abs() < 0.5 {
                    discs.push((circle.center.x, circle.center.y));
                }
            }
        }
        discs.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        (max_bottom, discs, text_bottom)
    }

    fn paint_call_variant(
        width: f32,
        height: f32,
        video: bool,
        group: bool,
        participants: usize,
    ) -> (Vec<(f32, f32)>, f32, f32) {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            video,
            CallUiPhase::Active,
            CallShape { outgoing: true, group, link: false },
        );
        call.video_remote = video;
        if video && !group {
            app.calls.media.stage_size = (720, 1280);
            app.calls.media.stage_texture = Some(ctx.load_texture(
                "stage",
                eframe::egui::ColorImage::filled([2, 2], eframe::egui::Color32::BLACK),
                eframe::egui::TextureOptions::default(),
            ));
        }
        call.participants = (0..participants)
            .map(|i| backend::CallParticipant {
                jid: format!("100{i}@s.whatsapp.net"),
                state: "connected".to_owned(),
                hand_raised: false,
                sharing: false,
            })
            .collect();
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(width, height),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut discs = Vec::new();
        let mut card_top = f32::INFINITY;
        let mut card_bottom = f32::NEG_INFINITY;
        for clipped in &out.shapes {
            let rect = clipped.shape.visual_bounding_rect();
            if rect.width() <= 340.0 {
                card_top = card_top.min(rect.top());
                card_bottom = card_bottom.max(rect.bottom());
            }
            if let eframe::egui::Shape::Circle(circle) = &clipped.shape {
                if (circle.radius - 28.0).abs() < 0.5 {
                    discs.push((circle.center.x, circle.center.y));
                }
            }
        }
        discs.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        (discs, card_top, card_bottom)
    }

    #[test]
    fn group_video_call_card_fits_the_minimum_window_height() {
        let (discs, _top, _bottom) = paint_call_variant(320.0, 480.0, true, true, 6);
        assert_eq!(discs.len(), 6, "four primary actions and the group row's two");
        for (x, y) in &discs {
            assert!(
                *y + 28.0 <= 480.0 && *x >= 28.0 && *x <= 292.0,
                "disc at ({x:.0},{y:.0}) is off screen"
            );
        }
    }

    #[test]
    fn one_to_one_video_call_card_fits_the_minimum_window_height() {
        let (_discs, top, bottom) = paint_call_variant(320.0, 480.0, true, false, 0);
        assert!(bottom > 0.0, "the harness must measure a card frame");
        assert!(
            top >= 0.0 && bottom <= 480.0,
            "the 1:1 video card frame spans {top:.0}..{bottom:.0} in a 480px window"
        );
    }

    #[test]
    fn ended_call_card_paints_no_waiting_room() {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            false,
            CallUiPhase::Ended,
            CallShape { outgoing: true, group: true, link: true },
        );
        call.waiting = Some(crate::call_ui::WaitingRoomUi {
            is_admin: true,
            approval_required: true,
            users: (0..3)
                .map(|i| backend::CallWaitingUser {
                    jid: format!("200{i}@s.whatsapp.net"),
                    phone: None,
                })
                .collect(),
        });
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(320.0, 480.0),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            if let eframe::egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.job.text.clone());
            }
        }
        assert!(
            texts.iter().all(|t| !t.contains("Admit") && !t.contains("Deny")),
            "no waiting-room controls paint on the ended card: {texts:?}"
        );
    }

    #[test]
    fn the_preview_tile_stays_inside_a_shrunken_stage() {
        // At the minimum window the cap
        // can shrink a group video stage below the preview
        // tile's fixed 88x62; the tile must not paint above
        // the stage (over the card and the window edge).
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            true,
            CallUiPhase::Active,
            CallShape { outgoing: true, group: true, link: false },
        );
        call.video_remote = true;
        call.participants = (0..6)
            .map(|i| backend::CallParticipant {
                jid: format!("100{i}@s.whatsapp.net"),
                state: "connected".to_owned(),
                hand_raised: false,
                sharing: false,
            })
            .collect();
        app.calls.media.stage_size = (1280, 720);
        app.calls.media.preview_size = (2, 2);
        app.calls.media.preview_texture = Some(ctx.load_texture(
            "preview",
            eframe::egui::ColorImage::filled([2, 2], eframe::egui::Color32::BLACK),
            eframe::egui::TextureOptions::default(),
        ));
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(320.0, 480.0),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut stage: Option<eframe::egui::Rect> = None;
        let mut tiles = Vec::new();
        for clipped in &out.shapes {
            let rect = clipped.shape.visual_bounding_rect();
            if let eframe::egui::Shape::Rect(r) = &clipped.shape {
                if (r.rect.width() - 280.0).abs() < 1.0 && r.corner_radius.nw == 12 {
                    stage = Some(r.rect);
                }
            }
            if (rect.width() - 88.0).abs() < 1.0 && (rect.height() - 62.0).abs() < 1.0 {
                tiles.push(rect);
            }
        }
        let stage = stage.expect("the stage paints");
        for tile in &tiles {
            assert!(
                tile.top() >= stage.top() && tile.left() >= stage.left(),
                "the tile {tile:?} escapes the stage {stage:?}"
            );
        }
    }

    /// With no stage texture, the
    /// placeholder Videocam glyph must stay inside the
    /// stage even when the roster cap shrinks the stage to
    /// zero height.
    #[test]
    fn the_stage_placeholder_glyph_stays_inside_a_shrunken_stage() {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            true,
            CallUiPhase::Active,
            CallShape { outgoing: true, group: true, link: false },
        );
        call.video_remote = true;
        call.participants = (0..6)
            .map(|i| backend::CallParticipant {
                jid: format!("100{i}@s.whatsapp.net"),
                state: "connected".to_owned(),
                hand_raised: false,
                sharing: false,
            })
            .collect();
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(320.0, 480.0),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut stage: Option<eframe::egui::Rect> = None;
        let mut glyph: Option<eframe::egui::Rect> = None;
        for clipped in &out.shapes {
            if let eframe::egui::Shape::Rect(r) = &clipped.shape {
                if (r.rect.width() - 280.0).abs() < 1.0 && r.corner_radius.nw == 12 {
                    stage = Some(r.rect);
                }
            }
            if let eframe::egui::Shape::Text(t) = &clipped.shape {
                if t.galley.job.text.contains('\u{e04b}') {
                    glyph = Some(clipped.shape.visual_bounding_rect());
                }
            }
        }
        let stage = stage.expect("the stage paints");
        assert!(stage.height() < 1.0, "control: the stage is shrunk to zero height");
        assert!(glyph.is_none(), "the glyph {glyph:?} escapes the stage {stage:?}");
    }

    /// The stage caption chip must
    /// stay inside the stage under the same zero-height
    /// shrink.
    #[test]
    fn the_stage_caption_chip_stays_inside_a_shrunken_stage() {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::state::App::new(crate::state::Args::parse(), &ctx);
        let mut call = CallUi::fresh(
            "call-1",
            7,
            "Group".to_owned(),
            true,
            CallUiPhase::Active,
            CallShape { outgoing: true, group: true, link: false },
        );
        call.video_remote = true;
        call.participants = (0..6)
            .map(|i| backend::CallParticipant {
                jid: format!("100{i}@s.whatsapp.net"),
                state: "connected".to_owned(),
                hand_raised: false,
                sharing: i == 0,
            })
            .collect();
        app.calls.media.stage_size = (1280, 720);
        app.calls.media.stage_texture = Some(ctx.load_texture(
            "item133-stage",
            eframe::egui::ColorImage::filled([2, 2], eframe::egui::Color32::WHITE),
            eframe::egui::TextureOptions::default(),
        ));
        app.calls.active = Some(call);
        let mut out = None;
        for frame in 0..3 {
            let input = eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(320.0, 480.0),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut frame_out = ctx.run_pass(input, |ctx| app.draw_call_overlay(ctx));
            frame_out.textures_delta.clear();
            out = Some(frame_out);
        }
        let out = out.unwrap();
        let mut stage: Option<eframe::egui::Rect> = None;
        let mut chip: Option<eframe::egui::Rect> = None;
        for clipped in &out.shapes {
            if let eframe::egui::Shape::Rect(r) = &clipped.shape {
                if (r.rect.width() - 280.0).abs() < 1.0 && r.corner_radius.nw == 12 {
                    stage = Some(r.rect);
                }
                if r.corner_radius.nw == 8 && r.rect.height() <= 24.0 {
                    chip = Some(r.rect);
                }
            }
        }
        let stage = stage.expect("the stage paints");
        assert!(stage.height() < 1.0, "control: the stage is shrunk to zero height");
        assert!(chip.is_none(), "the chip {chip:?} escapes the stage {stage:?}");
    }

    #[test]
    fn group_call_card_fits_the_minimum_window_height() {
        // At the 320x480 minimum the roster scrolls
        // inside its budget: nothing the card paints,
        // captions included, passes the window's bottom
        // edge, and all six action discs are on screen.
        let (max_bottom, discs, text_bottom) = paint_group_call(320.0, 480.0);
        assert!(max_bottom <= 480.0, "the card paints to {max_bottom:.0}px in a 480px window");
        assert!(
            text_bottom <= 480.0,
            "no caption paints past the window's bottom edge ({text_bottom:.0}px)"
        );
        assert_eq!(discs.len(), 6, "four primary actions and the group row's two");
        for (x, y) in &discs {
            assert!(
                *y + 28.0 <= 480.0 && *x >= 28.0 && *x <= 292.0,
                "disc at ({x:.0},{y:.0}) is off screen"
            );
        }
        // At a desktop size the budget exceeds the
        // sections' natural height, nothing scrolls, and
        // the card paints where the bounded layout puts
        // it (positions pinned from a measurement of the
        // fixed layout).
        let (max_bottom, discs, _text_bottom) = paint_group_call(1440.0, 900.0);
        assert!(max_bottom <= 900.0);
        assert_eq!(
            discs,
            vec![
                (591.0, 576.0),
                (677.0, 576.0),
                (763.0, 576.0),
                (849.0, 576.0),
                (634.0, 665.0),
                (806.0, 665.0),
            ],
            "the desktop card follows the compact section spacing"
        );
    }
}
