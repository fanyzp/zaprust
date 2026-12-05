//! Backend trait contract suite for quiz polls, run
//! against the FakeBackend through the public supervisor
//! API exactly as the app uses it. Split out of
//! contract.rs so that file stays within its line
//! ceiling; the harness below mirrors the parent suite's.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use backend::{
    spawn_backend, BackendChannels, BackendCommand, BackendConfig, BackendEvent, FakeBackend,
};

fn config() -> BackendConfig {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    BackendConfig {
        data_dir: std::env::temp_dir()
            .join(format!("whatsheaven-contract-{}-{n}", std::process::id())),
        account_id: "default".to_owned(),
        db_key: [0; 32],
    }
}

fn spawn(fake: FakeBackend) -> BackendChannels {
    spawn_backend(move || Box::new(fake.clone()), config(), Arc::new(|| {}))
}

fn collect_until(
    events: &Receiver<BackendEvent>,
    seconds: u64,
    mut done: impl FnMut(&BackendEvent) -> bool,
) -> Vec<BackendEvent> {
    let mut out = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    while std::time::Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(e) => {
                let stop = done(&e);
                out.push(e);
                if stop {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => panic!("event channel closed: {e}"),
        }
    }
    out
}

#[test]
fn create_quiz_flows_through_the_fake_and_is_votable() {
    let ch = spawn(FakeBackend::auto());
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    let _ = collect_until(&ch.events, 10, |e| matches!(e, BackendEvent::Connected { .. }));
    ch.commands
        .send(BackendCommand::CreatePoll {
            chat_jid: "10000000001@s.whatsapp.net".to_owned(),
            question: "Contract quiz?".to_owned(),
            options: vec!["London".to_owned(), "Paris".to_owned(), "Rome".to_owned()],
            // A quiz ignores the multiple flag: it is single-select.
            multiple: true,
            correct: Some(1),
        })
        .unwrap();
    let events = collect_until(&ch.events, 5, |e| {
        matches!(e, BackendEvent::MessageUpsert(m)
            if matches!(&m.kind, backend::LiveMessageKind::Poll { question, .. } if question == "Contract quiz?"))
    });
    let quiz = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::MessageUpsert(m)
                if matches!(&m.kind, backend::LiveMessageKind::Poll { question, .. } if question == "Contract quiz?") =>
            {
                Some(m)
            }
            _ => None,
        })
        .expect("created quiz is upserted");
    let quiz_id = quiz.id.clone();
    match &quiz.kind {
        backend::LiveMessageKind::Poll { multiple, correct, .. } => {
            assert!(!multiple, "a quiz upsert is single-select");
            assert_eq!(*correct, Some(1), "the upsert carries the correct index");
        }
        other => panic!("a poll kind: {other:?}"),
    }
    // Voting on the quiz uses the ordinary poll vote contract.
    ch.commands
        .send(BackendCommand::VotePoll {
            chat_jid: "10000000001@s.whatsapp.net".to_owned(),
            message_id: quiz_id.clone(),
            options: vec![1],
        })
        .unwrap();
    let voted = collect_until(&ch.events, 5, |e| {
        matches!(e, BackendEvent::PollVote { message_id: id, from_me: true, selected, .. }
            if *id == quiz_id && selected == &vec![1])
    });
    assert!(
        voted.iter().any(|e| matches!(e, BackendEvent::PollVote { from_me: true, .. })),
        "the quiz vote is answered by a PollVote event carrying my selection"
    );
    // A correct index naming no option is refused with an error,
    // and no poll is upserted for it.
    ch.commands
        .send(BackendCommand::CreatePoll {
            chat_jid: "10000000001@s.whatsapp.net".to_owned(),
            question: "Broken quiz?".to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
            multiple: false,
            correct: Some(5),
        })
        .unwrap();
    let refused = collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::Error { .. }));
    assert!(
        refused.iter().any(|e| matches!(e, BackendEvent::Error { .. })),
        "an out-of-range correct index answers with an error"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

