//! Poll bubble geometry.

/// One poll option row's height for a label laid out to
/// `label_h`: the label, a 5 px gap, the 4 px vote bar and
/// the breathing room under it, floored at the 36 px the
/// one-line row has always taken. Measure and paint share
/// this so the bar can never land on a wrapped second line.
pub(super) fn poll_option_row_h(label_h: f32) -> f32 {
    (label_h + 16.0).max(36.0)
}
