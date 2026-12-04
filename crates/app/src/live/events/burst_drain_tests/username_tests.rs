//! The username lookup outcome test for the burst drain
//! suite, in its own file so the suite file stays within
//! its fence.

use super::*;

/// Username lookup outcomes move only the dialog state
/// that asked, like the number outcomes: not-found and
/// key-required are their own states, a stale failure is
/// ignored, and a fetched contact identity lands in the
/// panel's caches (username, About, fetch-once release
/// on failure).
#[test]
fn username_outcomes_and_contact_info_land_in_the_dialog_and_panel_caches() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@emma.wilson".to_owned(),
        false,
    );
    assert_eq!(app.panels.new_chat.username_checking.as_deref(), Some("@emma.wilson"));
    match cmd_rx.try_recv() {
        Ok(BackendCommand::LookupUsername { username, username_key }) => {
            assert_eq!(username, "@emma.wilson");
            assert_eq!(username_key, None);
        }
        other => panic!("expected a LookupUsername, got {other:?}"),
    }
    tx.send(BackendEvent::UsernameNotFound { username: "@emma.wilson".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.new_chat.username_not_found.as_deref(), Some("@emma.wilson"));
    assert!(app.panels.new_chat.username_checking.is_none());
    assert!(app.panels.new_chat.username_error.is_none(), "not found is not an error");
    // A stale failure for a replaced input is ignored.
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@sarah.miller".to_owned(),
        false,
    );
    let _ = cmd_rx.try_recv();
    tx.send(BackendEvent::UsernameLookupFailed {
        username: "@emma.wilson".to_owned(),
        message: "stale".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.panels.new_chat.username_error.is_none(), "a stale outcome changes nothing");
    assert_eq!(app.panels.new_chat.username_checking.as_deref(), Some("@sarah.miller"));
    // Key-required is its own state, carrying the
    // server's spelling for the retry.
    tx.send(BackendEvent::UsernameKeyRequired {
        username: "@sarah.miller".to_owned(),
        server_username: Some("sarah.miller".to_owned()),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.panels.new_chat.username_key_required.as_deref(), Some("sarah.miller"));
    assert!(app.panels.new_chat.username_checking.is_none());
    // A fetched identity lands in the panel caches.
    tx.send(BackendEvent::ContactInfo {
        chat_jid: CHAT_JID.to_owned(),
        info: Some(backend::ContactUserInfo {
            jid: CHAT_JID.to_owned(),
            pn_jid: Some(CHAT_JID.to_owned()),
            lid: None,
            about: Some("On the water.".to_owned()),
            picture_id: None,
            is_business: false,
            verified_name: None,
            username: Some("sender.handle".to_owned()),
        }),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.contact_info[CHAT_JID].username.as_deref(),
        Some("sender.handle"),
        "the identity cache carries the username"
    );
    assert_eq!(
        app.session.contact_about[CHAT_JID], "On the water.",
        "the identity's About fills the About cache"
    );
    // A failed identity fetch releases the fetch-once
    // mark, so a later panel opening asks again.
    app.session.contact_info_requested.insert(CHAT_JID.to_owned());
    tx.send(BackendEvent::ContactInfoFailed {
        chat_jid: CHAT_JID.to_owned(),
        message: "lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.session.contact_info_requested.contains(CHAT_JID),
        "a failed fetch releases its mark"
    );
}

fn resolved_dm(jid: &str, title: &str, locked: bool) -> LiveChat {
    LiveChat {
        jid: jid.to_owned(),
        title: title.to_owned(),
        kind: LiveChatKind::Dm,
        preview: String::new(),
        preview_sender: None,
        timestamp: 0,
        unread: 0,
        unread_reported: false,
        archived: false,
        locked,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    }
}

/// A username lookup's success is correlated with the
/// dialog's outstanding username check, like its failure
/// outcomes: a success that arrives with no check in
/// flight is stale and opens nothing, and the success
/// that answers the outstanding check opens the chat.
#[test]
fn username_resolution_opens_only_while_its_check_is_outstanding() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    // No lookup of either kind is outstanding: the
    // resolution is stale and must not open the chat.
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm("10000000007@s.whatsapp.net", "Emma Wilson", false),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_ne!(
        app.chatlist.selected_chat,
        jid_id("10000000007@s.whatsapp.net"),
        "a resolution with no outstanding check opens nothing"
    );
    assert!(app.panels.new_chat.open, "the dialog stays open for a stale resolution");
    // The outstanding username check's own resolution
    // opens the chat and closes the dialog.
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@emma.wilson".to_owned(),
        false,
    );
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm("10000000007@s.whatsapp.net", "Emma Wilson", false),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.selected_chat,
        jid_id("10000000007@s.whatsapp.net"),
        "the outstanding check's resolution opens the chat"
    );
    assert!(!app.panels.new_chat.open, "the dialog closes on resolution");
}

/// A username lookup that resolves to a locked chat does
/// not open it while the locked folder is shut: the
/// folder gate the contact list enforces holds on the
/// lookup path too.
#[test]
fn username_lookup_resolving_to_a_locked_chat_does_not_open_it() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    tx.send(BackendEvent::ChatUpsert(resolved_dm(CHAT_JID, "Sender", true))).unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.folder_unlocked, "the folder starts shut in the fixture");
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@sender.handle".to_owned(),
        false,
    );
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm(CHAT_JID, "Sender", true),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_ne!(
        app.chatlist.selected_chat,
        jid_id(CHAT_JID),
        "a locked chat must not be opened by a username lookup"
    );
    assert!(!app.shell.conversation_open, "no conversation opens for the locked chat");
}

/// A username success that lands after the picker was
/// closed and reopened for another handle is the old
/// lookup's stale answer: it opens nothing, and it frees
/// the in-flight slot so the new lookup can start and its
/// own success opens its chat.
#[test]
fn stale_username_success_after_reopen_opens_nothing_and_frees_the_slot() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@emma.wilson".to_owned(),
        false,
    );
    let _ = cmd_rx.try_recv();
    // The picker closes and reopens; a lookup for another
    // handle cannot start while Emma's task is in flight.
    app.close_new_chat();
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@sarah.miller".to_owned(),
        false,
    );
    assert!(app.panels.new_chat.username_checking.is_none(), "the second lookup waits");
    assert!(cmd_rx.try_recv().is_err(), "no second lookup command was sent");
    // Emma's late success: stale, opens nothing, frees the
    // slot.
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm("10000000007@s.whatsapp.net", "Emma Wilson", false),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_ne!(
        app.chatlist.selected_chat,
        jid_id("10000000007@s.whatsapp.net"),
        "the stale success opens nothing"
    );
    assert!(app.session.username_lookup_in_flight.is_none(), "the slot is free again");
    // Sarah's lookup now starts, and its success opens her
    // chat.
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@sarah.miller".to_owned(),
        false,
    );
    // Other commands (the presence watch on the seeded
    // selection) may sit ahead of the lookup in the
    // channel; scan for it.
    let mut lookup = None;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::LookupUsername { username, .. } = cmd {
            lookup = Some(username);
            break;
        }
    }
    assert_eq!(lookup.as_deref(), Some("@sarah.miller"));
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm("10000000001@s.whatsapp.net", "Sarah Miller", false),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.chatlist.selected_chat,
        jid_id("10000000001@s.whatsapp.net"),
        "the current lookup's success opens its chat"
    );
}

/// A username failure outcome that lands after the picker
/// closed still releases the in-flight slot it names: the
/// worker has finished, so the next lookup may start.
#[test]
fn username_failure_after_close_releases_the_in_flight_slot() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@emma.wilson".to_owned(),
        false,
    );
    let _ = cmd_rx.try_recv();
    app.close_new_chat();
    tx.send(BackendEvent::UsernameNotFound { username: "@emma.wilson".to_owned() }).unwrap();
    drain_all(&mut app, &ctx);
    assert!(app.session.username_lookup_in_flight.is_none(), "the finished lookup frees its slot");
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@sarah.miller".to_owned(),
        false,
    );
    // Other commands (the presence watch on the seeded
    // selection) may sit ahead of the lookup in the
    // channel; scan for it.
    let mut lookup = None;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::LookupUsername { username, .. } = cmd {
            lookup = Some(username);
            break;
        }
    }
    assert_eq!(lookup.as_deref(), Some("@sarah.miller"));
}

/// Entering the new-group flow abandons a pending username
/// lookup: its late success must not open the found chat,
/// close the panel, or erase the group draft started in
/// the meantime.
#[test]
fn username_success_after_starting_a_new_group_keeps_the_group_draft() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    app.panels.new_chat.open = true;
    crate::live::actions::username_lookup::start_username_lookup(
        &mut app,
        "@emma.wilson".to_owned(),
        false,
    );
    let _ = cmd_rx.try_recv();
    crate::rich_ui::group_create::start_new_group(&mut app);
    assert!(
        app.panels.new_chat.username_checking.is_none(),
        "starting a group abandons the pending username lookup"
    );
    app.panels.groups.create_name = "Family".to_owned();
    tx.send(BackendEvent::ContactResolved {
        chat: resolved_dm("10000000007@s.whatsapp.net", "Emma Wilson", false),
        alt_jid: None,
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_ne!(
        app.chatlist.selected_chat,
        jid_id("10000000007@s.whatsapp.net"),
        "the abandoned lookup's success opens nothing"
    );
    assert!(app.panels.new_chat.open, "the panel stays open for the group flow");
    assert_eq!(
        app.panels.new_chat.step,
        crate::state::NewChatStep::GroupParticipants,
        "the panel stays on the participant picker"
    );
    assert_eq!(
        app.panels.groups.create_name, "Family",
        "the group draft survives the late lookup outcome"
    );
    assert!(app.session.username_lookup_in_flight.is_none(), "the slot is free again");
}
