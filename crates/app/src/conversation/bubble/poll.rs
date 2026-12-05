//! Poll bubble geometry and option marks.

/// One poll option row's height for a label laid out to
/// `label_h`: the label, a 5 px gap, the 4 px vote bar and
/// the breathing room under it, floored at the 36 px the
/// one-line row has always taken. Measure and paint share
/// this so the bar can never land on a wrapped second line.
pub(super) fn poll_option_row_h(label_h: f32) -> f32 {
    (label_h + 16.0).max(36.0)
}

/// Whether a quiz's correct answer is revealed to this
/// viewer: the creator always sees it, everyone else only
/// after voting, matching the official client's quiz
/// behavior. A plain poll (no correct answer) never reveals.
pub(super) fn quiz_reveal(correct: Option<usize>, mine: bool, my_votes: &[usize]) -> bool {
    correct.is_some() && (mine || !my_votes.is_empty())
}

/// Paints the mark inside one poll option's box at `pos`:
/// the vote check for an option the viewer picked, and on a
/// revealed quiz the correct option's check (in place of a
/// vote mark when the viewer did not pick it) or a wrong
/// pick's cross instead.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_poll_option_mark(
    painter: &eframe::egui::Painter,
    t: core::theme::Tokens,
    pos: eframe::egui::Pos2,
    reveal: bool,
    correct: Option<usize>,
    opt_idx: usize,
    my_votes: &[usize],
    bubble_color: eframe::egui::Color32,
) {
    // An option the user voted for carries the icon font's
    // check inside its box, the same mark the rest of the
    // app uses.
    if my_votes.contains(&opt_idx) && !(reveal && correct != Some(opt_idx)) {
        crate::icons::draw(
            painter,
            crate::icons::Icon::Check,
            pos,
            crate::icons::SIZE_BADGE,
            crate::theme::rgb(t.accent),
            bubble_color,
        );
    }
    if reveal && correct == Some(opt_idx) && !my_votes.contains(&opt_idx) {
        crate::icons::draw(
            painter,
            crate::icons::Icon::Check,
            pos,
            crate::icons::SIZE_BADGE,
            crate::theme::rgb(t.accent),
            bubble_color,
        );
    } else if reveal && correct != Some(opt_idx) && my_votes.contains(&opt_idx) {
        crate::icons::draw(
            painter,
            crate::icons::Icon::X,
            pos,
            crate::icons::SIZE_BADGE,
            crate::theme::rgb(t.danger),
            bubble_color,
        );
    }
}
