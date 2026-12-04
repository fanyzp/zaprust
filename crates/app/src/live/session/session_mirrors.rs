//! Session mirror cleanup at the end of a live session
//! (see [`clear_contact_and_privacy_mirrors`]).

use crate::state::SessionState;

/// The fetched About texts and the reported
/// privacy values are the ended account's mirrors
/// too: the next session asks and adopts its own
/// (the fetch-once marks went in
/// release_in_flight_state). The exception lists
/// follow their own contract: a fresh session
/// starts from what it can see, not from what the
/// ended session set.
pub(super) fn clear_contact_and_privacy_mirrors(session: &mut SessionState) {
    session.contact_about.clear();
    session.contact_info.clear();
    session.privacy_state.clear();
    session.privacy_exception_lists.clear();
}
