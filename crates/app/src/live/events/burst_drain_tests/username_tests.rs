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
