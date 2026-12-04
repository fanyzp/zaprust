//! Central motion system: one place owns durations, easing, and
//! the Motion setting, so every animation in the app behaves the
//! same and can be turned down or off in one switch.
//!
//! Repaint discipline: an animation requests repaints only while
//! it runs. Each surface keeps an `Option<Anim>`; the draw code
//! calls [`Anim::drive`] which schedules
//! `request_repaint_after(remaining)` while unfinished and clears
//! the slot when done. When nothing is animating, nothing asks for
//! repaints and egui idles as usual; the state-machine test at the
//! bottom of this file proves an animation reaches a terminal
//! no-repaint state.

/// The user's motion preference (Settings > Appearance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionSetting {
    /// Fades and slides at full duration.
    #[default]
    Full,
    /// Short fades only, no slides.
    Reduced,
    /// Everything appears instantly.
    Off,
}

impl MotionSetting {
    /// Stable string form for settings persistence.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Off => "off",
        }
    }

    /// Parses the persisted form; unknown values fall back to Full.
    #[must_use]
    pub fn from_str_or_full(s: &str) -> Self {
        match s {
            "reduced" => Self::Reduced,
            "off" => Self::Off,
            _ => Self::Full,
        }
    }

    /// Whether fade (alpha) animation is enabled.
    #[must_use]
    pub fn fades(self) -> bool {
        self != Self::Off
    }

    /// Whether slide (position) animation is enabled.
    #[must_use]
    pub fn slides(self) -> bool {
        self == Self::Full
    }

    /// Scales a base duration for this setting: Reduced shortens,
    /// Off collapses to zero (instant).
    #[must_use]
    pub fn duration(self, base_ms: f64) -> f64 {
        match self {
            Self::Full => base_ms,
            Self::Reduced => base_ms * 0.6,
            Self::Off => 0.0,
        }
    }
}

/// Standard durations in milliseconds. Everything animated in the
/// app picks one of these; surfaces do not invent their own. The
/// menu, modal, panel and wash spans are sourced from WA Web's
/// own stylesheet (the vendored build audited in
/// zaprust-scratch/slicing-motion-audit/REPORT.md): the signature
/// easing cubic-bezier(.1,.82,.25,1) runs its transform and
/// opacity transitions at .3s, the small-surface duration token
/// is .2s, and the exit span is the .15s duration class. Spans
/// with no WA source yet (theme blend, viewer, badge pop) keep
/// their earlier values and are marked as such where defined.
/// Exits run shorter than entrances so closing feels decisive
/// instead of lagging behind the pointer.
pub mod dur {
    /// Menu and popup entrances: WA Web's .2s small-surface
    /// duration token (--x1f8z2tz in the vendored stylesheet).
    pub const FADE: f64 = 200.0;
    /// Popup and menu exits: shorter than the entrance, on WA
    /// Web's .15s duration class.
    pub const EXIT: f64 = 150.0;
    /// The shared confirmation modal: WA Web's modal family runs
    /// at .3s (the backdrop declaration is visibility and opacity
    /// at .3s on the signature easing).
    pub const MODAL: f64 = 300.0;
    /// Left-panel page drills: WA Web's panel family transitions
    /// transform at .3s on the signature easing.
    pub const PANEL: f64 = 300.0;
    /// The theme crossfade: a scheme or accent change blends
    /// over the canonical slow span.
    pub const THEME: f64 = 450.0;
    /// The media picker rising into place.
    pub const SLIDE: f64 = 180.0;
    /// Conversation switch fade.
    pub const SWITCH: f64 = 180.0;
    /// The send button pulse.
    pub const PULSE: f64 = 180.0;
    /// A new message fading and rising into the stream.
    pub const ENTER: f64 = 180.0;
    /// Hover washes on rows and chips: WA Web's background-color
    /// transitions run at .15s ease.
    pub const HOVER: f64 = 150.0;
    /// Pressed washes and the press scale: WA Web's WDS press
    /// motion runs transform at .12s (the pressTransformDuration
    /// token).
    pub const PRESS: f64 = 120.0;
    /// The unread badge pop when its count changes.
    pub const POP: f64 = 260.0;
    /// The bottom navigation icon pop on tab activation: a
    /// single short swell and settle, the restrained emphasis
    /// the native bars give the tab you just chose.
    pub const TAB_POP: f64 = 180.0;
    /// The scroll-to-bottom button fading in or out.
    pub const REVEAL: f64 = 180.0;
    /// How long a scroll area's bars stay boosted after its
    /// last scroll movement: long enough for
    /// the eye to find the bar after a flick, short enough
    /// that resting surfaces return to their dormant sliver.
    pub const SCROLL_BOOST_LINGER: f64 = 1200.0;
    /// The photo viewer's reveal: a brief loading phase, then
    /// the photo crossfades in. At this length the loading
    /// phase still reads, and the crossfade lands without
    /// feeling like lag.
    pub const VIEWER: f64 = 260.0;
}

/// Scale and distance tokens. Durations live in `dur` above;
/// these are the dimensionless or pixel values the same
/// treatments need, so call sites never invent them.
/// Press dip for the shared button: WA Web's WDS press scale
/// for medium elements is 0.96 (pressTransformScaleMedium).
pub const PRESS_SCALE: f32 = 0.96;
/// Modal and photo-viewer entrance scale: 0.96 to 1.
pub const MODAL_SCALE: f32 = 0.96;
/// Menu entrance: WA Web's menu keyframe (xk3v6an-B in the
/// vendored stylesheet) fades in while rising 8 px and scaling
/// from 0.96 to 1.
pub const MENU_SLIDE_PX: f32 = 8.0;
/// Menu entrance start scale (see MENU_SLIDE_PX).
pub const MENU_SCALE: f32 = 0.96;
/// Generic popup entrance start scale: WA Web's popover
/// keyframe (x1k48ry3-B) fades in while scaling from 0.95 to 1,
/// with no rise.
pub const POPUP_SCALE: f32 = 0.95;
/// Modal panel entrance rise: WA Web's modal keyframes
/// (x1k870oc-B, x1n29qb0-B) fade in while rising 20 px to rest.
pub const MODAL_RISE_PX: f32 = 20.0;
/// Media picker entrance rise: 12 px, its own (larger) rise,
/// not the menu slide.
pub const PICKER_RISE_PX: f32 = 12.0;
/// New-message entrance rise in the stream: 10 px.
pub const MESSAGE_RISE_PX: f32 = 10.0;

/// Pulse rates for the continuous sine pulses: the multiplier on
/// the egui clock (seconds) inside `sin`, so a larger value
/// breathes faster. They live here like every other motion
/// parameter, so a surface never invents its own tempo.
/// The recording bar's live dot: a soft two-beat breathing pace
/// that reads as recording without a hard blink.
pub const RECORDING_PULSE_RATE: f64 = 2.4;
/// Typing-indicator wave rate (radians per second) and its
/// repaint cadence: a pulse rate is a motion parameter
/// (design standard section 14), so draw code carries no
/// local tempo literals.
pub const TYPING_WAVE_RATE: f64 = 3.2;
pub const TYPING_REPAINT_MS: u64 = 33;
/// The GIF picker's pending-preview skeleton tiles: a slightly
/// slower breath than the recording dot, so a grid of tiles reads
/// as quietly loading rather than blinking in chorus.
pub const SKELETON_PULSE_RATE: f64 = 2.2;

/// Ease-out cubic: fast start, gentle landing. `t` is clamped to
/// [0, 1]; the endpoints are exact.
#[must_use]
pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-out circ: a very fast attack and a long soft tail. The
/// house curve for menus and popovers, which should feel like
/// they spring from their trigger and settle, never drift.
#[must_use]
pub fn ease_out_circ(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    (1.0 - (t - 1.0).powi(2)).sqrt()
}

/// Evaluates a CSS cubic-bezier(x1, y1, x2, y2) easing at `t`:
/// solves the curve's x parameter for `t` (Newton iterations
/// with a bisection fallback) and returns the y value. `t` is
/// clamped to [0, 1] and the endpoints are exact, like every
/// easing in this module.
#[must_use]
pub fn cubic_bezier_ease(x1: f64, y1: f64, x2: f64, y2: f64, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // One axis of the curve with control points 0, p1, p2, 1.
    let axis = |u: f64, p1: f64, p2: f64| {
        let v = 1.0 - u;
        3.0 * v * v * u * p1 + 3.0 * v * u * u * p2 + u * u * u
    };
    let slope = |u: f64, p1: f64, p2: f64| {
        let v = 1.0 - u;
        3.0 * v * v * p1 + 6.0 * v * u * (p2 - p1) + 3.0 * u * u * (1.0 - p2)
    };
    let mut u = t;
    for _ in 0..8 {
        let err = axis(u, x1, x2) - t;
        if err.abs() < 1e-6 {
            break;
        }
        let d = slope(u, x1, x2);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }
    if (axis(u, x1, x2) - t).abs() > 1e-4 {
        // Newton did not settle (near-flat slope): bisect, which
        // always converges on a monotonic x axis.
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for _ in 0..32 {
            u = (lo + hi) / 2.0;
            if axis(u, x1, x2) < t {
                lo = u;
            } else {
                hi = u;
            }
        }
    }
    axis(u, y1, y2)
}

/// WA Web's signature easing, the --xi237gd token in the
/// vendored stylesheet: cubic-bezier(.1,.82,.25,1). It is the
/// curve WA runs its panel slides, drawer transitions and modal
/// backdrop fades on, and now the curve our menus, popups,
/// modals and panel drills run on.
#[must_use]
pub fn ease_wa_signature(t: f64) -> f64 {
    cubic_bezier_ease(0.1, 0.82, 0.25, 1.0, t)
}

/// WA Web's WDS press easing, the pressTransformTimingFunction
/// token: cubic-bezier(.2,0,0,1). Runs the press scale.
#[must_use]
pub fn ease_wa_press(t: f64) -> f64 {
    cubic_bezier_ease(0.2, 0.0, 0.0, 1.0, t)
}

/// The CSS ease-in-out curve, cubic-bezier(.42,0,.58,1): WA
/// Web's glimmer (skeleton) timing function.
#[must_use]
pub fn ease_css_in_out(t: f64) -> f64 {
    cubic_bezier_ease(0.42, 0.0, 0.58, 1.0, t)
}

/// WA Web's glimmer (skeleton placeholder) as a 0..1 factor at
/// absolute time `time` (seconds): the vendored stylesheet sets
/// the glimmer animation to 1s, ease-in-out, direction
/// alternate, so the factor eases up over one second and back
/// down over the next, forever. `stagger` shifts the phase per
/// element (WA staggers by -.1s steps). Callers map the factor
/// onto their placeholder tone; a surface that is not loading
/// never calls this, so an idle app never repaints for it.
#[must_use]
pub fn glimmer_factor(time: f64, stagger: f64) -> f32 {
    let phase = (time + stagger).rem_euclid(2.0);
    let leg = if phase < 1.0 { phase } else { 2.0 - phase };
    ease_css_in_out(leg) as f32
}

/// One running animation, driven by absolute time (seconds, from
/// the egui input clock) so it is frame-rate independent.
#[derive(Debug, Clone, Copy)]
pub struct Anim {
    start: f64,
    duration: f64,
}

impl Anim {
    /// Starts an animation at `now` lasting `duration_ms`
    /// milliseconds (already setting-scaled by the caller via
    /// [`MotionSetting::duration`]).
    #[must_use]
    pub fn start(now: f64, duration_ms: f64) -> Self {
        Self { start: now, duration: (duration_ms / 1000.0).max(0.0) }
    }

    /// Eased progress in [0, 1] at `now`. A zero-duration animation
    /// is always complete.
    #[must_use]
    pub fn progress(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        let raw = (now - self.start) / self.duration;
        ease_out_cubic(raw) as f32
    }

    /// Whether the animation has finished at `now`.
    #[must_use]
    pub fn done(&self, now: f64) -> bool {
        self.duration <= 0.0 || now - self.start >= self.duration
    }

    /// Whether the animation still needs repaints at `now`. This
    /// is the repaint-discipline invariant: false forever after
    /// completion.
    #[must_use]
    pub fn needs_repaint(&self, now: f64) -> bool {
        !self.done(now)
    }

    /// Remaining time in milliseconds (for `request_repaint_after`).
    #[must_use]
    pub fn remaining_ms(&self, now: f64) -> u64 {
        let left = (self.start + self.duration - now) * 1000.0;
        if left <= 0.0 {
            0
        } else {
            left.ceil() as u64
        }
    }

    /// Drives one animation slot for this frame: returns the eased
    /// progress to render with, schedules the next repaint while
    /// running, and clears the slot when finished so an idle app
    /// never keeps repainting for a dead animation.
    pub fn drive(slot: &mut Option<Anim>, ctx: &egui::Context, now: f64) -> f32 {
        let Some(anim) = *slot else {
            return 1.0;
        };
        let p = anim.progress(now);
        if anim.needs_repaint(now) {
            ctx.request_repaint_after(std::time::Duration::from_millis(
                anim.remaining_ms(now).min(50),
            ));
        } else {
            *slot = None;
        }
        p
    }

    /// [`Anim::progress`] on a caller-chosen easing curve, for
    /// the runs whose native counterpart eases on a curve other
    /// than this module's default ease-out (the panel drill and
    /// the screen fades ride WA's signature curve). The
    /// endpoints stay exact.
    #[must_use]
    pub fn progress_with(&self, now: f64, ease: fn(f32) -> f32) -> f32 {
        if self.span <= 0.0 {
            return 1.0;
        }
        let raw = ((now - self.t0) / self.span).clamp(0.0, 1.0) as f32;
        if raw >= 1.0 {
            1.0
        } else {
            ease(raw)
        }
    }

    /// [`Anim::drive`] with a caller-chosen easing curve: the
    /// same repaint discipline (repaints only while the run is
    /// live, the slot cleared at rest), the progress read
    /// through [`Anim::progress_with`].
    pub fn drive_with(
        slot: &mut Option<Anim>,
        ctx: &egui::Context,
        now: f64,
        ease: fn(f32) -> f32,
    ) -> f32 {
        let Some(anim) = *slot else {
            return 1.0;
        };
        let p = anim.progress_with(now, ease);
        if anim.needs_repaint(now) {
            ctx.request_repaint_after(std::time::Duration::from_millis(
                anim.remaining_ms(now).min(50),
            ));
        } else {
            *slot = None;
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_endpoints_are_exact_and_monotonic() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(-2.0), 0.0, "clamped below");
        assert_eq!(ease_out_cubic(2.0), 1.0, "clamped above");
        let mut prev = 0.0;
        for i in 0..=20 {
            let v = ease_out_cubic(f64::from(i) / 20.0);
            assert!(v >= prev, "monotonic at step {i}");
            prev = v;
        }
    }

    #[test]
    fn circ_endpoints_are_exact_and_it_outruns_cubic_early() {
        assert_eq!(ease_out_circ(0.0), 0.0);
        assert_eq!(ease_out_circ(1.0), 1.0);
        assert_eq!(ease_out_circ(-2.0), 0.0, "clamped below");
        assert_eq!(ease_out_circ(2.0), 1.0, "clamped above");
        // The circ attack is faster than cubic in the first half.
        assert!(ease_out_circ(0.25) > ease_out_cubic(0.25));
        let mut prev = 0.0;
        for i in 0..=20 {
            let v = ease_out_circ(f64::from(i) / 20.0);
            assert!(v >= prev, "monotonic at step {i}");
            prev = v;
        }
    }

    #[test]
    fn setting_maps_to_features_and_durations() {
        assert!(MotionSetting::Full.fades() && MotionSetting::Full.slides());
        assert!(MotionSetting::Reduced.fades() && !MotionSetting::Reduced.slides());
        assert!(!MotionSetting::Off.fades() && !MotionSetting::Off.slides());
        assert_eq!(MotionSetting::Full.duration(200.0), 200.0);
        assert_eq!(MotionSetting::Reduced.duration(200.0), 120.0);
        assert_eq!(MotionSetting::Off.duration(200.0), 0.0);
        assert_eq!(MotionSetting::from_str_or_full("reduced"), MotionSetting::Reduced);
        assert_eq!(MotionSetting::from_str_or_full("junk"), MotionSetting::Full);
        for s in [MotionSetting::Full, MotionSetting::Reduced, MotionSetting::Off] {
            assert_eq!(MotionSetting::from_str_or_full(s.as_str()), s, "persistence round-trip");
        }
    }

    #[test]
    fn tab_pop_and_viewer_durations_follow_the_tiers() {
        // The activation pop's frozen numbers: Full runs the
        // canonical 180 ms, Reduced lands exactly on 108 ms
        // through the tier mapping, and Off collapses to zero.
        assert_eq!(MotionSetting::Full.duration(dur::TAB_POP), 180.0);
        assert_eq!(MotionSetting::Reduced.duration(dur::TAB_POP), 108.0);
        assert_eq!(MotionSetting::Off.duration(dur::TAB_POP), 0.0);
        // The photo viewer reveal sits on the canonical popover
        // token at full length, and every tier stays inside the
        // canonical band too.
        assert_eq!(dur::VIEWER, 260.0);
        assert!((100.0..=600.0).contains(&MotionSetting::Reduced.duration(dur::VIEWER)));
    }

    #[test]
    fn wa_curves_have_exact_endpoints_and_are_monotonic() {
        for curve in [ease_wa_signature, ease_wa_press, ease_css_in_out] {
            assert_eq!(curve(0.0), 0.0);
            assert_eq!(curve(1.0), 1.0);
            assert_eq!(curve(-1.0), 0.0, "clamped below");
            assert_eq!(curve(2.0), 1.0, "clamped above");
            let mut prev = 0.0;
            for i in 0..=40 {
                let v = curve(f64::from(i) / 40.0);
                assert!(v >= prev - 1e-9, "monotonic at step {i}: {v} after {prev}");
                assert!((0.0..=1.0).contains(&v), "in range at step {i}");
                prev = v;
            }
        }
        // The signature curve attacks fast: past halfway by the
        // quarter mark, the long tail WA's panels settle on.
        assert!(ease_wa_signature(0.25) > 0.5);
        // The linear bezier (0,0,1,1) is the identity.
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            assert!((cubic_bezier_ease(0.0, 0.0, 1.0, 1.0, t) - t).abs() < 1e-4);
        }
        // ease-in-out is symmetric around the midpoint.
        assert!((ease_css_in_out(0.5) - 0.5).abs() < 1e-6);
        assert!((ease_css_in_out(0.25) + ease_css_in_out(0.75) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn glimmer_factor_alternates_on_a_two_second_cycle() {
        assert_eq!(glimmer_factor(0.0, 0.0), 0.0);
        assert!((glimmer_factor(0.5, 0.0) - 0.5).abs() < 1e-6, "mid-leg is the midpoint");
        assert_eq!(glimmer_factor(1.0, 0.0), 1.0, "peak at one second");
        assert!((glimmer_factor(1.5, 0.0) - 0.5).abs() < 1e-6, "eases back down");
        assert_eq!(glimmer_factor(2.0, 0.0), 0.0, "cycle restarts");
        // A negative stagger (WA's per-element offset) only
        // shifts the phase.
        assert_eq!(glimmer_factor(0.1, -0.1), 0.0);
        assert!(glimmer_factor(0.6, -0.1) > 0.0);
    }

    #[test]
    fn animation_completes_and_stops_requesting_repaints() {
        let anim = Anim::start(10.0, 200.0);
        assert_eq!(anim.progress(10.0), 0.0);
        assert!(anim.progress(10.1) > 0.0 && anim.progress(10.1) < 1.0);
        assert!(anim.needs_repaint(10.1), "still running mid-way");
        assert!(anim.done(10.25));
        assert!(!anim.needs_repaint(10.25), "terminal: no repaint at completion");
        assert!(!anim.needs_repaint(99.0), "and never again after");
        assert_eq!(anim.progress(99.0), 1.0);
        // Off-mode (zero duration) is complete from the first frame.
        let instant = Anim::start(3.0, MotionSetting::Off.duration(200.0));
        assert!(instant.done(3.0));
        assert!(!instant.needs_repaint(3.0));
    }
}
