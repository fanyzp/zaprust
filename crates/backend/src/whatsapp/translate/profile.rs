//! Identity and privacy translation: JID spellings, title
//! resolution and the privacy-settings map.

use crate::LiveChatKind;

/// Maps the library's privacy-settings response into our
/// category → value spelling map. Every category the library
/// returns is carried, including the ones the Privacy page has
/// no row for (`calladd`, `messages`, `defense`): silently
/// discarding fetched account state would lose settings the
/// account actually has. A category or value this build does
/// not know is carried under its wire spelling (the library's
/// `Other` fallback), so nothing the server sent is dropped.
pub(in super::super) fn privacy_map(
    resp: &whatsapp_rust::privacy_settings::PrivacySettingsResponse,
) -> std::collections::BTreeMap<String, String> {
    use whatsapp_rust::privacy_settings::{PrivacyCategory, PrivacyValue};
    let mut out = std::collections::BTreeMap::new();
    for setting in &resp.settings {
        let category = match &setting.category {
            PrivacyCategory::Last => "last",
            PrivacyCategory::Online => "online",
            PrivacyCategory::Profile => "profile",
            PrivacyCategory::Status => "status",
            PrivacyCategory::GroupAdd => "groupadd",
            PrivacyCategory::ReadReceipts => "readreceipts",
            PrivacyCategory::CallAdd => "calladd",
            PrivacyCategory::Messages => "messages",
            PrivacyCategory::DefenseMode => "defense",
            PrivacyCategory::Other(name) => name.as_str(),
        };
        let value = match &setting.value {
            PrivacyValue::All => "all",
            PrivacyValue::Contacts => "contacts",
            PrivacyValue::None => "none",
            PrivacyValue::ContactBlacklist => "contact_blacklist",
            PrivacyValue::MatchLastSeen => "match_last_seen",
            PrivacyValue::Known => "known",
            PrivacyValue::Off => "off",
            PrivacyValue::OnStandard => "on_standard",
            PrivacyValue::Other(v) => v.as_str(),
        };
        out.insert(category.to_owned(), value.to_owned());
    }
    out
}

/// Whether a display string is a raw identifier rather than a
/// name: nine or more characters, all digits. LIDs, phone numbers
/// and group ids all qualify; a person or group actually named
/// with a long digit string would be misread, which is accepted:
/// the cost is one unrenamed chat, never a wrong name.
pub(in super::super) fn is_raw_identifier(text: &str) -> bool {
    text.len() >= 9 && text.bytes().all(|b| b.is_ascii_digit())
}

/// The broadcast address WhatsApp delivers status posts under.
/// It is not a conversation: no chat row may ever be built from
/// it. Status posts are translated into `LiveStatus` values for
/// the Updates feed at this boundary (live arrivals in the
/// session's message handler, history payloads in
/// `translate_history_conversation`), never filed as a fake
/// direct chat titled "status" and never shelved in the chat
/// archive; history sync redelivers the ones the server still
/// holds at every link.
pub(in super::super) const STATUS_BROADCAST_JID: &str = "status@broadcast";

pub(in super::super) fn kind_of(jid: &str) -> LiveChatKind {
    if jid.ends_with("@g.us") {
        LiveChatKind::Group
    } else if jid.ends_with("@newsletter") {
        LiveChatKind::Channel
    } else if jid.ends_with("@broadcast") {
        // Broadcast lists (status@broadcast never reaches
        // here: it is filtered before classification).
        LiveChatKind::Broadcast
    } else {
        LiveChatKind::Dm
    }
}

pub(in super::super) fn user_part(jid: &str) -> String {
    bare_jid(jid).split('@').next().unwrap_or(jid).to_owned()
}

/// A JID with any device suffix removed: the wire spells a
/// person `user:device@server` when a specific device is
/// addressed, but identity (names, numbers, pairings) belongs
/// to the bare `user@server` form, so every display and
/// lookup path normalizes through here.
pub(in super::super) fn bare_jid(jid: &str) -> String {
    let (user, server) = match jid.split_once('@') {
        Some((user, server)) => (user, Some(server)),
        None => (jid, None),
    };
    let user = user.split(':').next().unwrap_or(user);
    match server {
        Some(server) => format!("{user}@{server}"),
        None => user.to_owned(),
    }
}

/// The masked form of a JID's user part, mirroring the app
/// member-row rule: the first three and last four digits with
/// the bullet separator, a `+` only for phone-number JIDs. This
/// is the last-resort display for a person or chat whose name
/// and number are not knowable: enough to tell rows apart,
/// never the raw identifier itself. A user part that is not
/// a long digit string is not a phone-like identifier and is
/// returned unchanged.
pub(in super::super) fn masked_user_part(jid: &str) -> String {
    let user = user_part(jid);
    if user.len() < 7 || !user.bytes().all(|b| b.is_ascii_digit()) {
        return user;
    }
    let masked = format!("{} ••• {}", &user[..3], &user[user.len() - 4..]);
    if jid.ends_with("@s.whatsapp.net") {
        format!("+{masked}")
    } else {
        masked
    }
}

/// Whether a display string is a server-masked phone number:
/// a `+`, then only digits and mask glyphs, with at least four
/// digits and at least three mask glyphs (the WhatsApp server
/// names an unsaved LID-era contact this way in history and
/// participant payloads: country code and the last two digits
/// visible, every middle digit replaced by one mask glyph).
/// The mask glyph varies by payload (bullet, bullet operator,
/// one dot leader, full block), so the shape is what is
/// recognised, never one codepoint. A string with a letter, a
/// space or any other character is not this shape: real names
/// are never eaten by the predicate.
pub(in super::super) fn is_masked_phone_title(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('+') else {
        return false;
    };
    let mut digits = 0usize;
    let mut masks = 0usize;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if matches!(c, '•' | '∙' | '․' | '·' | '●' | '∗' | '█') {
            masks += 1;
        } else {
            return false;
        }
    }
    digits >= 4 && masks >= 3
}

/// Whether a display string is a formatted phone number: a
/// `+` followed only by digits (the exact shape
/// `IdentityBook::phone_for` produces). Like the raw and
/// masked forms, it is a label for a person, not a name: a
/// chat titled by it is still unresolved and healable.
pub(in super::super) fn is_formatted_phone_title(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('+') else {
        return false;
    };
    rest.len() >= 7 && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a display string is a phone-number label in
/// either of its unresolved shapes: the server-masked form
/// or the formatted number. Both are labels for a person,
/// never a name.
pub(in super::super) fn is_phone_label(text: &str) -> bool {
    is_masked_phone_title(text) || is_formatted_phone_title(text)
}

/// Whether a chat title is still an unresolved placeholder for
/// the chat: the raw user part, its masked form, or (for a
/// direct chat) the server-masked phone form. The session
/// reports titles in any of those states for healing; a title
/// that advanced past them (a formatted phone, a name) is
/// settled.
pub(in super::super) fn title_is_unresolved(title: &str, chat_jid: &str) -> bool {
    title == user_part(chat_jid)
        || title == masked_user_part(chat_jid)
        || ((chat_jid.ends_with("@s.whatsapp.net") || chat_jid.ends_with("@lid"))
            && is_masked_phone_title(title))
}

/// The last-resort title for a chat nothing could name. A
/// person's chat shows the masked identifier, never the raw
/// number or LID. A
/// group or channel id is an opaque identifier, not a phone
/// number and not personal data: masking it would dress it up
/// as a number, so the raw id stays, and `title_is_unresolved`
/// still treats it as a placeholder a real subject heals over.
pub(in super::super) fn last_resort_title(chat_jid: &str, kind: &LiveChatKind) -> String {
    match kind {
        LiveChatKind::Dm => masked_user_part(chat_jid),
        _ => user_part(chat_jid),
    }
}
