//! Setting and unsetting favorite chats through app state.
//!
//! The pinned library has no public favorites setter; it only
//! dispatches the inbound sync. The wire shape is the one its
//! own tests build: a `FavoritesAction` in the `regular_high`
//! collection under the literal index `["favorites"]` (the
//! `schemas::FAVORITES` registry entry, whose only index part
//! is that literal, so no index arguments are passed), sent
//! with the generic patch machinery in
//! `Client::send_app_state_action`. The action is a whole-list
//! `Set`: every send carries the complete favorites list and
//! replaces the previous one, so the list sent here is always
//! computed from the session's synced list by
//! [`crate::favorites::next_favorites`], which refuses when no
//! favorites sync has arrived this session.

use whatsapp_rust::prelude::*;

use super::util::unix_now;

/// The `SyncActionValue` for one favorites `Set`, built the
/// same way the library's favorites tests build it: one
/// `Favorite` per chat JID, in list order, under
/// `favorites_action`, with the value's epoch-ms timestamp.
pub(crate) fn favorites_value(chat_jids: &[String], timestamp_ms: i64) -> wa::SyncActionValue {
    let mut proto = wa::SyncActionValue::default();
    proto.favorites_action = MessageField::some({
        let mut proto = wa::sync_action_value::FavoritesAction::default();
        proto.favorites = chat_jids
            .iter()
            .map(|id| {
                let mut proto = wa::sync_action_value::favorites_action::Favorite::default();
                proto.id = Some(id.clone());
                proto
            })
            .collect();
        proto
    });
    proto.timestamp = Some(timestamp_ms);
    proto
}

/// Sends the favorites `Set` for one toggle and returns the
/// complete list that was sent, so the caller can adopt it as
/// the session's known list. An unsynced session refuses
/// before anything is built or sent.
pub(crate) async fn set_chat_favorite(
    client: &Client,
    current: Option<&[String]>,
    chat_jid: &str,
    favorite: bool,
) -> Result<Vec<String>, whatsapp_rust::AppStateError> {
    let next = crate::favorites::next_favorites(current, chat_jid, favorite)
        .map_err(whatsapp_rust::AppStateError::InvalidRequest)?;
    let value = favorites_value(&next, unix_now() * 1000);
    client.send_app_state_action(&whatsapp_rust::schemas::FAVORITES, &[], &value).await?;
    Ok(next)
}

/// The session's record of the account's favorite chats:
/// `None` until a favorites sync (full or live) arrives, then
/// the complete list. The setter rewrites that whole list, so
/// it reads and updates this record and refuses while it is
/// `None`.
#[derive(Clone, Default)]
pub(crate) struct FavoritesTracker(std::sync::Arc<std::sync::Mutex<Option<Vec<String>>>>);

impl FavoritesTracker {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adopts a synced favorites list from an inbound event:
    /// a favorites sync is the session's record of the
    /// account's complete list, whichever device sent it.
    pub(crate) fn record_event(&self, event: &Event) {
        if let Event::FavoritesUpdate(update) = event {
            let chat_jids: Vec<String> = update
                .action
                .favorites
                .iter()
                .filter_map(|entry| entry.id.clone())
                .filter(|id| !id.is_empty())
                .collect();
            *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(chat_jids);
        }
    }

    /// The session's known favorites list: `None` until a
    /// favorites sync has been recorded this session.
    pub(crate) fn current(&self) -> Option<Vec<String>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Rewrites the synced list with one chat toggled and
    /// adopts the sent list as the known one on success:
    /// favorites are one whole-list record, not a per-chat
    /// mutation.
    pub(crate) async fn apply(
        &self,
        client: &Client,
        chat_jid: &str,
        action: crate::ChatAction,
    ) -> Result<(), whatsapp_rust::AppStateError> {
        let favorite = action == crate::ChatAction::Favorite;
        let current = self.current();
        let next = set_chat_favorite(client, current.as_deref(), chat_jid, favorite).await?;
        // A favorites sync that landed while the send was in
        // flight is newer than the list this send was built
        // from: adopt the sent toggle merged onto that list,
        // not the sent list itself, or the sync's change is
        // silently overwritten in the session record (and the
        // next toggle would rewrite the account list without
        // it).
        let mut slot = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *slot =
            Some(adopt_after_send(current.as_deref(), next, slot.as_deref(), chat_jid, favorite));
        Ok(())
    }
}

/// The session record to adopt after a toggle's send lands:
/// the sent list when the record did not move during the
/// send, and the toggle merged onto the record's newer list
/// when a favorites sync landed in flight (the merge is the
/// same whole-list arithmetic as the send itself; the record
/// is always known here, because the send refused while it
/// was not).
fn adopt_after_send(
    sent_from: Option<&[String]>,
    sent: Vec<String>,
    latest: Option<&[String]>,
    chat_jid: &str,
    favorite: bool,
) -> Vec<String> {
    match latest {
        Some(latest) if Some(latest) != sent_from => {
            crate::favorites::next_favorites(Some(latest), chat_jid, favorite).unwrap_or(sent)
        }
        _ => sent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_value_carries_the_complete_list_in_order() {
        let value = favorites_value(
            &["111@s.whatsapp.net".to_owned(), "222@g.us".to_owned()],
            1_700_000_000_000,
        );
        assert_eq!(value.timestamp, Some(1_700_000_000_000));
        let action = value.favorites_action.as_option().expect("the action is set");
        let ids: Vec<&str> = action.favorites.iter().filter_map(|f| f.id.as_deref()).collect();
        assert_eq!(ids, vec!["111@s.whatsapp.net", "222@g.us"]);
    }

    #[test]
    fn an_empty_list_is_a_valid_value_not_an_absent_action() {
        // Unfavoriting the last chat sends a Set with an empty
        // list; the action must still be present, or the
        // receiving side reads the mutation as malformed.
        let value = favorites_value(&[], 1_700_000_000_000);
        let action = value.favorites_action.as_option().expect("the action is set");
        assert!(action.favorites.is_empty());
    }

    #[test]
    fn the_schema_is_the_regular_high_favorites_record() {
        // The registry entry the send is driven by: collection,
        // name and the single literal index part the library's
        // own favorites test asserts.
        let schema = &whatsapp_rust::schemas::FAVORITES;
        assert_eq!(schema.name, "favorites");
        assert_eq!(schema.value_field, Some("favoritesAction"));
        assert_eq!(schema.collection.as_str(), "regular_high");
    }

    #[test]
    fn an_undisturbed_send_adopts_the_sent_list() {
        let base = list(&["111@s.whatsapp.net"]);
        let sent = list(&["111@s.whatsapp.net", "222@g.us"]);
        let adopted = adopt_after_send(Some(&base), sent.clone(), Some(&base), "222@g.us", true);
        assert_eq!(adopted, sent);
    }

    #[test]
    fn a_sync_landing_during_the_send_is_not_overwritten() {
        // The send was built from [111] and sent [111, 222];
        // while it was in flight a sync from another device
        // adopted [111, 333]. The record must keep 333 and
        // carry the toggle, not fall back to the sent list.
        let base = list(&["111@s.whatsapp.net"]);
        let sent = list(&["111@s.whatsapp.net", "222@g.us"]);
        let latest = list(&["111@s.whatsapp.net", "333@s.whatsapp.net"]);
        let adopted = adopt_after_send(Some(&base), sent, Some(&latest), "222@g.us", true);
        assert_eq!(adopted, list(&["111@s.whatsapp.net", "333@s.whatsapp.net", "222@g.us"]));
    }

    #[test]
    fn a_sync_landing_during_an_unfavorite_send_is_not_overwritten() {
        let base = list(&["111@s.whatsapp.net", "222@g.us"]);
        let sent = list(&["111@s.whatsapp.net"]);
        let latest = list(&["111@s.whatsapp.net", "222@g.us", "333@s.whatsapp.net"]);
        let adopted = adopt_after_send(Some(&base), sent, Some(&latest), "222@g.us", false);
        assert_eq!(adopted, list(&["111@s.whatsapp.net", "333@s.whatsapp.net"]));
    }

    /// The #129 restart gap, settled at the seam the #126
    /// resync repair feeds: before any favorites record is
    /// recorded, the tracker is unsynced and a toggle refuses;
    /// a `FavoritesUpdate` (which is what a RegularHigh
    /// snapshot replay re-emits through the session's event
    /// path, via `record_event`) seeds the record, and the
    /// same toggle then computes instead of refusing.
    #[test]
    fn a_recorded_favorites_update_seeds_the_tracker() {
        let tracker = FavoritesTracker::new();
        assert_eq!(tracker.current(), None, "a fresh session knows no favorites");
        assert_eq!(
            crate::favorites::next_favorites(
                tracker.current().as_deref(),
                "111@s.whatsapp.net",
                true
            ),
            Err(crate::favorites::FAVORITES_NOT_SYNCED.to_owned()),
            "an unseeded tracker refuses the toggle"
        );
        let mut action = whatsapp_rust::prelude::wa::sync_action_value::FavoritesAction::default();
        let mut entry =
            whatsapp_rust::prelude::wa::sync_action_value::favorites_action::Favorite::default();
        entry.id = Some("111@s.whatsapp.net".to_owned());
        action.favorites = vec![entry];
        let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .expect("valid timestamp");
        let event = Event::FavoritesUpdate(
            whatsapp_rust::wacore::types::events::FavoritesUpdate::builder()
                .timestamp(at)
                .action(Box::new(action))
                .from_full_sync(true)
                .build(),
        );
        tracker.record_event(&event);
        assert_eq!(
            tracker.current(),
            Some(list(&["111@s.whatsapp.net"])),
            "the replayed record is adopted as the session's list"
        );
        assert_eq!(
            crate::favorites::next_favorites(tracker.current().as_deref(), "222@g.us", true),
            Ok(list(&["111@s.whatsapp.net", "222@g.us"])),
            "a seeded tracker computes the toggle instead of refusing"
        );
    }
}
