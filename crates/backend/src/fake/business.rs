//! Fake business fixtures and command handlers.

use crate::{BackendCommand, BackendEvent, LiveMessage};

use super::*;

/// The scripted business's profile (business-fixture gate
/// only): a coffee roastery with hours, categories and a
/// website, shaped like the library's read.
pub(super) fn fixture_business_profile() -> crate::LiveBusinessProfile {
    let day = |day: &str, mode: &str, open: Option<u32>, close: Option<u32>| {
        crate::LiveBusinessDayHours {
            day: day.to_owned(),
            mode: mode.to_owned(),
            open_minutes: open,
            close_minutes: close,
        }
    };
    crate::LiveBusinessProfile {
        description: "Small-batch coffee roastery and cafe. Beans are roasted every Tuesday."
            .to_owned(),
        email: Some("hello@bumiroast.example".to_owned()),
        websites: vec!["https://bumiroast.example".to_owned()],
        categories: vec![
            crate::LiveBusinessCategory { id: "cat-cafe".to_owned(), name: "Cafe".to_owned() },
            crate::LiveBusinessCategory {
                id: "cat-roastery".to_owned(),
                name: "Coffee roastery".to_owned(),
            },
        ],
        address: Some("Jl. Kopi No. 8, Balikpapan".to_owned()),
        hours_timezone: Some("Asia/Makassar".to_owned()),
        hours: vec![
            day("mon", "specific_hours", Some(480), Some(1020)),
            day("tue", "specific_hours", Some(480), Some(1020)),
            day("wed", "specific_hours", Some(480), Some(1020)),
            day("thu", "specific_hours", Some(480), Some(1020)),
            day("fri", "specific_hours", Some(480), Some(1020)),
            day("sat", "specific_hours", Some(540), Some(840)),
            day("sun", "open_24h", None, None),
        ],
    }
}

/// The fake account's own business profile (business-fixture
/// gate only): the account runs a small shop of its own.
pub(super) fn fixture_own_business_profile() -> crate::LiveBusinessProfile {
    crate::LiveBusinessProfile {
        description: "The fake account's own shop.".to_owned(),
        email: None,
        websites: Vec::new(),
        categories: vec![crate::LiveBusinessCategory {
            id: "cat-cafe".to_owned(),
            name: "Cafe".to_owned(),
        }],
        address: None,
        hours_timezone: None,
        hours: Vec::new(),
    }
}

/// The scripted business category directory
/// (business-fixture gate only): a flat id and name list
/// in the shape the real backend's MEX parse returns,
/// including the two categories the scripted profiles
/// carry. A query narrows it the way the typeahead
/// would, by a case-insensitive name match.
pub(super) fn fixture_business_categories(query: Option<&str>) -> Vec<crate::LiveBusinessCategory> {
    let all = [
        ("cat-cafe", "Cafe"),
        ("cat-roastery", "Coffee roastery"),
        ("cat-bakery", "Bakery"),
        ("cat-restaurant", "Restaurant"),
        ("cat-grocery", "Grocery store"),
    ];
    all.iter()
        .filter(|(_, name)| query.is_none_or(|q| name.to_lowercase().contains(&q.to_lowercase())))
        .map(|(id, name)| crate::LiveBusinessCategory {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

/// One scripted catalog product.
pub(super) fn fixture_product(
    id: &str,
    name: &str,
    price: Option<i64>,
    sale: Option<i64>,
    availability: Option<&str>,
) -> crate::LiveProduct {
    crate::LiveProduct {
        id: id.to_owned(),
        name: Some(name.to_owned()),
        description: None,
        price_amount_1000: price,
        sale_amount_1000: sale,
        price_currency: Some("IDR".to_owned()),
        availability: availability.map(str::to_owned),
        hidden: false,
        image_url: Some(format!("https://cdn.example/{id}.jpg")),
    }
}

/// One page of the scripted catalog: three products and a
/// cursor, then two more and the end.
pub(super) fn fixture_catalog_page(
    after: Option<&str>,
) -> (Vec<crate::LiveProduct>, Option<String>) {
    match after {
        None => (
            vec![
                fixture_product(
                    "beans-arabica",
                    "Arabica Beans 200g",
                    Some(85_000_000),
                    None,
                    Some("IN_STOCK"),
                ),
                fixture_product(
                    "beans-robusta",
                    "Robusta Beans 200g",
                    Some(65_000_000),
                    None,
                    Some("IN_STOCK"),
                ),
                fixture_product(
                    "cold-brew",
                    "Cold Brew Bottle 250ml",
                    Some(35_000_000),
                    Some(28_000_000),
                    Some("IN_STOCK"),
                ),
            ],
            Some("page-2".to_owned()),
        ),
        Some(_) => (
            vec![
                fixture_product(
                    "drip-set",
                    "Drip Coffee Set",
                    Some(240_000_000),
                    None,
                    Some("OUT_OF_STOCK"),
                ),
                fixture_product("gift-card", "Gift Card", None, None, None),
            ],
            None,
        ),
    }
}

/// The scripted collections: one, with its products inline.
pub(super) fn fixture_collections() -> Vec<crate::LiveCollection> {
    vec![crate::LiveCollection {
        id: Some("starter-kits".to_owned()),
        name: Some("Starter kits".to_owned()),
        products: vec![
            fixture_product(
                "drip-set",
                "Drip Coffee Set",
                Some(240_000_000),
                None,
                Some("OUT_OF_STOCK"),
            ),
            fixture_product(
                "beans-arabica",
                "Arabica Beans 200g",
                Some(85_000_000),
                None,
                Some("IN_STOCK"),
            ),
        ],
    }]
}

/// The scripted order's details, matching the order
/// message's totals.
pub(super) fn fixture_order() -> crate::LiveOrder {
    let item = |name: &str, price: i64, quantity: i64| crate::LiveOrderItem {
        name: Some(name.to_owned()),
        price_amount_1000: Some(price),
        price_currency: Some("IDR".to_owned()),
        quantity: Some(quantity),
        variant: Vec::new(),
    };
    crate::LiveOrder {
        items: vec![
            item("Arabica Beans 200g", 85_000_000, 2),
            item("Cold Brew Bottle 250ml", 35_000_000, 1),
        ],
        subtotal_amount_1000: Some(205_000_000),
        total_amount_1000: Some(205_000_000),
        currency: Some("IDR".to_owned()),
    }
}

/// The scripted business DM's messages (business-fixture
/// gate only): a greeting, a text and the order message.
pub fn scripted_business_messages() -> Vec<LiveMessage> {
    let mut order = LiveMessage::text(
        "fake-order-msg-1",
        FAKE_BIZ_JID,
        Some("Bumi Roast Coffee".to_owned()),
        "Order",
        1_700_000_420,
        false,
    );
    order.kind = crate::LiveMessageKind::Order {
        order_id: FAKE_ORDER_ID.to_owned(),
        token: FAKE_ORDER_TOKEN.to_owned(),
        item_count: 3,
        total_amount_1000: 205_000_000,
        currency: "IDR".to_owned(),
        status: "ACCEPTED".to_owned(),
    };
    // The passcode the service masked from linked devices:
    // on the real backend it arrives as a business content
    // placeholder message from the business itself (sender
    // and timestamp intact), so the fixture carries it as a
    // message of the notice kind, not as a stub row.
    let mut passcode = LiveMessage::text(
        "fake-biz-otp",
        FAKE_BIZ_JID,
        Some("Bumi Roast Coffee".to_owned()),
        "You received a one-time passcode. For added security, you can only see it \
         on your primary device for WhatsApp. Learn more",
        1_700_000_410,
        false,
    );
    passcode.kind = crate::LiveMessageKind::Notice(crate::LiveNoticeKind::OneTimeCode);
    let mut messages = vec![
        LiveMessage::text(
            "fake-biz-1",
            FAKE_BIZ_JID,
            Some("Bumi Roast Coffee".to_owned()),
            "Hi! Our catalog is in the profile if you want to browse.",
            1_700_000_400,
            false,
        ),
        passcode,
        order,
        LiveMessage::text(
            "fake-biz-2",
            FAKE_BIZ_JID,
            Some("Bumi Roast Coffee".to_owned()),
            "It ships tomorrow morning, tracking follows by noon.",
            1_700_000_430,
            false,
        ),
    ];
    // The scripted business is a verified one: its messages
    // carry the certified name and the top asserted tier, the
    // same pair a real verified business's envelopes carry.
    for message in &mut messages {
        message.sender_verified_name = Some("Bumi Roast Coffee".to_owned());
        message.sender_verified_level = Some("high".to_owned());
    }
    // The official notices the service placed in this chat,
    // as history-sync stub entries deliver them on the real
    // backend: the encryption notice first, then the Meta AI
    // and business-platform disclosures. They take the same
    // message path as every other scripted row (a
    // LiveMessage upsert of the notice kind), never a
    // fixture-only rendering path.
    let notice = |id: &str, kind: crate::LiveNoticeKind, body: &str, timestamp: i64| {
        let mut msg = LiveMessage::text(id, FAKE_BIZ_JID, None, body, timestamp, false);
        msg.kind = crate::LiveMessageKind::Notice(kind);
        msg
    };
    messages.splice(
        0..0,
        [
            notice(
                "fake-biz-notice-e2e",
                crate::LiveNoticeKind::Encryption,
                "Messages and calls are end-to-end encrypted. Only people in this chat can \
                 read, listen to, or share them. Click to learn more",
                1_700_000_390,
            ),
            notice(
                "fake-biz-notice-ai",
                crate::LiveNoticeKind::MetaAi,
                "AI from Meta receives messages to improve AI quality and generate messages \
                 for this business. Click to learn more",
                1_700_000_392,
            ),
            notice(
                "fake-biz-notice-platform",
                crate::LiveNoticeKind::Business,
                "This business uses a secure service from Meta to manage this chat. Click to \
                 learn more.",
                1_700_000_395,
            ),
        ],
    );
    messages
}

/// Merges one own-business-profile delta into the stored
/// profile, with the contract's semantics: `None` leaves a
/// field untouched, `Some(None)` clears a text field, and
/// the hours replace wholesale.
pub(super) fn merge_business_update(
    profile: &mut crate::LiveBusinessProfile,
    update: &crate::LiveBusinessProfileUpdate,
) {
    if let Some(description) = &update.description {
        profile.description = description.clone().unwrap_or_default();
    }
    if let Some(email) = &update.email {
        profile.email = email.clone();
    }
    if let Some(address) = &update.address {
        profile.address = address.clone();
    }
    if let Some(websites) = &update.websites {
        profile.websites = websites.clone();
    }
    if let Some(categories) = &update.categories {
        profile.categories = categories
            .iter()
            .map(|id| {
                // Keep an existing profile name first, then
                // resolve a newly picked id from the fixture
                // directory (the picker offers ids the profile
                // never carried, such as cat-bakery), and only
                // then fall back to the id itself. The directory
                // lookup runs only while the business fixture
                // is on, so a business account without it keeps
                // the old id fallback.
                let name = profile
                    .categories
                    .iter()
                    .find(|c| &c.id == id)
                    .map(|c| c.name.clone())
                    .or_else(|| {
                        if business_fixture_enabled() {
                            fixture_business_categories(None)
                                .into_iter()
                                .find(|c| &c.id == id)
                                .map(|c| c.name)
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| id.clone());
                crate::LiveBusinessCategory { id: id.clone(), name }
            })
            .collect();
    }
    if let Some(hours) = &update.hours {
        profile.hours_timezone = hours.timezone.clone();
        profile.hours = hours.days.clone();
    }
}

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_business(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::FetchBusinessProfile { chat_jid } => {
            if take_failure(&mut ctx.fail_next, "FetchBusinessProfile") {
                ctx.events.emit(BackendEvent::BusinessProfileFetchFailed {
                    chat_jid,
                    message: "Could not load the business profile: connection lost".to_owned(),
                });
            } else {
                let profile = if business_fixture_enabled() && chat_jid == FAKE_BIZ_JID {
                    Some(fixture_business_profile())
                } else {
                    None
                };
                ctx.events.emit(BackendEvent::BusinessProfileFetched { chat_jid, profile });
            }
        }
        BackendCommand::FetchCatalog { chat_jid, after } => {
            if take_failure(&mut ctx.fail_next, "FetchCatalog") {
                ctx.events.emit(BackendEvent::CatalogFetchFailed {
                    chat_jid,
                    message: "Could not load the catalog: connection lost".to_owned(),
                });
            } else if business_fixture_enabled() && chat_jid == FAKE_BIZ_JID {
                let (products, after_cursor) = fixture_catalog_page(after.as_deref());
                ctx.events.emit(BackendEvent::CatalogFetched { chat_jid, products, after_cursor });
            } else {
                ctx.events.emit(BackendEvent::CatalogFetched {
                    chat_jid,
                    products: Vec::new(),
                    after_cursor: None,
                });
            }
        }
        BackendCommand::FetchCollections { chat_jid } => {
            if take_failure(&mut ctx.fail_next, "FetchCollections") {
                ctx.events.emit(BackendEvent::CollectionsFetchFailed {
                    chat_jid,
                    message: "Could not load the collections: connection lost".to_owned(),
                });
            } else {
                let collections = if business_fixture_enabled() && chat_jid == FAKE_BIZ_JID {
                    fixture_collections()
                } else {
                    Vec::new()
                };
                ctx.events.emit(BackendEvent::CollectionsFetched { chat_jid, collections });
            }
        }
        BackendCommand::FetchProductImage { url } => {
            if url.is_empty() {
                ctx.events.emit(BackendEvent::ProductImageFetchFailed { url });
            } else {
                let bytes = fixture_png(&url);
                ctx.events.emit(BackendEvent::ProductImageBytes { url, bytes });
            }
        }
        BackendCommand::FetchOrderDetails { chat_jid, order_id, token } => {
            if take_failure(&mut ctx.fail_next, "FetchOrderDetails") {
                ctx.events.emit(BackendEvent::OrderDetailsFetchFailed {
                    chat_jid,
                    order_id,
                    message: "Could not load the order: connection lost".to_owned(),
                });
            } else if business_fixture_enabled()
                && order_id == FAKE_ORDER_ID
                && token == FAKE_ORDER_TOKEN
            {
                ctx.events.emit(BackendEvent::OrderDetailsFetched {
                    chat_jid,
                    order_id,
                    order: fixture_order(),
                });
            } else {
                ctx.events.emit(BackendEvent::OrderDetailsFetchFailed {
                    chat_jid,
                    order_id,
                    message: "Could not load the order: not found".to_owned(),
                });
            }
        }
        BackendCommand::FetchOwnBusinessProfile => {
            if take_failure(&mut ctx.fail_next, "FetchOwnBusinessProfile") {
                ctx.events.emit(BackendEvent::OwnBusinessProfileFetchFailed {
                    message: "Could not load the business profile: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::OwnBusinessProfileFetched {
                    profile: ctx.own_business_state.clone(),
                });
            }
        }
        BackendCommand::UpdateOwnBusinessProfile { update } => {
            if take_failure(&mut ctx.fail_next, "UpdateOwnBusinessProfile") {
                ctx.events.emit(BackendEvent::OwnBusinessProfileSaveFailed {
                    message: "Business profile change failed: connection lost".to_owned(),
                });
            } else {
                if let Some(profile) = &mut ctx.own_business_state {
                    merge_business_update(profile, &update);
                }
                ctx.events.emit(BackendEvent::OwnBusinessProfileSaved);
            }
        }
        BackendCommand::FetchBusinessCategories { query } => {
            if take_failure(&mut ctx.fail_next, "FetchBusinessCategories") {
                ctx.events.emit(BackendEvent::BusinessCategoriesFetchFailed {
                    message: "Could not load the business categories: connection lost".to_owned(),
                });
            } else {
                let categories = if business_fixture_enabled() {
                    fixture_business_categories(query.as_deref())
                } else {
                    Vec::new()
                };
                ctx.events.emit(BackendEvent::BusinessCategoriesFetched { categories });
            }
        }
        BackendCommand::SaveLabel { label_id, name, color } => {
            if take_failure(&mut ctx.fail_next, "SaveLabel") {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::Save { label_id, name, color },
                    message: "Label change failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::LabelEdited {
                    label_id,
                    name: Some(name),
                    color: Some(color),
                    predefined_id: None,
                    deleted: false,
                });
            }
        }
        BackendCommand::DeleteLabel { label_id } => {
            if take_failure(&mut ctx.fail_next, "DeleteLabel") {
                ctx.events.emit(BackendEvent::LabelDeleteFailed {
                    label_id,
                    message: "Deleting the label failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::LabelDeleted { label_id });
            }
        }
        BackendCommand::SetChatLabel { label_id, chat_jid, labeled } => {
            if take_failure(&mut ctx.fail_next, "SetChatLabel") {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::SetChat { label_id, chat_jid, labeled },
                    message: "Label change failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::ChatLabelChanged { label_id, chat_jid, labeled });
            }
        }
        BackendCommand::SetMessageLabel { label_id, chat_jid, message_id, labeled } => {
            if take_failure(&mut ctx.fail_next, "SetMessageLabel") {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::SetMessage {
                        label_id,
                        chat_jid,
                        message_id,
                        labeled,
                    },
                    message: "Label change failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::MessageLabelChanged {
                    label_id,
                    chat_jid,
                    message_id,
                    labeled,
                });
            }
        }
        BackendCommand::SaveQuickReply { id, shortcut, message, keywords, count } => {
            if take_failure(&mut ctx.fail_next, "SaveQuickReply") {
                ctx.events.emit(BackendEvent::QuickReplyFailed {
                    id,
                    message: "Quick reply change failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::QuickReplyEdited {
                    id,
                    shortcut,
                    message,
                    keywords,
                    count,
                    deleted: false,
                });
            }
        }
        BackendCommand::DeleteQuickReply { id } => {
            if take_failure(&mut ctx.fail_next, "DeleteQuickReply") {
                ctx.events.emit(BackendEvent::QuickReplyDeleteFailed {
                    id,
                    message: "Deleting the quick reply failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::QuickReplyDeleted { id });
            }
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
