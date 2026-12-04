//! Backend trait contract suite for the channel admin
//! operations, run against the FakeBackend through the
//! public supervisor API exactly as the app uses it. Split
//! out of contract.rs so that file stays within its line
//! ceiling; the harness below mirrors the parent suite's.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use backend::fake::{FAKE_CHANNEL_JID, FAKE_OWN_CHANNEL_JID};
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

#[test]
fn channel_admin_ops_edit_and_picture() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["SetChannelPicture"];
    let ch = spawn(fake);
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    let _ = collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::Connected { .. }));
    ch.commands
        .send(BackendCommand::UpdateChannelInfo {
            jid: FAKE_CHANNEL_JID.to_owned(),
            name: Some("Renamed".to_owned()),
            description: None,
        })
        .unwrap();
    let refused =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelInfoUpdateFailed { .. }));
    assert!(
        matches!(&refused[refused.len() - 1], BackendEvent::ChannelInfoUpdateFailed { .. }),
        "a follower cannot edit the channel: {refused:?}"
    );
    ch.commands
        .send(BackendCommand::UpdateChannelInfo {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            name: Some("Weekend Builds Live".to_owned()),
            description: Some("Build logs, live from the workshop.".to_owned()),
        })
        .unwrap();
    let updated =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelInfoUpdated { .. }));
    let BackendEvent::ChannelInfoUpdated { channel } = &updated[updated.len() - 1] else {
        panic!("expected the updated channel: {updated:?}");
    };
    assert_eq!(channel.name, "Weekend Builds Live");
    assert_eq!(channel.description, "Build logs, live from the workshop.");
    ch.commands
        .send(BackendCommand::SetChannelPicture {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            image: Some(vec![0xFF, 0xD8, 0xFF]),
        })
        .unwrap();
    let failed =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelPictureFailed { .. }));
    assert!(
        matches!(&failed[failed.len() - 1], BackendEvent::ChannelPictureFailed { .. }),
        "the injected failure answers typed: {failed:?}"
    );
    ch.commands
        .send(BackendCommand::SetChannelPicture {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            image: Some(vec![0xFF, 0xD8, 0xFF]),
        })
        .unwrap();
    let pictured =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelPictureChanged { .. }));
    assert!(
        matches!(&pictured[pictured.len() - 1], BackendEvent::ChannelPictureChanged { .. }),
        "the picture set lands: {pictured:?}"
    );
    ch.commands
        .send(BackendCommand::SetChannelPicture {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            image: None,
        })
        .unwrap();
    let removed =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelPictureChanged { .. }));
    assert!(
        matches!(&removed[removed.len() - 1], BackendEvent::ChannelPictureChanged { .. }),
        "the picture removal lands: {removed:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The owned channel's admin and metadata operations, part two:
/// the follower-activity mute (carried by the channel list),
/// demoting an admin, and transferring ownership, after which
/// the old owner is an admin and can no longer transfer.
#[test]
fn channel_admin_ops_mute_demote_and_transfer() {
    let ch = spawn(FakeBackend::auto());
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    let _ = collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::Connected { .. }));
    let admin = "15551234567@s.whatsapp.net".to_owned();
    ch.commands
        .send(BackendCommand::UpdateChannelInfo {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            name: Some("Weekend Builds Live".to_owned()),
            description: Some("Build logs, live from the workshop.".to_owned()),
        })
        .unwrap();
    let updated =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelInfoUpdated { .. }));
    let BackendEvent::ChannelInfoUpdated { channel } = &updated[updated.len() - 1] else {
        panic!("expected the updated channel: {updated:?}");
    };
    assert_eq!(channel.name, "Weekend Builds Live");
    assert_eq!(channel.description, "Build logs, live from the workshop.");
    ch.commands
        .send(BackendCommand::SetChannelFollowerMuted {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            muted: true,
        })
        .unwrap();
    let muted =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelFollowerMuteSet { .. }));
    assert!(
        matches!(&muted[muted.len() - 1], BackendEvent::ChannelFollowerMuteSet { muted: true, .. }),
        "the follower mute lands: {muted:?}"
    );
    ch.commands.send(BackendCommand::FetchChannels).unwrap();
    let listed = collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelsListed { .. }));
    let BackendEvent::ChannelsListed { channels } = &listed[listed.len() - 1] else {
        panic!("expected the channel list: {listed:?}");
    };
    let own = channels.iter().find(|c| c.jid == FAKE_OWN_CHANNEL_JID).unwrap();
    assert!(own.follower_muted, "the list carries the follower mute: {own:?}");
    assert_eq!(own.name, "Weekend Builds Live");
    ch.commands
        .send(BackendCommand::DemoteChannelAdmin {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            user_jid: admin.clone(),
        })
        .unwrap();
    let demoted =
        collect_until(&ch.events, 5, |e| matches!(e, BackendEvent::ChannelAdminDemoted { .. }));
    assert!(
        matches!(
            &demoted[demoted.len() - 1],
            BackendEvent::ChannelAdminDemoted { user_jid, .. } if *user_jid == admin
        ),
        "the demotion lands: {demoted:?}"
    );
    ch.commands
        .send(BackendCommand::TransferChannelOwnership {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            user_jid: admin.clone(),
        })
        .unwrap();
    let moved = collect_until(&ch.events, 5, |e| {
        matches!(e, BackendEvent::ChannelOwnershipTransferred { .. })
    });
    assert!(
        matches!(
            &moved[moved.len() - 1],
            BackendEvent::ChannelOwnershipTransferred { user_jid, .. } if *user_jid == admin
        ),
        "the transfer lands: {moved:?}"
    );
    ch.commands
        .send(BackendCommand::TransferChannelOwnership {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            user_jid: admin.clone(),
        })
        .unwrap();
    let refused = collect_until(&ch.events, 5, |e| {
        matches!(e, BackendEvent::ChannelOwnershipTransferFailed { .. })
    });
    assert!(
        matches!(&refused[refused.len() - 1], BackendEvent::ChannelOwnershipTransferFailed { .. }),
        "a former owner cannot transfer again: {refused:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}
