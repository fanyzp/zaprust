//! Contact identity and blocklist event handlers for the
//! profile event family: the fetched public identity, the
//! username lookup outcomes, and the server blocklist
//! adoption, split out of `super::try_apply`.

use super::*;

/// A contact's fetched public identity landed.
pub(super) fn apply_contact_info(
    app: &mut App,
    chat_jid: String,
    info: Option<backend::ContactUserInfo>,
) {
    // The profile panel reads the contact's
    // username (and the identity's About, when it
    // carries one) from this cache. A certified
    // name in the identity is a roster fact like
    // the verified-name query's answer, so it
    // lands in the same book.
    if let Some(info) = info {
        if let Some(about) = &info.about {
            app.session.contact_about.insert(chat_jid.clone(), about.clone());
        }
        if let Some(name) = &info.verified_name {
            if let Some(session) = &mut app.session.live {
                session.verified_checked.insert(chat_jid.clone());
                if session.verified_names.get(&chat_jid) != Some(name) {
                    session.verified_names.insert(chat_jid.clone(), name.clone());
                    session.note_roster_change();
                }
            }
        }
        app.session.contact_info.insert(chat_jid, info);
    }
}

/// A contact identity fetch failed.
pub(super) fn apply_contact_info_failed(app: &mut App, chat_jid: &str) {
    // Nothing was learned: release the fetch-once
    // mark so a later opening of the panel asks
    // again instead of staying silent all session.
    app.session.contact_info_requested.remove(chat_jid);
}

/// A username lookup answered that no account uses the
/// handle.
pub(super) fn apply_username_not_found(app: &mut App, username: String) {
    // The outcome releases the in-flight slot it names,
    // even when the picker has closed since: the worker
    // has finished either way, and a stranded slot would
    // refuse every later lookup.
    if app.session.username_lookup_in_flight.as_deref() == Some(username.as_str()) {
        app.session.username_lookup_in_flight = None;
    }
    // Only the dialog's own outstanding username
    // check moves, like the number outcomes.
    if app.panels.new_chat.username_checking.as_deref() == Some(username.as_str()) {
        app.panels.new_chat.username_checking = None;
        app.panels.new_chat.username_not_found = Some(username);
        app.panels.new_chat.username_error = None;
    }
}

/// A username lookup answered that the account withholds
/// its identity behind its username key.
pub(super) fn apply_username_key_required(
    app: &mut App,
    username: String,
    server_username: Option<String>,
) {
    // The outcome releases the in-flight slot it names,
    // even when the picker has closed since (see
    // `apply_username_not_found`).
    if app.session.username_lookup_in_flight.as_deref() == Some(username.as_str()) {
        app.session.username_lookup_in_flight = None;
    }
    if app.panels.new_chat.username_checking.as_deref() == Some(username.as_str()) {
        app.panels.new_chat.username_checking = None;
        app.panels.new_chat.username_key_required = Some(server_username.unwrap_or(username));
        app.panels.new_chat.username_error = None;
    }
}

/// A username lookup itself failed.
pub(super) fn apply_username_lookup_failed(app: &mut App, username: String, message: String) {
    // The outcome releases the in-flight slot it names,
    // even when the picker has closed since (see
    // `apply_username_not_found`).
    if app.session.username_lookup_in_flight.as_deref() == Some(username.as_str()) {
        app.session.username_lookup_in_flight = None;
    }
    if app.panels.new_chat.username_checking.as_deref() == Some(username.as_str()) {
        app.panels.new_chat.username_checking = None;
        app.panels.new_chat.username_error = Some(message);
    }
}

/// The server's blocklist landed.
pub(super) fn apply_blocklist(app: &mut App, jids: Vec<String>) {
    // The server's list is the source of truth for
    // blocks: adopt it wholesale, replacing the
    // persisted copy that covered the time before
    // this fetch landed. Chat ids are JID hashes, so
    // the adoption needs no chat list. The adopted
    // set is written through to the persisted copy
    // (the encrypted archive store, privacy audit
    // A6), so the stored truth is the server's, not
    // merely the last local toggle's.
    app.session.blocked_chats = jids.iter().map(|j| jid_id(j)).collect();
    app.persist_blocked_chats();
    // A pending toggle this list confirms is settled
    // here, and only here does its success get
    // announced: at click time nothing was claimed.
    let confirmed: Vec<u64> = app
        .conversation
        .pending_blocks
        .keys()
        .filter(|id| {
            // The toggle's intent was the opposite of
            // the state it replaced: it is confirmed
            // when the adopted set now holds the chat
            // exactly when the toggle blocked it.
            let was_blocked = app.conversation.pending_blocks[*id];
            app.session.blocked_chats.contains(id) != was_blocked
        })
        .copied()
        .collect();
    for chat_id in confirmed {
        app.conversation.pending_blocks.remove(&chat_id);
        app.shell.notice = Some(Notice::info(if app.session.blocked_chats.contains(&chat_id) {
            "Contact blocked.".to_owned()
        } else {
            "Contact unblocked.".to_owned()
        }));
    }
}
