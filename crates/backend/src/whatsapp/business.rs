//! Business surfaces for the WhatsApp backend: reading a
//! business profile, its catalog and collections, and one
//! order's details through the library's business facade,
//! and applying the account's own business profile edits.
//! Every library type is mapped onto the backend's own
//! types here, so nothing of the library's business module
//! crosses the boundary (the layering rule in
//! `docs/ARCHITECTURE.md`).

use whatsapp_rust::prelude::*;
use whatsapp_rust::{
    BusinessHourMode, BusinessHoursConfig, BusinessHoursUpdate, BusinessProfile,
    BusinessProfileUpdate, CatalogOptions, CollectionOptions, DayOfWeek, Price, Product,
};

use crate::{
    LiveBusinessCategory, LiveBusinessDayHours, LiveBusinessHoursUpdate, LiveBusinessProfile,
    LiveBusinessProfileUpdate, LiveCollection, LiveOrder, LiveOrderItem, LiveProduct,
};

use super::util::error_words;

/// Products per catalog page. The official clients page at
/// a similar size; the cursor carries the rest.
pub(super) const CATALOG_PAGE: u32 = 50;
/// Products fetched inline per collection, and collections
/// per page: the collections query returns a prefix, so the
/// limit is also the truncation signal (a collection that
/// comes back full may hold more).
pub(super) const COLLECTION_ITEMS: u32 = 20;

/// Largest product image download accepted, in bytes.
pub(super) const MAX_PRODUCT_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// Maps one library business profile onto the contract's.
pub(super) fn map_profile(profile: BusinessProfile) -> LiveBusinessProfile {
    let hours = profile
        .business_hours
        .business_config
        .unwrap_or_default()
        .iter()
        .map(|config| LiveBusinessDayHours {
            day: config.day_of_week.as_str().to_owned(),
            mode: config.mode.as_str().to_owned(),
            open_minutes: config.open_time,
            close_minutes: config.close_time,
        })
        .collect();
    LiveBusinessProfile {
        description: profile.description,
        email: profile.email,
        websites: profile.website,
        categories: profile
            .categories
            .iter()
            .map(|c| LiveBusinessCategory { id: c.id.clone(), name: c.name.clone() })
            .collect(),
        address: profile.address,
        hours_timezone: profile.business_hours.timezone,
        hours,
    }
}

/// Maps one library product onto the contract's. The
/// display-dimension image URL wins over the stored-size
/// one: it is the size the surface asked for.
pub(super) fn map_product(product: &Product) -> LiveProduct {
    let price = |p: &Price| (Some(p.amount_1000), p.currency.clone());
    let (price_amount, price_currency) = product.price.as_ref().map_or((None, None), price);
    LiveProduct {
        id: product.id.clone(),
        name: product.name.clone(),
        description: product.description.clone(),
        price_amount_1000: price_amount,
        sale_amount_1000: product.sale_price.as_ref().map(|s| s.price.amount_1000),
        price_currency,
        availability: product.availability.as_ref().map(|a| a.as_str().to_owned()),
        hidden: product.is_hidden.unwrap_or(false),
        image_url: product.images.first().and_then(|img| {
            img.request_image_url.clone().or_else(|| img.original_image_url.clone())
        }),
    }
}

/// Reads one business's profile. `Ok(None)` is the
/// protocol's own answer for an account with no business
/// profile, not a failure.
pub(super) async fn fetch_business_profile(
    client: &Client,
    jid: &Jid,
) -> Result<Option<LiveBusinessProfile>, String> {
    client
        .get_business_profile(jid)
        .await
        .map(|found| found.map(map_profile))
        .map_err(|e| format!("Could not load the business profile: {}", error_words(&e)))
}

/// Whether the signed-in account itself is a business
/// account: it has a business profile where a consumer
/// account has none. An unreadable answer counts as not
/// business, so a consumer account is never refused on a
/// failed query.
pub(super) async fn own_account_is_business(client: &Client) -> bool {
    match client.pn() {
        Some(jid) => {
            fetch_business_profile(client, &jid).await.map(|found| found.is_some()).unwrap_or(false)
        }
        None => false,
    }
}

/// Reads one page of a business's catalog.
pub(super) async fn fetch_catalog(
    client: &Client,
    jid: &Jid,
    after: Option<String>,
) -> Result<(Vec<LiveProduct>, Option<String>), String> {
    let mut options = CatalogOptions::default().with_limit(CATALOG_PAGE);
    if let Some(cursor) = after {
        options = options.with_after(cursor);
    }
    let page = client
        .business()
        .get_catalog(jid, &options)
        .await
        .map_err(|e| format!("Could not load the catalog: {}", error_words(&e)))?;
    Ok((page.products.iter().map(map_product).collect(), page.after_cursor))
}

/// Reads a business's collections with their inline
/// products.
pub(super) async fn fetch_collections(
    client: &Client,
    jid: &Jid,
) -> Result<Vec<LiveCollection>, String> {
    let options = CollectionOptions::default()
        .with_collection_limit(CATALOG_PAGE)
        .with_item_limit(COLLECTION_ITEMS);
    let page = client
        .business()
        .get_collections(jid, &options)
        .await
        .map_err(|e| format!("Could not load the collections: {}", error_words(&e)))?;
    Ok(page
        .collections
        .iter()
        .map(|collection| LiveCollection {
            id: collection.id.clone(),
            name: collection.name.clone(),
            products: collection.products.iter().map(map_product).collect(),
        })
        .collect())
}

/// Reads one order's line items and totals.
pub(super) async fn fetch_order(
    client: &Client,
    jid: &Jid,
    order_id: &str,
    token: &str,
) -> Result<LiveOrder, String> {
    let order = client
        .business()
        .get_order(jid, order_id, token)
        .await
        .map_err(|e| format!("Could not load the order: {}", error_words(&e)))?;
    let items = order
        .products
        .iter()
        .map(|item| LiveOrderItem {
            name: item.name.clone(),
            price_amount_1000: item.price.as_ref().map(|p| p.amount_1000),
            price_currency: item.price.as_ref().and_then(|p| p.currency.clone()),
            quantity: item.quantity,
            variant: item
                .variant_properties
                .iter()
                .filter_map(|v| Some((v.name.clone()?, v.value.clone()?)))
                .collect(),
        })
        .collect();
    let details = order.price_details.as_ref();
    Ok(LiveOrder {
        items,
        subtotal_amount_1000: details.and_then(|d| d.subtotal.as_ref().map(|p| p.amount_1000)),
        total_amount_1000: details.and_then(|d| d.total.as_ref().map(|p| p.amount_1000)),
        currency: details.and_then(|d| d.currency.clone()),
    })
}

/// Downloads one catalog product image from its hosted
/// URL. The URL passes the same public-HTTPS gate the
/// profile picture download uses, and the read is
/// size-capped; redirects are not followed, for the same
/// reason as there. Blocking HTTP; call on a blocking
/// thread.
pub(super) fn download_product_image(url: &str) -> Option<Vec<u8>> {
    if !core::net::public_https_url_allowed(url) {
        return None;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .max_redirects(0)
        .build()
        .into();
    let mut response = agent.get(url).call().ok()?;
    response.body_mut().with_config().limit(MAX_PRODUCT_IMAGE_BYTES).read_to_vec().ok()
}

/// Applies one delta to the account's own business
/// profile, mapping the contract's tri-state fields onto
/// the library's delta type field by field.
pub(super) async fn update_own_business_profile(
    client: &Client,
    update: &LiveBusinessProfileUpdate,
) -> Result<(), String> {
    let mut delta = BusinessProfileUpdate::default();
    // Text fields: Some("") is the wire's clear, exactly
    // what the contract's Some(None) means.
    let text =
        |field: &Option<Option<String>>| field.as_ref().map(|v| v.clone().unwrap_or_default());
    delta.description = text(&update.description);
    delta.email = text(&update.email);
    delta.address = text(&update.address);
    delta.websites = update.websites.clone();
    delta.categories = update.categories.clone();
    if let Some(hours) = &update.hours {
        delta.business_hours = Some(map_hours_update(hours));
    }
    client
        .business()
        .update_profile(&delta)
        .await
        .map_err(|e| format!("Business profile change failed: {}", error_words(&e)))
}

/// Fetches the business category directory (the list a
/// category picker picks from) through the library's raw
/// MEX executor: the library generates the
/// `biz_get_categories_v2` operation but has no typed
/// facade for it, so the request is built with
/// `mex_operation!` and the response is parsed by
/// [`parse_business_categories`]. `query` narrows the
/// directory as a typeahead search string; `None` asks
/// for it unfiltered. Which variable values the server
/// expects have never been exercised against a live
/// business account, so this fetch is unverified until
/// that run happens.
pub(super) async fn fetch_business_categories(
    client: &Client,
    query: Option<&str>,
) -> Result<Vec<LiveBusinessCategory>, String> {
    use whatsapp_rust::wacore::iq::mex_operations::biz_get_categories_v2;
    let mut params = biz_get_categories_v2::QueryParams::default();
    params.query = query.map(str::to_owned);
    let mut variables = biz_get_categories_v2::Variables::default();
    variables.query_params = Some(params);
    let response = client
        .mex()
        .execute(whatsapp_rust::mex_operation!(biz_get_categories_v2).request(variables))
        .await
        .map_err(|e| format!("Could not load the business categories: {}", error_words(&e)))?;
    parse_business_categories(&response)
        .map_err(|message| format!("Could not load the business categories: {message}"))
}

/// Parses one `biz_get_categories_v2` MEX response into
/// the flat category list. The shape is the generated
/// mirror in the library's
/// `wacore::iq::mex_operations::biz_get_categories_v2`
/// module: the data's `whatsapp_catkit_typeahead_proxy`
/// carries `categories` as a three-level tree (the top
/// level over a middle level over leaf categories, every
/// node carrying `id` and `display_name`), flattened
/// here in pre-order. A node missing its id or its name
/// cannot be picked or shown, so it is skipped and its
/// children are still walked. The proxy's `not_a_biz`
/// entry is not a category and never lands in the list.
/// A response with no data is a failure, reported with
/// the server's fatal error wording when it sent one.
pub(super) fn parse_business_categories(
    response: &whatsapp_rust::MexResponse,
) -> Result<Vec<LiveBusinessCategory>, String> {
    let Some(data) = response.data.clone() else {
        return Err(match response.fatal_error() {
            Some(fatal) => error_words(&fatal.message).to_owned(),
            None => "the server sent no answer".to_owned(),
        });
    };
    let parsed: whatsapp_rust::wacore::iq::mex_operations::biz_get_categories_v2::Response =
        serde_json::from_value(data).map_err(|e| error_words(&e).to_owned())?;
    let mut categories = Vec::new();
    if let Some(proxy) = parsed.whatsapp_catkit_typeahead_proxy {
        for top in proxy.categories.unwrap_or_default() {
            push_category(&mut categories, top.id, top.display_name);
            for middle in top.categories.unwrap_or_default() {
                push_category(&mut categories, middle.id, middle.display_name);
                for leaf in middle.categories.unwrap_or_default() {
                    push_category(&mut categories, leaf.id, leaf.display_name);
                }
            }
        }
    }
    Ok(categories)
}

/// One parsed category node lands in the flat list only
/// when it carries both halves of the contract type.
fn push_category(
    categories: &mut Vec<LiveBusinessCategory>,
    id: Option<String>,
    name: Option<String>,
) {
    if let (Some(id), Some(name)) = (id, name) {
        categories.push(LiveBusinessCategory { id, name });
    }
}

/// Maps the contract's hours update onto the library's.
pub(super) fn map_hours_update(hours: &LiveBusinessHoursUpdate) -> BusinessHoursUpdate {
    BusinessHoursUpdate {
        timezone: hours.timezone.clone(),
        note: hours.note.clone(),
        config: hours
            .days
            .iter()
            .map(|day| {
                let mode = BusinessHourMode::from(day.mode.as_str());
                match (day.open_minutes, day.close_minutes) {
                    (Some(open), Some(close)) => BusinessHoursConfig::with_hours(
                        DayOfWeek::from(day.day.as_str()),
                        mode,
                        open,
                        close,
                    ),
                    _ => BusinessHoursConfig::new(DayOfWeek::from(day.day.as_str()), mode),
                }
            })
            .collect(),
    }
}

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_business(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::FetchBusinessProfile { chat_jid } => match chat_jid.parse::<Jid>() {
            Ok(jid) => match super::business::fetch_business_profile(&ctx.client, &jid).await {
                Ok(profile) => {
                    ctx.events.emit(BackendEvent::BusinessProfileFetched { chat_jid, profile })
                }
                Err(message) => {
                    ctx.events.emit(BackendEvent::BusinessProfileFetchFailed { chat_jid, message })
                }
            },
            Err(e) => ctx.events.emit(BackendEvent::BusinessProfileFetchFailed {
                chat_jid,
                message: format!("Invalid address: {}", error_words(&e)),
            }),
        },
        BackendCommand::FetchCatalog { chat_jid, after } => match chat_jid.parse::<Jid>() {
            Ok(jid) => match super::business::fetch_catalog(&ctx.client, &jid, after).await {
                Ok((products, after_cursor)) => ctx.events.emit(BackendEvent::CatalogFetched {
                    chat_jid,
                    products,
                    after_cursor,
                }),
                Err(message) => {
                    ctx.events.emit(BackendEvent::CatalogFetchFailed { chat_jid, message })
                }
            },
            Err(e) => ctx.events.emit(BackendEvent::CatalogFetchFailed {
                chat_jid,
                message: format!("Invalid address: {}", error_words(&e)),
            }),
        },
        BackendCommand::FetchCollections { chat_jid } => match chat_jid.parse::<Jid>() {
            Ok(jid) => match super::business::fetch_collections(&ctx.client, &jid).await {
                Ok(collections) => {
                    ctx.events.emit(BackendEvent::CollectionsFetched { chat_jid, collections })
                }
                Err(message) => {
                    ctx.events.emit(BackendEvent::CollectionsFetchFailed { chat_jid, message })
                }
            },
            Err(e) => ctx.events.emit(BackendEvent::CollectionsFetchFailed {
                chat_jid,
                message: format!("Invalid address: {}", error_words(&e)),
            }),
        },
        BackendCommand::FetchProductImage { url } => {
            // A hosted image download, on a blocking
            // thread like the profile picture download.
            let sink_image = ctx.events.clone();
            tokio::task::spawn_blocking(move || {
                match super::business::download_product_image(&url) {
                    Some(bytes) => sink_image.emit(BackendEvent::ProductImageBytes { url, bytes }),
                    None => sink_image.emit(BackendEvent::ProductImageFetchFailed { url }),
                }
            });
        }
        BackendCommand::FetchOrderDetails { chat_jid, order_id, token } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    match super::business::fetch_order(&ctx.client, &jid, &order_id, &token).await {
                        Ok(order) => ctx.events.emit(BackendEvent::OrderDetailsFetched {
                            chat_jid,
                            order_id,
                            order,
                        }),
                        Err(message) => ctx.events.emit(BackendEvent::OrderDetailsFetchFailed {
                            chat_jid,
                            order_id,
                            message,
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::OrderDetailsFetchFailed {
                    chat_jid,
                    order_id,
                    message: format!("Invalid address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::FetchOwnBusinessProfile => {
            // The account's own JID, phone form first:
            // the business profile query addresses the
            // account the same way it addresses any
            // business.
            match ctx.client.pn().or_else(|| ctx.client.lid()) {
                Some(jid) => {
                    match super::business::fetch_business_profile(&ctx.client, &jid).await {
                        Ok(profile) => {
                            ctx.events.emit(BackendEvent::OwnBusinessProfileFetched { profile })
                        }
                        Err(message) => {
                            ctx.events.emit(BackendEvent::OwnBusinessProfileFetchFailed { message })
                        }
                    }
                }
                None => ctx.events.emit(BackendEvent::OwnBusinessProfileFetchFailed {
                    message: "The account address is not known yet.".to_owned(),
                }),
            }
        }
        BackendCommand::UpdateOwnBusinessProfile { update } => {
            match super::business::update_own_business_profile(&ctx.client, &update).await {
                Ok(()) => ctx.events.emit(BackendEvent::OwnBusinessProfileSaved),
                Err(message) => {
                    ctx.events.emit(BackendEvent::OwnBusinessProfileSaveFailed { message })
                }
            }
        }
        BackendCommand::FetchBusinessCategories { query } => {
            match super::business::fetch_business_categories(&ctx.client, query.as_deref()).await {
                Ok(categories) => {
                    ctx.events.emit(BackendEvent::BusinessCategoriesFetched { categories })
                }
                Err(message) => {
                    ctx.events.emit(BackendEvent::BusinessCategoriesFetchFailed { message })
                }
            }
        }
        BackendCommand::SaveLabel { label_id, name, color } => {
            if let Err(e) = ctx.client.labels().create_label(&label_id, &name, color).await {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::Save { label_id, name, color },
                    message: format!("Label change failed: {}", error_words(&e)),
                });
            }
        }
        BackendCommand::DeleteLabel { label_id } => {
            match ctx.client.labels().delete_label(&label_id).await {
                Ok(()) => ctx.events.emit(BackendEvent::LabelDeleted { label_id }),
                Err(e) => ctx.events.emit(BackendEvent::LabelDeleteFailed {
                    label_id,
                    message: format!("Deleting the label failed: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::SetChatLabel { label_id, chat_jid, labeled } => {
            let result = match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if labeled {
                        ctx.client.labels().add_chat_label(&label_id, &jid).await
                    } else {
                        ctx.client.labels().remove_chat_label(&label_id, &jid).await
                    }
                }
                Err(e) => Err(whatsapp_rust::AppStateError::InvalidRequest(format!(
                    "invalid chat address: {}",
                    error_words(&e)
                ))),
            };
            if let Err(e) = result {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::SetChat { label_id, chat_jid, labeled },
                    message: format!("Label change failed: {}", error_words(&e)),
                });
            }
        }
        BackendCommand::SetMessageLabel { label_id, chat_jid, message_id, labeled } => {
            let parsed = chat_jid
                .parse::<Jid>()
                .map_err(|e| {
                    whatsapp_rust::AppStateError::InvalidRequest(format!(
                        "invalid chat address: {}",
                        error_words(&e)
                    ))
                })
                .and_then(|jid| {
                    whatsapp_rust::MessageId::new(&message_id).map(|mid| (jid, mid)).map_err(|_| {
                        whatsapp_rust::AppStateError::InvalidRequest(
                            "invalid message id".to_owned(),
                        )
                    })
                });
            let result = match parsed {
                Ok((jid, mid)) => {
                    if labeled {
                        ctx.client.labels().add_message_label(&label_id, &jid, &mid).await
                    } else {
                        ctx.client.labels().remove_message_label(&label_id, &jid, &mid).await
                    }
                }
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                ctx.events.emit(BackendEvent::LabelActionFailed {
                    action: crate::LabelAction::SetMessage {
                        label_id,
                        chat_jid,
                        message_id,
                        labeled,
                    },
                    message: format!("Label change failed: {}", error_words(&e)),
                });
            }
        }
        BackendCommand::SaveQuickReply { id, shortcut, message, keywords, count } => {
            if let Err(e) = ctx
                .client
                .quick_replies()
                .set_quick_reply(&id, &shortcut, &message, keywords, count)
                .await
            {
                ctx.events.emit(BackendEvent::QuickReplyFailed {
                    id,
                    message: format!("Quick reply change failed: {}", error_words(&e)),
                });
            }
        }
        BackendCommand::DeleteQuickReply { id } => {
            match ctx.client.quick_replies().delete_quick_reply(&id).await {
                Ok(()) => ctx.events.emit(BackendEvent::QuickReplyDeleted { id }),
                Err(e) => ctx.events.emit(BackendEvent::QuickReplyDeleteFailed {
                    id,
                    message: format!("Deleting the quick reply failed: {}", error_words(&e)),
                }),
            }
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use crate::{BackendCommand, BackendEvent};

#[cfg(test)]
mod tests {
    use super::*;

    /// One MEX response carrying the given data value.
    fn response_with(data: serde_json::Value) -> whatsapp_rust::MexResponse {
        whatsapp_rust::MexResponse { data: Some(data), errors: None }
    }

    /// The v2 tree flattens in pre-order: every level's
    /// own entry lands before its children, a node with
    /// no id is skipped without losing the walk, and the
    /// proxy's not-a-business entry is not a category.
    /// The fixture's keys are the generated mirror's
    /// field names in
    /// `wacore::iq::mex_operations::biz_get_categories_v2`.
    #[test]
    fn category_response_flattens_the_v2_tree() {
        let response = response_with(serde_json::json!({
            "whatsapp_catkit_typeahead_proxy": {
                "categories": [
                    { "id": "100", "display_name": "Food and drink", "categories": [
                        { "id": "110", "display_name": "Cafe", "categories": [
                            { "id": "111", "display_name": "Coffee shop" },
                            { "id": "112", "display_name": "Tea house" }
                        ]},
                        { "id": "120", "display_name": "Bakery", "categories": null }
                    ]},
                    { "id": "200", "display_name": "Shopping", "categories": null },
                    { "display_name": "No id, cannot be picked", "categories": null }
                ],
                "not_a_biz": { "id": "0", "display_name": "Not a business" }
            }
        }));
        let categories = parse_business_categories(&response).expect("the tree parses");
        let pairs: Vec<(&str, &str)> =
            categories.iter().map(|c| (c.id.as_str(), c.name.as_str())).collect();
        assert_eq!(
            pairs,
            vec![
                ("100", "Food and drink"),
                ("110", "Cafe"),
                ("111", "Coffee shop"),
                ("112", "Tea house"),
                ("120", "Bakery"),
                ("200", "Shopping"),
            ]
        );
    }

    /// A response whose proxy is absent or carries no
    /// categories is an empty directory, not a failure.
    #[test]
    fn category_response_without_a_proxy_is_an_empty_directory() {
        let response =
            response_with(serde_json::json!({ "whatsapp_catkit_typeahead_proxy": null }));
        assert_eq!(parse_business_categories(&response), Ok(Vec::new()));
        let response = response_with(serde_json::json!({}));
        assert_eq!(parse_business_categories(&response), Ok(Vec::new()));
    }

    /// A response with no data at all is a failure, with
    /// or without a fatal error riding along.
    #[test]
    fn category_response_without_data_fails() {
        let response = whatsapp_rust::MexResponse { data: None, errors: None };
        assert!(parse_business_categories(&response).is_err());
        let response = whatsapp_rust::MexResponse {
            data: None,
            errors: Some(vec![whatsapp_rust::MexGraphQLError {
                message: "connection lost".to_owned(),
                extensions: None,
            }]),
        };
        let message = parse_business_categories(&response).expect_err("no data must fail");
        assert!(message.contains("connection"), "message: {message}");
    }
}
