#[cfg(test)]
mod star_mark_read_action_tests {
    use super::{mark_read_action_state, star_action_state};
    use whatsapp_rust::prelude::wa::sync_action_value::{
        MarkChatAsReadAction, StarAction, SyncActionMessage, SyncActionMessageRange,
    };

    fn star(starred: Option<bool>) -> StarAction {
        let mut action = StarAction::default();
        action.starred = starred;
        action
    }

    fn mark_read(read: Option<bool>, range_messages: Option<usize>) -> MarkChatAsReadAction {
        let mut action = MarkChatAsReadAction::default();
        action.read = read;
        if let Some(count) = range_messages {
            let mut range = SyncActionMessageRange::default();
            range.messages = (0..count).map(|_| SyncActionMessage::default()).collect();
            action.message_range = Some(range).into();
        }
        action
    }

    #[test]
    fn only_an_explicit_true_stars() {
        assert!(star_action_state(&star(Some(true))));
        assert!(!star_action_state(&star(Some(false))));
        assert!(!star_action_state(&star(None)));
    }

    #[test]
    fn explicit_true_marks_read_with_no_unread() {
        assert_eq!(mark_read_action_state(&mark_read(Some(true), None)), (true, 0));
        // A range riding on a read mark changes nothing: the
        // chat is read, the count is 0.
        assert_eq!(mark_read_action_state(&mark_read(Some(true), Some(4))), (true, 0));
    }

    #[test]
    fn mark_unread_counts_the_range_messages() {
        assert_eq!(mark_read_action_state(&mark_read(Some(false), Some(3))), (false, 3));
        // No range, or an empty one, lists no unread messages;
        // the badge floor is the app's decision, not the wire's.
        assert_eq!(mark_read_action_state(&mark_read(Some(false), None)), (false, 0));
        assert_eq!(mark_read_action_state(&mark_read(Some(false), Some(0))), (false, 0));
        assert_eq!(mark_read_action_state(&mark_read(None, Some(2))), (false, 2));
    }
}
