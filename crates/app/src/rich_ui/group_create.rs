//! The new-group flow: two pages inside the new-chat panel
//! (the participant picker, then the group-info page), plus
//! the panel's post-draw action application for them. The
//! flow lives in the panel, never in a centered dialog and
//! never in the conversation's popup pass, so its entry
//! points work with no conversation open. (The flow used to
//! be a centered modal armed by a flag that only the
//! conversation popup pass rendered: from the new-chat
//! picker, with no chat open, "New group" dead-ended on the
//! plain chat list.)
//!
//! Free functions over the app state, per MODULES.md rule
//! 3; the panel in `menus` and the entry points elsewhere
//! call in here.

use eframe::egui::{self, RichText, Vec2};

use crate::theme::{rgb, SP_1, SP_2, SP_3};

/// Drops the new-group draft (name, picked participants,
/// picker search, inline error): the flow's pages read only
/// this state, so a draft never survives the panel closing
/// or the flow being re-entered.
pub(crate) fn reset_group_draft(app: &mut crate::state::App) {
    app.panels.groups.create_name.clear();
    app.panels.groups.create_participants.clear();
    app.panels.groups.create_search.clear();
    app.panels.groups.create_error = None;
}

/// Opens the new-group flow on its first page, the
/// participant picker, inside the new-chat panel: the panel
/// is shell-drawn, so the flow works with no conversation
/// open. Every entry (the picker's New group row, the New
/// group shortcut, the chat list kebab) starts from a fresh
/// draft.
pub(crate) fn start_new_group(app: &mut crate::state::App) {
    reset_group_draft(app);
    // The group flow takes over the shared new-chat state:
    // abandon any lookup or save the step being left had in
    // flight, so its late outcome cannot act on the panel
    // (a resolved lookup would open the found chat over the
    // picker and discard the draft being started).
    app.panels.new_chat.clear_lookup_state();
    app.panels.new_chat.saving = None;
    app.panels.new_chat.open = true;
    app.panels.new_chat.step = crate::state::NewChatStep::GroupParticipants;
}

/// Whether two picker contacts are the same participant:
/// the full identity (chat, JID, name, phone), never the
/// (name, phone) pair alone, which two distinct contacts
/// can share (the same name and no known number, reached
/// through different chats or JIDs).
pub(crate) fn same_participant(
    a: &crate::state::NewChatContact,
    b: &crate::state::NewChatContact,
) -> bool {
    a.chat_id == b.chat_id && a.jid == b.jid && a.name == b.name && a.phone == b.phone
}

/// Toggles one contact in the group draft's participant
/// selection, keyed on the full participant identity.
pub(crate) fn toggle_participant(
    app: &mut crate::state::App,
    contact: &crate::state::NewChatContact,
) {
    let selected = &mut app.panels.groups.create_participants;
    if let Some(pos) = selected.iter().position(|c| same_participant(c, contact)) {
        selected.remove(pos);
    } else {
        selected.push(contact.clone());
    }
}

/// The addresses the create sends for the picked
/// participants: each one's phone number when known (the
/// backend normalises numbers and JIDs alike), else the
/// person's own JID. A display name is not an address the
/// backend can parse, so it goes out only for a contact
/// with neither (a demo roster entry), which is all the
/// demo create has ever carried.
pub(crate) fn participant_addresses(participants: &[crate::state::NewChatContact]) -> Vec<String> {
    participants
        .iter()
        .map(|c| {
            if !c.phone.trim().is_empty() {
                c.phone.clone()
            } else if !c.jid.trim().is_empty() {
                c.jid.clone()
            } else {
                c.name.clone()
            }
        })
        .collect()
}

/// Applies the new-chat panel's post-draw actions for the
/// group flow and for Back, in the panel's own order: the
/// participants page's next, the info page's create, then
/// one level of Back (the group-info page returns to the
/// participant picker with the draft intact; leaving the
/// participant picker abandons the draft; any other
/// sub-step returns to the picker and abandons what it
/// started, so a late lookup or save outcome cannot move
/// the panel after the user left the step).
pub(crate) fn apply_panel_actions(
    app: &mut crate::state::App,
    step: crate::state::NewChatStep,
    back: bool,
    group_next: bool,
    group_create: bool,
) {
    if group_next {
        app.panels.new_chat.step = crate::state::NewChatStep::GroupInfo;
    }
    if group_create && app.do_create_group() {
        // A failed create returns false and the group-info
        // page stays open with the error inline.
        app.close_new_chat();
    }
    if back {
        match step {
            crate::state::NewChatStep::GroupInfo => {
                app.panels.new_chat.step = crate::state::NewChatStep::GroupParticipants;
            }
            crate::state::NewChatStep::GroupParticipants => {
                reset_group_draft(app);
                app.panels.new_chat.step = crate::state::NewChatStep::Picker;
            }
            _ => {
                app.panels.new_chat.step = crate::state::NewChatStep::Picker;
                app.panels.new_chat.checking = None;
                app.panels.new_chat.saving = None;
                app.panels.new_chat.not_found = None;
                app.panels.new_chat.error = None;
                app.panels.new_chat.save_error = None;
            }
        }
    }
}

/// The new-group flow's first page, the native
/// construction: a search field, the picked participants
/// as removable chips, and the contact list in alphabetical
/// sections with a checkbox on every row. The accent next
/// button sits at the panel's bottom right once at least
/// one participant is picked, and reports through
/// `go_next`.
pub(crate) fn draw_participants_page(
    app: &mut crate::state::App,
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    go_next: &mut bool,
) {
    // The footer is laid out first (bottom-up) so the list
    // above it gets the remaining height.
    ui.with_layout(egui::Layout::bottom_up(egui::Align::RIGHT), |ui| {
        if !app.panels.groups.create_participants.is_empty() {
            ui.add_space(SP_2);
            if action_button(ui, t, crate::icons::Icon::ChevronRight) {
                *go_next = true;
            }
        }
        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.set_width(ui.available_width());
            crate::widgets::search_pill(
                ui,
                t,
                egui::Id::unique("new_group_search"),
                &crate::i18n::t("chats.search_name_number_username"),
                &mut app.panels.groups.create_search,
            );
            if !app.panels.groups.create_participants.is_empty() {
                ui.add_space(SP_2);
                // Photos resolve up front, like the list's:
                // the resolver needs the app mutably, so the
                // picks are cloned out of it first.
                let picked = app.panels.groups.create_participants.clone();
                let photos: Vec<Option<egui::TextureId>> = picked
                    .iter()
                    .map(|contact| app.new_chat_contact_photo(ui.ctx(), contact))
                    .collect();
                let mut remove: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, contact) in picked.iter().enumerate() {
                        if participant_chip(ui, t, contact, photos[i]) {
                            remove = Some(i);
                        }
                    }
                });
                if let Some(i) = remove {
                    app.panels.groups.create_participants.remove(i);
                }
            }
            draw_participant_list(app, ui, t);
        });
    });
}

/// The participant picker's contact list: the new-chat
/// picker's merged contacts under the page's own search,
/// in alphabetical sections, each row carrying its pick
/// checkbox. An empty result paints the same no-contacts
/// line the picker paints.
fn draw_participant_list(app: &mut crate::state::App, ui: &mut egui::Ui, t: core::theme::Tokens) {
    app.ensure_picker_abouts();
    let contacts = crate::live::filter_new_chat_contacts(
        &app.new_chat_contacts(),
        &app.panels.groups.create_search,
    );
    if contacts.is_empty() {
        ui.add_space(SP_2);
        ui.label(
            RichText::new(crate::i18n::t("chats.no_contacts")).size(13.0).color(rgb(t.text_faint)),
        );
        ui.add_space(SP_1);
        return;
    }
    // Photos resolve up front, like the picker's: the
    // resolver needs the app mutably.
    let photos: Vec<Option<egui::TextureId>> =
        contacts.iter().map(|contact| app.new_chat_contact_photo(ui.ctx(), contact)).collect();
    egui::ScrollArea::vertical().id_salt("new_group_contacts").show(ui, |ui| {
        let mut section: Option<char> = None;
        for (contact, photo) in contacts.iter().zip(photos.iter()) {
            let key = super::menus::new_chat_section_key(&contact.name);
            if section != Some(key) {
                section = Some(key);
                ui.add_space(SP_2);
                ui.label(RichText::new(key.to_string()).size(13.0).color(rgb(t.text_secondary)));
                ui.add_space(SP_1);
            }
            let selected =
                app.panels.groups.create_participants.iter().any(|c| same_participant(c, contact));
            if contact_row(ui, t, contact, *photo, selected) {
                toggle_participant(app, contact);
            }
        }
    });
}

/// The new-group flow's second page, the native
/// construction: the group photo circle, the name field,
/// the picked participants, and the accent create button
/// at the panel's bottom right, reporting through
/// `create`. A failed create keeps the page open with the
/// error inline (see App::do_create_group).
pub(crate) fn draw_info_page(
    app: &mut crate::state::App,
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    create: &mut bool,
) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::RIGHT), |ui| {
        ui.add_space(SP_2);
        if action_button(ui, t, crate::icons::Icon::Check) {
            *create = true;
        }
        // The content scrolls under the pinned create
        // button: the photo circle, the subject field, and
        // one row per participant are taller than a short
        // panel, and unscrolled they clip with no way to
        // reach the lower rows.
        egui::ScrollArea::vertical().id_salt("new_group_info").show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_info_content(app, ui, t);
        });
    });
}

/// One contact row of the group participant picker: the
/// new-chat picker's row (photo or initials avatar, then
/// the name), plus the selection checkbox at the right
/// edge: an accent disc with a check when the contact is
/// picked, an empty ring when it is not. Returns true when
/// clicked (a click toggles the pick).
fn contact_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    contact: &crate::state::NewChatContact,
    photo: Option<egui::TextureId>,
    selected: bool,
) -> bool {
    let row = crate::widgets::list_row_std(
        ui,
        t,
        ("new_group_contact", contact.name.clone(), contact.phone.clone()),
        selected,
        egui::Sense::click(),
    );
    if let Some(tex) = photo {
        crate::widgets::paint_photo_avatar(ui.painter(), row.avatar_center(), 25.0, tex);
    } else {
        crate::widgets::paint_avatar(
            ui.painter(),
            row.avatar_center(),
            25.0,
            &contact.name,
            false,
            super::menus::new_chat_seed(&contact.name, &contact.phone),
        );
    }
    crate::widgets::paint_row_title(
        ui,
        &row,
        &contact.name,
        crate::theme::medium(17.0),
        rgb(t.text_primary),
        row.rect.width() - 86.0,
    );
    if !contact.about.is_empty() {
        crate::widgets::paint_row_snippet(
            ui,
            &row,
            &contact.about,
            egui::FontId::proportional(14.0),
            rgb(t.text_secondary),
            row.rect.right() - 52.0,
        );
    }
    let center = egui::pos2(row.rect.right() - 26.0, row.rect.center().y);
    if selected {
        ui.painter().circle_filled(center, 11.0, rgb(t.accent));
        crate::icons::draw(
            ui.painter(),
            crate::icons::Icon::Check,
            center,
            crate::icons::SIZE_ROW,
            rgb(t.on_accent()),
            rgb(t.accent),
        );
    } else {
        ui.painter().circle_stroke(center, 11.0, egui::Stroke::new(1.5, rgb(t.text_faint)));
    }
    row.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One picked participant's chip on the participant
/// picker: the contact's photo (or initials avatar), the
/// name, and a trailing x, on a pill. Returns true when
/// the x is clicked (the pick is removed).
fn participant_chip(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    contact: &crate::state::NewChatContact,
    photo: Option<egui::TextureId>,
) -> bool {
    let mut remove = false;
    egui::Frame::new()
        .fill(rgb(t.bg_panel_alt))
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
                if let Some(tex) = photo {
                    crate::widgets::paint_photo_avatar(ui.painter(), rect.center(), 12.0, tex);
                } else {
                    crate::widgets::paint_avatar(
                        ui.painter(),
                        rect.center(),
                        12.0,
                        &contact.name,
                        false,
                        super::menus::new_chat_seed(&contact.name, &contact.phone),
                    );
                }
                ui.label(RichText::new(&contact.name).size(13.0).color(rgb(t.text_primary)));
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::click());
                crate::icons::draw(
                    ui.painter(),
                    crate::icons::Icon::X,
                    rect.center(),
                    crate::icons::SIZE_BADGE,
                    rgb(t.text_secondary),
                    rgb(t.bg_panel_alt),
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    remove = true;
                }
            });
        });
    remove
}

/// The group subject field, the native anatomy: frameless
/// text over a baseline rule instead of a boxed field, the
/// rule faint at rest and in the accent at full weight
/// while the field has keyboard focus.
fn subject_field(ui: &mut egui::Ui, t: core::theme::Tokens, value: &mut String, hint: &str) {
    let width = ui.available_width();
    let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(2, 8));
    let shown = frame.show(ui, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .frame(egui::Frame::NONE)
                .hint_text(hint)
                .desired_width((width - 4.0).max(0.0)),
        )
    });
    let rect = shown.response.rect;
    let y = rect.bottom() + 1.0;
    let (color, weight) =
        if shown.inner.has_focus() { (rgb(t.accent), 2.0) } else { (rgb(t.text_faint), 1.0) };
    ui.painter().hline(rect.x_range(), y, egui::Stroke::new(weight, color));
}

/// One picked participant's row on the group-info page:
/// the photo (or initials avatar) and the name, display
/// only. Painted on a fixed-height row rect (a centered
/// horizontal layout would reserve the whole remaining
/// height of the page and strand the row in its middle).
fn participant_row(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    contact: &crate::state::NewChatContact,
    photo: Option<egui::TextureId>,
) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), egui::Sense::hover());
    let center = egui::pos2(rect.left() + 20.0, rect.center().y);
    if let Some(tex) = photo {
        crate::widgets::paint_photo_avatar(ui.painter(), center, 20.0, tex);
    } else {
        crate::widgets::paint_avatar(
            ui.painter(),
            center,
            20.0,
            &contact.name,
            false,
            super::menus::new_chat_seed(&contact.name, &contact.phone),
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 52.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &contact.name,
        crate::theme::medium(15.0),
        rgb(t.text_primary),
    );
}

/// The group flow's circular accent action button (the
/// native next / create affordance): a 48 px accent disc
/// with a light glyph, painted like the portrait FAB.
/// Returns true when clicked.
fn action_button(ui: &mut egui::Ui, t: core::theme::Tokens, icon: crate::icons::Icon) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(48.0), egui::Sense::click());
    ui.painter().circle_filled(rect.center(), 24.0, rgb(t.accent));
    crate::icons::draw(
        ui.painter(),
        icon,
        rect.center(),
        // Derived scale: half the 48 px hit box, the FAB's
        // own proportion.
        24.0,
        rgb(t.on_accent()),
        rgb(t.accent),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The group-info page's content: the photo circle, the
/// subject field, and the picked participants as rows.
/// Drawn inside the page's scroll area (see draw_info_page).
fn draw_info_content(app: &mut crate::state::App, ui: &mut egui::Ui, t: core::theme::Tokens) {
    // The photo circle: the group's avatar
    // placeholder with the camera affordance, the
    // native page's centrepiece. (Picking a real
    // photo is not wired in this client yet; the
    // circle is the honest placeholder, not a
    // control that pretends to work.)
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(120.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 60.0, rgb(t.bg_panel_alt));
        crate::icons::draw(
            ui.painter(),
            crate::icons::Icon::PhotoCamera,
            rect.center(),
            crate::icons::SIZE_LARGE,
            rgb(t.text_secondary),
            rgb(t.bg_panel_alt),
        );
    });
    ui.add_space(SP_3);
    subject_field(ui, t, &mut app.panels.groups.create_name, &crate::i18n::t("groups.name_label"));
    if !app.session.live_mode {
        ui.add_space(SP_1);
        ui.label(
            RichText::new(crate::i18n::t("groups.demo_note")).size(10.0).color(rgb(t.text_faint)),
        );
    }
    if let Some(error) = &app.panels.groups.create_error {
        ui.add_space(SP_1);
        ui.label(RichText::new(error.clone()).size(12.0).color(rgb(t.danger)));
    }
    let count = app.panels.groups.create_participants.len();
    if count > 0 {
        ui.add_space(SP_3);
        let count_label = if count == 1 {
            crate::i18n::t("groups.participant_one")
        } else {
            crate::i18n::tf("groups.participants_count", "count", &count.to_string())
        };
        ui.label(RichText::new(count_label).size(12.0).color(rgb(t.text_secondary)));
        // The picked participants as rows (avatar
        // and name), the native listing; picking and
        // unpicking live on the participants page.
        // (Cloned out of the app first: the photo
        // resolver needs the app mutably.)
        let picked = app.panels.groups.create_participants.clone();
        let photos: Vec<Option<egui::TextureId>> =
            picked.iter().map(|contact| app.new_chat_contact_photo(ui.ctx(), contact)).collect();
        for (contact, photo) in picked.iter().zip(photos.iter()) {
            ui.add_space(SP_1);
            participant_row(ui, t, contact, *photo);
        }
    }
}
