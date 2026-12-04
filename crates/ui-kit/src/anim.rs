//! Animation helpers for the living UI: small reusable building
//! blocks on top of egui's built-in animation functions
//! (`animate_bool_with_time_and_easing` and
//! `animate_value_with_time`), so surfaces stop hand-rolling
//! one-off tweens.
//!
//! Repaint discipline: egui's animate functions request repaints
//! only while a value is still moving, and every helper here
//! follows the same rule, so an idle app never spins for a dead
//! animation. The one exception is the typing indicator, which
//! repaints on a slow timer for exactly as long as it is mounted
//! (that is, while somebody is actually typing).
//!
//! Usage patterns:
//! - Hover and press washes: [`hover_factor`] / [`press_factor`]
//!   return a 0..1 factor; mix the resting fill toward the hover
//!   or pressed fill with `core::theme::mix` and paint with the
//!   result. Keys must be unique per widget instance, e.g.
//!   `("chat_row", chat.id)`.
//! - New message entrances: bracket the message loop with
//!   [`begin_message_stream`] / [`end_message_stream`] and ask
//!   [`message_entrance`] for each bubble's opacity and rise.
//! - Count badges: [`pop_scale`] gives a badge a small pop on the
//!   frame its number changes, then settles back to 1.0.
//! - Activations: [`activation_pop`] gives a navigation icon or
//!   a floating action button one subtle swell when it is
//!   chosen, governed end to end by the Motion setting.
//! - Free-form scalars: [`scalar`] eases any f32 toward a target.

use egui::{self, Color32, Id, Pos2, Sense, Vec2};
use std::collections::HashSet;
use std::time::Duration;

/// Standard durations in seconds, derived from the single
/// millisecond table in `motion::dur` so the two modules can
/// never drift apart: motion owns the numbers, this module only
/// re-expresses them in the seconds the egui animate functions
/// take.
pub mod dur {
    /// A new message fading and rising into the stream.
    pub const ENTER: f32 = (crate::motion::dur::ENTER / 1000.0) as f32;
    /// Hover washes on rows and chips.
    pub const HOVER: f32 = (crate::motion::dur::HOVER / 1000.0) as f32;
    /// Pressed washes (snappier than hover).
    pub const PRESS: f32 = (crate::motion::dur::PRESS / 1000.0) as f32;
    /// The unread badge pop when its count changes.
    pub const POP: f32 = (crate::motion::dur::POP / 1000.0) as f32;
    /// The bottom navigation icon pop on tab activation.
    pub const TAB_POP: f32 = (crate::motion::dur::TAB_POP / 1000.0) as f32;
    /// A switch thumb sliding between its two resting states.
    pub const SWITCH: f32 = (crate::motion::dur::SWITCH / 1000.0) as f32;
}

/// Ease-out cubic shaped for egui's easing slot; the curve itself
/// lives in `motion`, the single source of truth for easing.
fn ease_out(t: f32) -> f32 {
    crate::motion::ease_out_cubic(f64::from(t)) as f32
}

/// WA Web's signature easing shaped for the phase machines
/// below (see `motion::ease_wa_signature`): the curve WA runs
/// its menus, popovers, modals and panel transitions on.
fn ease_wa(t: f32) -> f32 {
    crate::motion::ease_wa_signature(f64::from(t)) as f32
}

/// WDS's press easing shaped for egui's easing slot (see
/// `motion::ease_wa_press`): the curve WDS runs a pressed
/// control's transform on.
fn ease_wa_press(t: f32) -> f32 {
    crate::motion::ease_wa_press(f64::from(t)) as f32
}

/// The pop bump curve: 0 at both ends, 1 at the midpoint, so a
/// scale of `1.0 + 0.3 * bump(p)` swells and settles smoothly.
fn bump(p: f32) -> f32 {
    (p.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

/// Publishes the frame's Motion setting for the wash helpers
/// below. The shared widgets (buttons, menu rows, icon buttons)
/// are free functions that receive theme tokens but not the
/// App, so they cannot be handed the setting directly; the
/// shell publishes it once per frame instead, and the helpers
/// read it back. Anything drawn outside a shell frame (unit
/// tests, one-off tools) sees the Full default.
pub fn publish_motion(ctx: &egui::Context, motion: crate::motion::MotionSetting) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("anim_motion_setting"), motion));
}

/// The Motion setting published for this frame, or Full when
/// none was published (see [`publish_motion`]).
fn current_motion(ui: &egui::Ui) -> crate::motion::MotionSetting {
    ui.ctx()
        .data(|d| d.get_temp::<crate::motion::MotionSetting>(Id::unique("anim_motion_setting")))
        .unwrap_or_default()
}

/// Smooth 0..1 factor for a boolean state (hovered, pressed,
/// selected) using egui's animation manager: it eases over `secs`
/// and egui repaints only while the value is still moving. The
/// run is scaled by the frame's Motion setting like every other
/// animation: Reduced shortens it, and Off snaps the factor to
/// its resting value instantly, so a wash under Motion Off is a
/// plain instant fill, never a tween the user asked to disable.
fn bool_factor(ui: &egui::Ui, id: Id, on: bool, secs: f32) -> f32 {
    let scaled = (current_motion(ui).duration(f64::from(secs) * 1000.0) / 1000.0) as f32;
    if scaled <= 0.0 {
        return if on { 1.0 } else { 0.0 };
    }
    ui.ctx().animate_bool_with_time_and_easing(id, on, scaled, ease_out)
}

/// Eased hover factor for the widget identified by `key`:
/// 0 at rest, 1 fully hovered. Mix fills with it.
pub fn hover_factor(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    hovered: bool,
) -> f32 {
    bool_factor(ui, Id::unique(("anim_hover", key)), hovered, dur::HOVER)
}

/// Eased pressed factor, the companion to [`hover_factor`] with a
/// shorter duration so presses feel responsive.
pub fn press_factor(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    pressed: bool,
) -> f32 {
    bool_factor(ui, Id::unique(("anim_press", key)), pressed, dur::PRESS)
}

/// The pressed factor on WDS's own press motion: the PRESS span
/// eased on the WDS press curve cubic-bezier(.2, 0, 0, 1)
/// instead of the shared ease-out. For the press SCALE
/// specifically (the wash keeps press_factor): WDS animates a
/// pressed control's transform on this curve toward its press
/// scale token. Scaled by the frame's Motion setting exactly
/// like bool_factor (Off snaps to the resting value).
pub fn press_scale_factor(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    pressed: bool,
) -> f32 {
    let id = Id::unique(("anim_press_scale", key));
    let scaled = (current_motion(ui).duration(f64::from(dur::PRESS) * 1000.0) / 1000.0) as f32;
    if scaled <= 0.0 {
        return if pressed { 1.0 } else { 0.0 };
    }
    ui.ctx().animate_bool_with_time_and_easing(id, pressed, scaled, ease_wa_press)
}

/// Eased factor for a switch thumb's slide between its on and
/// off resting states, on the motion system's SWITCH duration:
/// Reduced shortens the slide and Off snaps it, like every other
/// factor here.
pub fn switch_factor(ui: &egui::Ui, key: impl std::hash::Hash + std::fmt::Debug, on: bool) -> f32 {
    bool_factor(ui, Id::unique(("anim_switch", key)), on, dur::SWITCH)
}

/// Eased 0..1 factor for a two-state morph (the composer's
/// microphone becoming the send button is the user): 0 rests at
/// the off state, 1 at the on state, and the run between them
/// takes the popup FADE duration as scaled by the Motion setting,
/// so Reduced shortens the morph and Off snaps it instantly like
/// every other animation. Unlike [`animate_once`] this needs no
/// seeding: a toggle's first frame is its resting state by
/// definition.
pub fn swap_factor(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    on: bool,
    motion: crate::motion::MotionSetting,
) -> f32 {
    let secs = (motion.duration(crate::motion::dur::FADE) / 1000.0) as f32;
    if secs <= 0.0 {
        return if on { 1.0 } else { 0.0 };
    }
    ui.ctx().animate_bool_with_time_and_easing(Id::unique(("anim_swap", key)), on, secs, ease_out)
}

/// Eases a scalar toward `target` over `secs`
/// (`animate_value_with_time` under the hood). Good for sizes and
/// offsets that should glide instead of snapping.
pub fn scalar(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    target: f32,
    secs: f32,
) -> f32 {
    ui.ctx().animate_value_with_time(Id::unique(("anim_scalar", key)), target, secs)
}

/// Runs a 0..1 animation exactly once for `id`, starting on the
/// first frame the id is seen. egui's animate functions return
/// the target instantly for a brand new id, so the first frame is
/// seeded with `false` through temp data and the run starts on
/// the next frame.
fn animate_once(ui: &egui::Ui, id: Id, secs: f32) -> f32 {
    let started_id = id.with("started");
    let started = ui.data_mut(|d| *d.get_temp_mut_or_default::<bool>(started_id));
    let p = ui.ctx().animate_bool_with_time_and_easing(id, started, secs, ease_out);
    if !started {
        ui.data_mut(|d| d.insert_temp(started_id, true));
    }
    p
}

/// Per-conversation record of which messages have already been
/// rendered, kept in egui temp data. `primed` flips true at the
/// end of a frame that was rendered in full while unprimed:
/// everything on such a frame is history and must not animate.
/// A frame that starts primed and crosses the seen cap partway
/// through does not count (see `end_frame`).
#[derive(Clone, Default)]
struct StreamSeen {
    chat: u64,
    primed: bool,
    seen: HashSet<u64>,
    /// The seen cap was crossed during the current frame, so
    /// the set no longer holds every id rendered before the
    /// crossing and this frame cannot complete a re-prime.
    cap_crossed_this_frame: bool,
}

/// Cap on the seen set: past this many rendered ids the record
/// re-primes instead of growing for the life of the chat. The
/// re-prime completes only once a whole frame has been rendered
/// while unprimed with no further cap crossing: that frame is
/// treated as history (nothing on it animates, exactly like a
/// chat's first frame), then fresh arrivals animate again.
const STREAM_SEEN_CAP: usize = 4_096;

impl StreamSeen {
    /// Starts a stream frame for `chat_id`. Switching chats
    /// resets the record, so the newly opened history primes
    /// silently instead of cascading in.
    fn begin_frame(&mut self, chat_id: u64) {
        if self.chat != chat_id {
            self.chat = chat_id;
            self.primed = false;
            self.seen.clear();
        }
        self.cap_crossed_this_frame = false;
    }

    /// Ends a stream frame. An unprimed record primes here only
    /// when the frame that just ended ran unprimed from its
    /// first message and never crossed the cap: a frame whose
    /// cap crossing happened partway through only re-primed its
    /// own suffix, so priming waits for the next, complete
    /// frame instead of reporting the pre-crossing history as
    /// fresh on it.
    fn end_frame(&mut self, chat_id: u64) {
        if self.chat != chat_id || self.primed {
            return;
        }
        if self.cap_crossed_this_frame {
            return;
        }
        self.primed = true;
    }

    /// Records one rendered message and returns whether it is a
    /// fresh arrival (not rendered on earlier frames of this
    /// chat, after the priming frame).
    fn observe(&mut self, chat_id: u64, msg_id: u64) -> bool {
        if self.chat != chat_id || !self.primed {
            self.seen.insert(msg_id);
            if self.seen.len() > STREAM_SEEN_CAP {
                self.seen.clear();
                self.cap_crossed_this_frame = true;
                self.seen.insert(msg_id);
            }
            return false;
        }
        let fresh = self.seen.insert(msg_id);
        if self.seen.len() > STREAM_SEEN_CAP {
            self.seen.clear();
            self.primed = false;
            self.cap_crossed_this_frame = true;
            self.seen.insert(msg_id);
        }
        fresh
    }
}

fn stream_id() -> Id {
    Id::unique("anim_stream_seen")
}

/// Call once before the message loop of the open conversation.
/// Switching chats resets the record, so the newly opened history
/// is primed silently instead of cascading in.
pub fn begin_message_stream(ui: &egui::Ui, chat_id: u64) {
    ui.data_mut(|d| {
        d.get_temp_mut_or_default::<StreamSeen>(stream_id()).begin_frame(chat_id);
    });
}

/// Call once after the message loop. This completes a priming
/// frame only when the frame ran unprimed from its first
/// message (see [`StreamSeen::end_frame`]); from the frame after
/// a completed prime on, any message id not yet seen counts as
/// a fresh arrival.
pub fn end_message_stream(ui: &egui::Ui, chat_id: u64) {
    ui.data_mut(|d| {
        d.get_temp_mut_or_default::<StreamSeen>(stream_id()).end_frame(chat_id);
    });
}

/// The entrance for one bubble: returns `(opacity, rise_px)` to
/// apply while drawing it. A message animates only when it is a
/// genuinely new arrival (its id was not rendered on earlier
/// frames of this chat), sits near the end of the stream (older
/// history synced in later never animates) and `enabled` (the
/// user's Motion setting allows fades). Everything else returns
/// the resting `(1.0, 0.0)`. The animation is a fade from 0.15
/// opacity plus a 10 px upward rise over [`dur::ENTER`].
pub fn message_entrance(
    ui: &egui::Ui,
    chat_id: u64,
    msg_id: u64,
    near_end: bool,
    enabled: bool,
) -> (f32, f32) {
    let fresh = ui.data_mut(|d| {
        d.get_temp_mut_or_default::<StreamSeen>(stream_id()).observe(chat_id, msg_id)
    });
    if !fresh || !near_end || !enabled {
        return (1.0, 0.0);
    }
    let p = animate_once(ui, Id::unique(("anim_msg_in", chat_id, msg_id)), dur::ENTER);
    (0.15 + 0.85 * p, (1.0 - p) * crate::motion::MESSAGE_RISE_PX)
}

/// Scale for a count badge, shaped on WA Web's own badge pop
/// keyframe (x195q88q-B in the vendored stylesheet): the badge
/// dips to .94, swells through 1.04 at the 60% mark, and
/// settles at 1. (The keyframe's span is not in the vendored
/// component chunks, so the run keeps the POP duration; only
/// the shape is WA's.) The pop restarts on the frame `value`
/// changes; the first sight of a badge never pops. Time based
/// (the same pattern as `motion::Anim`) because a pop is a
/// pulse, not a transition toward a new resting value.
/// Requests a repaint only while the pop is running.
pub fn pop_scale(ui: &egui::Ui, key: impl std::hash::Hash + std::fmt::Debug, value: u32) -> f32 {
    let id = Id::unique(("anim_pop", key));
    let now = ui.input(|i| i.time);
    let start = ui.data_mut(|d| {
        let slot = d.get_temp_mut_or_default::<Option<(u32, f64)>>(id);
        match slot {
            None => {
                *slot = Some((value, f64::NEG_INFINITY));
                None
            }
            Some((v, _)) if *v != value => {
                *slot = Some((value, now));
                Some(now)
            }
            Some((_, t)) => Some(*t),
        }
    });
    let Some(start) = start else { return 1.0 };
    // The span is seconds, like every other run in this file:
    // duration() counts in the millisecond table, so the
    // seconds constant scales up on the way in and the result
    // scales back down, the conversion bool_factor uses. (An
    // earlier form fed the seconds value straight in, which
    // shrank the span to 0.00026s: the badge painted its dip
    // for one frame and was done.) Reduced shortens the span.
    let span = current_motion(ui).duration(f64::from(dur::POP) * 1000.0) / 1000.0;
    let p = if span <= 0.0 { 1.0 } else { ((now - start) / span) as f32 };
    if p >= 1.0 {
        return 1.0;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(16));
    badge_pop_shape(p)
}

/// WA Web's badge pop keyframe as a pure shape: .94 at 0, 1.04
/// at .6, 1 at 1, linear between the stops (CSS applies the
/// animation's timing function across the whole run; the stops
/// and values are the sourced part).
fn badge_pop_shape(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if p >= 1.0 {
        // The settle is exactly 1: the interpolated form
        // (1.04 - 0.04 * ((p - 0.6) / 0.4)) lands a hair under
        // in f32, and the keyframe's last stop is 1.
        return 1.0;
    }
    if p < 0.6 {
        0.94 + (1.04 - 0.94) * (p / 0.6)
    } else {
        1.04 - 0.04 * ((p - 0.6) / 0.4)
    }
}

/// The activation pop's parameters at a Motion setting, as
/// `(duration seconds, peak extra scale)`, or `None` when the
/// setting forbids the pop outright (Off). The peaks are the
/// owner's "tipis banget" spec made literal: Full swells to
/// 1.12, inside the 1.08-1.15 band; Reduced is clearly
/// dampened at 1.05 over the setting's shortened duration.
fn activation_params(motion: crate::motion::MotionSetting) -> Option<(f32, f32)> {
    use crate::motion::MotionSetting;
    match motion {
        MotionSetting::Off => None,
        MotionSetting::Full => Some((dur::TAB_POP, 0.12)),
        MotionSetting::Reduced => {
            Some(((motion.duration(crate::motion::dur::TAB_POP) / 1000.0) as f32, 0.05))
        }
    }
}

/// The activation pop's scale at linear progress `p`: exactly
/// 1.0 at both ends (the bump is only evaluated strictly
/// inside the run, so the settle is exact, never a float
/// residue), swelling to `1.0 + peak` at the midpoint on the
/// shared bump curve. No overshoot: the bump never exceeds 1,
/// so the scale never exceeds `1.0 + peak`.
pub fn activation_scale(p: f32, peak: f32) -> f32 {
    if p <= 0.0 || p >= 1.0 {
        return 1.0;
    }
    1.0 + peak * bump(p)
}

/// One element's activation-pop state, kept in egui temp
/// data. A pop fires on an activation edge: the element
/// becoming active (a tab being selected) or an explicit
/// `fired` from the caller (a tap on the already-active tab,
/// a FAB click). The first sight of an element never pops:
/// priming records the resting state silently, the same rule
/// the badge pop follows.
#[derive(Clone, Copy, Default)]
struct PopRun {
    primed: bool,
    was_active: bool,
    start: Option<f64>,
}

impl PopRun {
    /// Advances the run for this frame and returns
    /// `(scale, running)`. `running` is the repaint contract:
    /// true only while the pop is genuinely in flight, false
    /// forever once it completes, so an idle app never keeps
    /// repainting for it.
    fn drive(
        &mut self,
        now: f64,
        active: bool,
        fired: bool,
        motion: crate::motion::MotionSetting,
    ) -> (f32, bool) {
        let Some((secs, peak)) = activation_params(motion) else {
            // Off (or a mid-flight switch to Off): static,
            // exactly 1.0, and any live run is cancelled.
            self.start = None;
            self.primed = true;
            self.was_active = active;
            return (1.0, false);
        };
        if !self.primed {
            self.primed = true;
            self.was_active = active;
            return (1.0, false);
        }
        if fired || (active && !self.was_active) {
            self.start = Some(now);
        }
        self.was_active = active;
        let Some(start) = self.start else {
            return (1.0, false);
        };
        let p = ((now - start) / f64::from(secs)) as f32;
        if p >= 1.0 {
            self.start = None;
            return (1.0, false);
        }
        (activation_scale(p, peak), true)
    }
}

/// Scale for an element that pops when it is activated: the
/// portrait bottom navigation icons on tab switch (and on a
/// tap of the already-selected tab), the floating action
/// buttons on click. One pop per activation; repaints are
/// requested only while a pop is in flight, and at rest the
/// scale is exactly 1.0, so idle frames render identically
/// to an app without the pop. All parameters come from the
/// Motion setting via [`activation_params`]: Off never pops.
pub fn activation_pop(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    active: bool,
    fired: bool,
    motion: crate::motion::MotionSetting,
) -> f32 {
    let id = Id::unique(("anim_activation_pop", key));
    let now = ui.input(|i| i.time);
    let (scale, running) =
        ui.data_mut(|d| d.get_temp_mut_or_default::<PopRun>(id).drive(now, active, fired, motion));
    if running {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    scale
}

/// Which way a popup's visibility animation is travelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PopupPhase {
    Entering,
    Open,
    Exiting,
}

/// One popup's visibility animation state, kept in egui temp
/// data. `from` is the progress the current run started at, so
/// reversing direction mid-flight never jumps.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PopupAnim {
    phase: PopupPhase,
    start: f64,
    from: f32,
}

/// The visibility of one popup, as an eased progress in 0..1, or
/// `None` when the popup should not be drawn at all. Call this
/// every frame with the popup's open flag:
///
/// - closed and never opened (or fully exited): `None`, draw
///   nothing;
/// - opening: progress runs 0 to 1 over the popup fade duration
///   on WA Web's signature easing;
/// - open: `Some(1.0)`;
/// - closing: progress runs from wherever it was back to 0 over
///   the shorter exit duration, then `None`.
///
/// Because the caller keeps drawing while the exit runs, menus
/// and panels fade and shrink out instead of vanishing the frame
/// their state flips. Callers pass `exiting = progress.is_some()
/// && !open` and ignore interactions while exiting. The Motion
/// setting gates the whole thing: Off means open is `Some(1.0)`
/// and closed is `None`, instantly. Pair the progress with
/// [`popup_transform`] for the scale half.
pub fn popup_phase(
    ctx: &egui::Context,
    key: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    motion: crate::motion::MotionSetting,
) -> Option<f32> {
    phase_run(
        ctx,
        ("anim_popup_phase", key),
        open,
        motion,
        crate::motion::dur::FADE,
        crate::motion::dur::EXIT,
    )
}

/// The modal phase machine: the same run as [`popup_phase`]
/// but on the canonical modal span (MODAL 260 ms in, EXIT
/// 100 ms out), for the shared confirmation modal. Its state
/// lives under its own id namespace, so a modal never shares
/// a run with a popup that happens to use the same key.
pub fn modal_phase(
    ctx: &egui::Context,
    key: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    motion: crate::motion::MotionSetting,
) -> Option<f32> {
    phase_run(
        ctx,
        ("anim_modal_phase", key),
        open,
        motion,
        crate::motion::dur::MODAL,
        crate::motion::dur::EXIT,
    )
}

/// The shared phase machine behind [`popup_phase`] and
/// [`modal_phase`]: `enter_ms`/`exit_ms` are the two spans in
/// milliseconds, Motion-scaled by the caller.
fn phase_run(
    ctx: &egui::Context,
    key: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    motion: crate::motion::MotionSetting,
    enter_ms: f64,
    exit_ms: f64,
) -> Option<f32> {
    if !motion.fades() {
        return if open { Some(1.0) } else { None };
    }
    let enter = motion.duration(enter_ms) / 1000.0;
    let exit = motion.duration(exit_ms) / 1000.0;
    if enter <= 0.0 || exit <= 0.0 {
        return if open { Some(1.0) } else { None };
    }
    // The key already carries its namespace (popup or modal),
    // as handed in by the wrapper above.
    let id = Id::unique(key);
    let now = ctx.input(|i| i.time);
    let state = ctx.data_mut(|d| *d.get_temp_mut_or_default::<Option<PopupAnim>>(id));
    // The progress the stored run has reached right now, used
    // when the direction flips mid-flight.
    let current = |a: PopupAnim| -> f32 {
        match a.phase {
            PopupPhase::Open => 1.0,
            PopupPhase::Entering => {
                let x = ((now - a.start) / enter).clamp(0.0, 1.0) as f32;
                a.from + (1.0 - a.from) * ease_wa(x)
            }
            PopupPhase::Exiting => {
                let x = ((now - a.start) / exit).clamp(0.0, 1.0) as f32;
                a.from * (1.0 - ease_wa(x))
            }
        }
    };
    let (next, progress) = match (open, state) {
        (true, None) => {
            // A transition starting schedules its next frame
            // like a transition already in flight does: without
            // it the popup can sit at progress 0 until some
            // unrelated repaint happens.
            ctx.request_repaint_after(Duration::from_millis(16));
            (Some(PopupAnim { phase: PopupPhase::Entering, start: now, from: 0.0 }), 0.0)
        }
        (true, Some(a)) if a.phase == PopupPhase::Exiting => {
            let p = current(a);
            ctx.request_repaint_after(Duration::from_millis(16));
            (Some(PopupAnim { phase: PopupPhase::Entering, start: now, from: p }), p)
        }
        (true, Some(a)) => {
            let p = current(a);
            if a.phase == PopupPhase::Open {
                (Some(a), 1.0)
            } else if now - a.start >= enter {
                (Some(PopupAnim { phase: PopupPhase::Open, start: now, from: 1.0 }), 1.0)
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
                (Some(a), p)
            }
        }
        (false, None) => (None, 0.0),
        (false, Some(a)) if a.phase != PopupPhase::Exiting => {
            let p = current(a);
            (Some(PopupAnim { phase: PopupPhase::Exiting, start: now, from: p }), p)
        }
        (false, Some(a)) => {
            let p = current(a);
            if now - a.start >= exit {
                (None, 0.0)
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
                (Some(a), p)
            }
        }
    };
    if next != state {
        ctx.data_mut(|d| d.insert_temp(id, next));
    }
    if next.is_none() {
        None
    } else {
        Some(progress)
    }
}

/// Applies the scale half of a popup entrance to an Area drawn
/// this frame: its layer is scaled from POPUP_SCALE (0.95, WA
/// Web's popover keyframe) to 1.0 around `anchor` (the trigger
/// the popup belongs to), so the popup reads as growing out of
/// what opened it. Opacity is the caller's half (`ui.set_opacity`
/// inside the Area). A finished run (p = 1) touches nothing.
pub fn popup_transform(ctx: &egui::Context, area_id: Id, anchor: Pos2, p: f32) {
    if p >= 0.999 {
        return;
    }
    let s = crate::motion::POPUP_SCALE + (1.0 - crate::motion::POPUP_SCALE) * p;
    let layer = egui::LayerId::new(egui::Order::Foreground, area_id);
    ctx.transform_layer_shapes(
        layer,
        egui::emath::TSTransform {
            translation: Vec2::new(anchor.x * (1.0 - s), anchor.y * (1.0 - s)),
            scaling: s,
        },
    );
}

/// Applies the rise half of a modal entrance to an Area drawn
/// this frame: its layer is translated down by MODAL_RISE_PX
/// (20 px) at p = 0 and rises to rest at p = 1, WA Web's modal
/// keyframe treatment (fade plus a 20 px rise, no scale). The
/// caller's opacity half (`ui.set_opacity` inside the Area)
/// runs on the same progress, and the backdrop dim follows it
/// too, so card and dim move as one family. Pair with
/// [`modal_phase`]; a finished run (p = 1) touches nothing. The
/// rise is a slide, so under Reduced or Off (no slides) the
/// modal only fades in place and this touches nothing. The
/// `anchor` argument is kept for signature parity with the
/// other transforms; a pure translation does not need it.
pub fn modal_transform(ctx: &egui::Context, area_id: Id, _anchor: Pos2, p: f32) {
    if p >= 0.999 {
        return;
    }
    let motion = ctx
        .data(|d| d.get_temp::<crate::motion::MotionSetting>(Id::unique("anim_motion_setting")))
        .unwrap_or_default();
    if !motion.slides() {
        return;
    }
    let layer = egui::LayerId::new(egui::Order::Foreground, area_id);
    ctx.transform_layer_shapes(
        layer,
        egui::emath::TSTransform {
            translation: Vec2::new(0.0, (1.0 - p) * crate::motion::MODAL_RISE_PX),
            scaling: 1.0,
        },
    );
}

/// Applies the menu entrance: WA Web's menu keyframe treatment
/// (fade, rise 8 px, scale from MENU_SCALE 0.96 to 1) over the
/// popup FADE span. Pair with [`popup_phase`]; a finished run
/// (p = 1) touches nothing. The scale and the rise are spatial,
/// so under Reduced or Off (no slides) the menu only fades (the
/// caller's opacity half) and this touches nothing.
pub fn menu_transform(ctx: &egui::Context, area_id: Id, anchor: Pos2, p: f32) {
    if p >= 0.999 {
        return;
    }
    let motion = ctx
        .data(|d| d.get_temp::<crate::motion::MotionSetting>(Id::unique("anim_motion_setting")))
        .unwrap_or_default();
    if !motion.slides() {
        return;
    }
    let s = crate::motion::MENU_SCALE + (1.0 - crate::motion::MENU_SCALE) * p;
    let layer = egui::LayerId::new(egui::Order::Foreground, area_id);
    ctx.transform_layer_shapes(
        layer,
        egui::emath::TSTransform {
            translation: Vec2::new(
                anchor.x * (1.0 - s),
                anchor.y * (1.0 - s) + (1.0 - p) * crate::motion::MENU_SLIDE_PX,
            ),
            scaling: s,
        },
    );
}

/// The enter half of the popup treatment for egui's stock
/// popups (the kebab buttons' `Popup::menu`, the ComboBox
/// dropdowns). egui paints those popups itself inside an Area
/// whose id the call site can derive, so the shared phase
/// machine and the layer transform apply to them exactly like
/// the hand-built menus: while the popup is open, its layer
/// scales in from the anchor on the FADE run. The other two
/// halves of the treatment are honestly out of reach without
/// forking egui: the popup's frame is painted before its
/// content closure runs, so an opacity set inside the closure
/// cannot fade the frame, and the popup stops being drawn the
/// same frame egui decides it closed, so no exit frame ever
/// reaches the app. The phase machine still runs on the real
/// open state every frame, which keeps its bookkeeping current
/// for the next open. Call this right after the popup's show
/// call, with the popup's Area id and the trigger's anchor
/// point. Motion Off collapses the run to nothing, like every
/// other animation here.
pub fn stock_popup_enter(ctx: &egui::Context, popup_id: Id, anchor: Pos2) {
    let motion = ctx
        .data(|d| d.get_temp::<crate::motion::MotionSetting>(Id::unique("anim_motion_setting")))
        .unwrap_or_default();
    let open = egui::Popup::is_id_open(ctx, popup_id);
    if let Some(p) = popup_phase(ctx, ("stock_popup", popup_id), open, motion) {
        if open {
            // Stock popups are menus (kebab menus, ComboBox
            // dropdowns), so they take the menu slide.
            menu_transform(ctx, popup_id, anchor, p);
        }
    }
}

/// The typing indicator: three dots that bounce and fade in a
/// staggered wave. Paints into a small strip the caller allocates
/// inline (for example next to the header's "typing" label).
/// Unlike the other helpers this one repaints on a 33 ms timer
/// for as long as it is mounted (50 ms visibly stepped the
/// bounce); mount it only while a typing state is actually
/// showing. The wave runs a full cycle in about two seconds,
/// with each dot a fifth of a cycle behind the last, which is
/// the tempo mainstream chat indicators settle at: quick enough
/// to read as alive, slow enough to never feel frantic.
pub fn typing_dots(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(30.0, 12.0), Sense::hover());
    let time = ui.input(|i| i.time);
    let painter = ui.painter();
    for i in 0..3 {
        let wave = (time * crate::motion::TYPING_WAVE_RATE + f64::from(i) * 0.65).sin() * 0.5 + 0.5;
        let lift = (wave as f32).powf(1.5);
        let center = Pos2::new(rect.left() + 4.0 + i as f32 * 10.0, rect.center().y - 2.2 * lift);
        let alpha = (110.0 + 130.0 * lift) as u8;
        painter.circle_filled(
            center,
            2.6,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha),
        );
    }
    ui.ctx().request_repaint_after(Duration::from_millis(crate::motion::TYPING_REPAINT_MS));
}

#[cfg(test)]
mod tests {
    use super::{
        activation_params, activation_scale, bump, ease_out, PopRun, StreamSeen, STREAM_SEEN_CAP,
    };

    #[test]
    fn stream_seen_stays_bounded_in_a_long_chat() {
        let mut s = StreamSeen {
            chat: 7,
            primed: true,
            seen: std::collections::HashSet::new(),
            cap_crossed_this_frame: false,
        };
        // A long session in one chat: 100k distinct messages
        // rendered one per frame. Before the cap the set grew to
        // the full 100k entries and never shrank until the user
        // switched chats.
        for id in 0..100_000u64 {
            s.begin_frame(7);
            s.observe(7, id);
            s.end_frame(7);
        }
        assert!(s.seen.len() <= STREAM_SEEN_CAP, "seen set bounded, got {}", s.seen.len());
    }

    /// Runs one full stream frame through the real
    /// begin/entrance/end flow and returns each message's
    /// entrance for that frame.
    fn stream_frame(ctx: &egui::Context, frame: u64, chat: u64, ids: &[u64]) -> Vec<(f32, f32)> {
        let out = std::cell::RefCell::new(Vec::new());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(800.0, 600.0),
            )),
            time: Some(frame as f64 * 0.05),
            ..Default::default()
        };
        let output = ctx.run_pass(input, |ctx| {
            // A bare root Ui: the stream helpers only touch
            // temp data through it, never layout.
            let ui = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("stream_test_root"),
                egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(800.0, 600.0),
                )),
            );
            super::begin_message_stream(&ui, chat);
            for &id in ids {
                out.borrow_mut().push(super::message_entrance(&ui, chat, id, true, true));
            }
            super::end_message_stream(&ui, chat);
        });
        output.drop_without_applying_deltas();
        out.into_inner()
    }

    #[test]
    fn stream_seen_pre_cap_history_stays_silent_after_a_cap_reset() {
        let ctx = egui::Context::default();
        let chat = 7;
        let history = [1u64, 2, 3];
        // Frame 1 primes the chat: its history never animates.
        let priming = stream_frame(&ctx, 0, chat, &history);
        assert!(priming.iter().all(|&e| e == (1.0, 0.0)), "priming frame is silent");
        // Frame 2 starts live and crosses the cap mid-frame:
        // history first, then enough new ids to overflow.
        let mut crossing: Vec<u64> = history.to_vec();
        crossing.extend(1_000..(1_000 + STREAM_SEEN_CAP as u64 + 1_000));
        let _ = stream_frame(&ctx, 1, chat, &crossing);
        // Frame 3 re-renders the pre-cap history. The cap reset
        // in frame 2 only re-primed that frame's suffix, so this
        // history must still be silent, not fresh.
        let after = stream_frame(&ctx, 2, chat, &history);
        assert!(
            after.iter().all(|&e| e == (1.0, 0.0)),
            "pre-cap history must not animate after a cap reset, got {after:?}"
        );
        // Frame 4: the same history is still silent, and a
        // genuine arrival animates again.
        let mut next = history.to_vec();
        next.push(999_999);
        let frame4 = stream_frame(&ctx, 3, chat, &next);
        assert!(frame4[..3].iter().all(|&e| e == (1.0, 0.0)), "history stays silent");
        assert_ne!(frame4[3], (1.0, 0.0), "a genuine arrival animates after re-priming");
    }

    #[test]
    fn stream_seen_freshness_survives_a_cap_reset() {
        let mut s = StreamSeen {
            chat: 7,
            primed: true,
            seen: std::collections::HashSet::new(),
            cap_crossed_this_frame: false,
        };
        s.begin_frame(7);
        assert!(s.observe(7, 1), "first sight after priming is fresh");
        assert!(!s.observe(7, 1), "second sight is not fresh");
        // Fill past the cap inside this same frame. The reset
        // starts a re-prime, but this frame only re-primed its
        // suffix, so its end must not complete the prime.
        for id in 2..(STREAM_SEEN_CAP as u64 + 2) {
            s.observe(7, id);
        }
        s.end_frame(7);
        assert!(!s.primed, "a mid-frame cap reset does not complete the re-prime");
        // The next frame is the first complete re-prime frame:
        // neither the message that crossed the cap nor a
        // pre-cap id animates on it.
        s.begin_frame(7);
        assert!(!s.observe(7, STREAM_SEEN_CAP as u64 + 1), "no spurious entrance after reset");
        assert!(!s.observe(7, 1), "pre-cap history stays silent on the re-prime frame");
        s.end_frame(7);
        assert!(s.primed, "one complete unprimed frame completes the re-prime");
        s.begin_frame(7);
        assert!(s.observe(7, 999_999), "a genuine arrival still animates after re-priming");
        s.end_frame(7);
        s.begin_frame(8);
        assert!(!s.observe(8, 5), "a chat switch primes silently");
        s.end_frame(8);
    }
    use crate::motion::MotionSetting;

    #[test]
    fn ease_out_endpoints_are_exact() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(-1.0), 0.0, "clamped below");
        assert_eq!(ease_out(2.0), 1.0, "clamped above");
    }

    #[test]
    fn bump_peaks_midway_and_settles_at_both_ends() {
        assert!(bump(0.0).abs() < 1e-6);
        assert!((bump(0.5) - 1.0).abs() < 1e-6);
        assert!(bump(1.0).abs() < 1e-4);
        assert!(bump(0.25) > 0.0 && bump(0.25) < 1.0);
    }

    #[test]
    fn badge_pop_shape_hits_the_wa_keyframe_stops() {
        assert!((super::badge_pop_shape(0.0) - 0.94).abs() < 1e-6, "dips to .94 at 0");
        assert!((super::badge_pop_shape(0.6) - 1.04).abs() < 1e-6, "peaks 1.04 at .6");
        assert!((super::badge_pop_shape(1.0) - 1.0).abs() < 1e-6, "settles at 1");
        assert!(super::badge_pop_shape(0.3) > 0.94 && super::badge_pop_shape(0.3) < 1.04);
        assert!(super::badge_pop_shape(0.8) > 1.0 && super::badge_pop_shape(0.8) < 1.04);
        assert_eq!(super::badge_pop_shape(-1.0), super::badge_pop_shape(0.0), "clamped below");
        assert_eq!(super::badge_pop_shape(2.0), 1.0, "clamped above");
    }

    #[test]
    fn activation_scale_endpoints_are_exactly_one() {
        for peak in [0.12, 0.05] {
            assert_eq!(activation_scale(0.0, peak), 1.0, "exact at the start");
            assert_eq!(activation_scale(1.0, peak), 1.0, "exact at the settle");
            assert_eq!(activation_scale(-0.5, peak), 1.0, "clamped before");
            assert_eq!(activation_scale(1.5, peak), 1.0, "clamped after");
        }
    }

    #[test]
    fn activation_scale_never_exceeds_its_peak() {
        // The Full peak sits inside the owner's 1.08-1.15 band;
        // Reduced is dampened well under it.
        let (full_secs, full_peak) = activation_params(MotionSetting::Full).unwrap();
        let (reduced_secs, reduced_peak) = activation_params(MotionSetting::Reduced).unwrap();
        assert!((1.08..=1.15).contains(&(1.0 + full_peak)), "Full peak in the spec band");
        assert!(reduced_peak < full_peak, "Reduced is dampened");
        assert!(reduced_secs < full_secs, "Reduced is shorter");
        assert_eq!(activation_params(MotionSetting::Off), None, "Off forbids the pop");
        for peak in [full_peak, reduced_peak] {
            for i in 0..=100 {
                let s = activation_scale(i as f32 / 100.0, peak);
                assert!((1.0..=1.0 + peak).contains(&s), "capped at step {i}");
            }
            assert!((activation_scale(0.5, peak) - (1.0 + peak)).abs() < 1e-6, "peak at midpoint");
        }
    }

    #[test]
    fn activation_pop_fires_on_the_selection_edge_and_finishes() {
        let full = MotionSetting::Full;
        let mut run = PopRun::default();
        // First sight primes silently, even when already active:
        // an app that opens on the Chats tab must not pop.
        assert_eq!(run.drive(10.0, true, false, full), (1.0, false));
        // Steady state: no run, no repaint requests, forever.
        assert_eq!(run.drive(10.5, true, false, full), (1.0, false));
        // Switching away and back is the activation edge.
        assert_eq!(run.drive(11.0, false, false, full), (1.0, false));
        let (s, running) = run.drive(12.0, true, false, full);
        assert_eq!(s, 1.0, "the pop starts from rest");
        assert!(running, "and reports itself in flight");
        let (s, running) = run.drive(12.08, true, false, full);
        assert!(s > 1.0 && s <= 1.12, "mid-pop inside the cap, got {s}");
        assert!(running);
        // Just past the duration's end (180 ms) the run is
        // finished, and it stays finished: the repaint contract
        // is terminal.
        assert_eq!(run.drive(12.19, true, false, full), (1.0, false));
        assert_eq!(run.drive(99.0, true, false, full), (1.0, false));
    }

    #[test]
    fn activation_pop_fires_on_tap_and_off_is_always_static() {
        let full = MotionSetting::Full;
        let mut run = PopRun::default();
        assert_eq!(run.drive(0.0, true, false, full), (1.0, false), "primed");
        // A tap on the already-active element fires through
        // `fired`, with no selection edge involved.
        let (_, running) = run.drive(1.0, true, true, full);
        assert!(running, "tap starts the pop");
        // Off yields exactly 1.0 on every input, even mid-run
        // and even on an explicit fire.
        assert_eq!(run.drive(1.05, true, true, MotionSetting::Off), (1.0, false));
        assert_eq!(run.drive(2.0, false, true, MotionSetting::Off), (1.0, false));
        assert_eq!(run.drive(3.0, true, false, MotionSetting::Off), (1.0, false));
    }
}
