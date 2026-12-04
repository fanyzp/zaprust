use super::*;

/// The community query side: a ParticipatingCommunities
/// answer replaces the tag-derived set (a tagged community
/// the answer omits drops out), the subgroup answer splits
/// the community's groups into joined and other, the linked
/// participants land as the community's member rows, and a
/// joined answer moves an other group into the roster.
#[test]
pub(super) fn community_query_answers_drive_the_communities_surfaces() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for chat in backend::fake::scripted_chats() {
        tx.send(BackendEvent::ChatUpsert(chat)).unwrap();
    }
    drain_all(&mut app, &ctx);
    assert_eq!(app.communities().len(), 1, "the scripted community derives from tags");
    // An answer that reports no communities replaces the
    // derived set wholesale.
    tx.send(BackendEvent::ParticipatingCommunities { communities: Vec::new() }).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(app.communities().len(), 0, "an empty participating answer empties the list");
    tx.send(BackendEvent::ParticipatingCommunities {
        communities: vec![backend::CommunityOverview {
            jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
            name: Some("Weekend Community (live demo)".to_owned()),
            description: Some("Reported description".to_owned()),
            participant_count: Some(3),
        }],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let communities = app.communities();
    assert_eq!(communities.len(), 1, "the reported community is offered");
    assert_eq!(
        communities[0].description.as_deref(),
        Some("Reported description"),
        "the reported description reaches the home"
    );
    tx.send(BackendEvent::CommunitySubgroups {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
        subgroups: vec![
            backend::CommunitySubgroupInfo {
                jid: backend::fake::FAKE_GROUP_JID.to_owned(),
                subject: "Weekend Plans (live demo)".to_owned(),
                participant_count: Some(3),
                is_default_sub_group: false,
                is_general_chat: true,
                is_hidden_group: false,
            },
            backend::CommunitySubgroupInfo {
                jid: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID.to_owned(),
                subject: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_TITLE.to_owned(),
                participant_count: Some(12),
                is_default_sub_group: false,
                is_general_chat: false,
                is_hidden_group: false,
            },
        ],
    })
    .unwrap();
    tx.send(BackendEvent::CommunityLinkedParticipants {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
        members: vec![(
            "10000000001@s.whatsapp.net".to_owned(),
            "Sarah Miller".to_owned(),
            true,
            None,
        )],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let parent_id = jid_id(backend::fake::FAKE_COMMUNITY_JID);
    let other_id = jid_id(backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID);
    let communities = app.communities();
    assert_eq!(
        communities[0].group_chat_ids,
        vec![jid_id(backend::fake::FAKE_GROUP_JID)],
        "the roster subgroup is a group you are in"
    );
    assert_eq!(communities[0].other_group_ids, vec![other_id], "the rest are other groups");
    assert!(
        app.session.community_other_chats
            .iter()
            .any(|c| c.id == other_id && c.title == backend::fake::FAKE_COMMUNITY_OTHER_GROUP_TITLE),
        "the other group is held outside the chat list with its reported subject"
    );
    assert!(!app.chatlist.chats.iter().any(|c| c.id == other_id), "and is not a chat-list row");
    let rows = app.session.community_linked_members.get(&parent_id).expect("linked rows stored");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Sarah Miller");
    assert!(rows[0].admin);
}

/// The join half of the community query side: a joined
/// answer moves an other group into the roster and out of
/// the holding slot.
#[test]
pub(super) fn community_query_join_moves_the_group_into_the_roster() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for chat in backend::fake::scripted_chats() {
        tx.send(BackendEvent::ChatUpsert(chat)).unwrap();
    }
    drain_all(&mut app, &ctx);
    tx.send(BackendEvent::ParticipatingCommunities {
        communities: vec![backend::CommunityOverview {
            jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
            name: Some("Weekend Community (live demo)".to_owned()),
            description: Some("Reported description".to_owned()),
            participant_count: Some(3),
        }],
    })
    .unwrap();
    tx.send(BackendEvent::CommunitySubgroups {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
        subgroups: vec![backend::CommunitySubgroupInfo {
            jid: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID.to_owned(),
            subject: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_TITLE.to_owned(),
            participant_count: Some(12),
            is_default_sub_group: false,
            is_general_chat: false,
            is_hidden_group: false,
        }],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let other_id = jid_id(backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID);
    // The join answer moves the group into the roster and
    // out of the other-groups holding slot.
    tx.send(BackendEvent::CommunitySubgroupJoined {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
        group: LiveChat {
            jid: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID.to_owned(),
            title: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_TITLE.to_owned(),
            kind: LiveChatKind::Group,
            preview: String::new(),
            preview_sender: None,
            timestamp: BASE_TS,
            unread: 0,
            unread_reported: false,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: Some(backend::fake::FAKE_COMMUNITY_JID.to_owned()),
            is_parent: false,
            from_history: false,
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        app.chatlist.chats.iter().any(|c| c.id == other_id),
        "the joined group joins the roster"
    );
    assert!(
        !app.session.community_other_chats.iter().any(|c| c.id == other_id),
        "and leaves the holding slot"
    );
    let communities = app.communities();
    assert!(communities[0].group_chat_ids.contains(&other_id), "and renders under your groups");
    assert!(communities[0].other_group_ids.is_empty(), "with no other groups left");
}

/// A failed community query releases its own latch (the
/// CodeRabbit Major on PR #125): the participating latch and
/// a community's query latch each release only on their own
/// failure event, so reopening the surface asks again, and
/// an unrelated query's latch stands.
#[test]
pub(super) fn community_query_failure_releases_the_query_latches() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.session.participating_requested = true;
    let community_id = jid_id(backend::fake::FAKE_COMMUNITY_JID);
    app.session.community_query_requested.insert(community_id);
    tx.send(BackendEvent::CommunityQueryFailed {
        community_jid: None,
        message: "Fetching the communities failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.session.participating_requested, "the participating latch releases");
    assert!(
        app.session.community_query_requested.contains(&community_id),
        "the community's latch is a different query's and stands"
    );
    assert!(app.shell.notice.is_some(), "the failure surfaces as a notice");
    tx.send(BackendEvent::CommunityQueryFailed {
        community_jid: Some(backend::fake::FAKE_COMMUNITY_JID.to_owned()),
        message: "Fetching the community groups failed: connection lost".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(
        !app.session.community_query_requested.contains(&community_id),
        "the community latch releases on its own failure"
    );
}

/// A created subgroup joins the parent's cached subgroup
/// list (the second CodeRabbit Major on PR #125, second
/// round): the derived home view takes membership from the
/// cache alone once it exists, so the created group must be
/// filed into it, and the unjoined subgroups the cache
/// already carried must stay listed.
#[test]
pub(super) fn created_subgroup_joins_the_cached_subgroup_list() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    for chat in backend::fake::scripted_chats() {
        tx.send(BackendEvent::ChatUpsert(chat)).unwrap();
    }
    drain_all(&mut app, &ctx);
    // The participating answer lands first, so the derived
    // view reads this community from the reported set.
    tx.send(BackendEvent::ParticipatingCommunities {
        communities: vec![backend::CommunityOverview {
            jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
            name: Some("Weekend Community (live demo)".to_owned()),
            description: None,
            participant_count: Some(3),
        }],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let community_id = jid_id(backend::fake::FAKE_COMMUNITY_JID);
    app.session.community_subgroups.insert(
        community_id,
        vec![backend::CommunitySubgroupInfo {
            jid: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID.to_owned(),
            subject: backend::fake::FAKE_COMMUNITY_OTHER_GROUP_TITLE.to_owned(),
            participant_count: Some(12),
            is_default_sub_group: false,
            is_general_chat: false,
            is_hidden_group: false,
        }],
    );
    let new_jid = "10000000099@g.us";
    tx.send(BackendEvent::CommunitySubgroupCreated {
        community_jid: backend::fake::FAKE_COMMUNITY_JID.to_owned(),
        group: LiveChat {
            jid: new_jid.to_owned(),
            title: "New Subgroup".to_owned(),
            kind: LiveChatKind::Group,
            preview: String::new(),
            preview_sender: None,
            timestamp: BASE_TS,
            unread: 0,
            unread_reported: false,
            archived: false,
            locked: false,
            pinned: false,
            ephemeral_secs: 0,
            muted: false,
            mute_until: 0,
            parent_jid: Some(backend::fake::FAKE_COMMUNITY_JID.to_owned()),
            is_parent: false,
            from_history: false,
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let cached = &app.session.community_subgroups[&community_id];
    assert_eq!(cached.len(), 2, "the cache keeps the unjoined subgroup and gains the created one");
    assert!(cached.iter().any(|sg| sg.jid == new_jid), "the created group is filed in the cache");
    let communities = app.communities();
    assert!(
        communities[0].group_chat_ids.contains(&jid_id(new_jid)),
        "the created group renders under your groups"
    );
    assert!(
        communities[0]
            .other_group_ids
            .contains(&jid_id(backend::fake::FAKE_COMMUNITY_OTHER_GROUP_JID)),
        "the unjoined subgroup stays listed under other groups"
    );
}
