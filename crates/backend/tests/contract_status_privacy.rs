//! Backend trait contract suite for status privacy, run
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

/// Drives a fresh auto backend to the linked state and returns the
/// channels plus the command log (shared with the fake).
fn linked_backend() -> (BackendChannels, Arc<std::sync::Mutex<Vec<String>>>) {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let fake = FakeBackend::auto_with_log(log.clone());
    let ch = spawn(fake);
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    let _ = collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::Connected { .. }));
    (ch, log)
}

/// The status-privacy round trip on the fake: a set lands
/// as a PrivacyState carrying the audience keys, a fetch
/// reads the same audience back, and a second set replaces
/// mode and list together, matching the real backend's
/// answer contract for the command.
#[test]
fn status_privacy_set_fetch_round_trip() {
    let (ch, _log) = linked_backend();
    let audience = |events: &[BackendEvent]| -> Option<(String, String)> {
        events.iter().rev().find_map(|e| match e {
            BackendEvent::PrivacyState(map) => Some((
                map.get("statusprivacy").cloned().unwrap_or_default(),
                map.get("statusprivacy_list").cloned().unwrap_or_default(),
            )),
            _ => None,
        })
    };
    let until_state = |ch: &BackendChannels| {
        collect_until(
            &ch.events,
            5,
            |e| matches!(e, BackendEvent::PrivacyState(m) if m.contains_key("statusprivacy")),
        )
    };
    ch.commands
        .send(BackendCommand::SetStatusPrivacy {
            mode: "except".to_owned(),
            jids: vec![
                "6281111111111@s.whatsapp.net".to_owned(),
                "6282222222222@s.whatsapp.net".to_owned(),
            ],
        })
        .unwrap();
    let set = until_state(&ch);
    assert_eq!(
        audience(&set),
        Some((
            "except".to_owned(),
            "6281111111111@s.whatsapp.net,6282222222222@s.whatsapp.net".to_owned()
        )),
        "the set answers with the audience it wrote: {set:?}"
    );
    ch.commands.send(BackendCommand::FetchStatusPrivacy).unwrap();
    let fetched = until_state(&ch);
    assert_eq!(audience(&fetched), audience(&set), "the fetch reads back what the set wrote");
    ch.commands
        .send(BackendCommand::SetStatusPrivacy {
            mode: "share_with".to_owned(),
            jids: vec!["6281111111111@s.whatsapp.net".to_owned()],
        })
        .unwrap();
    let replaced = until_state(&ch);
    assert_eq!(
        audience(&replaced),
        Some(("share_with".to_owned(), "6281111111111@s.whatsapp.net".to_owned())),
        "the second set replaces mode and list together: {replaced:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}
