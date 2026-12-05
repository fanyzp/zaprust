//! Quiz poll receive-path tests: a quiz creation from
//! another client classifies with its correct index, and a
//! locally created quiz's upsert carries it. Split out of
//! `translate` so that file's fence is untouched.

use super::translate::{classify_message, poll_creation_upsert};
use crate::LiveMessageKind;
use whatsapp_rust::prelude::wa;
use whatsapp_rust::prelude::MessageField;

const NOW: i64 = 1_700_000_000;
const CHAT: &str = "120363000000000000@g.us";

/// A quiz creation from another client classifies as a
/// single-select poll carrying its correct index, resolved
/// from the answer's name or, failing that, its hash. A
/// regular poll carries no correct index.
#[test]
fn quiz_creation_classifies_with_its_correct_index() {
    let build = |answer: wa::message::poll_creation_message::Option| {
        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Capital of France?".to_owned());
        poll.options = ["London", "Paris", "Rome"]
            .iter()
            .map(|name| {
                let mut option = wa::message::poll_creation_message::Option::default();
                option.option_name = Some((*name).to_owned());
                option
            })
            .collect();
        poll.selectable_options_count = Some(1);
        poll.poll_type = Some(wa::message::PollType::QUIZ);
        poll.correct_answer = MessageField::some(answer);
        let mut msg = wa::Message::default();
        msg.poll_creation_message_v3 = MessageField::some(poll);
        msg
    };
    let mut by_name = wa::message::poll_creation_message::Option::default();
    by_name.option_name = Some("Paris".to_owned());
    let (kind, _) = classify_message(&build(by_name));
    let LiveMessageKind::Poll { multiple, correct, .. } = kind else {
        panic!("a poll kind: {kind:?}");
    };
    assert!(!multiple);
    assert_eq!(correct, Some(1));

    let mut by_hash = wa::message::poll_creation_message::Option::default();
    by_hash.option_hash = Some(
        whatsapp_rust::wacore::poll::compute_option_hash("Rome")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
    );
    let (kind, _) = classify_message(&build(by_hash));
    let LiveMessageKind::Poll { correct, .. } = kind else {
        panic!("a poll kind: {kind:?}");
    };
    assert_eq!(correct, Some(2));
}

#[test]
fn poll_creation_upsert_for_a_quiz_carries_the_correct_index() {
    let msg = poll_creation_upsert(
        CHAT,
        "Capital of France?",
        &["London".to_owned(), "Paris".to_owned()],
        false,
        Some(1),
        "QUIZ1",
        &[9u8; 32],
        "me@s.whatsapp.net",
        NOW,
    );
    let LiveMessageKind::Poll { multiple, correct, .. } = &msg.kind else {
        panic!("a poll kind: {:?}", msg.kind);
    };
    assert!(!multiple);
    assert_eq!(*correct, Some(1));
}
