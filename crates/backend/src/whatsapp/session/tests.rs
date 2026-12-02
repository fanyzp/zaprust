use super::*;
use super::super::send_queue::run_send_isolated;
use super::super::session_helpers::logout_problem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn run_test(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime builds")
        .block_on(future);
}

/// The post-logout wipe: the account's
/// session directory, device identity included, is removed,
/// and the chat archive at the data-dir root, a separate
/// local store the logout does not own, is untouched.
#[test]
fn logout_wipe_removes_the_session_dir_and_keeps_the_archive() {
    let root = std::env::temp_dir()
        .join(format!("whatsheaven-logout-wipe-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let account = root.join("accounts").join("default");
    std::fs::create_dir_all(&account).expect("account dir");
    std::fs::write(account.join("session.db"), b"device identity").expect("session store");
    std::fs::write(root.join("archive.db"), b"chat archive").expect("archive");
    remove_account_dir_after_logout(&account);
    assert!(!account.exists(), "the session directory is gone after logout");
    assert_eq!(
        std::fs::read(root.join("archive.db")).expect("archive survives"),
        b"chat archive",
        "the archive is a separate store and stays"
    );
    // A second wipe over a missing directory is not an error.
    remove_account_dir_after_logout(&account);
    let _ = std::fs::remove_dir_all(&root);
}

/// A server-confirmed logout is the clean case: nothing to
/// tell the user.
#[test]
fn confirmed_logout_reports_no_problem() {
    use whatsapp_rust::DeregistrationOutcome;
    assert!(logout_problem(&DeregistrationOutcome::Confirmed).is_none());
}

/// The broadcast-list refusal keys on the address alone:
/// every `@broadcast` address except the status feed is a
/// broadcast list, and ordinary chats never match.
#[test]
fn broadcast_list_addresses_are_recognized() {
    assert!(is_broadcast_list("12345@broadcast"));
    assert!(!is_broadcast_list("status@broadcast"));
    assert!(!is_broadcast_list("12345@s.whatsapp.net"));
    assert!(!is_broadcast_list("120363123456789012@g.us"));
    assert!(!is_broadcast_list("12345@newsletter"));
}

/// A logout that never reached the server (the socket was
/// down) must be reported: the phone still lists this device
/// as linked, and silence would read as a completed logout.
#[test]
fn offline_logout_reports_a_problem() {
    use whatsapp_rust::{DeregistrationOutcome, DeregistrationSkipReason};
    let outcome = DeregistrationOutcome::NotAttempted(DeregistrationSkipReason::Offline);
    let problem = logout_problem(&outcome).expect("offline logout is reported");
    assert!(problem.contains("still appear linked"), "honest wording: {problem}");
}

/// A handler that announces it started, then sleeps far past
/// every test budget: the stand-in for a slow network call
/// occupying the dispatch loop.
async fn slow_handler(
    started: std::sync::Arc<AtomicBool>,
    finished: std::sync::Arc<AtomicBool>,
) {
    started.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(30)).await;
    finished.store(true, Ordering::SeqCst);
}

/// Runs `await_handler` over a slow handler on its own task,
/// resolving to how the wait ended.
fn spawn_wait(
    started: std::sync::Arc<AtomicBool>,
    finished: std::sync::Arc<AtomicBool>,
) -> (tokio::sync::mpsc::Sender<BackendCommand>, tokio::task::JoinHandle<&'static str>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
    let handle = tokio::spawn(async move {
        let mut pending: VecDeque<BackendCommand> = VecDeque::new();
        let mut run = std::future::pending::<()>();
        match await_handler(slow_handler(started, finished), &mut rx, &mut pending, &mut run)
            .await
        {
            HandlerEnd::Finished => "finished",
            HandlerEnd::Shutdown => "shutdown",
            HandlerEnd::RunEnded(()) => "run ended",
        }
    });
    (tx, handle)
}

async fn wait_until_started(started: &AtomicBool) {
    while !started.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
}

/// The core guarantee of the dispatch contract: Shutdown does
/// not queue behind a slow in-flight command. It drops the
/// handler where it sleeps and ends the wait at once.
#[test]
fn shutdown_preempts_a_slow_handler() {
    let started = std::sync::Arc::new(AtomicBool::new(false));
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    let started_wait = started.clone();
    let finished_wait = finished.clone();
    run_test(async move {
        let (tx, waiting) = spawn_wait(started_wait, finished_wait);
        wait_until_started(&started).await;
        tx.send(BackendCommand::Shutdown).await.expect("channel open");
        let end = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("shutdown must preempt promptly, not after the handler")
            .expect("the waiting task did not panic");
        assert_eq!(end, "shutdown");
        assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
    });
}

/// A closed command channel means the UI is gone: the same
/// preemption as Shutdown, with nothing ever sent.
#[test]
fn channel_closure_preempts_like_shutdown() {
    let started = std::sync::Arc::new(AtomicBool::new(false));
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    let started_wait = started.clone();
    let finished_wait = finished.clone();
    run_test(async move {
        let (tx, waiting) = spawn_wait(started_wait, finished_wait);
        wait_until_started(&started).await;
        drop(tx);
        let end = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("closure must preempt promptly, not after the handler")
            .expect("the waiting task did not panic");
        assert_eq!(end, "shutdown");
        assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
    });
}

/// The bot run loop ending on its own (logout, a stopped
/// connection) also preempts: the session is over, so the
/// in-flight command's result no longer matters.
#[test]
fn run_end_preempts_a_slow_handler() {
    let started = std::sync::Arc::new(AtomicBool::new(false));
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    let started_in = started.clone();
    let finished_in = finished.clone();
    run_test(async move {
        let (_tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
        let mut pending: VecDeque<BackendCommand> = VecDeque::new();
        // The run is already over by the time the wait starts.
        let mut run = std::future::ready(7_u32);
        let end = tokio::time::timeout(
            Duration::from_secs(5),
            await_handler(
                slow_handler(started_in, finished_in),
                &mut rx,
                &mut pending,
                &mut run,
            ),
        )
        .await
        .expect("the run outcome must preempt promptly");
        assert!(matches!(end, HandlerEnd::RunEnded(7)));
        assert!(started.load(Ordering::SeqCst), "the handler was in flight");
        assert!(!finished.load(Ordering::SeqCst), "the handler never completed");
    });
}

/// The per-chat send queues drain strictly in enqueue order
/// per chat, chats do not block each other, and the drain
/// slot discipline holds: the first enqueue for a chat asks
/// for a drain, enqueues while that drain is live (including
/// while it is executing the last queued send) do not, and
/// once a pop finds the queue empty the next enqueue asks
/// for a fresh drain.
#[test]
fn chat_send_queues_drain_in_order_per_chat() {
    fn text(chat: &str, body: &str) -> BackendCommand {
        BackendCommand::SendText {
            chat_jid: chat.to_owned(),
            send_id: None,
            body: body.to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        }
    }
    fn body_of(cmd: &BackendCommand) -> &str {
        match cmd {
            BackendCommand::SendText { body, .. } => body,
            other => panic!("expected a text send, got {other:?}"),
        }
    }
    let mut queues = ChatSendQueues::new();
    assert!(queues.enqueue("a@x".to_owned(), text("a@x", "a1")), "first send spawns a drain");
    assert!(queues.enqueue("b@x".to_owned(), text("b@x", "b1")), "another chat, its own drain");
    assert!(
        !queues.enqueue("a@x".to_owned(), text("a@x", "a2")),
        "a live drain takes the append"
    );
    // Chat B drains fully while A still holds its queue.
    assert_eq!(body_of(&queues.pop_next("b@x").unwrap()), "b1");
    assert!(queues.pop_next("b@x").is_none(), "an empty pop releases the drain slot");
    assert!(queues.enqueue("b@x".to_owned(), text("b@x", "b2")), "a released chat spawns anew");
    // A drains in issue order, and while its drain is
    // executing the last popped send, a fresh enqueue still
    // appends instead of spawning a competing drain.
    assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a1");
    assert!(
        !queues.enqueue("a@x".to_owned(), text("a@x", "a3")),
        "mid-drain append, no new drain"
    );
    assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a2");
    assert_eq!(body_of(&queues.pop_next("a@x").unwrap()), "a3");
    assert!(queues.pop_next("a@x").is_none());
    assert!(queues.enqueue("a@x".to_owned(), text("a@x", "a4")), "a drained chat spawns anew");
}

/// Closing the queues (the session-end path) hands back
/// every still-queued send across all chats, in per-chat
/// order, marks the queues closed so no drain executes
/// another send, and releases every drain slot. A drain
/// that wakes afterwards takes nothing for its chat.
#[test]
fn chat_send_queues_close_takes_all_queued_sends() {
    fn text(chat: &str, body: &str) -> BackendCommand {
        BackendCommand::SendText {
            chat_jid: chat.to_owned(),
            send_id: Some(format!("id-{body}")),
            body: body.to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        }
    }
    let mut queues = ChatSendQueues::new();
    assert!(!queues.is_closed());
    queues.enqueue("a@x".to_owned(), text("a@x", "a1"));
    queues.enqueue("a@x".to_owned(), text("a@x", "a2"));
    queues.enqueue("b@x".to_owned(), text("b@x", "b1"));
    // One send is in flight (popped) when the session ends;
    // it is the executing drain's to settle, not the close's.
    let in_flight = queues.pop_next("a@x").expect("a1 popped");
    assert_eq!(
        queued_send_identity(&in_flight).map(|(_, id)| id),
        Some(Some("id-a1".to_owned()))
    );
    let stranded = queues.close_and_take_all();
    assert!(queues.is_closed());
    // Chats come back in no particular order relative to
    // each other (the map decides), so compare as a set;
    // per-chat order is what the queue discipline promises.
    let mut ids: Vec<Option<String>> =
        stranded.iter().filter_map(queued_send_identity).map(|(_, id)| id).collect();
    ids.sort();
    assert_eq!(ids, vec![Some("id-a2".to_owned()), Some("id-b1".to_owned())]);
    assert!(queues.take_chat("a@x").is_empty(), "nothing left for a late drain to take");
    assert!(queues.pop_next("b@x").is_none());
}

/// Sends that will never execute are each failed with one
/// MessageSendFailed naming their own send ID and the
/// Offline kind, so their echoes settle instead of
/// restoring as Sending after a restart.
#[test]
fn fail_queued_sends_emits_one_offline_failure_per_send() {
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let cmd = BackendCommand::SendText {
        chat_jid: "a@x".to_owned(),
        send_id: Some("id-a1".to_owned()),
        body: "hello".to_owned(),
        quoted: None,
        ephemeral_secs: 0,
    };
    fail_queued_sends(&sink, vec![cmd]);
    match rx.try_recv() {
        Ok(BackendEvent::MessageSendFailed { chat_jid, message_id, failure }) => {
            assert_eq!(chat_jid, "a@x");
            assert_eq!(message_id, "id-a1");
            assert_eq!(failure.kind, crate::SendFailureKind::Offline);
            assert_eq!(failure.stage, crate::SendFailureStage::Other);
        }
        other => panic!("expected one MessageSendFailed, got {other:?}"),
    }
    assert!(rx.try_recv().is_err(), "exactly one failure event");
}

/// An id-less queued send cannot be failed by name: mixed
/// with an id-carrying send it emits nothing, and the one
/// failure event names the carried ID exactly.
#[test]
fn fail_queued_sends_skips_id_less_sends() {
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let with_id = BackendCommand::SendText {
        chat_jid: "a@x".to_owned(),
        send_id: Some("id-a1".to_owned()),
        body: "hello".to_owned(),
        quoted: None,
        ephemeral_secs: 0,
    };
    let without_id = BackendCommand::SendText {
        chat_jid: "a@x".to_owned(),
        send_id: None,
        body: "hello again".to_owned(),
        quoted: None,
        ephemeral_secs: 0,
    };
    fail_queued_sends(&sink, vec![with_id, without_id]);
    match rx.try_recv() {
        Ok(BackendEvent::MessageSendFailed { chat_jid, message_id, failure }) => {
            assert_eq!(chat_jid, "a@x");
            assert_eq!(message_id, "id-a1");
            assert_eq!(failure.kind, crate::SendFailureKind::Offline);
            assert_eq!(failure.stage, crate::SendFailureStage::Other);
        }
        other => panic!("expected one MessageSendFailed, got {other:?}"),
    }
    assert!(rx.try_recv().is_err(), "exactly one failure event");
}

/// An id-less queued send alone emits no failure event at
/// all, rather than one naming a fabricated ID.
#[test]
fn fail_queued_sends_emits_nothing_for_id_less_send_alone() {
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let sink = EventSink { tx, wake: std::sync::Arc::new(|| {}) };
    let without_id = BackendCommand::SendText {
        chat_jid: "a@x".to_owned(),
        send_id: None,
        body: "hello".to_owned(),
        quoted: None,
        ephemeral_secs: 0,
    };
    fail_queued_sends(&sink, vec![without_id]);
    assert!(rx.try_recv().is_err(), "no failure event for an id-less send");
}

/// The drain's panic isolation: a panicking send future is
/// an observed join error (so the guard can fail that send
/// and the drain can continue), and a normal future joins
/// cleanly.
#[test]
fn send_isolation_observes_a_panic() {
    run_test(async move {
        let panicked = run_send_isolated(async move {
            panic!("a send blew up");
        })
        .await;
        assert!(panicked.expect_err("the panic must surface").is_panic());
        run_send_isolated(async move {}).await.expect("a calm send joins cleanly");
    });
}

/// Commands that arrive while a handler runs are not lost and
/// not reordered: they queue into `pending`, in arrival order,
/// and the handler still runs to completion.
#[test]
fn commands_arriving_mid_handler_queue_in_order() {
    run_test(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<BackendCommand>(8);
        tx.send(BackendCommand::ConnectQr).await.expect("channel open");
        tx.send(BackendCommand::ConnectPairCode { phone: "123".to_owned() })
            .await
            .expect("channel open");
        let mut pending: VecDeque<BackendCommand> = VecDeque::new();
        let mut run = std::future::pending::<()>();
        let handler = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let end = await_handler(handler, &mut rx, &mut pending, &mut run).await;
        assert!(matches!(end, HandlerEnd::Finished));
        assert_eq!(
            pending.into_iter().collect::<Vec<_>>(),
            vec![
                BackendCommand::ConnectQr,
                BackendCommand::ConnectPairCode { phone: "123".to_owned() },
            ]
        );
    });
}
