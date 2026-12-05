//! Profile and identity event handlers: own and business profiles, contacts, presence, avatars, labels, quick replies.

use super::*;
use crate::state::App;

mod contact_remove;
mod identity;

/// Routes a number lookup's resolution to the surface
/// that owns the check: the new-chat dialog (its answer
/// opens the conversation) or the Calls dial sheet (its
/// answer starts the call). Only a surface still standing
/// acts on the answer: a lookup the user cancelled while
/// it was in flight does not yank them anywhere.
fn apply_lookup_resolved(app: &mut App, chat: backend::LiveChat, alt_jid: Option<String>) {
    // The success outcome is correlated with its request like
    // the failure outcomes below: it answers only the surface
    // whose outstanding check names the number this resolution
    // is for. A slow success for a number the user has since
    // replaced must not open the old number's chat.
    if app.panels.new_chat.open {
        let outstanding = app.panels.new_chat.checking.clone();
        if outstanding.is_some_and(|phone| lookup_matches(&phone, &chat, alt_jid.as_deref())) {
            app.apply_contact_resolved(chat, alt_jid);
        } else if app.session.username_lookup_in_flight.is_some() {
            // A username lookup's success carries no input
            // back (the event names only the resolved chat),
            // so it is correlated through the session's
            // in-flight slot: the success answers the lookup
            // only while the slot names the very handle the
            // dialog is still checking. Any other success
            // while a lookup is in flight is that lookup's
            // stale answer (the dialog has moved on, or was
            // closed and reopened): it frees the slot and
            // opens nothing.
            let in_flight = app.session.username_lookup_in_flight.take();
            if in_flight.is_some() && in_flight == app.panels.new_chat.username_checking {
                app.apply_contact_resolved(chat, alt_jid);
            }
        }
    } else if let Some(phone) = app.calls.dial.checking.clone() {
        if lookup_matches(&phone, &chat, alt_jid.as_deref()) {
            app.apply_call_dial_resolved(chat, alt_jid);
        } else {
            // No standing check answers this success: if a
            // username lookup is in flight, this is its
            // stale answer landing after the dialog closed;
            // free the slot so a later lookup can start.
            app.session.username_lookup_in_flight = None;
        }
    } else {
        app.session.username_lookup_in_flight = None;
    }
}

/// Whether a resolved chat is the answer to the lookup of
/// `phone`: either of the chat's identity forms (its own JID or
/// the alternate the backend reported) must name the checked
/// number. The comparison runs on digit strings, so the typed
/// formatting never matters.
fn lookup_matches(phone: &str, chat: &backend::LiveChat, alt_jid: Option<&str>) -> bool {
    let Some(want) = backend::phone_digits(phone) else {
        return false;
    };
    std::iter::once(chat.jid.as_str()).chain(alt_jid).any(|jid| {
        let user = jid.split(['@', ':']).next().unwrap_or("");
        !user.is_empty() && user.chars().filter(char::is_ascii_digit).collect::<String>() == want
    })
}

/// Routes a not-on-WhatsApp answer to the surface whose
/// outstanding check it answers (section 23): a stale
/// outcome for an input the user has since replaced is
/// ignored by both surfaces.
fn apply_lookup_not_found(app: &mut App, phone: String) {
    if app.panels.new_chat.checking.as_deref() == Some(phone.as_str()) {
        app.panels.new_chat.checking = None;
        app.panels.new_chat.not_found = Some(phone);
        app.panels.new_chat.error = None;
    } else if app.calls.dial.checking.as_deref() == Some(phone.as_str()) {
        app.apply_call_dial_not_found(phone);
    }
}

/// Routes a failed lookup to the surface whose outstanding
/// check it answers, under the same staleness rule as the
/// not-found answer.
fn apply_lookup_failed(app: &mut App, phone: String, message: String) {
    if app.panels.new_chat.checking.as_deref() == Some(phone.as_str()) {
        app.panels.new_chat.checking = None;
        app.panels.new_chat.error = Some(message);
    } else if app.calls.dial.checking.as_deref() == Some(phone.as_str()) {
        app.apply_call_dial_failed(message);
    }
}
/// Applies one event of this family to the app. Returns the
/// event back when it belongs to another family; the sets are
/// disjoint and together cover every `BackendEvent` variant
/// (see `super::App::apply_event`).
pub(super) fn try_apply(
    app: &mut App,
    ctx: &egui::Context,
    event: BackendEvent,
) -> Option<BackendEvent> {
    match event {
        BackendEvent::PrivacyState(map) => {
            app.apply_privacy_state(map);
        }
        BackendEvent::SavedContacts { contacts } => {
            // The backend reports the saved set whole, so
            // the session's copy is replaced, never merged:
            // a contact the book dropped must leave the
            // status audience and the people pickers too.
            // The form map is rebuilt from the same report:
            // each contact's canonical JID maps to itself
            // and each alternate form maps to the canonical
            // JID, so a list entry recorded in any known
            // form resolves to the one canonical person key.
            let mut healed_list: Option<Vec<String>> = None;
            if let Some(session) = &mut app.session.live {
                let mut saved_contacts = std::collections::HashMap::new();
                let mut saved_contact_forms = std::collections::HashMap::new();
                for contact in contacts {
                    saved_contact_forms.insert(contact.jid.clone(), contact.jid.clone());
                    for alt_jid in &contact.alt_jids {
                        saved_contact_forms.insert(alt_jid.clone(), contact.jid.clone());
                    }
                    saved_contacts.insert(contact.jid, contact.name);
                }
                // A re-point retires the person's previous
                // form: it leaves the new form map while the
                // person's stable alternate form persists
                // under the new canonical key. Successive
                // reports are the only place that continuity
                // is visible, so the retirements are learned
                // here, before the old map is replaced, at
                // entry granularity (see retired_follows):
                // a form can also change hands inside the
                // one step, re-saved under a new contact
                // while its old owner moves, and that follow
                // is learned the same way. A form the new
                // report knows again stops being retired:
                // the current map is the authority for it
                // from then on. The same comparison marks
                // the forms that changed hands from an
                // owner who left the saved set entirely
                // (see orphaned_forms): no follow exists
                // for those, and the heal below drops the
                // entries naming them. A form a fresh
                // follow claims is spoken for by its old
                // owner's move, so any older orphan mark
                // on it clears; a mark also clears when the
                // form leaves the new form map. Every edge
                // this report learns is stamped with the
                // session's report step, which advances
                // once per report: whether a follow was
                // learned with the move a heal is following
                // or in a later report than it is exactly
                // what the heal walk needs to tell a
                // handoff inside one step from a second
                // move across steps (see
                // resolve_stored_jid_follow_first), and
                // the stamp is the only place that ordering
                // survives.
                session.saved_contacts_report_step =
                    session.saved_contacts_report_step.wrapping_add(1);
                let report_step = session.saved_contacts_report_step;
                let follows = retired_follows(&session.saved_contact_forms, &saved_contact_forms);
                let orphans = orphaned_forms(&session.saved_contact_forms, &saved_contact_forms);
                session
                    .retired_contact_forms
                    .retain(|form, _| !saved_contact_forms.contains_key(form));
                session.retired_contact_forms.extend(
                    follows.into_iter().map(|(form, target)| (form, (target, report_step))),
                );
                let retired = &session.retired_contact_forms;
                session.orphaned_contact_forms.retain(|form| {
                    saved_contact_forms.contains_key(form) && !retired.contains_key(form)
                });
                session.orphaned_contact_forms.extend(orphans);
                session.saved_contacts = saved_contacts;
                session.saved_contact_forms = saved_contact_forms;
                // The name directory learns the pairings
                // this report carries:
                // names seeded under one form before the
                // pairing was known are copied under the
                // person's other form, so mentions resolve
                // under either form from this report on.
                let name_pairs: Vec<(String, String)> = session
                    .names
                    .iter()
                    .flat_map(|(jid, name)| {
                        session
                            .counterpart_jids(jid)
                            .into_iter()
                            .map(|form| (form, name.clone()))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                for (form, name) in name_pairs {
                    session.names.entry(form).or_insert(name);
                }
                // The stored status privacy list is healed
                // entry by entry (see heal_stored_entry):
                // an entry naming a retired form follows
                // the person to their new canonical key, or
                // the exception (or the share_with choice)
                // it records silently stops naming that
                // person: in except mode they would receive
                // the status at their new number, against
                // the explicit pick. An entry whose person
                // left the saved set while their form
                // passed to a different identified person
                // drops out: it names nobody now, and
                // leaving it in would retarget it to the
                // form's new holder. Entries the new report
                // still knows, with no retirement learned
                // for them, are left exactly as recorded,
                // so a report that teaches nothing rewrites
                // nothing.
                let mut any_followed = false;
                let mut followed: Vec<String> = Vec::new();
                for jid in &app.panels.updates.status_privacy_list {
                    if let Some(resolved) = session.heal_stored_entry(jid) {
                        any_followed |= resolved != *jid;
                        followed.push(resolved);
                    }
                }
                if any_followed {
                    // A follow can land two entries on the
                    // person they both name (the old form
                    // and the new one were both recorded):
                    // the healed list names each person
                    // once.
                    let mut seen = std::collections::HashSet::new();
                    followed.retain(|jid| seen.insert(jid.clone()));
                }
                if followed != app.panels.updates.status_privacy_list {
                    healed_list = Some(followed);
                }
            }
            if let Some(list) = healed_list {
                // The stored list followed a contact across
                // their number change: the mirror moves, and
                // the account record is re-sent so it heals
                // on the account too, not only here (the
                // phone and other devices read the record).
                // A report landing is a data change, not a
                // viewing, so this dispatch does not cross
                // the discipline the privacy editors keep:
                // nothing is ever sent for merely opening an
                // editor.
                app.panels.updates.status_privacy_list = list.clone();
                // In contacts mode the re-send is held:
                // the command keeps the record's stored
                // list by design in that mode, so the
                // healed list cannot land there (see
                // apply_privacy_state for the read-back
                // loop the discarded write would feed).
                // The mirror has already followed above;
                // the healed list reaches the record with
                // the next list-mode write.
                if app.session.live_mode && app.panels.updates.status_privacy_mode != "contacts" {
                    app.send_backend(BackendCommand::SetStatusPrivacy {
                        mode: app.panels.updates.status_privacy_mode.clone(),
                        jids: list,
                    });
                }
            }
        }
        BackendEvent::OwnProfile(profile) => {
            app.apply_own_profile(profile);
        }
        BackendEvent::OwnProfileSaveFailed { message } => {
            app.apply_own_profile_save_failed(message);
        }
        BackendEvent::LabelEdited { label_id, name, color, predefined_id, deleted } => {
            app.apply_label_edited(label_id, name, color, predefined_id, deleted);
        }
        BackendEvent::ChatLabelChanged { label_id, chat_jid, labeled } => {
            app.apply_chat_label_changed(label_id, chat_jid, labeled);
        }
        BackendEvent::MessageLabelChanged { label_id, chat_jid, message_id, labeled } => {
            app.apply_message_label_changed(label_id, chat_jid, message_id, labeled);
        }
        BackendEvent::LabelActionFailed { action, message } => {
            app.apply_label_action_failed(action, message);
        }
        BackendEvent::LabelDeleted { label_id } => {
            app.apply_label_deleted(label_id);
        }
        BackendEvent::LabelDeleteFailed { message, .. } => {
            app.apply_label_delete_failed(message);
        }
        BackendEvent::QuickReplyEdited { id, shortcut, message, keywords, count, deleted } => {
            app.apply_quick_reply_edited(
                backend::LiveQuickReply { id, shortcut, message, keywords, count },
                deleted,
            );
        }
        BackendEvent::QuickReplyFailed { id, message } => {
            app.apply_quick_reply_failed(id, message);
        }
        BackendEvent::QuickReplyDeleted { id } => {
            app.apply_quick_reply_deleted(id);
        }
        BackendEvent::QuickReplyDeleteFailed { message, .. } => {
            app.apply_quick_reply_delete_failed(message);
        }
        BackendEvent::BusinessProfileFetched { chat_jid, profile } => {
            app.apply_business_profile_fetched(chat_jid, profile);
        }
        BackendEvent::ContactAbout { chat_jid, about } => {
            // The profile panel reads About only from this
            // cache in live mode, never from the presence
            // subtitle.
            app.session.contact_about.insert(chat_jid, about);
        }
        BackendEvent::ContactsAbout { abouts } => {
            // The pickers' bulk About answer joins the same
            // session cache the profile panel reads, so a
            // contact answered here is never re-asked there:
            // the answered JIDs join the dock's fetch-once
            // set too, spelled as the answer names them.
            for (jid, about) in abouts {
                app.session.contact_about_requested.insert(jid.clone());
                app.session.contact_about.insert(jid, about);
            }
        }
        BackendEvent::ContactsAboutFailed { .. } => {
            // Nothing is known about the requested contacts;
            // their bulk fetch-once marks stand in the
            // picker's own set, so the pickers do not re-ask
            // on every frame (the session cache's ask-once
            // doctrine, the single fetch's shape). The
            // profile dock's set is untouched, so the dock
            // still asks for each contact on its own.
        }
        BackendEvent::ContactInfo { chat_jid, info } => {
            identity::apply_contact_info(app, chat_jid, info);
        }
        BackendEvent::ContactInfoFailed { chat_jid, .. } => {
            identity::apply_contact_info_failed(app, &chat_jid);
        }
        BackendEvent::BusinessProfileFetchFailed { chat_jid, message } => {
            app.apply_business_profile_fetch_failed(chat_jid, message);
        }
        BackendEvent::CatalogFetched { chat_jid, products, after_cursor } => {
            app.apply_catalog_fetched(chat_jid, products, after_cursor);
        }
        BackendEvent::CatalogFetchFailed { chat_jid, message } => {
            app.apply_catalog_fetch_failed(chat_jid, message);
        }
        BackendEvent::CollectionsFetched { chat_jid, collections } => {
            app.apply_collections_fetched(chat_jid, collections);
        }
        BackendEvent::CollectionsFetchFailed { chat_jid, message } => {
            app.apply_collections_fetch_failed(chat_jid, message);
        }
        BackendEvent::ProductImageBytes { url, bytes } => {
            app.apply_product_image_bytes(ctx, url, bytes);
        }
        BackendEvent::ProductImageFetchFailed { url } => {
            app.apply_product_image_fetch_failed(url);
        }
        BackendEvent::OrderDetailsFetched { chat_jid, order_id, order } => {
            app.apply_order_details_fetched(chat_jid, order_id, order);
        }
        BackendEvent::OrderDetailsFetchFailed { chat_jid, order_id, message } => {
            app.apply_order_details_fetch_failed(chat_jid, order_id, message);
        }
        BackendEvent::OwnBusinessProfileFetched { profile } => {
            app.apply_own_business_fetched(profile);
        }
        BackendEvent::OwnBusinessProfileFetchFailed { message } => {
            app.apply_own_business_fetch_failed(message);
        }
        BackendEvent::OwnBusinessProfileSaved => {
            app.apply_own_business_saved();
        }
        BackendEvent::OwnBusinessProfileSaveFailed { message } => {
            app.apply_own_business_save_failed(message);
        }
        BackendEvent::Blocklist(jids) => {
            identity::apply_blocklist(app, jids);
        }
        BackendEvent::VerifiedNameResult { jid, name } => {
            if let Some(session) = &mut app.session.live {
                session.verified_checked.insert(jid.clone());
                if let Some(name) = name {
                    // A verified name landing or changing is
                    // a roster change; the same name
                    // reported again is not.
                    if session.verified_names.get(&jid) != Some(&name) {
                        session.verified_names.insert(jid, name);
                        session.note_roster_change();
                    }
                }
            }
        }
        BackendEvent::AvatarBytes { jid, picture_id, bytes } => {
            // The request is answered: the in-flight mark
            // clears whatever the bytes turn out to be, or
            // every retry rule below it stays unreachable
            // for the whole session.
            if let Some(session) = &mut app.session.live {
                session.avatar_requested.remove(&jid);
            }
            // Persist first (the store is the launch seed),
            // then decode into the live texture cache. Bytes
            // that do not decode are dropped, never painted
            // and never stored as a picture.
            let now = i64::try_from(crate::state::now_unix()).unwrap_or(0);
            if let Some(tex) = crate::media::decode_photo(ctx, &bytes) {
                if let Some(session) = &mut app.session.live {
                    if let Some(store) = &session.store {
                        let _ = store.put_avatar(&jid, picture_id.as_deref(), Some(&bytes), now);
                    }
                    session.avatar_missing.remove(&jid);
                    session.put_avatar_bytes(jid.clone(), bytes);
                }
                app.media.live_avatar_textures.insert(jid, tex);
            }
        }
        BackendEvent::AvatarMissing { jid } => {
            let now = i64::try_from(crate::state::now_unix()).unwrap_or(0);
            if let Some(session) = &mut app.session.live {
                if let Some(store) = &session.store {
                    let _ = store.put_avatar(&jid, None, None, now);
                }
                // Answered: the in-flight mark clears, so
                // the negative's own 24-hour re-ask rule in
                // ensure_avatar can actually fire later.
                session.avatar_requested.remove(&jid);
                session.avatar_missing.insert(jid, now);
            }
        }
        BackendEvent::AvatarUnavailable { jid } => {
            // No answer arrived, so nothing is recorded as
            // a miss (and nothing is persisted): the
            // in-flight mark clears and an in-memory
            // timestamp backdated to five minutes before
            // the negative window ends rate-limits the
            // retry to once per five minutes of display
            // instead of once per paint.
            let now = i64::try_from(crate::state::now_unix()).unwrap_or(0);
            if let Some(session) = &mut app.session.live {
                session.avatar_requested.remove(&jid);
                session.avatar_missing.insert(jid, now - 86_400 + 300);
            }
        }
        BackendEvent::AvatarChanged { jid } => {
            // The wire says this identity's picture changed:
            // every cached form is stale. The next display
            // refetches through `ensure_avatar`.
            app.drop_avatar(&jid);
        }
        BackendEvent::ContactResolved { chat, alt_jid } => {
            apply_lookup_resolved(app, chat, alt_jid);
        }
        BackendEvent::ContactNotFound { phone } => {
            apply_lookup_not_found(app, phone);
        }
        BackendEvent::ContactLookupFailed { phone, message } => {
            apply_lookup_failed(app, phone, message);
        }
        BackendEvent::UsernameNotFound { username } => {
            identity::apply_username_not_found(app, username);
        }
        BackendEvent::UsernameKeyRequired { username, server_username } => {
            identity::apply_username_key_required(app, username, server_username);
        }
        BackendEvent::UsernameLookupFailed { username, message } => {
            identity::apply_username_lookup_failed(app, username, message);
        }
        BackendEvent::ContactSaved { phone, request_id } => {
            // Only the form's own outstanding save moves:
            // a landed save continues into the lookup that
            // opens the chat (see apply_contact_saved).
            app.apply_contact_saved(&phone, request_id);
        }
        BackendEvent::ContactSaveFailed { phone, message, request_id } => {
            contact_remove::apply_contact_save_failed(app, phone, message, request_id);
        }
        BackendEvent::ContactRemoved { phone, request_id } => {
            contact_remove::apply_contact_removed(app, phone, request_id);
        }
        BackendEvent::ContactRemoveFailed { phone, message, request_id } => {
            contact_remove::apply_contact_remove_failed(app, phone, message, request_id);
        }
        BackendEvent::TypingReceived { chat_jid, typing } => {
            let chat_id = jid_id(&chat_jid);
            if typing {
                app.session.live_typing.insert(chat_id, std::time::Instant::now());
            } else {
                app.session.live_typing.remove(&chat_id);
            }
        }
        BackendEvent::PresenceReceived { chat_jid, online, last_seen } => {
            // Only the watched chat's reports are stored;
            // the watch (see `sync_presence_watch`) owns the
            // entry's lifetime, so a report for a chat the
            // user already left cannot resurrect stale
            // presence there.
            let chat_id = jid_id(&chat_jid);
            if app.session.presence_watch.as_ref().is_some_and(|(id, _)| *id == chat_id) {
                app.session
                    .live_presence
                    .insert(chat_id, crate::state::ContactPresence { online, last_seen });
            }
        }
        BackendEvent::ChatRenamed { chat_jid, title, authoritative } => {
            app.apply_chat_renamed(&chat_jid, &title, authoritative);
        }
        BackendEvent::SenderNamed { sender_jid, name } => {
            app.apply_sender_named(&sender_jid, &name);
        }
        event => return Some(event),
    }
    None
}

#[cfg(test)]
mod link_previews_tests;
