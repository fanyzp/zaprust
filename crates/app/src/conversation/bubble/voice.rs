//! Voice note bubble geometry: the play pill, the waveform
//! lane, the download slot and the playback speeds.

use eframe::egui::{Pos2, Rect, Vec2};

/// Playback snapshot for one voice message: how far through it the
/// player is, whether it is audibly playing right now, and the rate
/// chosen on the speed pill.
#[derive(Clone, Copy)]
pub(crate) struct VoiceSnap {
    /// Progress through the message, 0.0 to 1.0.
    pub(crate) progress: f32,
    /// True while playing; false while paused mid-message.
    pub(crate) playing: bool,
    /// Playback rate shown on the speed pill (1.0, 1.5 or 2.0).
    pub(crate) speed: f32,
    /// Seconds of the note the output has actually consumed,
    /// read from the playback engine (not derived from the
    /// declared duration).
    pub(crate) elapsed_secs: f32,
}

/// Playback rates the speed pill cycles through, in order.
pub(super) const VOICE_SPEEDS: [f32; 3] = [1.0, 1.5, 2.0];

/// The pill step after `current` (1x to 1.5x to 2x, then back
/// to 1x). Pure: the per-message rates themselves live in the
/// app's playback state (see `App::voice_speed`), this module
/// only owns the pill's geometry and labels.
pub(crate) fn next_voice_speed(current: f32) -> f32 {
    VOICE_SPEEDS.iter().copied().find(|s| *s > current + 0.01).unwrap_or(VOICE_SPEEDS[0])
}

/// The pill step below `current` (2x to 1.5x to 1x, clamped
/// at 1x). Pure, like [`next_voice_speed`].
pub(crate) fn prev_voice_speed(current: f32) -> f32 {
    VOICE_SPEEDS.iter().copied().rev().find(|s| *s < current - 0.01).unwrap_or(VOICE_SPEEDS[0])
}

/// The speed pill's label for a rate: "1x", "1.5x" or "2x".
pub(super) fn speed_label(speed: f32) -> &'static str {
    if (speed - 1.5).abs() < 0.01 {
        "1.5x"
    } else if (speed - 2.0).abs() < 0.01 {
        "2x"
    } else {
        "1x"
    }
}

/// Voice note geometry, shared by the measure, paint and hit-test
/// passes so the speed pill's click target is exactly what is drawn.
/// The kind area is 48 px tall: play disc on the left, waveform and
/// speed pill on the upper row, duration under the waveform.
pub(super) const VOICE_H: f32 = 48.0;
pub(super) const VOICE_PILL_W: f32 = 42.0;
pub(super) const VOICE_PILL_H: f32 = 22.0;

/// The lane the hover chevron owns at the bubble's top-right
/// corner, reserved out of the voice row's right side: the
/// chevron's zone starts 30 px left of the bubble's right edge
/// and the content ends 9 px short of it, so the row's own
/// controls (the speed pill, the download chip) stop 24 px
/// short of the content's right edge, which puts their right
/// edge 3 px clear of the zone, and never sit under the
/// chevron, whose click would otherwise steal theirs.
pub(super) const CHEVRON_LANE: f32 = 24.0;

/// The speed pill's rect for a voice bubble whose content origin is
/// `(x, y)` with inner width `inner_w`.
pub(super) fn voice_pill_rect(x: f32, y: f32, inner_w: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + inner_w - CHEVRON_LANE - VOICE_PILL_W, y + 5.0),
        Vec2::new(VOICE_PILL_W, VOICE_PILL_H),
    )
}

/// The waveform strip's rect for a voice bubble whose content
/// origin is `(x, y)` with inner width `inner_w`: the bars start
/// right of the play disc and stop short of the speed pill while a
/// session is active, and short of the download chip while a
/// received note has no session, so the bars never run under
/// either control and read as clipped by the bubble's right edge.
/// Shared by the paint and hit-test passes so
/// seeking lands exactly on the bars the user sees. Vertically it
/// covers the bars (centred on `y + 16`) with a little slack.
pub(super) fn voice_wave_rect(x: f32, y: f32, inner_w: f32, session: bool, download: bool) -> Rect {
    let reserve = if session {
        VOICE_PILL_W + 8.0 + CHEVRON_LANE
    } else if download {
        VOICE_DL + 8.0 + CHEVRON_LANE
    } else {
        0.0
    };
    // The right edge never crosses the left: on a bubble too
    // narrow for the play disc plus the reserve, the strip is
    // empty rather than inverted (an inverted rect panics the
    // playhead clamp in the paint pass).
    let x1 = (x + inner_w - reserve).max(x + 52.0);
    Rect::from_min_max(Pos2::new(x + 52.0, y + 4.0), Pos2::new(x1, y + 28.0))
}

/// The seek fraction for a pointer x inside the waveform strip.
pub(super) fn voice_seek_fraction(wave: Rect, px: f32) -> f32 {
    if wave.width() <= 0.0 {
        return 0.0;
    }
    ((px - wave.left()) / wave.width()).clamp(0.0, 1.0)
}

/// The download chip's rect for an incoming voice note's top-right
/// corner. Hidden while a playback session parks the speed pill
/// there; see the paint and hit-test passes.
pub(super) const VOICE_DL: f32 = 26.0;

pub(super) fn voice_dl_rect(x: f32, y: f32, inner_w: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + inner_w - CHEVRON_LANE - VOICE_DL - 2.0, y + 2.0),
        Vec2::splat(VOICE_DL),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_waveform_reserves_the_download_and_speed_slots() {
        let plain = voice_wave_rect(0.0, 0.0, 264.0, false, false);
        assert_eq!(plain.right(), 264.0);
        let with_dl = voice_wave_rect(0.0, 0.0, 264.0, false, true);
        assert_eq!(with_dl.right(), 264.0 - VOICE_DL - 8.0 - CHEVRON_LANE);
        let with_pill = voice_wave_rect(0.0, 0.0, 264.0, true, false);
        assert_eq!(with_pill.right(), 264.0 - VOICE_PILL_W - 8.0 - CHEVRON_LANE);
    }

    #[test]
    fn voice_waveform_never_inverts_on_a_narrow_bubble() {
        // Inner width below the play disc plus the download
        // reserve: the strip collapses to empty at its left
        // edge instead of inverting (the paint pass clamps the
        // playhead into this rect, and an inverted clamp
        // panics).
        let wave = voice_wave_rect(10.0, 0.0, 40.0, false, true);
        assert_eq!(wave.left(), 62.0);
        assert_eq!(wave.right(), wave.left());
        assert_eq!(wave.width(), 0.0);
        // The clamp the paint pass performs is panic-free on it.
        let _ = 20.0_f32.clamp(wave.left(), wave.right());
    }
}
