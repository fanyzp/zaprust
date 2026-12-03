use crate::state::{App, Args, GallerySection};

fn demo_app() -> App {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    App::new(Args::for_test(), &ctx)
}

#[test]
fn hub_aggregates_media_across_all_chats() {
    let app = demo_app();
    let items = app.media_hub_section_items(GallerySection::Media);
    // The demo dataset carries media in more than one
    // chat; a hub that only read the open conversation
    // would miss the other chats' items.
    let chats: std::collections::HashSet<u64> = items.iter().map(|i| i.chat_id).collect();
    assert!(!items.is_empty(), "demo data carries media");
    assert!(chats.len() > 1, "media comes from more than one chat: {chats:?}");
    // Every item must actually live in the chat it is
    // attributed to: an aggregation that read the open
    // conversation for every chat would misattribute
    // the selected chat's media to all the others.
    for item in &items {
        let chat = app.chatlist.chats.iter().find(|c| c.id == item.chat_id).expect("chat exists");
        assert!(
            app.media_hub_source(chat).iter().any(|m| m.id == item.msg.id),
            "item {} is attributed to chat {} but does not live there",
            item.msg.id,
            item.chat_id
        );
    }
}

#[test]
fn hub_aggregation_matches_per_chat_gallery_counts() {
    let app = demo_app();
    // Sum the per-chat gallery derivations; the hub's
    // flattened count must equal them exactly.
    let mut media = 0;
    let mut docs = 0;
    let mut links = 0;
    for chat in &app.chatlist.chats {
        let source = app.media_hub_source(chat);
        media += core::model::gallery_media(source).len();
        docs += core::model::gallery_docs(source).len();
        links += core::model::gallery_links(source).len();
    }
    assert_eq!(app.media_hub_section_items(GallerySection::Media).len(), media);
    assert_eq!(app.media_hub_section_items(GallerySection::Docs).len(), docs);
    assert_eq!(app.media_hub_section_items(GallerySection::Links).len(), links);
}

#[test]
fn hub_search_matches_sender_and_caption() {
    let mut app = demo_app();
    app.panels.media_hub.searching = true;
    app.panels.media_hub.query = "sarah".to_owned();
    let hits = app.media_hub_section_items(GallerySection::Media);
    for item in &hits {
        assert!(super::hub_item_matches(&item.msg, "sarah"), "a search hit must match the query");
    }
    app.panels.media_hub.query = "zzz-no-such-sender".to_owned();
    assert!(
        app.media_hub_section_items(GallerySection::Media).is_empty(),
        "a query nothing matches empties the section"
    );
}

#[test]
fn hub_selection_toggles_membership() {
    let mut app = demo_app();
    app.media_hub_toggle_selected(7, 42);
    assert_eq!(app.panels.media_hub.selected, vec![(7, 42)]);
    app.media_hub_toggle_selected(7, 42);
    assert!(app.panels.media_hub.selected.is_empty());
}

#[test]
fn hub_star_and_delete_act_in_the_items_own_chat() {
    let mut app = demo_app();
    // A media item from a chat that is not the selected
    // one: the actions must land in that chat, not in
    // the open conversation.
    let item = app
        .media_hub_section_items(GallerySection::Media)
        .into_iter()
        .find(|i| i.chat_id != app.chatlist.selected_chat)
        .expect("demo media exists outside the selected chat");
    let (chat_id, msg_id) = (item.chat_id, item.msg.id);
    app.media_hub_toggle_star(chat_id, msg_id);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).expect("chat exists");
    assert!(
        chat.messages.iter().any(|m| m.id == msg_id && m.starred),
        "the star lands in the item's own chat"
    );
    app.media_hub_delete_for_me(chat_id, msg_id);
    let chat = app.chatlist.chats.iter().find(|c| c.id == chat_id).expect("chat exists");
    assert!(
        chat.messages.iter().all(|m| m.id != msg_id),
        "the delete removes the item from its own chat"
    );
}

#[test]
fn hub_forward_from_names_the_source_chat() {
    let mut app = demo_app();
    // Forward a message that lives in a non-selected
    // chat into the selected chat, through the
    // generalised forward the hub's picker path uses.
    let item = app
        .media_hub_section_items(GallerySection::Media)
        .into_iter()
        .find(|i| i.chat_id != app.chatlist.selected_chat && !i.msg.is_view_once())
        .expect("demo media exists outside the selected chat");
    let target = app.chatlist.selected_chat;
    let before =
        app.chatlist.chats.iter().find(|c| c.id == target).map(|c| c.messages.len()).unwrap_or(0);
    app.do_forward_from(item.msg.id, target, item.chat_id);
    let after =
        app.chatlist.chats.iter().find(|c| c.id == target).map(|c| c.messages.len()).unwrap_or(0);
    assert!(after > before, "the forwarded copy lands in the target chat");
}
#[test]
fn hub_docs_action_targets_the_items_own_chat_when_ids_collide() {
    let mut app = demo_app();
    // One chat owns a document; a second chat receives a
    // copy of it under the SAME message id (ids are only
    // unique within a chat in live data).
    let mut owner: Option<(usize, u64, core::model::Message)> = None;
    for (idx, chat) in app.chatlist.chats.iter().enumerate() {
        let source = app.media_hub_source(chat);
        if let Some(doc) = core::model::gallery_docs(source).first() {
            owner = Some((idx, chat.id, (*doc).clone()));
        }
    }
    let (owner_idx, owner_chat, doc) = owner.expect("demo data carries a document");
    let (other_idx, other_chat) = app
        .chatlist
        .chats
        .iter()
        .enumerate()
        .find(|(idx, c)| *idx != owner_idx && c.id != app.chatlist.selected_chat)
        .map(|(idx, c)| (idx, c.id))
        .expect("a second, non-selected chat exists");
    let shared_id = doc.id;
    app.chatlist.chats[other_idx].messages.push(doc);
    let items = app.media_hub_section_items(GallerySection::Docs);
    let colliding: Vec<u64> =
        items.iter().filter(|i| i.msg.id == shared_id).map(|i| i.chat_id).collect();
    assert_eq!(colliding.len(), 2, "both chats carry the shared id: {colliding:?}");
    // The trap: the section list is newest-first (the
    // flattened chat order reversed), so an id-only lookup
    // (the old Docs path) lands on the item of whichever
    // chat sits later in the chat list, regardless of
    // which row was clicked.
    let winner = if owner_idx > other_idx { owner_chat } else { other_chat };
    let victim = if owner_idx > other_idx { other_chat } else { owner_chat };
    let by_id = items.iter().find(|i| i.msg.id == shared_id).expect("the id resolves");
    assert_eq!(by_id.chat_id, winner, "the id-only lookup picks the later chat");
    assert_ne!(victim, winner);
    // The keyed resolution the Docs branch now uses names
    // the clicked row's own chat, for the open action and
    // for the selection toggle alike.
    let opened = super::hub_item_by_key(&items, (victim, shared_id)).expect("key resolves");
    assert_eq!(opened.chat_id, victim, "the Docs action targets the row's own chat");
    app.media_hub_toggle_selected(victim, shared_id);
    assert_eq!(app.panels.media_hub.selected, vec![(victim, shared_id)]);
}

#[test]
fn hub_open_from_gallery_uses_the_full_open_path() {
    let mut app = demo_app();
    assert!(!app.panels.media_hub.open, "the hub starts closed");
    // The contact gallery's "See media from all chats" row
    // reports through GalleryActions; applying it must run
    // App::open_media_hub (which pages every chat in live
    // mode), not merely set the open flag.
    let actions = crate::profile::gallery::GalleryActions {
        open_media_hub: true,
        ..Default::default()
    };
    app.apply_gallery_actions(actions);
    assert!(app.panels.media_hub.open, "the gallery row opens the hub");
}

#[test]
fn hub_download_in_flight_is_scoped_to_the_chat_and_message() {
    let mut app = demo_app();
    // Two chats carrying a message under the SAME id (ids
    // are only unique within a chat), mirroring the Docs
    // collision case above.
    let item = app
        .media_hub_section_items(GallerySection::Media)
        .into_iter()
        .find(|i| !i.msg.is_view_once())
        .expect("demo media exists");
    let (chat_a, shared_id, msg) = (item.chat_id, item.msg.id, item.msg.clone());
    let other_idx = app
        .chatlist
        .chats
        .iter()
        .position(|c| c.id != chat_a && c.id != app.chatlist.selected_chat)
        .expect("a second, non-selected chat exists");
    let chat_b = app.chatlist.chats[other_idx].id;
    app.chatlist.chats[other_idx].messages.push(msg);
    // Chat A's download of the shared id is in flight.
    app.media.downloads.insert(shared_id);
    app.panels.media_hub.downloads_in_flight.insert((chat_a, shared_id));
    // Chat B's request for its own message with that id must
    // not be swallowed by chat A's download: in demo mode it
    // reaches the outcome notice instead of returning silently.
    app.shell.notice = None;
    app.media_hub_download(chat_b, shared_id);
    assert!(
        app.shell.notice.is_some(),
        "chat B's download request produces an outcome, not silence"
    );
    // Chat A's own repeat request is the one that is already
    // in flight, so it returns without any outcome.
    app.shell.notice = None;
    app.media_hub_download(chat_a, shared_id);
    assert!(app.shell.notice.is_none(), "chat A's download is already in flight");
}

#[test]
fn hub_link_click_reports_the_pair_only_when_selecting() {
    use crate::profile::gallery::link_click_item;
    // Selecting: the click names the item's own chat, so the
    // hub toggles it instead of opening the browser.
    assert_eq!(link_click_item(true, Some(7), 42), Some((7, 42)));
    // Not selecting: nothing is reported and the row opens
    // the URL, as the per-chat gallery always has.
    assert_eq!(link_click_item(false, Some(7), 42), None);
    // A per-chat row has no chat to name.
    assert_eq!(link_click_item(true, None, 42), None);
}

#[test]
fn hub_search_field_stays_usable_on_narrow_panels() {
    use eframe::egui::{Pos2, Rect};
    // Panel widths at and below the old breaking point: a
    // fixed 300pt left offset left a zero-width field (and a
    // negative usable text width) on a 384pt panel.
    for panel_w in [320.0, 384.0, 480.0, 704.0, 1180.0] {
        let header = Rect::from_min_max(Pos2::ZERO, Pos2::new(panel_w, 64.0));
        let field = super::search_field_rect(header, panel_w);
        assert!(field.width() > 100.0, "panel {panel_w}: field width {}", field.width());
        let inner = super::search_field_inner(field);
        assert!(
            inner.width() > 0.0,
            "panel {panel_w}: usable text width {} must stay positive",
            inner.width()
        );
    }
    // Wide panels keep the field beside the title block.
    let header = Rect::from_min_max(Pos2::ZERO, Pos2::new(1180.0, 64.0));
    assert_eq!(super::search_field_rect(header, 1180.0).left(), 300.0);
}

#[test]
fn hub_star_selection_applies_the_majority_rule() {
    let mut app = demo_app();
    // Star state read back through the hub's own resolver,
    // so items from any chat (selected or not) qualify.
    let starred =
        |app: &App, key: (u64, u64)| app.media_hub_message(key.0, key.1).is_some_and(|m| m.starred);
    let items: Vec<(u64, u64)> = app
        .media_hub_section_items(GallerySection::Media)
        .into_iter()
        .take(3)
        .map(|i| (i.chat_id, i.msg.id))
        .collect();
    assert_eq!(items.len(), 3, "demo media carries three hub items");
    for &key in &items {
        if starred(&app, key) {
            app.media_hub_toggle_star(key.0, key.1);
        }
        assert!(!starred(&app, key), "the case starts unstarred");
    }
    app.panels.media_hub.selected = items.clone();
    // Majority unstarred (one of three starred): star all.
    app.media_hub_toggle_star(items[0].0, items[0].1);
    app.media_hub_star_selection();
    assert!(items.iter().all(|&k| starred(&app, k)), "a mixed selection stars uniformly");
    // Majority starred (two of three): unstar all.
    app.media_hub_toggle_star(items[0].0, items[0].1);
    app.media_hub_star_selection();
    assert!(items.iter().all(|&k| !starred(&app, k)), "a majority-starred selection unstars");
    // Exact tie (one of two starred): star all.
    app.panels.media_hub.selected = items[..2].to_vec();
    app.media_hub_toggle_star(items[0].0, items[0].1);
    app.media_hub_star_selection();
    assert!(items[..2].iter().all(|&k| starred(&app, k)), "a tie stars all");
}
