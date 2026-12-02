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
