#[cfg(test)]
mod clear_chat_action_tests {
    use super::clear_chat_bound;
    use whatsapp_rust::prelude::wa::sync_action_value::{ClearChatAction, SyncActionMessageRange};

    fn clear(range: Option<SyncActionMessageRange>) -> ClearChatAction {
        let mut action = ClearChatAction::default();
        if let Some(range) = range {
            action.message_range = Some(range).into();
        }
        action
    }

    #[test]
    fn the_bound_is_the_range_last_message_timestamp() {
        let mut range = SyncActionMessageRange::default();
        range.last_message_timestamp = Some(1_700_000_000);
        assert_eq!(clear_chat_bound(&clear(Some(range))), Some(1_700_000_000));
    }

    #[test]
    fn no_range_or_no_bound_means_unbounded() {
        assert_eq!(clear_chat_bound(&clear(None)), None);
        // A range that lists messages but stamps no bound
        // still bounds nothing: the list enumerates what the
        // clearing device held, it does not narrow the clear.
        let range = SyncActionMessageRange::default();
        assert_eq!(clear_chat_bound(&clear(Some(range))), None);
    }
}
