use super::*;
use crate::{spawn_backend, BackendChannels, WakeFn};
use std::sync::Arc;
use std::time::Duration;

/// The generated fixture is a real PNG (the app's decoder
/// must accept what the fake serves as avatar and sticker
/// bytes): signature, IHDR dimensions, and per-seed variety.
#[test]
fn fixture_png_is_a_valid_deterministic_png() {
    let bytes = fixture_png("628123@s.whatsapp.net");
    assert_eq!(&bytes[..8], &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    // IHDR width and height sit at fixed offsets in the file.
    assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 96);
    assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 96);
    assert_eq!(bytes, fixture_png("628123@s.whatsapp.net"), "same seed, same picture");
    assert_ne!(bytes, fixture_png("628999@s.whatsapp.net"), "another seed, another hue");
}

fn start(fake: FakeBackend) -> BackendChannels {
    let wake: WakeFn = Arc::new(|| {});
    spawn_backend(
        move || Box::new(fake.clone()) as Box<dyn Backend>,
        BackendConfig {
            data_dir: std::path::PathBuf::from("test-data"),
            account_id: "default".to_owned(),
            db_key: [0; 32],
        },
        wake,
    )
}

fn next(ch: &BackendChannels) -> BackendEvent {
    ch.events.recv_timeout(Duration::from_secs(5)).expect("event must arrive")
}

/// The fake's own profile reports the account's published
/// own addresses, mirroring the real backend: the app's
/// self chat matching keys on them, so a fake that left
/// them empty would silently exercise only the name
/// fallback the real path no longer needs.
#[test]
fn baseline_own_profile_reports_the_fake_own_addresses() {
    let profile = baseline_own_profile();
    assert_eq!(profile.jid, FAKE_OWN_JID);
    assert_eq!(profile.lid, FAKE_OWN_LID);
}

/// The played receipt command is part of the contract: the
/// fake records it in the command log like MarkAsRead, so
/// app tests can prove a play gesture dispatched it.
#[test]
fn mark_as_played_is_logged_by_the_fake() {
    let log: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ch = start(FakeBackend::auto_with_log(log.clone()));
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    for _ in 0..12 {
        match ch.events.recv_timeout(Duration::from_secs(5)) {
            Ok(BackendEvent::Connected { .. }) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    ch.commands
        .send(BackendCommand::MarkAsPlayed {
            chat_jid: FAKE_DM_JID.to_owned(),
            sender_jid: None,
            message_ids: vec!["v1".to_owned(), "v2".to_owned()],
        })
        .unwrap();
    ch.commands.send(BackendCommand::Shutdown).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let lines = log.lock().unwrap().join("\n");
    assert!(lines.contains(&format!("mark_as_played:{FAKE_DM_JID}:2")), "log: {lines}");
}

#[test]
fn qr_flow_emits_payload_then_linked_script() {
    let ch = start(FakeBackend::auto());
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    assert_eq!(
        next(&ch),
        BackendEvent::QrCode {
            payload: FAKE_QR_PAYLOAD.to_owned(),
            valid_for: Duration::from_secs(3600),
        }
    );
    assert!(matches!(next(&ch), BackendEvent::Connected { .. }));
    for _ in 0..6 {
        let _ = next(&ch);
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The fake scripts the whole group and interactive
/// surface: add-with-history and its retry, member
/// labels, reports to admins, and interactive
/// answers.
#[test]
fn group_long_tail_surface_is_scripted() {
    let ch = start(FakeBackend::auto());
    let record = |id: &str, body: &str| crate::HistoryMessageRecord {
        id: id.to_owned(),
        author_jid: Some(FAKE_MEMBER2_JID.to_owned()),
        from_me: false,
        timestamp: 1_700_000_100,
        body: body.to_owned(),
        mentions: Vec::new(),
        delivery: None,
    };
    // Add with history: the share reports what it carried.
    ch.commands
        .send(BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            participants: vec!["10000000020@s.whatsapp.net".to_owned()],
            history: vec![record("h1", "first"), record("h2", "second")],
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    let reported = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::GroupHistoryReported { added, report, .. } => {
                Some((added.clone(), report.clone()))
            }
            _ => None,
        })
        .expect("the add outcome is reported");
    assert_eq!(reported.0, vec!["10000000020@s.whatsapp.net".to_owned()]);
    assert!(
        matches!(reported.1, crate::HistoryShareReport::Shared { messages: 2 }),
        "two records shared: {:?}",
        reported.1
    );
    // No records: the share is honestly skipped.
    ch.commands
        .send(BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            participants: vec!["10000000021@s.whatsapp.net".to_owned()],
            history: Vec::new(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Skipped { .. },
                ..
            }
        )),
        "an empty history skips: {events:?}"
    );
    // A flaky add fails the share retryably; the retry
    // then shares it.
    ch.commands
        .send(BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            participants: vec!["flaky1@s.whatsapp.net".to_owned()],
            history: vec![record("h3", "third")],
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Failed { retryable: true, .. },
                ..
            }
        )),
        "the flaky share fails retryably: {events:?}"
    );
    ch.commands
        .send(BackendCommand::RetryGroupHistoryShare { chat_jid: FAKE_GROUP_JID.to_owned() })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Shared { messages: 1 },
                ..
            }
        )),
        "the retry shares: {events:?}"
    );
    // Member labels: the set answers, and the member list
    // that follows carries the scripted labels.
    ch.commands
        .send(BackendCommand::SetOwnMemberLabel {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            label: "Coordinator".to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::MemberLabelSet { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::MemberLabelSet { label, .. } if label == "Coordinator"
        )),
        "the label set is answered: {events:?}"
    );
    ch.commands
        .send(BackendCommand::FetchGroupMembers { chat_jid: FAKE_GROUP_JID.to_owned() })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupMembers { .. }));
    let members_event = events
        .iter()
        .find(|e| matches!(e, BackendEvent::GroupMembers { .. }))
        .expect("the member list answers");
    match members_event {
        BackendEvent::GroupMembers { members, own_label, .. } => {
            assert_eq!(own_label.as_deref(), Some("Coordinator"));
            assert!(
                members.iter().any(|(jid, _, _, label)| {
                    jid == FAKE_MEMBER3_JID && label.as_deref() == Some("Design")
                }),
                "Emma's scripted label rides the list: {members:?}"
            );
        }
        _ => unreachable!(),
    }
    // Reports: reporting answers, and the admin fetch
    // lists the seeded report plus the new one.
    ch.commands
        .send(BackendCommand::ReportMessageToAdmins {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            message_id: "fake-loc-1".to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::MessageReportedToAdmins { .. }));
    assert!(
        events.iter().any(|e| matches!(e, BackendEvent::MessageReportedToAdmins { .. })),
        "the report is answered: {events:?}"
    );
    ch.commands
        .send(BackendCommand::FetchReportedMessages { chat_jid: FAKE_GROUP_JID.to_owned() })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::ReportedMessages { .. }));
    let reports = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::ReportedMessages { reports, .. } => Some(reports.clone()),
            _ => None,
        })
        .expect("the reported list answers");
    assert_eq!(reports.len(), 2, "seeded plus new: {reports:?}");
    assert!(reports.iter().any(|r| r.message_id == "fake-carousel-1"));
    assert!(reports.iter().any(|r| r.message_id == "fake-loc-1"));
    // An interactive answer echoes as its chosen text.
    ch.commands
        .send(BackendCommand::SendInteractiveResponse {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            send_id: None,
            message_id: "fake-buttons-1".to_owned(),
            sender_jid: Some(FAKE_DM_JID.to_owned()),
            from_me: false,
            is_list: false,
            flavor: crate::LiveButtonsFlavor::Buttons,
            choice_index: 0,
            choice_id: "1".to_owned(),
            choice_text: "Yes".to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::MessageUpsert(_)));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::MessageUpsert(m) if m.body == "Yes" && m.from_me
        )),
        "the answer echoes as its text: {events:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// A plain participant change with a scripted refusal:
/// the refused address is reported by name in a
/// ParticipantsRefused event and never joins the member
/// list, while the accepted address lands. The fake's
/// mirror of the real backend's per-participant answers.
#[test]
fn participant_change_reports_a_scripted_refusal() {
    let ch = start(FakeBackend::auto());
    ch.commands
        .send(BackendCommand::GroupParticipants {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            participants: vec![
                "10000000030@s.whatsapp.net".to_owned(),
                "refused-10000000031@s.whatsapp.net".to_owned(),
            ],
            op: crate::ParticipantOp::Add,
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::ParticipantsRefused { .. }));
    let (op, refused) = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::ParticipantsRefused { op, refused, .. } => Some((*op, refused.clone())),
            _ => None,
        })
        .expect("the refusal is reported");
    assert_eq!(op, crate::ParticipantOp::Add);
    assert_eq!(
        refused,
        vec![("refused-10000000031@s.whatsapp.net".to_owned(), "not on WhatsApp".to_owned())]
    );
    let members = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::GroupMembers { members, .. } => Some(members.clone()),
            _ => None,
        })
        .expect("the member list still lands");
    assert!(members.iter().any(|(j, ..)| j == "10000000030@s.whatsapp.net"));
    assert!(!members.iter().any(|(j, ..)| j.contains("refused")));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Failure injection for StartGroupCall: it answers an
/// injected failure with the same generic error the
/// live backend uses, starts no call, and succeeds on
/// the next attempt.
#[test]
fn injected_start_group_call_failure_then_success() {
    let fake = FakeBackend { fail_next: vec!["StartGroupCall"], ..FakeBackend::auto() };
    let ch = start(fake);
    linked(&ch);
    // The linked script leaves its scripted incoming call
    // ringing; decline it so no call is in progress.
    ch.commands.send(BackendCommand::RejectCall).unwrap();
    collect_until(&ch, &|e| {
        matches!(e, BackendEvent::CallChanged { phase: crate::CallPhase::Ended, .. })
    });
    ch.commands
        .send(BackendCommand::StartGroupCall { chat_jid: FAKE_GROUP_JID.to_owned(), video: false })
        .unwrap();
    // The declined call's log entry may land first; collect
    // until the injected failure itself arrives.
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::Error { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::Error { message }
                if message == "Starting the group call failed: connection lost"
        )),
        "expected the injected failure: {events:?}"
    );
    ch.commands
        .send(BackendCommand::StartGroupCall { chat_jid: FAKE_GROUP_JID.to_owned(), video: false })
        .unwrap();
    let events = collect_until(&ch, &|e| {
        matches!(e, BackendEvent::CallChanged { phase: crate::CallPhase::Ringing, .. })
    });
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::CallChanged { phase: crate::CallPhase::Ringing, .. }
        )),
        "the second attempt starts the call: {events:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// An injected RetryGroupHistoryShare failure answers
/// the retryable failure and keeps the prepared share,
/// so the next retry still lands it.
#[test]
fn injected_history_retry_failure_keeps_the_share() {
    let fake = FakeBackend { fail_next: vec!["RetryGroupHistoryShare"], ..FakeBackend::auto() };
    let ch = start(fake);
    linked(&ch);
    // A flaky add fails the share retryably and prepares
    // the retry.
    ch.commands
        .send(BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            participants: vec!["flaky1@s.whatsapp.net".to_owned()],
            history: vec![crate::HistoryMessageRecord {
                id: "h1".to_owned(),
                author_jid: Some(FAKE_MEMBER2_JID.to_owned()),
                from_me: false,
                timestamp: 1_700_000_100,
                body: "first".to_owned(),
                mentions: Vec::new(),
                delivery: None,
            }],
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Failed { retryable: true, .. },
                ..
            }
        )),
        "the flaky share fails retryably: {events:?}"
    );
    // The injected retry failure: same retryable shape,
    // and the prepared share survives it.
    ch.commands
        .send(BackendCommand::RetryGroupHistoryShare { chat_jid: FAKE_GROUP_JID.to_owned() })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Failed { error, retryable: true },
                ..
            } if error == "sharing the history failed: connection lost"
        )),
        "the injected retry failure answers retryably: {events:?}"
    );
    // The next retry lands the share: the injected failure
    // consumed nothing.
    ch.commands
        .send(BackendCommand::RetryGroupHistoryShare { chat_jid: FAKE_GROUP_JID.to_owned() })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupHistoryReported { .. }));
    assert!(
        events.iter().any(|e| matches!(
            e,
            BackendEvent::GroupHistoryReported {
                report: crate::HistoryShareReport::Shared { messages: 1 },
                ..
            }
        )),
        "the kept share lands on the next retry: {events:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn waiting_fake_stops_at_the_qr() {
    let ch = start(FakeBackend::waiting());
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    assert!(matches!(next(&ch), BackendEvent::QrCode { .. }));
    assert!(
        ch.events.recv_timeout(Duration::from_millis(200)).is_err(),
        "no Connected may follow in waiting mode"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn demo_script_is_ordered_bounded_and_finite() {
    let script = demo_script();
    assert!((12..=20).contains(&script.len()), "a dozen-plus steps, got {}", script.len());
    assert!(script[0].at >= Duration::from_secs(3), "the script starts a few seconds in");
    assert!(
        script.last().expect("non-empty").at <= Duration::from_secs(180),
        "the script wraps up within a few minutes"
    );
    for pair in script.windows(2) {
        assert!(pair[0].at <= pair[1].at, "steps are scheduled in order");
    }
}

#[test]
fn demo_script_covers_the_feature_surface() {
    let script = demo_script();
    let has = |pred: &dyn Fn(&BackendEvent) -> bool| script.iter().any(|s| pred(&s.event));
    // Typing resolves into a message in the same chat: a
    // typing-on step precedes the DM's first scripted upsert.
    let typing_on = script
        .iter()
        .position(|s| {
            matches!(s.event, BackendEvent::TypingReceived { typing: true, ref chat_jid } if chat_jid == FAKE_DM_JID)
        })
        .expect("typing starts in the DM");
    let first_dm_upsert = script
        .iter()
        .position(|s| {
            matches!(s.event, BackendEvent::MessageUpsert(ref m) if m.chat_jid == FAKE_DM_JID && m.id.starts_with("fake-live"))
        })
        .expect("a scripted DM message arrives");
    assert!(typing_on < first_dm_upsert, "typing comes before the message it announces");
    // Reactions, poll votes, media, a quote reply, a channel
    // post and the delivered-to-read receipt progression.
    assert!(has(&|e| matches!(e, BackendEvent::ReactionUpdate { .. })), "reactions land");
    assert!(
        has(&|e| matches!(e, BackendEvent::PollVote { .. })),
        "poll votes arrive as vote events"
    );
    assert!(
        has(
            &|e| matches!(e, BackendEvent::MessageUpsert(m) if matches!(m.kind, crate::LiveMessageKind::Media { .. }))
        ),
        "media arrives"
    );
    assert!(
        has(&|e| matches!(e, BackendEvent::MessageUpsert(m) if m.quoted_body.is_some())),
        "a quote reply arrives"
    );
    assert!(
        has(&|e| matches!(e, BackendEvent::MessageUpsert(m) if m.chat_jid == FAKE_CHANNEL_JID)),
        "the channel posts"
    );
    assert!(
        has(&|e| matches!(e, BackendEvent::Receipt { kind: crate::ReceiptKind::Read, .. })),
        "ticks reach read"
    );
    // New scripted messages continue the linked script's
    // clock instead of jumping backwards.
    for s in &script {
        if let BackendEvent::MessageUpsert(m) = &s.event {
            if m.id.starts_with("fake-live") {
                assert!(m.timestamp > 1_700_000_300, "{} predates the linked script", m.id);
            }
        }
    }
}

#[test]
fn only_the_demo_variant_plays_the_script() {
    assert!(FakeBackend::demo().demo_script);
    assert!(!FakeBackend::auto().demo_script);
    assert!(!FakeBackend::waiting().demo_script);
    assert!(!FakeBackend::waiting().auto_connect, "waiting behavior is unchanged");
}

#[test]
fn demo_backend_emits_scripted_events_after_linking() {
    // The script schedule is compressed 20x (typing at
    // 0.2s, the first message at 0.35s): the same events
    // land in the same order, the wait just does not cost
    // the schedule's real seconds.
    let fake = FakeBackend { script_rate: 20, ..FakeBackend::demo() };
    let ch = start(fake);
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    // Drain until the first scheduled message lands; the
    // budget is generous for a loaded machine.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(!left.is_zero(), "the scripted message never arrived");
        match ch.events.recv_timeout(left) {
            Ok(BackendEvent::MessageUpsert(m)) if m.id == "fake-live-1" => break,
            Ok(_) => {}
            Err(e) => panic!("event channel failed while waiting for the script: {e}"),
        }
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn pair_code_flow_is_deterministic() {
    let ch = start(FakeBackend::auto());
    ch.commands.send(BackendCommand::ConnectPairCode { phone: "12025550123".to_owned() }).unwrap();
    let code = match next(&ch) {
        BackendEvent::PairCode { code } => code,
        other => panic!("expected PairCode, got {other:?}"),
    };
    assert_eq!(code.len(), 8);
    assert_eq!(code, fake_pair_code("12025550123"));
    assert!(code.chars().all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn send_text_echoes_and_replies_in_the_dm() {
    let ch = start(FakeBackend::auto());
    ch.commands
        .send(BackendCommand::SendText {
            chat_jid: FAKE_DM_JID.to_owned(),
            send_id: None,
            body: "hello".to_owned(),
            quoted: None,
            ephemeral_secs: 0,
        })
        .unwrap();
    // The send is acknowledged with its protocol ID before the
    // echo upsert lands, mirroring the live backend.
    let sent_id = match next(&ch) {
        BackendEvent::MessageSent { chat_jid, message_id, .. } => {
            assert_eq!(chat_jid, FAKE_DM_JID);
            message_id
        }
        other => panic!("expected MessageSent, got {other:?}"),
    };
    match next(&ch) {
        BackendEvent::MessageUpsert(m) => {
            assert!(m.from_me);
            assert_eq!(m.body, "hello");
            assert_eq!(m.id, sent_id);
        }
        other => panic!("expected echo upsert, got {other:?}"),
    }
    // Receipt progression (sent → delivered → read) legitimately
    // interleaves with the scripted reply; skip receipts and
    // wait for the reply upsert itself.
    loop {
        match next(&ch) {
            BackendEvent::Receipt { .. } => {}
            BackendEvent::MessageUpsert(m) => {
                assert!(!m.from_me);
                break;
            }
            other => panic!("expected scripted reply, got {other:?}"),
        }
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn post_text_status_is_recorded_and_answers_posted() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ch = start(FakeBackend::auto_with_log(log.clone()));
    ch.commands
        .send(BackendCommand::PostTextStatus {
            text: "Out for a walk".to_owned(),
            recipients: vec![FAKE_DM_JID.to_owned()],
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::StatusPosted { text, message_id } => {
            assert_eq!(text, "Out for a walk");
            assert_eq!(message_id, "fake-status-post-1");
        }
        other => panic!("expected StatusPosted, got {other:?}"),
    }
    // The post is delivered back under the broadcast, like a
    // real one.
    match next(&ch) {
        BackendEvent::StatusReceived { status } => {
            assert!(status.from_me);
            assert_eq!(status.body, "Out for a walk");
        }
        other => panic!("expected the StatusReceived echo, got {other:?}"),
    }
    let recorded = log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert_eq!(recorded, ["post_text_status:Out for a walk:1:contacts"]);
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Connects the fake and drains the linked script, so a
/// test starts from a quiet channel.
fn linked(ch: &BackendChannels) {
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    // The script's last word is the scripted incoming call;
    // drain until it has been seen, then until the channel
    // is quiet.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut saw_call = false;
    while std::time::Instant::now() < deadline {
        match ch.events.recv_timeout(Duration::from_millis(300)) {
            Ok(BackendEvent::IncomingCall { .. }) => {
                saw_call = true;
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(saw_call, "the linked script ends with its scripted call");
    while ch.events.recv_timeout(Duration::from_millis(100)).is_ok() {}
}

/// Failure injection: a kind named in `fail_next` fails
/// once with its typed failure event and changes no state,
/// so the same command succeeds on the next attempt. This
/// is what lets the app prove its rollbacks.
#[test]
fn injected_clear_chat_failure_leaves_the_chat_intact() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["ClearChat"];
    let ch = start(fake);
    linked(&ch);
    ch.commands
        .send(BackendCommand::ClearChat { chat_jid: FAKE_DM_JID.to_owned(), keep_starred: false })
        .unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::ClearChatFailed { .. }));
    assert!(
        matches!(&failed[failed.len() - 1], BackendEvent::ClearChatFailed { chat_jid, .. } if chat_jid == FAKE_DM_JID),
        "the injected failure answers with the typed event: {failed:?}"
    );
    ch.commands
        .send(BackendCommand::ClearChat { chat_jid: FAKE_DM_JID.to_owned(), keep_starred: false })
        .unwrap();
    let cleared = collect_until(&ch, &|e| matches!(e, BackendEvent::ChatCleared { .. }));
    assert!(
        matches!(&cleared[cleared.len() - 1], BackendEvent::ChatCleared { chat_jid, .. } if chat_jid == FAKE_DM_JID),
        "the injection is one-shot and the chat survived it: {cleared:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Failure injection for a poll vote: the failed vote emits
/// no PollVote, and the retry lands.
#[test]
fn injected_vote_failure_then_success() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["VotePoll"];
    let ch = start(fake);
    linked(&ch);
    let vote = BackendCommand::VotePoll {
        chat_jid: FAKE_DM_JID.to_owned(),
        message_id: "fake-poll-1".to_owned(),
        options: vec![1],
    };
    ch.commands.send(vote.clone()).unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::PollVoteFailed { .. }));
    assert!(
        failed.iter().all(|e| !matches!(e, BackendEvent::PollVote { .. })),
        "a failed vote emits no vote: {failed:?}"
    );
    ch.commands.send(vote).unwrap();
    let voted = collect_until(&ch, &|e| matches!(e, BackendEvent::PollVote { .. }));
    assert!(
        matches!(&voted[voted.len() - 1], BackendEvent::PollVote { selected, .. } if selected == &vec![1]),
        "the retry lands: {voted:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// An event round trip on the fake: create lands as a
/// message, my RSVP echoes back as an event response, an
/// edit (here a cancellation) lands as an edit event.
#[test]
fn event_create_respond_edit_round_trip() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::CreateEvent {
            chat_jid: FAKE_DM_JID.to_owned(),
            name: "Team lunch".to_owned(),
            description: String::new(),
            start_time: 1_700_086_400,
            end_time: 1_700_097_200,
            location: "Canteen".to_owned(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: true,
        })
        .unwrap();
    let created = collect_until(&ch, &|e| {
        matches!(e, BackendEvent::MessageUpsert(msg)
            if matches!(&msg.kind, crate::LiveMessageKind::Event { name, .. } if name == "Team lunch"))
    });
    assert!(
        matches!(&created[created.len() - 1], BackendEvent::MessageUpsert(msg)
            if msg.event_secret.is_some() && msg.event_creator.is_some()),
        "the created event carries its secret and creator: {created:?}"
    );
    ch.commands
        .send(BackendCommand::RespondEvent {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-event-1".to_owned(),
            response: crate::EventRsvp::Going,
            extra_guest_count: None,
        })
        .unwrap();
    let answered = collect_until(&ch, &|e| matches!(e, BackendEvent::EventResponse { .. }));
    assert!(
        matches!(
            &answered[answered.len() - 1],
            BackendEvent::EventResponse { from_me: true, response: crate::EventRsvp::Going, .. }
        ),
        "my answer echoes back: {answered:?}"
    );
    ch.commands
        .send(BackendCommand::EditEvent {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-event-mine-1".to_owned(),
            name: "Release retrospective".to_owned(),
            description: String::new(),
            start_time: 1_700_200_000,
            end_time: 0,
            location: String::new(),
            join_link: "https://meet.example.com/retro".to_owned(),
            scheduled_call: true,
            extra_guests: false,
            canceled: true,
        })
        .unwrap();
    let edited = collect_until(&ch, &|e| matches!(e, BackendEvent::EventEdited { .. }));
    assert!(
        matches!(&edited[edited.len() - 1], BackendEvent::EventEdited { canceled: true, .. }),
        "the cancellation lands as an edit: {edited:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Failure injection for the event commands: each failure
/// is the typed event and no success event leaks.
#[test]
fn injected_event_failures_are_typed() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["RespondEvent", "EditEvent"];
    let ch = start(fake);
    linked(&ch);
    ch.commands
        .send(BackendCommand::RespondEvent {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-event-1".to_owned(),
            response: crate::EventRsvp::Maybe,
            extra_guest_count: None,
        })
        .unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::EventRespondFailed { .. }));
    assert!(
        failed.iter().all(|e| !matches!(e, BackendEvent::EventResponse { .. })),
        "a failed RSVP emits no response: {failed:?}"
    );
    ch.commands
        .send(BackendCommand::EditEvent {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-event-mine-1".to_owned(),
            name: "X".to_owned(),
            description: String::new(),
            start_time: 1_700_200_000,
            end_time: 0,
            location: String::new(),
            join_link: String::new(),
            scheduled_call: false,
            extra_guests: false,
            canceled: false,
        })
        .unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::EventEditFailed { .. }));
    assert!(
        failed.iter().all(|e| !matches!(e, BackendEvent::EventEdited { .. })),
        "a failed edit emits no edit: {failed:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Failure injection for delete-for-me: the message stays
/// until the uninjected retry removes it.
#[test]
fn injected_delete_for_me_failure_then_success() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["DeleteMessageForMe"];
    let ch = start(fake);
    linked(&ch);
    let delete = BackendCommand::DeleteMessageForMe {
        chat_jid: FAKE_DM_JID.to_owned(),
        message_id: "fake-poll-1".to_owned(),
        sender_jid: None,
        from_me: false,
        delete_media: false,
        message_timestamp: None,
    };
    ch.commands.send(delete.clone()).unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::DeleteForMeFailed { .. }));
    assert!(
        failed.iter().all(|e| !matches!(e, BackendEvent::MessageDeletedForMe { .. })),
        "a failed delete removes nothing: {failed:?}"
    );
    ch.commands.send(delete).unwrap();
    let deleted = collect_until(&ch, &|e| matches!(e, BackendEvent::MessageDeletedForMe { .. }));
    assert!(
        matches!(&deleted[deleted.len() - 1], BackendEvent::MessageDeletedForMe { message_id, .. } if message_id == "fake-poll-1"),
        "the retry lands: {deleted:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Collects events until `done` matches one, with a
/// deadline; returns everything collected, match included.
fn collect_until(ch: &BackendChannels, done: &dyn Fn(&BackendEvent) -> bool) -> Vec<BackendEvent> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut out = Vec::new();
    while std::time::Instant::now() < deadline {
        // A quiet slice is not the end: the page thread
        // answers after 900 ms, so only the deadline stops
        // the collection.
        if let Ok(event) = ch.events.recv_timeout(Duration::from_millis(500)) {
            let finished = done(&event);
            out.push(event);
            if finished {
                break;
            }
        }
    }
    out
}

/// Channels: the subscribed list answers with the
/// scripted metadata (roles included), an invite lookup
/// finds the discoverable channel as a Guest, following
/// files its chat row and flips the role, and unfollowing
/// takes it back out of the list.
#[test]
fn channel_list_lookup_follow_and_unfollow_flow() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands.send(BackendCommand::FetchChannels).unwrap();
    let listed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelsListed { .. }));
    let BackendEvent::ChannelsListed { channels } = &listed[listed.len() - 1] else {
        panic!("expected the channel list: {listed:?}");
    };
    assert_eq!(channels.len(), 2, "the two scripted subscriptions: {channels:?}");
    let city = channels.iter().find(|c| c.jid == FAKE_CHANNEL_JID).expect("city news listed");
    assert_eq!(city.role, crate::LiveChannelRole::Follower);
    assert_eq!(city.followers, 12_483);
    assert!(city.verified);
    let own =
        channels.iter().find(|c| c.jid == FAKE_OWN_CHANNEL_JID).expect("the owned channel listed");
    assert_eq!(own.role, crate::LiveChannelRole::Owner);

    ch.commands
        .send(BackendCommand::LookupChannel { code: FAKE_DISCOVERABLE_INVITE.to_owned() })
        .unwrap();
    let found = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelFound { .. }));
    let BackendEvent::ChannelFound { channel, code } = &found[found.len() - 1] else {
        panic!("expected the found channel: {found:?}");
    };
    assert_eq!(code, FAKE_DISCOVERABLE_INVITE, "the answer echoes the submitted code");
    assert_eq!(channel.jid, FAKE_DISCOVERABLE_CHANNEL_JID);
    assert_eq!(channel.role, crate::LiveChannelRole::Guest);
    assert_eq!(channel.followers, 3_208);

    ch.commands
        .send(BackendCommand::FollowChannel { jid: FAKE_DISCOVERABLE_CHANNEL_JID.to_owned() })
        .unwrap();
    let followed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelFollowed { .. }));
    assert!(
        followed.iter().any(|e| matches!(e, BackendEvent::ChatUpsert(chat)
            if chat.jid == FAKE_DISCOVERABLE_CHANNEL_JID)),
        "following files the chat row first: {followed:?}"
    );
    let BackendEvent::ChannelFollowed { channel } = &followed[followed.len() - 1] else {
        panic!("expected the follow answer: {followed:?}");
    };
    assert_eq!(channel.role, crate::LiveChannelRole::Follower);

    ch.commands
        .send(BackendCommand::UnfollowChannel { jid: FAKE_DISCOVERABLE_CHANNEL_JID.to_owned() })
        .unwrap();
    let unfollowed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelUnfollowed { .. }));
    assert!(
        matches!(&unfollowed[unfollowed.len() - 1], BackendEvent::ChannelUnfollowed { jid }
            if jid == FAKE_DISCOVERABLE_CHANNEL_JID),
        "the unfollow answers: {unfollowed:?}"
    );
    ch.commands.send(BackendCommand::FetchChannels).unwrap();
    let listed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelsListed { .. }));
    let BackendEvent::ChannelsListed { channels } = &listed[listed.len() - 1] else {
        panic!("expected the channel list: {listed:?}");
    };
    assert!(
        channels.iter().all(|c| c.jid != FAKE_DISCOVERABLE_CHANNEL_JID),
        "an unfollowed channel leaves the subscribed list: {channels:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// An unknown invite code fails with its typed event,
/// and an injected follow failure changes no state: the
/// retry follows for real.
#[test]
fn channel_lookup_and_follow_failures_are_typed() {
    let mut fake = FakeBackend::auto();
    fake.fail_next = vec!["FollowChannel"];
    let ch = start(fake);
    linked(&ch);
    ch.commands
        .send(BackendCommand::LookupChannel { code: "NoSuchChannelCode".to_owned() })
        .unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelLookupFailed { .. }));
    assert!(
        matches!(&failed[failed.len() - 1], BackendEvent::ChannelLookupFailed { code, .. }
            if code == "NoSuchChannelCode"),
        "an unknown code answers with the typed failure echoing its code: {failed:?}"
    );
    ch.commands
        .send(BackendCommand::FollowChannel { jid: FAKE_DISCOVERABLE_CHANNEL_JID.to_owned() })
        .unwrap();
    let failed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelFollowFailed { .. }));
    assert!(
        matches!(&failed[failed.len() - 1], BackendEvent::ChannelFollowFailed { .. }),
        "the injected failure answers typed: {failed:?}"
    );
    ch.commands
        .send(BackendCommand::FollowChannel { jid: FAKE_DISCOVERABLE_CHANNEL_JID.to_owned() })
        .unwrap();
    let followed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelFollowed { .. }));
    assert!(
        matches!(&followed[followed.len() - 1], BackendEvent::ChannelFollowed { channel }
            if channel.role == crate::LiveChannelRole::Follower),
        "the retry lands: {followed:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Channel history pages walk server IDs newest first,
/// two at a time, and the last page says the history is
/// exhausted.
#[test]
fn channel_history_pages_by_server_id() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    let page = |ch: &BackendChannels, before: Option<u64>| {
        ch.commands
            .send(BackendCommand::FetchChannelHistory {
                jid: FAKE_CHANNEL_JID.to_owned(),
                count: 2,
                before,
            })
            .unwrap();
        collect_until(ch, &|e| matches!(e, BackendEvent::ChannelHistoryFetched { .. }))
    };
    let first = page(&ch, None);
    let ids: Vec<&str> = first
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["fake-ch-5", "fake-ch-4"], "the newest page first: {first:?}");
    assert!(
        matches!(
            &first[first.len() - 1],
            BackendEvent::ChannelHistoryFetched { added: 2, end_of_history: false, .. }
        ),
        "more pages exist: {first:?}"
    );
    let second = page(&ch, Some(104));
    let ids: Vec<&str> = second
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["fake-ch-3", "fake-ch-2"], "the page before 104: {second:?}");
    let third = page(&ch, Some(102));
    assert!(
        matches!(
            &third[third.len() - 1],
            BackendEvent::ChannelHistoryFetched { added: 1, end_of_history: true, .. }
        ),
        "the last page ends the history: {third:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// A channel reaction and a poll vote settle through
/// their typed events, and the next history fetch carries
/// both in the server record: my reaction on the update,
/// my ballot and the moved tally on the poll.
#[test]
fn channel_reaction_and_poll_vote_land_in_the_record() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::ReactToChannelUpdate {
            jid: FAKE_CHANNEL_JID.to_owned(),
            server_id: 101,
            emoji: "❤️".to_owned(),
        })
        .unwrap();
    let set = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelReactionSet { .. }));
    assert!(
        matches!(&set[set.len() - 1], BackendEvent::ChannelReactionSet { server_id: 101, .. }),
        "the reaction settles: {set:?}"
    );
    ch.commands
        .send(BackendCommand::VoteChannelPoll {
            jid: FAKE_CHANNEL_JID.to_owned(),
            server_id: 104,
            options: vec!["Every weekend".to_owned()],
        })
        .unwrap();
    let voted = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelPollVoted { .. }));
    assert!(
        matches!(&voted[voted.len() - 1], BackendEvent::ChannelPollVoted { server_id: 104, .. }),
        "the vote settles: {voted:?}"
    );
    ch.commands
        .send(BackendCommand::FetchChannelHistory {
            jid: FAKE_CHANNEL_JID.to_owned(),
            count: 30,
            before: None,
        })
        .unwrap();
    let history = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelHistoryFetched { .. }));
    let first = history
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) if m.id == "fake-ch-1" => Some(m),
            _ => None,
        })
        .next_back()
        .expect("the first update is in the page");
    assert_eq!(first.my_reaction.as_deref(), Some("❤️"), "my reaction is recorded");
    let poll = history
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) if m.id == "fake-ch-4" => Some(m),
            _ => None,
        })
        .next_back()
        .expect("the poll is in the page");
    match &poll.kind {
        crate::LiveMessageKind::Poll { options, my_votes, .. } => {
            assert_eq!(my_votes, &vec![0], "my ballot is recorded");
            assert_eq!(options[0].1, 413, "the tally moved by my vote");
        }
        other => panic!("expected the poll, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Community management: linking the scripted
/// unlinked group files it under the community (and an
/// unknown group is refused with its code), creating a
/// subgroup answers with a parented roster entry, removing
/// a member takes them out of the parent's refreshed list,
/// unlinking stands a group alone again, and deactivation
/// is answered while the subgroups survive.
#[test]
fn community_management_round_trip() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::LinkCommunityGroups {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            group_jids: vec![FAKE_UNLINKED_GROUP_JID.to_owned(), "99999999999@g.us".to_owned()],
        })
        .unwrap();
    let linked_events = collect_until(&ch, &|e| matches!(e, BackendEvent::ChatCommunity { .. }));
    let answer = linked_events
        .iter()
        .find_map(|e| match e {
            BackendEvent::CommunityGroupsLinked { linked, failed, .. } => {
                Some((linked.clone(), failed.clone()))
            }
            _ => None,
        })
        .expect("the link answer arrives");
    assert_eq!(answer.0, vec![FAKE_UNLINKED_GROUP_JID.to_owned()], "the real group links");
    assert_eq!(
        answer.1,
        vec![("99999999999@g.us".to_owned(), 404)],
        "the unknown group is refused with its code"
    );
    assert!(
        linked_events.iter().any(|e| matches!(
            e,
            BackendEvent::ChatCommunity { chat_jid, parent_jid: Some(p), .. }
                if chat_jid == FAKE_UNLINKED_GROUP_JID && p == FAKE_COMMUNITY_JID
        )),
        "the linked group re-reports its structure: {linked_events:?}"
    );
    ch.commands
        .send(BackendCommand::CreateCommunitySubgroup {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            name: "Trail Food".to_owned(),
        })
        .unwrap();
    let created =
        collect_until(&ch, &|e| matches!(e, BackendEvent::CommunitySubgroupCreated { .. }));
    let subgroup_jid = match &created[created.len() - 1] {
        BackendEvent::CommunitySubgroupCreated { group, .. } => {
            assert_eq!(group.title, "Trail Food");
            assert_eq!(group.parent_jid.as_deref(), Some(FAKE_COMMUNITY_JID));
            group.jid.clone()
        }
        other => panic!("expected the subgroup answer, got {other:?}"),
    };
    ch.commands
        .send(BackendCommand::FetchGroupMembers { chat_jid: FAKE_COMMUNITY_JID.to_owned() })
        .unwrap();
    let _ = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupMembers { .. }));
    ch.commands
        .send(BackendCommand::RemoveCommunityParticipants {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            participants: vec!["10000000004@s.whatsapp.net".to_owned()],
        })
        .unwrap();
    let removed = collect_until(&ch, &|e| matches!(e, BackendEvent::GroupMembers { .. }));
    assert!(
        removed.iter().any(|e| matches!(
            e,
            BackendEvent::CommunityParticipantsRemoved { participants, .. }
                if participants == &vec!["10000000004@s.whatsapp.net".to_owned()]
        )),
        "the removal is answered: {removed:?}"
    );
    match &removed[removed.len() - 1] {
        BackendEvent::GroupMembers { members, .. } => {
            assert!(
                !members.iter().any(|(j, _, _, _)| j == "10000000004@s.whatsapp.net"),
                "the refreshed parent list loses the removed member: {members:?}"
            );
        }
        other => panic!("expected the refreshed member list, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::UnlinkCommunityGroups {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            group_jids: vec![subgroup_jid.clone()],
        })
        .unwrap();
    let unlinked_events = collect_until(&ch, &|e| matches!(e, BackendEvent::ChatCommunity { .. }));
    assert!(
        unlinked_events.iter().any(|e| matches!(
            e,
            BackendEvent::CommunityGroupsUnlinked { unlinked, .. }
                if unlinked == &vec![subgroup_jid.clone()]
        )),
        "the unlink is answered: {unlinked_events:?}"
    );
    ch.commands
        .send(BackendCommand::DeactivateCommunity { community_jid: FAKE_COMMUNITY_JID.to_owned() })
        .unwrap();
    let deactivated =
        collect_until(&ch, &|e| matches!(e, BackendEvent::CommunityDeactivated { .. }));
    assert!(
        matches!(&deactivated[deactivated.len() - 1], BackendEvent::CommunityDeactivated { .. }),
        "the deactivation is answered: {deactivated:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The owned channel's admin powers: posting a poll,
/// editing and revoking an own update, and the info
/// fetch with its admin count and follower sample. A
/// follower channel refuses the poll with its typed
/// failure.
#[test]
fn channel_admin_powers_and_info() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::CreateChannelPoll {
            jid: FAKE_CHANNEL_JID.to_owned(),
            question: "Follower poll?".to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
            multiple: false,
        })
        .unwrap();
    let refused = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelPollFailed { .. }));
    assert!(
        matches!(&refused[refused.len() - 1], BackendEvent::ChannelPollFailed { .. }),
        "a follower cannot post a poll: {refused:?}"
    );
    ch.commands
        .send(BackendCommand::CreateChannelPoll {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            question: "Ship the channels round this week?".to_owned(),
            options: vec!["Ship it".to_owned(), "One more day".to_owned()],
            multiple: false,
        })
        .unwrap();
    let created = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelPollCreated { .. }));
    assert!(
        created.iter().any(|e| matches!(e, BackendEvent::MessageUpsert(m)
            if matches!(&m.kind, crate::LiveMessageKind::Poll { .. }))),
        "the created poll lands as an upsert: {created:?}"
    );
    ch.commands
        .send(BackendCommand::EditChannelUpdate {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            message_id: "fake-own-1".to_owned(),
            text: "Build log: the release pipeline is green, again".to_owned(),
        })
        .unwrap();
    let edited = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelUpdateEdited { .. }));
    assert!(
        matches!(&edited[edited.len() - 1], BackendEvent::ChannelUpdateEdited { message_id, .. }
            if message_id == "fake-own-1"),
        "the edit settles: {edited:?}"
    );
    ch.commands
        .send(BackendCommand::RevokeChannelUpdate {
            jid: FAKE_OWN_CHANNEL_JID.to_owned(),
            message_id: "fake-own-2".to_owned(),
        })
        .unwrap();
    let revoked = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelUpdateRevoked { .. }));
    assert!(
        matches!(&revoked[revoked.len() - 1], BackendEvent::ChannelUpdateRevoked { message_id, .. }
            if message_id == "fake-own-2"),
        "the revoke settles: {revoked:?}"
    );
    ch.commands
        .send(BackendCommand::FetchChannelInfo { jid: FAKE_OWN_CHANNEL_JID.to_owned() })
        .unwrap();
    let info = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelInfoFetched { .. }));
    let BackendEvent::ChannelInfoFetched { info } = &info[info.len() - 1] else {
        panic!("expected the channel info: {info:?}");
    };
    assert_eq!(info.admin_count, Some(2));
    assert_eq!(info.follower_names.len(), 3);
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Creating a channel answers with the created metadata
/// (Owner role), files its chat row first, and lists it
/// among the subscriptions afterwards.
#[test]
fn channel_create_flow() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::CreateChannel {
            name: "Harbor Builds".to_owned(),
            description: "What the harbor crew is building".to_owned(),
        })
        .unwrap();
    let created = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelCreated { .. }));
    assert!(
        created.iter().any(|e| matches!(e, BackendEvent::ChatUpsert(_))),
        "the chat row is filed first: {created:?}"
    );
    let BackendEvent::ChannelCreated { channel } = &created[created.len() - 1] else {
        panic!("expected the created channel: {created:?}");
    };
    assert_eq!(channel.name, "Harbor Builds");
    assert_eq!(channel.role, crate::LiveChannelRole::Owner);
    assert_eq!(channel.followers, 0);
    ch.commands.send(BackendCommand::FetchChannels).unwrap();
    let listed = collect_until(&ch, &|e| matches!(e, BackendEvent::ChannelsListed { .. }));
    let BackendEvent::ChannelsListed { channels } = &listed[listed.len() - 1] else {
        panic!("expected the channel list: {listed:?}");
    };
    assert!(
        channels.iter().any(|c| c.name == "Harbor Builds"),
        "the new channel is subscribed: {channels:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn older_pages_land_in_order_and_the_last_ends_history() {
    // Page ordering is the subject, not the simulated
    // round-trip delay, so this fake answers at once.
    let fake = FakeBackend { history_page_delay: Duration::ZERO, ..FakeBackend::auto() };
    let ch = start(fake);
    linked(&ch);
    // Page A, anchored on the oldest scripted message.
    ch.commands
        .send(BackendCommand::FetchOlderMessages {
            chat_jid: FAKE_DM_JID.to_owned(),
            oldest_message_id: "fake-1".to_owned(),
            oldest_from_me: false,
            oldest_timestamp_ms: 1_700_000_100_000,
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::HistoryPageFetched { .. }));
    let ids: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::MessageUpsert(m) => Some(m.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["fake-old-a1", "fake-old-a2", "fake-old-a3"], "page A lands whole");
    assert!(
        matches!(
            events.last(),
            Some(BackendEvent::HistoryPageFetched { added: 3, end_of_history: false, .. })
        ),
        "page A completes with more behind it: {:?}",
        events.last()
    );
    // Page B, anchored on page A's oldest: the end.
    ch.commands
        .send(BackendCommand::FetchOlderMessages {
            chat_jid: FAKE_DM_JID.to_owned(),
            oldest_message_id: "fake-old-a1".to_owned(),
            oldest_from_me: false,
            oldest_timestamp_ms: 1_700_000_020_000,
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::HistoryPageFetched { .. }));
    assert!(
        matches!(
            events.last(),
            Some(BackendEvent::HistoryPageFetched { added: 2, end_of_history: true, .. })
        ),
        "page B completes the history: {:?}",
        events.last()
    );
    // Any other anchor (or chat) answers empty and ended:
    // the phone had nothing older to give.
    ch.commands
        .send(BackendCommand::FetchOlderMessages {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            oldest_message_id: "fake-1".to_owned(),
            oldest_from_me: false,
            oldest_timestamp_ms: 1_700_000_100_000,
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::HistoryPageFetched { .. }));
    assert_eq!(events.len(), 1, "an empty page carries no upserts");
    assert!(
        matches!(
            events[0],
            BackendEvent::HistoryPageFetched { added: 0, end_of_history: true, .. }
        ),
        "an empty page is the end: {:?}",
        events[0]
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn group_picture_set_and_remove_show_in_fetch_avatar() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    let picture = fixture_png(FAKE_GROUP_JID);
    ch.commands
        .send(BackendCommand::SetGroupPicture {
            chat_jid: FAKE_GROUP_JID.to_owned(),
            image: Some(picture.clone()),
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::GroupPictureChanged { ref chat_jid } if chat_jid == FAKE_GROUP_JID),
        "the set confirms"
    );
    ch.commands
        .send(BackendCommand::FetchAvatar { jid: FAKE_GROUP_JID.to_owned(), community: false })
        .unwrap();
    match next(&ch) {
        BackendEvent::AvatarBytes { bytes, picture_id, .. } => {
            assert_eq!(bytes, picture, "the fetch serves the picture that was set");
            assert_eq!(picture_id.as_deref(), Some("fake-picture-set"));
        }
        other => panic!("expected the set picture, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::SetGroupPicture { chat_jid: FAKE_GROUP_JID.to_owned(), image: None })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::GroupPictureChanged { .. }), "the remove confirms");
    ch.commands
        .send(BackendCommand::FetchAvatar { jid: FAKE_GROUP_JID.to_owned(), community: false })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::AvatarMissing { .. }),
        "after removal the group has no picture in test mode"
    );
    // A group the fake does not know refuses honestly.
    ch.commands
        .send(BackendCommand::SetGroupPicture {
            chat_jid: "99999999999@g.us".to_owned(),
            image: Some(picture),
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::GroupPictureFailed { .. }),
        "an unknown group fails, never silently succeeds"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn meta_ai_bot_picture_flows_through_fetch_avatar() {
    // The bot is a server contact like any other: in the demo
    // world its JID answers the plain avatar fetch with the
    // same fixture picture every other identity gets, so the
    // app's avatar pipeline can carry the bot's picture to
    // every surface exactly as it carries a contact's.
    let ch = start(FakeBackend::demo());
    linked(&ch);
    ch.commands
        .send(BackendCommand::FetchAvatar { jid: FAKE_META_AI_JID.to_owned(), community: false })
        .unwrap();
    // The demo script plays its own scheduled events on the
    // same channel, so collect until the fetch's answer lands
    // instead of expecting it to be the very next event.
    let events = collect_until(
        &ch,
        &|e| matches!(e, BackendEvent::AvatarBytes { jid, .. } if jid == FAKE_META_AI_JID),
    );
    let answer = events
        .iter()
        .find(|e| matches!(e, BackendEvent::AvatarBytes { jid, .. } if jid == FAKE_META_AI_JID))
        .expect("the bot's fetch must be answered");
    match answer {
        BackendEvent::AvatarBytes { bytes, picture_id, .. } => {
            assert_eq!(
                *bytes,
                fixture_png(FAKE_META_AI_JID),
                "the bot gets its own seeded picture"
            );
            assert_eq!(picture_id.as_deref(), Some("fake-picture"));
        }
        other => panic!("expected the bot's picture bytes, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn lookup_resolves_the_directory_and_refuses_the_rest() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    // A fresh person, typed with formatting.
    ch.commands
        .send(BackendCommand::LookupContact { phone: "+1 (000) 000-0007".to_owned() })
        .unwrap();
    match next(&ch) {
        BackendEvent::ContactResolved { chat, .. } => {
            assert_eq!(chat.jid, "10000000007@s.whatsapp.net");
            assert_eq!(chat.title, "Emma Wilson");
        }
        other => panic!("expected a resolution, got {other:?}"),
    }
    // A roster person resolves to the roster chat itself.
    ch.commands.send(BackendCommand::LookupContact { phone: "10000000001".to_owned() }).unwrap();
    match next(&ch) {
        BackendEvent::ContactResolved { chat, .. } => {
            assert_eq!(chat.jid, FAKE_DM_JID);
            assert_eq!(chat.title, "Sarah Miller (live demo)");
        }
        other => panic!("expected the roster chat, got {other:?}"),
    }
    // A well-formed number nobody owns: not on WhatsApp.
    ch.commands.send(BackendCommand::LookupContact { phone: "999999999".to_owned() }).unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactNotFound { .. }),
        "an unowned number is a plain not-found"
    );
    // A malformed number: a failed lookup, never a
    // not-found.
    ch.commands.send(BackendCommand::LookupContact { phone: "123".to_owned() }).unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactLookupFailed { .. }),
        "a malformed number fails the lookup"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn save_contact_lands_in_the_directory_and_the_saved_reports() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    // A number nobody owns yet: not on WhatsApp.
    ch.commands.send(BackendCommand::LookupContact { phone: "10000000099".to_owned() }).unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactNotFound { .. }),
        "before the save the number is unknown"
    );
    // Save it under a name, as the new-contact form does.
    ch.commands
        .send(BackendCommand::SaveContact {
            phone: "+1 (000) 000-0099".to_owned(),
            full_name: "Nadia Rahman".to_owned(),
            first_name: "Nadia".to_owned(),
            save_on_primary: true,
            request_id: 7,
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactSaved { request_id: 7, .. }),
        "the save confirms and echoes the request id"
    );
    // The saved-contacts report the app-state echo
    // produces carries the new contact under its name.
    match next(&ch) {
        BackendEvent::SavedContacts { contacts } => {
            assert!(
                contacts
                    .iter()
                    .any(|c| { c.jid == "10000000099@s.whatsapp.net" && c.name == "Nadia Rahman" }),
                "the saved contact stands in the report: {contacts:?}"
            );
        }
        other => panic!("expected a saved-contacts report, got {other:?}"),
    }
    // And a later lookup resolves the number to the
    // saved person, under the saved name.
    ch.commands.send(BackendCommand::LookupContact { phone: "10000000099".to_owned() }).unwrap();
    match next(&ch) {
        BackendEvent::ContactResolved { chat, .. } => {
            assert_eq!(chat.jid, "10000000099@s.whatsapp.net");
            assert_eq!(chat.title, "Nadia Rahman");
        }
        other => panic!("expected a resolution, got {other:?}"),
    }
    // A malformed number fails the save, never a
    // silent success.
    ch.commands
        .send(BackendCommand::SaveContact {
            phone: "123".to_owned(),
            full_name: "Nobody".to_owned(),
            first_name: "Nobody".to_owned(),
            save_on_primary: false,
            request_id: 8,
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactSaveFailed { request_id: 8, .. }),
        "a malformed number fails the save"
    );
    // Saving over a number whose chat already exists
    // renames that chat on the next lookup: the saved
    // name wins over the scripted title.
    ch.commands
        .send(BackendCommand::SaveContact {
            phone: "10000000001".to_owned(),
            full_name: "Sarah Renamed".to_owned(),
            first_name: "Sarah".to_owned(),
            save_on_primary: false,
            request_id: 9,
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::ContactSaved { request_id: 9, .. }),
        "the rename save confirms"
    );
    // (The saved-contacts report follows; drain it.)
    assert!(
        matches!(next(&ch), BackendEvent::SavedContacts { .. }),
        "the rename lands in the saved reports"
    );
    ch.commands.send(BackendCommand::LookupContact { phone: "10000000001".to_owned() }).unwrap();
    match next(&ch) {
        BackendEvent::ContactResolved { chat, .. } => {
            assert_eq!(chat.jid, FAKE_DM_JID);
            assert_eq!(chat.title, "Sarah Renamed");
        }
        other => panic!("expected a resolution under the saved name, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn post_text_status_refuses_an_empty_text_or_audience() {
    let ch = start(FakeBackend::auto());
    ch.commands
        .send(BackendCommand::PostTextStatus {
            text: "  ".to_owned(),
            recipients: vec![FAKE_DM_JID.to_owned()],
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::StatusPostFailed { .. }),
        "an empty status text is refused"
    );
    ch.commands
        .send(BackendCommand::PostTextStatus {
            text: "Hello".to_owned(),
            recipients: Vec::new(),
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::StatusPostFailed { .. }),
        "an empty audience is refused"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn post_media_status_is_recorded_and_answers_posted() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ch = start(FakeBackend::auto_with_log(log.clone()));
    ch.commands
        .send(BackendCommand::PostMediaStatus {
            kind: crate::MediaKind::Photo,
            data: vec![1, 2, 3],
            mime: "image/png".to_owned(),
            caption: "Trailhead".to_owned(),
            thumbnail: vec![9],
            seconds: 0,
            recipients: vec![FAKE_DM_JID.to_owned()],
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::StatusMediaPosted { status } => {
            assert!(status.from_me);
            assert_eq!(status.id, "fake-status-post-1");
            assert_eq!(status.body, "Trailhead");
            assert!(matches!(
                status.kind,
                crate::LiveMessageKind::Media { media: crate::MediaKind::Photo, .. }
            ));
        }
        other => panic!("expected StatusMediaPosted, got {other:?}"),
    }
    // The post is delivered back under the broadcast too.
    assert!(matches!(next(&ch), BackendEvent::StatusReceived { .. }));
    let recorded = log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert_eq!(recorded, ["post_media_status:Photo:3:1"]);
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn post_media_status_refuses_like_the_real_backend() {
    let ch = start(FakeBackend::auto());
    let post = |data: Vec<u8>, kind: crate::MediaKind, recipients: Vec<String>| {
        BackendCommand::PostMediaStatus {
            kind,
            data,
            mime: "image/png".to_owned(),
            caption: String::new(),
            thumbnail: Vec::new(),
            seconds: 0,
            recipients,
            privacy: "contacts".to_owned(),
        }
    };
    ch.commands
        .send(post(Vec::new(), crate::MediaKind::Photo, vec![FAKE_DM_JID.to_owned()]))
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::StatusPostFailed { .. }), "empty payload refused");
    ch.commands.send(post(vec![1], crate::MediaKind::Voice, vec![FAKE_DM_JID.to_owned()])).unwrap();
    assert!(matches!(next(&ch), BackendEvent::StatusPostFailed { .. }), "voice kind refused");
    ch.commands.send(post(vec![1], crate::MediaKind::Photo, Vec::new())).unwrap();
    assert!(matches!(next(&ch), BackendEvent::StatusPostFailed { .. }), "empty audience refused");
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn delete_status_answers_deleted_and_echoes_the_revoke() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ch = start(FakeBackend::auto_with_log(log.clone()));
    ch.commands
        .send(BackendCommand::DeleteStatus {
            message_id: "fake-status-mine-1".to_owned(),
            recipients: vec![FAKE_DM_JID.to_owned()],
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::StatusDeleted { message_id } => {
            assert_eq!(message_id, "fake-status-mine-1");
        }
        other => panic!("expected StatusDeleted, got {other:?}"),
    }
    match next(&ch) {
        BackendEvent::MessageRevoked { chat_jid, message_id } => {
            assert_eq!(chat_jid, "status@broadcast");
            assert_eq!(message_id, "fake-status-mine-1");
        }
        other => panic!("expected the broadcast revoke echo, got {other:?}"),
    }
    let recorded = log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert_eq!(recorded, ["delete_status:fake-status-mine-1:1"]);
    // An empty audience refuses: there is nobody to send
    // the revoke to.
    ch.commands
        .send(BackendCommand::DeleteStatus {
            message_id: "fake-status-mine-1".to_owned(),
            recipients: Vec::new(),
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::StatusDeleteFailed { .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// A WhatsApp Business account cannot add or delete status
/// from a linked device (Business linked devices FAQ), so a
/// business fake refuses all three status mutations while a
/// consumer fake posts and deletes (the tests above).
#[test]
fn business_account_status_mutations_are_refused() {
    let fake = FakeBackend { business_account: true, ..FakeBackend::auto() };
    let ch = start(fake);
    ch.commands
        .send(BackendCommand::PostTextStatus {
            text: "Out for a walk".to_owned(),
            recipients: vec![FAKE_DM_JID.to_owned()],
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::StatusPostFailed { message } => {
            assert_eq!(
                message,
                "Adding status is not supported on linked devices for a WhatsApp Business account."
            );
        }
        other => panic!("expected StatusPostFailed, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::PostMediaStatus {
            kind: crate::MediaKind::Photo,
            data: vec![1],
            mime: "image/png".to_owned(),
            caption: String::new(),
            thumbnail: Vec::new(),
            seconds: 0,
            recipients: vec![FAKE_DM_JID.to_owned()],
            privacy: "contacts".to_owned(),
        })
        .unwrap();
    assert!(
        matches!(next(&ch), BackendEvent::StatusPostFailed { .. }),
        "media status post refused for a business account"
    );
    ch.commands
        .send(BackendCommand::DeleteStatus {
            message_id: "fake-status-mine-1".to_owned(),
            recipients: vec![FAKE_DM_JID.to_owned()],
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::StatusDeleteFailed { message, .. } => {
            assert_eq!(
                message,
                "Deleting status is not supported on linked devices for a WhatsApp Business account."
            );
        }
        other => panic!("expected StatusDeleteFailed, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn injected_failures_answer_the_typed_failure_events() {
    let fake = FakeBackend {
        fail_next: vec!["React", "StarMessage", "PinMessage", "FetchOlderMessages"],
        ..FakeBackend::auto()
    };
    let ch = start(fake);
    linked(&ch);
    ch.commands
        .send(BackendCommand::React {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-1".to_owned(),
            sender_jid: None,
            from_me: false,
            emoji: "👍".to_owned(),
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::ReactionFailed { .. }));
    ch.commands
        .send(BackendCommand::StarMessage {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-1".to_owned(),
            sender_jid: None,
            from_me: false,
            star: true,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::StarFailed { .. }));
    ch.commands
        .send(BackendCommand::PinMessage {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-1".to_owned(),
            sender_jid: None,
            from_me: false,
            pin: true,
            duration: crate::PinDuration::Days7,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::PinFailed { .. }));
    ch.commands
        .send(BackendCommand::FetchOlderMessages {
            chat_jid: FAKE_DM_JID.to_owned(),
            oldest_message_id: "fake-1".to_owned(),
            oldest_from_me: false,
            oldest_timestamp_ms: 1_700_000_100_000,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::HistoryFetchFailed { .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn own_changes_echo_the_changed_events() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::StarMessage {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-1".to_owned(),
            sender_jid: None,
            from_me: false,
            star: true,
        })
        .unwrap();
    // The upsert lands first, then the server echo.
    assert!(matches!(next(&ch), BackendEvent::MessageUpsert(_)));
    match next(&ch) {
        BackendEvent::StarChanged { starred, .. } => assert!(starred),
        other => panic!("expected StarChanged, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::ChatAction {
            chat_jid: FAKE_DM_JID.to_owned(),
            action: crate::ChatAction::Archive,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::ChatUpsert(_)));
    match next(&ch) {
        BackendEvent::ArchiveChanged { archived, .. } => assert!(archived),
        other => panic!("expected ArchiveChanged, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

#[test]
fn demo_video_fetch_serves_the_fixture_and_download_saves_it() {
    let ch = start(FakeBackend::demo());
    linked(&ch);
    // A regular video fetch lands the fixture in the video
    // cache and answers with the path.
    ch.commands
        .send(BackendCommand::FetchVideo {
            chat_jid: "status@broadcast".to_owned(),
            message_id: "fake-status-mike-1".to_owned(),
            video_ref: None,
            view_once: false,
        })
        .unwrap();
    let path = match next(&ch) {
        BackendEvent::VideoReady { path, .. } => path,
        other => panic!("expected VideoReady, got {other:?}"),
    };
    let written = std::fs::read(&path).expect("the cached fixture exists");
    assert_eq!(written, FIXTURE_MP4);
    std::fs::remove_file(&path).ok();
    // A view-once video answers with its bytes instead.
    ch.commands
        .send(BackendCommand::FetchVideo {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-vo-1".to_owned(),
            video_ref: None,
            view_once: true,
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::VideoBytes { bytes, .. } => assert_eq!(bytes, FIXTURE_MP4),
        other => panic!("expected VideoBytes, got {other:?}"),
    }
    // A download saves the fixture under the downloads
    // folder and answers with the saved path.
    ch.commands
        .send(BackendCommand::DownloadMedia {
            chat_jid: "status@broadcast".to_owned(),
            message_id: "fake-status-mike-1".to_owned(),
            document_ref: None,
        })
        .unwrap();
    let saved = match next(&ch) {
        BackendEvent::MediaSaved { path, .. } => path,
        other => panic!("expected MediaSaved, got {other:?}"),
    };
    let written = std::fs::read(&saved).expect("the saved fixture exists");
    assert_eq!(written, FIXTURE_MP4);
    std::fs::remove_file(&saved).ok();
    // A view-once download refuses.
    ch.commands
        .send(BackendCommand::DownloadMedia {
            chat_jid: FAKE_DM_JID.to_owned(),
            message_id: "fake-vo-1".to_owned(),
            document_ref: None,
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::MediaDownloadFailed { .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The fake's SetPrivacyExceptions answer carries the
/// confirmed list under the category's
/// `{category}_exceptions` key, the same contract the real
/// backend's read-back follows, so demo and test runs
/// reconcile the app's exception mirror the same way.
#[test]
fn fake_privacy_exceptions_state_carries_the_confirmed_list() {
    let ch = start(FakeBackend::demo());
    linked(&ch);
    ch.commands
        .send(BackendCommand::SetPrivacyExceptions {
            category: "profile".to_owned(),
            jids: vec!["628111222333@s.whatsapp.net".to_owned()],
        })
        .unwrap();
    match next(&ch) {
        BackendEvent::PrivacyState(map) => {
            assert_eq!(map.get("profile").map(String::as_str), Some("contact_blacklist"));
            assert_eq!(
                map.get("profile_exceptions").map(String::as_str),
                Some("628111222333@s.whatsapp.net")
            );
        }
        other => panic!("expected PrivacyState, got {other:?}"),
    }
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The armed passkey fixture models the server gate end to
/// end: the QR event lands, then the passkey demand (never
/// the linked script, even on an auto-connect fake), the
/// assertion advances to the verification code, and only
/// the confirmation links.
#[test]
fn passkey_gate_flow_links_only_after_confirmation() {
    let ch = start(FakeBackend { passkey_required: true, ..FakeBackend::auto() });
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    assert!(matches!(next(&ch), BackendEvent::QrCode { .. }));
    assert_eq!(
        next(&ch),
        BackendEvent::PasskeyRequired {
            request_options_json: FAKE_PASSKEY_OPTIONS_JSON.to_owned(),
        }
    );
    ch.commands
        .send(BackendCommand::SubmitPasskeyAssertion {
            assertion_json: vec![1, 2, 3],
            credential_id: vec![4, 5],
        })
        .unwrap();
    assert_eq!(
        next(&ch),
        BackendEvent::PasskeyConfirmation {
            code: FAKE_PASSKEY_CODE.to_owned(),
            skip_handoff_ux: false
        }
    );
    ch.commands.send(BackendCommand::ConfirmPasskeyLink).unwrap();
    assert!(matches!(next(&ch), BackendEvent::Connected { .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// A new connect flow retires a pending confirmation: a
/// confirm issued against the previous flow's stage must
/// not link the new flow, which has had no assertion yet.
#[test]
fn a_new_connect_flow_retires_a_pending_passkey_confirmation() {
    let ch = start(FakeBackend { passkey_required: true, ..FakeBackend::auto() });
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    assert!(matches!(next(&ch), BackendEvent::QrCode { .. }));
    assert!(matches!(next(&ch), BackendEvent::PasskeyRequired { .. }));
    ch.commands
        .send(BackendCommand::SubmitPasskeyAssertion {
            assertion_json: vec![1, 2, 3],
            credential_id: vec![4, 5],
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::PasskeyConfirmation { .. }));
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    assert!(matches!(next(&ch), BackendEvent::QrCode { .. }));
    assert!(matches!(next(&ch), BackendEvent::PasskeyRequired { .. }));
    ch.commands.send(BackendCommand::ConfirmPasskeyLink).unwrap();
    assert!(matches!(next(&ch), BackendEvent::PasskeyFailed { continuation: true, .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Without an armed gate the passkey commands answer with
/// typed failures instead of being silently swallowed, so a
/// host bug (answering a gate that was never presented) is
/// visible in tests.
#[test]
fn passkey_commands_fail_honestly_without_an_armed_gate() {
    let ch = start(FakeBackend::auto());
    ch.commands
        .send(BackendCommand::SubmitPasskeyAssertion {
            assertion_json: Vec::new(),
            credential_id: Vec::new(),
        })
        .unwrap();
    assert!(matches!(next(&ch), BackendEvent::PasskeyFailed { continuation: false, .. }));
    ch.commands.send(BackendCommand::ConfirmPasskeyLink).unwrap();
    assert!(matches!(next(&ch), BackendEvent::PasskeyFailed { continuation: true, .. }));
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// Community query side: the participating set names the
/// scripted community with its metadata, the subgroup list
/// carries the joined and not-joined subgroups with their
/// counts, the linked participants answer with the member
/// rows, a join lands the not-joined subgroup in the
/// roster, and the approval subgroup answers with the
/// approval-required event instead of a join.
#[test]
fn community_query_side_round_trip() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands.send(BackendCommand::FetchParticipatingCommunities).unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::ParticipatingCommunities { .. }));
    match &events[events.len() - 1] {
        BackendEvent::ParticipatingCommunities { communities } => {
            assert_eq!(communities.len(), 1);
            assert_eq!(communities[0].jid, FAKE_COMMUNITY_JID);
            assert_eq!(communities[0].name.as_deref(), Some("Weekend Community (live demo)"));
            assert!(communities[0].description.is_some());
            assert_eq!(communities[0].participant_count, Some(3));
        }
        other => panic!("expected the participating answer, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::FetchCommunitySubgroups {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::CommunitySubgroups { .. }));
    match &events[events.len() - 1] {
        BackendEvent::CommunitySubgroups { subgroups, .. } => {
            assert_eq!(subgroups.len(), 3);
            let joined = &subgroups[0];
            assert_eq!(joined.jid, FAKE_GROUP_JID);
            assert_eq!(joined.participant_count, Some(3));
            assert!(joined.is_general_chat);
            let other = &subgroups[1];
            assert_eq!(other.jid, FAKE_COMMUNITY_OTHER_GROUP_JID);
            assert_eq!(other.subject, FAKE_COMMUNITY_OTHER_GROUP_TITLE);
            assert_eq!(other.participant_count, Some(12));
        }
        other => panic!("expected the subgroups answer, got {other:?}"),
    }
    ch.commands
        .send(BackendCommand::FetchCommunityLinkedParticipants {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
        })
        .unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::CommunityLinkedParticipants { .. }));
    match &events[events.len() - 1] {
        BackendEvent::CommunityLinkedParticipants { members, .. } => {
            assert_eq!(members.len(), 3);
            assert!(members
                .iter()
                .any(|(j, _, admin, _)| { j == "10000000001@s.whatsapp.net" && *admin }));
        }
        other => panic!("expected the linked participants answer, got {other:?}"),
    }
}

/// Community query side, the joins: the approval subgroup
/// answers with the approval-required event instead of a
/// join, a plain join lands the not-joined subgroup in
/// the roster, and an unknown subgroup join fails.
#[test]
fn community_query_side_joins() {
    let ch = start(FakeBackend::auto());
    linked(&ch);
    ch.commands
        .send(BackendCommand::JoinCommunitySubgroup {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            subgroup_jid: FAKE_COMMUNITY_APPROVAL_GROUP_JID.to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| {
        matches!(e, BackendEvent::CommunitySubgroupJoinApprovalRequired { .. })
    });
    assert!(
        matches!(
            &events[events.len() - 1],
            BackendEvent::CommunitySubgroupJoinApprovalRequired { subgroup_jid, .. }
                if subgroup_jid == FAKE_COMMUNITY_APPROVAL_GROUP_JID
        ),
        "the approval subgroup answers approval-required: {events:?}"
    );
    ch.commands
        .send(BackendCommand::JoinCommunitySubgroup {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            subgroup_jid: FAKE_COMMUNITY_OTHER_GROUP_JID.to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::CommunitySubgroupJoined { .. }));
    match &events[events.len() - 1] {
        BackendEvent::CommunitySubgroupJoined { group, .. } => {
            assert_eq!(group.jid, FAKE_COMMUNITY_OTHER_GROUP_JID);
            assert_eq!(group.title, FAKE_COMMUNITY_OTHER_GROUP_TITLE);
            assert_eq!(group.parent_jid.as_deref(), Some(FAKE_COMMUNITY_JID));
        }
        other => panic!("expected the joined answer, got {other:?}"),
    }
    // After the join, the subgroup is a roster chat: the
    // participating set still names the one community, and
    // an unknown subgroup join fails as an Error.
    ch.commands
        .send(BackendCommand::JoinCommunitySubgroup {
            community_jid: FAKE_COMMUNITY_JID.to_owned(),
            subgroup_jid: "99999999999@g.us".to_owned(),
        })
        .unwrap();
    let events = collect_until(&ch, &|e| matches!(e, BackendEvent::Error { .. }));
    assert!(
        matches!(&events[events.len() - 1], BackendEvent::Error { .. }),
        "an unknown subgroup join fails: {events:?}"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// The recording chat state and own-presence publication
/// are part of the contract: the fake records both in the
/// command log, so app tests can prove the composer and
/// foreground lifecycles dispatched them.
#[test]
fn recording_and_own_presence_are_logged_by_the_fake() {
    let log: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ch = start(FakeBackend::auto_with_log(log.clone()));
    ch.commands.send(BackendCommand::ConnectQr).unwrap();
    for _ in 0..12 {
        match ch.events.recv_timeout(Duration::from_secs(5)) {
            Ok(BackendEvent::Connected { .. }) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    ch.commands
        .send(BackendCommand::SetRecording { chat_jid: FAKE_DM_JID.to_owned(), recording: true })
        .unwrap();
    ch.commands
        .send(BackendCommand::SetRecording { chat_jid: FAKE_DM_JID.to_owned(), recording: false })
        .unwrap();
    ch.commands.send(BackendCommand::SetOwnPresence { available: true }).unwrap();
    ch.commands.send(BackendCommand::SetOwnPresence { available: false }).unwrap();
    ch.commands.send(BackendCommand::Shutdown).unwrap();
    // The commands are processed on the fake's own thread:
    // wait until all four log entries have landed (bounded,
    // so a lost entry still fails) instead of sleeping a
    // fixed span and reading whatever has arrived by then.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let lines = loop {
        let lines = log.lock().unwrap().join("\n");
        if lines.contains("own_presence:false") || std::time::Instant::now() > deadline {
            break lines;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(lines.contains(&format!("recording:{FAKE_DM_JID}:true")), "log: {lines}");
    assert!(lines.contains(&format!("recording:{FAKE_DM_JID}:false")), "log: {lines}");
    assert!(lines.contains("own_presence:true"), "log: {lines}");
    assert!(lines.contains("own_presence:false"), "log: {lines}");
}

/// The lock serializing the tests that flip the process-wide
/// business fixture gate. business_fixture_enabled reads the
/// WHATSHEAVEN_FAKE_BUSINESS environment variable on every
/// call, so two such tests running in parallel can clear the
/// gate under the other test backend thread: a remove_var that
/// lands while the other test is saving its profile skips the
/// directory lookup and stores the category id as its name.
/// Hold the guard for the whole test body. A poisoned lock is
/// recovered because each test sets the variable itself first.
static BUSINESS_FIXTURE_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The category directory command answers through the
/// fake like the real backend: with the business fixture
/// on, the scripted directory lands (a query narrows it
/// by name), and an injected failure answers the failed
/// event instead. The fixture gate is process-wide, so
/// this test holds the shared gate lock and sets it for its
/// own run only.
#[test]
fn business_categories_come_from_the_fixture_and_fail_on_injection() {
    business_categories_scenario();
}

/// The category directory scenario, shared with the
/// concurrent-gate regression test below. Holds the shared
/// fixture-gate lock for its whole run: the gate is
/// process-wide, so this scenario sets it, runs, and clears
/// it before returning.
fn business_categories_scenario() {
    let _gate = BUSINESS_FIXTURE_GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    std::env::set_var("WHATSHEAVEN_FAKE_BUSINESS", "1");
    let ch = start(FakeBackend::auto());
    ch.commands.send(BackendCommand::FetchBusinessCategories { query: None }).unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::BusinessCategoriesFetched { .. }));
    let categories = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::BusinessCategoriesFetched { categories } => Some(categories.clone()),
            _ => None,
        })
        .expect("the directory is reported");
    assert!(categories.iter().any(|c| c.id == "cat-cafe" && c.name == "Cafe"));
    assert!(categories.len() > 1, "the directory is a list, not one entry");
    ch.commands
        .send(BackendCommand::FetchBusinessCategories { query: Some("coffee".to_owned()) })
        .unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::BusinessCategoriesFetched { .. }));
    let narrowed = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::BusinessCategoriesFetched { categories } => Some(categories.clone()),
            _ => None,
        })
        .expect("the narrowed directory is reported");
    assert_eq!(narrowed.len(), 1);
    assert_eq!(narrowed[0].id, "cat-roastery");
    ch.commands.send(BackendCommand::Shutdown).unwrap();
    std::env::remove_var("WHATSHEAVEN_FAKE_BUSINESS");

    let fake = FakeBackend { fail_next: vec!["FetchBusinessCategories"], ..FakeBackend::auto() };
    let ch = start(fake);
    ch.commands.send(BackendCommand::FetchBusinessCategories { query: None }).unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::BusinessCategoriesFetchFailed { .. }));
    assert!(
        events.iter().any(|e| matches!(e, BackendEvent::BusinessCategoriesFetchFailed { .. })),
        "the injected failure is reported"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
}

/// A category picked from the directory keeps its display
/// name on the own profile: the stored profile starts with
/// only cat-cafe, so selecting cat-bakery from the directory
/// used to store the id itself as the name until the next
/// fetch. The fixture gate is process-wide, so this test
/// holds the shared gate lock and sets it for its own run
/// only.
#[test]
fn own_business_profile_resolves_new_category_names_from_the_directory() {
    own_business_profile_scenario();
}

/// The own-profile scenario, shared with the
/// concurrent-gate regression test below. Holds the shared
/// fixture-gate lock for its whole run, like the category
/// scenario above.
fn own_business_profile_scenario() {
    let _gate = BUSINESS_FIXTURE_GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    std::env::set_var("WHATSHEAVEN_FAKE_BUSINESS", "1");
    let ch = start(FakeBackend::auto());
    ch.commands
        .send(BackendCommand::UpdateOwnBusinessProfile {
            update: crate::LiveBusinessProfileUpdate {
                categories: Some(vec!["cat-cafe".to_owned(), "cat-bakery".to_owned()]),
                ..Default::default()
            },
        })
        .unwrap();
    let saved = collect_until(&ch, &|e| matches!(e, BackendEvent::OwnBusinessProfileSaved));
    assert!(
        saved.iter().any(|e| matches!(e, BackendEvent::OwnBusinessProfileSaved)),
        "the update is saved"
    );
    ch.commands.send(BackendCommand::FetchOwnBusinessProfile).unwrap();
    let events =
        collect_until(&ch, &|e| matches!(e, BackendEvent::OwnBusinessProfileFetched { .. }));
    let profile = events
        .iter()
        .find_map(|e| match e {
            BackendEvent::OwnBusinessProfileFetched { profile } => profile.clone(),
            _ => None,
        })
        .expect("the own profile is reported");
    assert_eq!(
        profile.categories,
        vec![
            crate::LiveBusinessCategory { id: "cat-cafe".to_owned(), name: "Cafe".to_owned() },
            crate::LiveBusinessCategory { id: "cat-bakery".to_owned(), name: "Bakery".to_owned() },
        ],
        "a newly picked directory id resolves to its name, not the id"
    );
    ch.commands.send(BackendCommand::Shutdown).unwrap();
    std::env::remove_var("WHATSHEAVEN_FAKE_BUSINESS");
}

/// The two gate scenarios run under one lock, so they must
/// stay green when they overlap: run both on two threads at
/// once, several rounds, and let a round fail if either
/// scenario trips an assertion. Without the shared lock the
/// remove_var of one clears the gate under the other test
/// backend thread and a round fails about half the time.
#[test]
fn business_fixture_gate_survives_concurrent_profile_and_category_runs() {
    for _ in 0..5 {
        let categories = std::thread::spawn(business_categories_scenario);
        let profile = std::thread::spawn(own_business_profile_scenario);
        categories.join().expect("the category scenario runs to its assertions");
        profile.join().expect("the profile scenario runs to its assertions");
    }
}
