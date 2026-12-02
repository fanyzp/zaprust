#[cfg(test)]
mod mute_action_tests {
    use super::mute_action_state;
    use whatsapp_rust::prelude::wa::sync_action_value::MuteAction;

    const NOW_MS: i64 = 1_700_000_000_000;

    fn action(muted: Option<bool>, mute_end_timestamp: Option<i64>) -> MuteAction {
        let mut action = MuteAction::default();
        action.muted = muted;
        action.mute_end_timestamp = mute_end_timestamp;
        action
    }

    #[test]
    fn indefinite_mute_is_muted() {
        // -1 is the indefinite spelling the library itself sends.
        assert!(mute_action_state(&action(Some(true), Some(-1)), NOW_MS));
        // A missing end reads as indefinite too.
        assert!(mute_action_state(&action(Some(true), None), NOW_MS));
    }

    #[test]
    fn timed_mute_lasts_until_its_end() {
        assert!(mute_action_state(&action(Some(true), Some(NOW_MS + 3_600_000)), NOW_MS));
        assert!(!mute_action_state(&action(Some(true), Some(NOW_MS - 1)), NOW_MS));
    }

    #[test]
    fn unmute_and_absent_flag_are_not_muted() {
        assert!(!mute_action_state(&action(Some(false), Some(0)), NOW_MS));
        assert!(!mute_action_state(&action(None, None), NOW_MS));
    }
}
