//! The new-chat picker's username lookup dispatch (see
//! [`start_username_lookup`]).

use super::*;
use crate::state::App;

/// Starts the new-chat picker's lookup for a username:
/// the search text as typed (a leading `@` is kept; the
/// backend strips it), or the key-required retry for the
/// username that withheld its identity, carrying the key
/// the user typed. The dialog tracks the in-flight input
/// so a late outcome for a replaced input is ignored.
pub(crate) fn start_username_lookup(app: &mut App, username: String, with_key: bool) {
    let username = username.trim().to_owned();
    if username.is_empty()
        || app.panels.new_chat.username_checking.is_some()
        || app.session.username_lookup_in_flight.is_some()
    {
        // One username lookup at a time, session-wide: the
        // success event carries no input back, so a second
        // lookup starting while the first task may still
        // finish would make its answer unidentifiable. The
        // in-flight slot clears when the running lookup's
        // own outcome lands.
        return;
    }
    app.panels.new_chat.username_not_found = None;
    app.panels.new_chat.username_error = None;
    if !with_key {
        app.panels.new_chat.username_key_required = None;
        app.panels.new_chat.username_key.clear();
    }
    let username_key = if with_key {
        let key = app.panels.new_chat.username_key.trim().to_owned();
        if key.is_empty() {
            return;
        }
        Some(key)
    } else {
        None
    };
    if app.send_backend_outcome(BackendCommand::LookupUsername {
        username: username.clone(),
        username_key,
    }) {
        app.session.username_lookup_in_flight = Some(username.clone());
        app.panels.new_chat.username_checking = Some(username);
    }
}
