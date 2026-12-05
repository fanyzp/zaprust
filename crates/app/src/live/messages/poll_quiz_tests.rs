//! Quiz poll drafts sent from the live composer: the
//! CreatePoll command a quiz draft produces, and the refusal
//! to send one with no marked correct answer. Split out of
//! `messages` so that file's fence is untouched; the harness
//! is the reaction tests' live app.

use super::reaction_tests::live_app;
use super::*;
use crate::live::jid_id;

const DM_JID: &str = "6281234567890@s.whatsapp.net";

/// A quiz draft sends the CreatePoll command in quiz
/// mode: single-select, with the correct index remapped
/// past blank draft rows so it still names the marked
/// option in the sent list.
#[test]
fn a_quiz_draft_sends_create_poll_with_its_correct_index() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    let chat_id = jid_id(DM_JID);
    app.chatlist.selected_chat = chat_id;
    app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
    app.conversation.composer.poll_draft = Some(crate::state::PollDraft {
        question: "Capital of France?".to_owned(),
        options: vec![String::new(), "London".to_owned(), "Paris".to_owned()],
        multiple: true,
        quiz: true,
        correct: Some(2),
    });
    app.send_poll_draft();
    assert!(app.conversation.composer.poll_draft.is_none(), "the draft is consumed");
    let sent = std::iter::from_fn(|| cmd_rx.try_recv().ok())
        .find_map(|cmd| match cmd {
            backend::BackendCommand::CreatePoll { options, multiple, correct, .. } => {
                Some((options, multiple, correct))
            }
            _ => None,
        })
        .expect("a CreatePoll command was sent");
    assert_eq!(sent.0, vec!["London".to_owned(), "Paris".to_owned()]);
    assert!(!sent.1, "a quiz is sent single-select");
    assert_eq!(sent.2, Some(1), "the correct index follows its option past the blank row");
}

/// A quiz with no marked correct answer is not sent:
/// the draft comes back with the instruction notice.
#[test]
fn a_quiz_draft_without_a_correct_answer_is_not_sent() {
    let (mut app, _tx, _ctx, cmd_rx) = live_app();
    let chat_id = jid_id(DM_JID);
    app.chatlist.selected_chat = chat_id;
    app.session.live.as_mut().unwrap().jids.insert(chat_id, DM_JID.to_owned());
    app.conversation.composer.poll_draft = Some(crate::state::PollDraft {
        question: "Capital of France?".to_owned(),
        options: vec!["London".to_owned(), "Paris".to_owned()],
        multiple: false,
        quiz: true,
        correct: None,
    });
    app.send_poll_draft();
    assert!(app.conversation.composer.poll_draft.is_some(), "the draft is restored");
    assert!(cmd_rx.try_recv().is_err(), "no command was sent");
    let notice = app.shell.notice.as_ref().expect("a notice stands");
    assert!(
        notice.text.contains("correct answer"),
        "the notice says what is missing: {}",
        notice.text
    );
}
