//! Chat-row merge protections for history and arrival
//! upserts: the fields an upsert cannot know are preserved
//! from the chat this client already holds. Split out of
//! `events/mod.rs` under the module fences' successor-swap
//! pattern (see MODULES.md).

use super::*;

/// The mute flag and its end time ride together: an
/// arrival upsert reporting "not muted" or a zero end must
/// not unmute a chat this client knows is muted, nor turn
/// a timed mute permanent by zeroing its end.
pub(super) fn protect_mute(merged: &mut LiveChat, known: Option<&Chat>) {
    // Same protection for mute: an arrival upsert reports
    // `false` without knowing better, so it must not unmute
    // a chat this client knows is muted. Server-side mute
    // changes have their own authoritative path
    // (MuteChanged events); this merge only protects the
    // stored value, exactly as for the timer above.
    if !merged.muted {
        if let Some(known) = known {
            // A timed mute whose end has already passed is
            // spent: carrying its flag without its end would
            // read as an indefinite mute that the expiry
            // pass (which skips rows with no end) never
            // lifts, so a lapsed mute is carried as unmuted.
            let now = i64::try_from(unix_now_secs()).unwrap_or(0);
            let known_until = i64::try_from(known.mute_until).unwrap_or(0);
            let spent = known.mute_until != 0 && known_until <= now;
            merged.muted = known.muted && !spent;
        }
    }
    // The mute's end time gets the same protection, and
    // without it the protection above was a trap: an
    // arrival upsert reports mute_until 0 ("no end"),
    // the merge kept `muted` but zeroed the end, and a
    // timed mute silently became a permanent one. Only a
    // live timed mute is preserved (a known end already in
    // the past is spent either way), and real unmutes and
    // re-mutes arrive through MuteChanged, never through
    // this merge.
    if merged.mute_until == 0 {
        if let Some(known) = known {
            let now = i64::try_from(unix_now_secs()).unwrap_or(0);
            let known_until = i64::try_from(known.mute_until).unwrap_or(0);
            if known.muted && known_until > now {
                merged.mute_until = known_until;
            }
        }
    }
}
