//! The business surfaces inside the contact profile dock
//! (parity P10, rows 130): the fetched business profile as a
//! dock section, and the catalog as a dock sub-view that
//! takes the body over the way the gallery does.
//!
//! Both are free functions over the business state: the dock
//! draws inside a scroll closure that cannot call `&mut App`
//! methods, so fetches leave as commands the dock sends when
//! the draw is done.

use super::dock::{dock_prose, dock_row, dock_separator};
use crate::icons::Icon;
use crate::state::{BusinessState, ProductImageState};
use crate::theme::{rgb, SP_1, SP_2, SP_3, SP_4};
use backend::{BackendCommand, LiveBusinessProfile, LiveProduct};
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// Starts a product image fetch when the URL has none yet:
/// the state machine makes repeat calls free, and a failed
/// or gated URL settles through the failure event.
fn ensure_image(business: &mut BusinessState, commands: &mut Vec<BackendCommand>, url: &str) {
    if url.is_empty() || business.product_images.contains_key(url) {
        return;
    }
    business.product_images.insert(url.to_owned(), ProductImageState::Loading);
    commands.push(BackendCommand::FetchProductImage { url: url.to_owned() });
}

/// Lays text out the way the bubble module does (its own
/// helper is private to it).
fn layout_text(
    ui: &egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    wrap: f32,
) -> std::sync::Arc<egui::Galley> {
    ui.ctx().fonts_mut(|f| f.layout(text.to_owned(), font, color, wrap))
}

/// The wire day name's locale key.
fn day_key(day: &str) -> &'static str {
    match day {
        "mon" => "business.day_mon",
        "tue" => "business.day_tue",
        "wed" => "business.day_wed",
        "thu" => "business.day_thu",
        "fri" => "business.day_fri",
        "sat" => "business.day_sat",
        _ => "business.day_sun",
    }
}

/// One day's hours as display text: the mode word, or the
/// open and close times for specific hours.
fn day_hours_text(day: &backend::LiveBusinessDayHours) -> String {
    match day.mode.as_str() {
        "open_24h" => crate::i18n::t("business.open_24h"),
        "appointment_only" => crate::i18n::t("business.appointment_only"),
        "specific_hours" => {
            let fmt = |mins: u32| format!("{:02}:{:02}", mins / 60, mins % 60);
            match (day.open_minutes, day.close_minutes) {
                (Some(o), Some(c)) => format!("{} - {}", fmt(o), fmt(c)),
                _ => crate::i18n::t("business.open_24h"),
            }
        }
        _ => crate::i18n::t("business.closed"),
    }
}

/// The fetched business profile for `jid`, when the fetch
/// answered with one: the one existence test every business
/// surface in the dock shares.
pub(super) fn business_profile(business: &BusinessState, jid: &str) -> Option<LiveBusinessProfile> {
    business.profiles.get(jid).cloned().flatten()
}

/// Whether the business is open at `now_unix`, and the
/// one-line hours summary the native status row carries.
/// Computed from the profile's real hours in the profile's
/// own timezone (the device zone when the profile names
/// none or an unknown one). `None` when the profile states
/// no hours at all, in which case no status row is painted.
pub(super) fn open_status(profile: &LiveBusinessProfile, now_unix: i64) -> Option<(bool, String)> {
    if profile.hours.is_empty() {
        return None;
    }
    if profile.hours.iter().all(|d| d.mode == "open_24h") && profile.hours.len() >= 7 {
        return Some((true, crate::i18n::t("business.open_24h_short")));
    }
    let zone = profile.hours_timezone.as_deref().and_then(tzdb::tz_by_name).or_else(tzdb::local_tz);
    let offset = zone
        .and_then(|z| z.find_local_time_type(now_unix).ok())
        .map_or(0, |local| i64::from(local.ut_offset()));
    let local = now_unix + offset;
    let day_index = local.div_euclid(86_400);
    let minute = (local.rem_euclid(86_400) / 60) as u32;
    // Day 0 of the unix epoch was a Thursday.
    const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    let today = DAYS[((day_index.rem_euclid(7) + 4) % 7) as usize];
    let todays: Vec<&backend::LiveBusinessDayHours> =
        profile.hours.iter().filter(|d| d.day == today).collect();
    if todays.is_empty() {
        return Some((false, crate::i18n::t("business.closed")));
    }
    let mut open = false;
    for day in &todays {
        match day.mode.as_str() {
            "open_24h" => open = true,
            "specific_hours" => {
                if let (Some(o), Some(c)) = (day.open_minutes, day.close_minutes) {
                    let inside =
                        if c > o { minute >= o && minute < c } else { minute >= o || minute < c };
                    open = open || inside;
                }
            }
            _ => {}
        }
    }
    let summary = day_hours_text(todays[0]);
    Some((open, summary))
}

/// What the business identity area's action circles ask
/// the panel to do after the draw.
#[derive(Default)]
pub(super) struct BusinessIdentityActions {
    /// The Share circle was clicked (the profile text is
    /// already on the clipboard; the panel posts its notice).
    pub share: bool,
    /// The Add circle was clicked: open the new-contact form
    /// prefilled with this contact, the app's add-contact
    /// path (its save sends the SaveContact command).
    pub add: bool,
}

/// The native identity lines under a business contact's
/// name: the category line, then the open line in the
/// accent colour when the business is open now, then the
/// two action circles the native identity area carries,
/// Add and Share side by side with their labels under
/// them.
pub(super) fn business_identity_lines(
    ui: &mut egui::Ui,
    t: Tokens,
    profile: &LiveBusinessProfile,
    share_text: &str,
) -> BusinessIdentityActions {
    let mut actions = BusinessIdentityActions::default();
    if !profile.categories.is_empty() {
        let names: Vec<&str> = profile.categories.iter().map(|c| c.name.as_str()).collect();
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(names.join(" • ")).size(12.0).color(rgb(t.text_secondary)));
        });
    }
    if let Some((open, summary)) = open_status(profile, crate::state::now_unix() as i64) {
        if open {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(summary).size(12.0).color(rgb(t.accent)));
            });
        }
    }
    ui.add_space(SP_2);
    ui.vertical_centered(|ui| {
        ui.horizontal(|ui| {
            if identity_circle_button(ui, t, Icon::PersonAdd, "business.add", "business_add_circle")
            {
                actions.add = true;
            }
            ui.add_space(SP_4);
            if identity_circle_button(
                ui,
                t,
                Icon::Share,
                "business.share_profile",
                "business_share_circle",
            ) {
                ui.ctx().copy_text(share_text.to_owned());
                actions.share = true;
            }
        });
    });
    actions
}

/// One action circle of the business identity area: a
/// filled disc carrying its glyph with its label under it,
/// the native Add / Share controls. Returns true on the
/// click frame.
fn identity_circle_button(
    ui: &mut egui::Ui,
    t: Tokens,
    icon: Icon,
    label_key: &'static str,
    anim_id: &'static str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(64.0, 76.0), egui::Sense::click());
    let center = egui::pos2(rect.center().x, rect.top() + 26.0);
    let base = t.bg_panel_alt;
    let hov = crate::anim::hover_factor(ui, (anim_id,), resp.hovered());
    let fill =
        if hov > 0.001 { core::theme::mix(base, core::theme::hover_step(base), hov) } else { base };
    ui.painter().circle_filled(center, 26.0, rgb(fill));
    crate::icons::draw(ui.painter(), icon, center, 22.0, rgb(t.text_primary), rgb(fill));
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + 66.0),
        egui::Align2::CENTER_CENTER,
        crate::i18n::t(label_key),
        egui::FontId::proportional(12.0),
        rgb(t.text_primary),
    );
    let clicked = resp.clicked();
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

/// The business section of a contact profile, in its native
/// upper-panel form: the "This is a business account." line,
/// the open/closed status row computed from the real hours
/// (an expander: its chevron reveals the week's hours list
/// under the row), then description, the email and website
/// link lines, address, and the row that opens the catalog.
/// The Add and Share circles live in the identity area
/// above (see [`business_identity_lines`]), and the
/// category line lives there too, under the name. Drawn
/// only when the fetch answered with a profile; a contact
/// with no business profile gets no section at all.
pub(super) fn business_section(
    ui: &mut egui::Ui,
    t: Tokens,
    business: &mut BusinessState,
    jid: &str,
    commands: &mut Vec<BackendCommand>,
) {
    let Some(profile) = business_profile(business, jid) else {
        return;
    };
    {
        // The native business marker line: the line at the
        // prose inset, the small info glyph at the right
        // edge.
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 42.0), egui::Sense::hover());
        ui.painter().text(
            egui::pos2(rect.left() + super::dock::DOCK_LABEL_X, rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t("business.this_is_business"),
            crate::theme::medium(15.0),
            rgb(t.text_primary),
        );
        crate::icons::draw(
            ui.painter(),
            Icon::Info,
            egui::pos2(rect.right() - 14.0, rect.center().y),
            18.0,
            rgb(t.accent),
            rgb(t.bg_panel),
        );
        ui.add_space(SP_1);
        if let Some((open, summary)) = open_status(&profile, crate::state::now_unix() as i64) {
            let (label, color) = if open {
                (crate::i18n::t("business.open_now"), t.accent)
            } else {
                (crate::i18n::t("business.closed_now"), t.text_primary)
            };
            let expanded = hours_expanded(ui.ctx(), jid);
            let resp = super::dock::dock_info_row(
                ui,
                t,
                Some((Icon::Schedule, t.text_secondary)),
                &label,
                Some(&summary),
                None,
                color,
            );
            // The native status row is an expander: the
            // chevron at its right edge points down while
            // the week's hours are hidden and up while they
            // show under the row.
            crate::icons::draw(
                ui.painter(),
                hours_chevron(expanded),
                egui::pos2(resp.rect.right() - 14.0, resp.rect.center().y),
                crate::icons::SIZE_ROW,
                rgb(t.text_faint),
                rgb(t.bg_panel),
            );
            if resp.clicked() {
                toggle_hours_expanded(ui.ctx(), jid);
            }
            if expanded {
                hours_list(ui, t, &profile);
            }
        }
        dock_separator(ui, t);
        if !profile.description.is_empty() {
            dock_prose(ui, |ui| {
                ui.label(RichText::new(&profile.description).size(15.0).color(rgb(t.text_primary)));
            });
            ui.add_space(SP_1);
        }
        if let Some(email) = &profile.email {
            link_line(ui, t, email, &format!("mailto:{email}"));
        }
        for site in &profile.websites {
            match website_target(site) {
                Some(target) => link_line(ui, t, site, &target),
                None => info_line(ui, t, site),
            }
        }
        if let Some(address) = &profile.address {
            info_line(ui, t, address);
        }
        ui.add_space(SP_2);
        dock_separator(ui, t);
        if dock_row(
            ui,
            t,
            Some((Icon::Storefront, t.text_secondary)),
            &crate::i18n::t("business.view_catalog"),
            t.text_primary,
            true,
        )
        .clicked()
        {
            business.catalog_open_for = Some(jid.to_owned());
            let plan = business.catalogs.get(jid).map(|state| state.fetch_plan());
            let (fetch_catalog, fetch_collections) = match plan {
                None => (true, true),
                Some((catalog, collections)) => (catalog, collections),
            };
            if fetch_collections {
                if let Some(state) = business.catalogs.get_mut(jid) {
                    state.collections_loading = true;
                }
                commands.push(BackendCommand::FetchCollections { chat_jid: jid.to_owned() });
            }
            if fetch_catalog {
                // The first page's in-flight entry exists
                // from the ask: entries were
                // created only by the answer arms, so a
                // back-and-reopen before the answer asked
                // twice and the page landed twice.
                business.catalogs.entry(jid.to_owned()).or_insert_with(|| {
                    crate::state::CatalogState {
                        products: Vec::new(),
                        after: None,
                        loading: true,
                        failed: None,
                        collections: None,
                        collections_loading: false,
                        landed: false,
                    }
                });
                commands
                    .push(BackendCommand::FetchCatalog { chat_jid: jid.to_owned(), after: None });
            }
        }
    }
}

/// The week's hours list the status row expands to: one
/// row per stated day, the day name on the label line and
/// its hours right-aligned. Only painted while the status
/// row is expanded (see [`hours_expanded`]).
fn hours_list(ui: &mut egui::Ui, t: Tokens, profile: &LiveBusinessProfile) {
    ui.add_space(SP_2);
    for day in &profile.hours {
        ui.horizontal(|ui| {
            ui.add_space(super::dock::DOCK_LABEL_X);
            ui.label(
                RichText::new(crate::i18n::t(day_key(&day.day)))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(day_hours_text(day)).size(12.0).color(rgb(t.text_primary)));
            });
        });
    }
}

/// The data key for one business's hours expansion. The
/// expansion is view state, not app state: it lives in the
/// frame data under the business's own id, the way the
/// composer keeps its per-frame marks there.
fn hours_expanded_id(jid: &str) -> egui::Id {
    egui::Id::unique(("business_hours_expanded", jid))
}

/// Whether the hours list under `jid`'s status row is
/// expanded. Collapsed is the default, chosen from the
/// native form: the status row itself already carries
/// today's state ("Open now" plus today's hours), so the
/// week's list is revealed on demand, not stacked open.
fn hours_expanded(ctx: &egui::Context, jid: &str) -> bool {
    ctx.data(|d| d.get_temp::<bool>(hours_expanded_id(jid))).unwrap_or(false)
}

/// Flips `jid`'s hours expansion: the status row's click.
fn toggle_hours_expanded(ctx: &egui::Context, jid: &str) {
    let next = !hours_expanded(ctx, jid);
    ctx.data_mut(|d| d.insert_temp(hours_expanded_id(jid), next));
}

/// The status row's chevron for an expansion state: down
/// while the hours are hidden, up while they show, the
/// expand_more / expand_less pair of the native rows.
fn hours_chevron(expanded: bool) -> Icon {
    if expanded {
        Icon::ChevronUp
    } else {
        Icon::ChevronDown
    }
}

/// A secondary info line inside the business section.
fn info_line(ui: &mut egui::Ui, t: Tokens, text: &str) {
    dock_prose(ui, |ui| {
        ui.label(RichText::new(text).size(12.0).color(rgb(t.text_secondary)));
    });
}

/// The OS target for one business website value, or None
/// when the value names a scheme this surface will not
/// hand to the OS. Only http and https open; a scheme-less
/// value takes https. A business profile is remote data:
/// a file: or custom scheme in it must not reach whatever
/// local handler claims it from a single click (the chat
/// link opener enforces the same policy). A refused value
/// renders as plain text instead of a link.
fn website_target(site: &str) -> Option<String> {
    if let Some((scheme, _)) = site.split_once("://") {
        if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            Some(site.to_owned())
        } else {
            None
        }
    } else {
        Some(format!("https://{site}"))
    }
}

/// One contact link line of the business section: the email
/// or website in the native green link style at the prose
/// inset, opening its target with the OS handler the way
/// chat links open. The open runs in the background: the
/// synchronous opener can block on a slow handler, which
/// would freeze the draw that called it.
fn link_line(ui: &mut egui::Ui, t: Tokens, text: &str, target: &str) {
    dock_prose(ui, |ui| {
        let resp = ui
            .label(RichText::new(text).size(15.0).color(rgb(t.accent)))
            .interact(egui::Sense::click());
        if resp.clicked() {
            let _ = open::that_in_background(target);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    });
}

/// One product row: the thumbnail when its bytes are here
/// (a neutral tile while they load or when they failed),
/// the name, and the price line with the sale price struck
/// through beside it when one is set.
fn product_row(
    ui: &mut egui::Ui,
    t: Tokens,
    business: &mut BusinessState,
    commands: &mut Vec<BackendCommand>,
    product: &LiveProduct,
) {
    let width = ui.available_width();
    let (rect, _resp) = ui.allocate_exact_size(egui::vec2(width, 56.0), egui::Sense::hover());
    let painter = ui.painter().clone();
    // The thumbnail slot.
    let tile = egui::Rect::from_min_size(
        egui::pos2(rect.left() + super::dock::DOCK_LABEL_X, rect.top() + 4.0),
        egui::vec2(48.0, 48.0),
    );
    painter.rect_filled(tile, egui::CornerRadius::same(8), rgb(t.bg_panel_alt));
    let image_url: &str = product.image_url.as_deref().unwrap_or("");
    if !image_url.is_empty() {
        ensure_image(business, commands, image_url);
    }
    match business.product_images.get(image_url) {
        Some(ProductImageState::Ready(handle)) => {
            painter.image(
                handle.id(),
                tile,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        _ => {
            crate::icons::draw(
                &painter,
                Icon::Storefront,
                tile.center(),
                20.0,
                rgb(t.text_faint),
                rgb(t.bg_panel_alt),
            );
        }
    }
    let text_x = tile.right() + 10.0;
    let name = product.name.as_deref().unwrap_or("");
    let name_g = layout_text(
        ui,
        name,
        crate::theme::semibold(15.0),
        rgb(t.text_primary),
        rect.right() - text_x - 8.0,
    );
    painter.galley(egui::pos2(text_x, rect.top() + 8.0), name_g, rgb(t.text_primary));
    // The price line: sale price first (it is the price that
    // applies), the regular price struck through after it.
    let mut price_line = String::new();
    if let Some(sale) = product.sale_amount_1000 {
        price_line.push_str(&crate::live::format_money(
            sale,
            product.price_currency.as_deref().unwrap_or(""),
        ));
        if let Some(price) = product.price_amount_1000 {
            price_line.push_str("  ");
            price_line.push_str(&crate::live::format_money(
                price,
                product.price_currency.as_deref().unwrap_or(""),
            ));
        }
    } else if let Some(price) = product.price_amount_1000 {
        price_line.push_str(&crate::live::format_money(
            price,
            product.price_currency.as_deref().unwrap_or(""),
        ));
    }
    if product.availability.as_deref() == Some("OUT_OF_STOCK") {
        if !price_line.is_empty() {
            price_line.push_str("  ·  ");
        }
        price_line.push_str(&crate::i18n::t("business.out_of_stock"));
    }
    let price_g = layout_text(
        ui,
        &price_line,
        egui::FontId::proportional(12.0),
        rgb(t.text_secondary),
        rect.right() - text_x - 8.0,
    );
    painter.galley(egui::pos2(text_x, rect.top() + 30.0), price_g, rgb(t.text_secondary));
}

/// The catalog sub-view: collections as sections when the
/// business has them, otherwise the flat paged product list,
/// with the load-more row while the server offers a cursor.
pub(crate) fn catalog_body(
    ui: &mut egui::Ui,
    t: Tokens,
    business: &mut BusinessState,
    jid: &str,
    commands: &mut Vec<BackendCommand>,
) {
    // Back row.
    if dock_row(
        ui,
        t,
        Some((Icon::ArrowBack, t.text_secondary)),
        &crate::i18n::t("business.catalog_title"),
        t.text_primary,
        false,
    )
    .clicked()
    {
        business.catalog_open_for = None;
        return;
    }
    ui.add_space(SP_3);
    let Some(state) = business.catalogs.get(jid) else {
        ui.label(
            RichText::new(crate::i18n::t("business.catalog_loading"))
                .size(12.0)
                .color(rgb(t.text_faint)),
        );
        return;
    };
    // The draw needs owned copies: painting a row can queue
    // an image fetch against the same state.
    let products = state.products.clone();
    let collections = state.collections.clone();
    let after = state.after.clone();
    let loading = state.loading;
    // The failure text replaces the view only when nothing
    // ever landed; with products or collections on screen a
    // later page's failure must not hide them, and the
    // load-more row below is that page's retry.
    let failed = state.failed.is_some()
        && products.is_empty()
        && collections.as_ref().is_none_or(|c| c.is_empty());
    if failed {
        ui.label(
            RichText::new(crate::i18n::t("business.catalog_failed"))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        // A surviving cursor still owes the load-more row
        // below: it is that page's retry in the failure
        // branch too.
        if !state.offers_next_page() {
            return;
        }
    }
    let collections: Vec<backend::LiveCollection> = collections.unwrap_or_default();
    if !failed && products.is_empty() && collections.is_empty() {
        ui.label(
            RichText::new(crate::i18n::t("business.catalog_empty"))
                .size(12.0)
                .color(rgb(t.text_faint)),
        );
        // An empty view with a surviving cursor still owes
        // the load-more row below: it is the only route to
        // the next page.
        if !state.offers_next_page() {
            return;
        }
    }
    if !collections.is_empty() {
        for collection in &collections {
            ui.label(
                RichText::new(collection.name.as_deref().unwrap_or(""))
                    .font(crate::theme::semibold(15.0))
                    .color(rgb(t.text_primary)),
            );
            ui.add_space(SP_1);
            for product in collection.products.iter().filter(|p| !p.hidden) {
                product_row(ui, t, business, commands, product);
            }
            ui.add_space(SP_3);
        }
    } else if !products.is_empty() {
        for product in &products {
            product_row(ui, t, business, commands, product);
        }
    }
    if loading {
        ui.label(
            RichText::new(crate::i18n::t("business.catalog_loading"))
                .size(12.0)
                .color(rgb(t.text_faint)),
        );
    } else if let Some(after) = &after {
        let after = after.clone();
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("business.load_more"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            if let Some(state) = business.catalogs.get_mut(jid) {
                state.loading = true;
            }
            commands.push(BackendCommand::FetchCatalog {
                chat_jid: jid.to_owned(),
                after: Some(after),
            });
        }
    }
}

#[cfg(test)]
mod open_status_tests {
    use super::open_status;
    use backend::{LiveBusinessCategory, LiveBusinessDayHours, LiveBusinessProfile};

    fn profile(hours: Vec<LiveBusinessDayHours>) -> LiveBusinessProfile {
        LiveBusinessProfile {
            description: String::new(),
            email: None,
            websites: Vec::new(),
            categories: Vec::<LiveBusinessCategory>::new(),
            address: None,
            hours_timezone: Some("UTC".to_owned()),
            hours,
        }
    }

    fn day(day: &str, mode: &str, open: Option<u32>, close: Option<u32>) -> LiveBusinessDayHours {
        LiveBusinessDayHours {
            day: day.to_owned(),
            mode: mode.to_owned(),
            open_minutes: open,
            close_minutes: close,
        }
    }

    // 2026-12-01 is a Tuesday; 10:00 UTC that day.
    const TUE_10_UTC: i64 = 1_796_119_200;

    #[test]
    fn open_inside_specific_hours() {
        let p = profile(vec![day("tue", "specific_hours", Some(9 * 60), Some(17 * 60))]);
        let (open, _) = open_status(&p, TUE_10_UTC).expect("hours stated");
        assert!(open, "10:00 is inside 09:00-17:00");
    }

    #[test]
    fn closed_outside_specific_hours() {
        let p = profile(vec![day("tue", "specific_hours", Some(9 * 60), Some(17 * 60))]);
        let (open, _) = open_status(&p, TUE_10_UTC + 8 * 3600).expect("hours stated");
        assert!(!open, "18:00 is outside 09:00-17:00");
    }

    #[test]
    fn open_24h_all_week_reads_open() {
        let p = profile(
            ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
                .iter()
                .map(|d| day(d, "open_24h", None, None))
                .collect(),
        );
        let (open, summary) = open_status(&p, TUE_10_UTC).expect("hours stated");
        assert!(open);
        assert_eq!(summary, "Open 24 hours");
    }

    #[test]
    fn no_hours_no_status() {
        assert!(open_status(&profile(Vec::new()), TUE_10_UTC).is_none());
    }

    #[test]
    fn a_day_with_no_stated_hours_is_closed() {
        let p = profile(vec![day("mon", "specific_hours", Some(9 * 60), Some(17 * 60))]);
        let (open, _) = open_status(&p, TUE_10_UTC).expect("hours stated");
        assert!(!open, "Tuesday has no stated hours");
    }
}

#[cfg(test)]
mod hours_expansion_tests {
    use super::{hours_chevron, hours_expanded, toggle_hours_expanded};
    use crate::icons::Icon;

    const JID: &str = "6281200000001@s.whatsapp.net";
    const OTHER: &str = "6281200000002@s.whatsapp.net";

    #[test]
    fn hours_start_collapsed() {
        let ctx = eframe::egui::Context::default();
        assert!(!hours_expanded(&ctx, JID), "no click yet: the status row starts collapsed");
    }

    #[test]
    fn toggling_the_status_row_expands_then_collapses() {
        let ctx = eframe::egui::Context::default();
        toggle_hours_expanded(&ctx, JID);
        assert!(hours_expanded(&ctx, JID), "one click reveals the week's hours");
        toggle_hours_expanded(&ctx, JID);
        assert!(!hours_expanded(&ctx, JID), "a second click hides them again");
    }

    #[test]
    fn expansion_is_per_business() {
        let ctx = eframe::egui::Context::default();
        toggle_hours_expanded(&ctx, JID);
        assert!(hours_expanded(&ctx, JID));
        assert!(!hours_expanded(&ctx, OTHER), "another business keeps its own state");
    }

    #[test]
    fn the_chevron_points_down_collapsed_and_up_expanded() {
        assert_eq!(hours_chevron(false), Icon::ChevronDown, "collapsed: expand_more");
        assert_eq!(hours_chevron(true), Icon::ChevronUp, "expanded: expand_less");
    }
}
