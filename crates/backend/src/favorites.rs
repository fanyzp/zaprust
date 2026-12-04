//! The favorites list arithmetic shared by the real and fake
//! backends. The account's favorites live in a single app-state
//! record, so setting or unsetting one chat rewrites the whole
//! list: the new list is always built from the complete current
//! list, never from a partial guess.

/// Why a toggle was refused before anything was sent: this
/// session has not received the account's favorites sync yet,
/// so the current list is unknown and a whole-list rewrite
/// could drop favorites set on other devices.
pub(crate) const FAVORITES_NOT_SYNCED: &str =
    "Favorites have not synced from the account yet, so changing them now could drop favorites set on another device. Try again once sync finishes.";

/// The complete favorites list after toggling one chat.
/// `current` is the account's synced list for this session;
/// `None` refuses the toggle instead of guessing. Adding keeps
/// the existing order and appends a new favorite at the end;
/// removing drops only the named chat.
pub(crate) fn next_favorites(
    current: Option<&[String]>,
    chat_jid: &str,
    favorite: bool,
) -> Result<Vec<String>, String> {
    let Some(current) = current else {
        return Err(FAVORITES_NOT_SYNCED.to_owned());
    };
    let mut next: Vec<String> = current.to_vec();
    if favorite {
        if !next.iter().any(|jid| jid == chat_jid) {
            next.push(chat_jid.to_owned());
        }
    } else {
        next.retain(|jid| jid != chat_jid);
    }
    Ok(next)
}

/// Rewrites a known favorites list in place with one chat
/// toggled, keeping the current list when the toggle is
/// refused. The fake backend's scripted state is complete by
/// construction, so its list is always known.
pub(crate) fn rewrite_in_place(state: &mut Vec<String>, chat_jid: &str, action: crate::ChatAction) {
    let favorite = action == crate::ChatAction::Favorite;
    if let Ok(next) = next_favorites(Some(state), chat_jid, favorite) {
        *state = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn toggle_on_preserves_all_pre_existing_favorites() {
        let current = list(&["111@s.whatsapp.net", "222@g.us", "333@s.whatsapp.net"]);
        let next = next_favorites(Some(&current), "444@s.whatsapp.net", true).unwrap();
        assert_eq!(
            next,
            list(&["111@s.whatsapp.net", "222@g.us", "333@s.whatsapp.net", "444@s.whatsapp.net"]),
            "a toggle on must carry every pre-existing favorite, in order"
        );
    }

    #[test]
    fn toggle_on_an_existing_favorite_changes_nothing() {
        let current = list(&["111@s.whatsapp.net", "222@g.us"]);
        let next = next_favorites(Some(&current), "222@g.us", true).unwrap();
        assert_eq!(next, current, "no duplicate, no reorder");
    }

    #[test]
    fn toggle_off_removes_only_the_target() {
        let current = list(&["111@s.whatsapp.net", "222@g.us", "333@s.whatsapp.net"]);
        let next = next_favorites(Some(&current), "222@g.us", false).unwrap();
        assert_eq!(next, list(&["111@s.whatsapp.net", "333@s.whatsapp.net"]));
    }

    #[test]
    fn toggle_off_the_last_favorite_leaves_an_empty_list() {
        let current = list(&["111@s.whatsapp.net"]);
        let next = next_favorites(Some(&current), "111@s.whatsapp.net", false).unwrap();
        assert!(next.is_empty());
    }

    #[test]
    fn toggle_off_a_chat_that_is_not_favorite_changes_nothing() {
        let current = list(&["111@s.whatsapp.net"]);
        let next = next_favorites(Some(&current), "999@s.whatsapp.net", false).unwrap();
        assert_eq!(next, current);
    }

    #[test]
    fn an_unsynced_session_refuses_both_directions() {
        for favorite in [true, false] {
            let err = next_favorites(None, "111@s.whatsapp.net", favorite).unwrap_err();
            assert_eq!(err, FAVORITES_NOT_SYNCED);
        }
    }

    #[test]
    fn a_synced_empty_list_is_known_and_toggleable() {
        let next = next_favorites(Some(&[]), "111@s.whatsapp.net", true).unwrap();
        assert_eq!(next, list(&["111@s.whatsapp.net"]));
    }
}
