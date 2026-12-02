#[cfg(test)]
mod mute_until_tests {
    use super::mute_action_until;
    use whatsapp_rust::prelude::wa::sync_action_value::MuteAction;

    fn action(muted: Option<bool>, mute_end_timestamp: Option<i64>) -> MuteAction {
        let mut action = MuteAction::default();
        action.muted = muted;
        action.mute_end_timestamp = mute_end_timestamp;
        action
    }

    #[test]
    fn timed_mute_reports_its_end_in_seconds() {
        assert_eq!(mute_action_until(&action(Some(true), Some(1_700_028_800_000))), 1_700_028_800);
    }

    #[test]
    fn indefinite_and_unmuted_report_no_end() {
        assert_eq!(mute_action_until(&action(Some(true), Some(-1))), 0);
        assert_eq!(mute_action_until(&action(Some(true), None)), 0);
        assert_eq!(mute_action_until(&action(Some(false), Some(1_700_028_800_000))), 0);
    }
}
