//! The persisted comment target of a composer draft: the
//! settings-document half of the channel-comment draft
//! rule. A draft typed against an armed comment target
//! persists the target with the text and restores both, so
//! a restored draft's Send goes out as a comment on the
//! post it was written for, never as an ordinary top-level
//! post (CodeRabbit #127: restored comment drafts can be
//! sent as ordinary posts). Free functions over `App`, the
//! shape the module fences require outside the legacy
//! files. The in-session half (parking the target with the
//! draft across chat switches) is the composer's own
//! `ParkedComposer` machinery in `state`.

use crate::state::{App, ParkedComposer};

/// The drafts value of the settings document: every parked
/// per-chat draft plus the open chat's draft under the
/// selected chat's id, keyed by chat id as a string (JSON
/// object keys are strings). Whitespace-only drafts carry
/// nothing worth restoring and are left out, the parking
/// rule in switch_composer_chat applied on the way out.
/// (The drafts writer lives here with its comment-target
/// companion so the settings file keeps its legacy size.)
pub(crate) fn drafts_document(app: &App) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (id, draft) in &app.conversation.composer.chat_drafts {
        if !draft.trim().is_empty() {
            map.insert(id.to_string(), serde_json::Value::String(draft.clone()));
        }
    }
    if !app.conversation.composer.draft.trim().is_empty() {
        map.insert(
            app.chatlist.selected_chat.to_string(),
            serde_json::Value::String(app.conversation.composer.draft.clone()),
        );
    }
    serde_json::Value::Object(map)
}

/// The draft comment targets value of the settings
/// document: for every chat whose draft is persisted (the
/// same set the drafts value writes), the comment target
/// that draft was typed against, as
/// `[post id, sender, excerpt]` (the composer's own
/// `comment_to` triple). A draft with no armed target
/// leaves no entry, so a plain draft restores as a plain
/// draft; a target whose draft is gone (cleared, sent)
/// leaves none either, so it cannot resurrect.
pub(crate) fn document(app: &App) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (id, parked) in &app.conversation.composer.chat_parked {
        if let Some(target) = &parked.comment_to {
            if app
                .conversation
                .composer
                .chat_drafts
                .get(id)
                .is_some_and(|draft| !draft.trim().is_empty())
            {
                map.insert(id.to_string(), serde_json::json!([target.0, target.1, target.2]));
            }
        }
    }
    if !app.conversation.composer.draft.trim().is_empty() {
        if let Some(target) = &app.conversation.composer.comment_to {
            map.insert(
                app.chatlist.selected_chat.to_string(),
                serde_json::json!([target.0, target.1, target.2]),
            );
        }
    }
    serde_json::Value::Object(map)
}

/// The load half of [`document`]: each persisted target
/// parks with its draft, as a parked-composer bundle
/// holding only the target (the chat switch and
/// [`restore_open_target`] restore it from there). A
/// target naming a chat with no restored draft is
/// dropped: a target without its text arms nothing.
pub(crate) fn load(app: &mut App, v: &serde_json::Value) {
    let Some(targets) = v["draft_comment_targets"].as_object() else { return };
    for (id, target) in targets {
        let Some(id) = id
            .parse::<u64>()
            .ok()
            .filter(|id| app.conversation.composer.chat_drafts.contains_key(id))
        else {
            continue;
        };
        let Some(target) = target.as_array() else { continue };
        let (Some(post), Some(sender), Some(excerpt)) = (
            target.first().and_then(serde_json::Value::as_u64),
            target.get(1).and_then(serde_json::Value::as_str),
            target.get(2).and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        app.conversation.composer.chat_parked.insert(
            id,
            ParkedComposer {
                staged: Vec::new(),
                staged_caption: String::new(),
                reply_to: None,
                comment_to: Some((post, sender.to_owned(), excerpt.to_owned())),
                editing_id: None,
                poll_draft: None,
                location_draft: None,
                event_draft: None,
            },
        );
    }
}

/// Moves the open chat's restored comment target out of
/// its parked bundle into the composer, the target half
/// of `restore_open_draft`. Only a bundle holding nothing
/// but the target (the shape [`load`] parks) is consumed,
/// and only while no target is armed: a draft the
/// constructor placed (the --demo-draft QA hook) is not a
/// restored draft, so its caller leaves the parked copy
/// parked, the same rule as the draft text itself.
pub(crate) fn restore_open_target(app: &mut App, selected: u64) {
    if app.conversation.composer.comment_to.is_some() {
        return;
    }
    let only_target = app.conversation.composer.chat_parked.get(&selected).is_some_and(|parked| {
        parked.comment_to.is_some()
            && parked.staged.is_empty()
            && parked.staged_caption.is_empty()
            && parked.reply_to.is_none()
            && parked.editing_id.is_none()
            && parked.poll_draft.is_none()
            && parked.location_draft.is_none()
            && parked.event_draft.is_none()
    });
    if only_target {
        if let Some(parked) = app.conversation.composer.chat_parked.remove(&selected) {
            app.conversation.composer.comment_to = parked.comment_to;
        }
    }
}
