#[cfg(test)]
mod pin_archive_action_tests {
    use super::{archive_action_state, pin_action_state};
    use whatsapp_rust::prelude::wa::sync_action_value::{ArchiveChatAction, PinAction};

    fn pin(pinned: Option<bool>) -> PinAction {
        let mut action = PinAction::default();
        action.pinned = pinned;
        action
    }

    fn archive(archived: Option<bool>) -> ArchiveChatAction {
        let mut action = ArchiveChatAction::default();
        action.archived = archived;
        action
    }

    #[test]
    fn only_an_explicit_true_pins() {
        assert!(pin_action_state(&pin(Some(true))));
        assert!(!pin_action_state(&pin(Some(false))));
        assert!(!pin_action_state(&pin(None)));
    }

    #[test]
    fn only_an_explicit_true_archives() {
        assert!(archive_action_state(&archive(Some(true))));
        assert!(!archive_action_state(&archive(Some(false))));
        assert!(!archive_action_state(&archive(None)));
    }
}
