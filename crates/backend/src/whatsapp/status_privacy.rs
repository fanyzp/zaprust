//! Status privacy: the setting spelling map and the
//! status-privacy commands.

use whatsapp_rust::prelude::*;

use crate::{BackendCommand, BackendEvent};

use super::util::{error_words, unix_now};

/// The library's status privacy setting for one post, from
/// the spelling the post commands carry. An unknown spelling
/// falls back to the contacts setting, the library's own
/// default, rather than refusing a post over a label.
pub(super) fn status_privacy_setting(spelling: &str) -> whatsapp_rust::StatusPrivacySetting {
    match spelling {
        "allowlist" => whatsapp_rust::StatusPrivacySetting::AllowList,
        "denylist" => whatsapp_rust::StatusPrivacySetting::DenyList,
        _ => whatsapp_rust::StatusPrivacySetting::Contacts,
    }
}

/// The status-privacy action one set command writes, or
/// `None` for a mode spelling the command does not carry.
/// The write starts from the record the library already
/// holds (`current`, the action synced from the phone) and
/// changes only the mode and, for the two list modes, the
/// list itself in the record's `user_jid` field: a syncd
/// `Set` replaces the record whole, so building a fresh
/// action would erase the fields this command does not edit
/// (custom lists, the `modes` list, the cross-posting flags)
/// from the account, and switching to the contacts audience
/// would erase the list a later switch back still names.
/// The shape itself is the library's own: collection
/// `regular_high`, schema `STATUS_PRIVACY` version 7, index
/// `["status_privacy"]`, value field `statusPrivacy`, and the
/// proto's mode numbering (ALLOW_LIST 0, DENY_LIST 1,
/// CONTACTS 2), which the inbound path validates (a `Set` on
/// that index with a present mode) and persists whole.
pub(super) fn status_privacy_write(
    current: Option<&wa::sync_action_value::StatusPrivacyAction>,
    mode: &str,
    jids: &[String],
) -> Option<wa::sync_action_value::StatusPrivacyAction> {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
    let distribution = match mode {
        "contacts" => Mode::CONTACTS,
        "except" => Mode::DENY_LIST,
        "share_with" => Mode::ALLOW_LIST,
        _ => return None,
    };
    let mut action = current.cloned().unwrap_or_default();
    action.mode = Some(distribution.into());
    if mode != "contacts" {
        action.user_jid = jids.to_vec();
    }
    Some(action)
}

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_status_privacy(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::SetStatusPrivacy { mode, jids } => {
            // The record stores the list in the
            // saved set's canonical JID forms, so
            // a pick the editor offered under a
            // contact's other form still names the
            // person the audience computation
            // compares against, on this device and
            // on the phone.
            let jids = {
                let book = ctx.identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let mut seen = std::collections::HashSet::new();
                jids.iter()
                    .map(|jid| book.canonical_key(jid))
                    .filter(|jid| seen.insert(jid.clone()))
                    .collect::<Vec<String>>()
            };
            // The audience record the phone edits,
            // changed only in the mode and the list
            // (see status_privacy_write): the fields
            // this command does not edit survive it.
            let written =
                status_privacy_write(ctx.client.status().audience().as_deref(), &mode, &jids);
            match written {
                Some(action) => {
                    let mut value = wa::SyncActionValue::default();
                    value.status_privacy = MessageField::some(action);
                    value.timestamp = Some(unix_now() * 1000);
                    match ctx
                        .client
                        .send_app_state_action(&whatsapp_rust::schemas::STATUS_PRIVACY, &[], &value)
                        .await
                    {
                        Ok(()) => {
                            emit_privacy_state_with_status(
                                &ctx.client,
                                &ctx.events,
                                &ctx.identities,
                            )
                            .await;
                        }
                        Err(e) => {
                            ctx.events.emit(BackendEvent::Error {
                                message: format!(
                                    "Status privacy change failed: {}",
                                    error_words(&e)
                                ),
                            });
                            // Re-assert the kept state,
                            // like a failed SetPrivacy. The
                            // audience half is emitted directly
                            // from the retained record first:
                            // restoring it must not depend on a
                            // second fetch succeeding, or a
                            // doubly-failing network leaves the
                            // app holding the rejected (possibly
                            // empty) list with nothing emitted.
                            let retained =
                                super::privacy::status_audience_map(&ctx.client, &ctx.identities);
                            if retained.is_empty() {
                                emit_privacy_state_with_status(
                                    &ctx.client,
                                    &ctx.events,
                                    &ctx.identities,
                                )
                                .await;
                            } else {
                                ctx.events.emit(BackendEvent::PrivacyState(retained));
                            }
                        }
                    }
                }
                None => ctx.events.emit(BackendEvent::Error {
                    message: "Unknown status privacy mode.".to_owned(),
                }),
            }
        }
        BackendCommand::FetchStatusPrivacy => {
            emit_privacy_state_with_status(&ctx.client, &ctx.events, &ctx.identities).await;
        }
        _ => return Err(cmd),
    }
    Ok(())
}

use super::privacy::emit_privacy_state_with_status;
#[cfg(test)]
mod tests {
    use super::status_privacy_write;

    use whatsapp_rust::prelude::wa;

    /// A status-privacy record as the phone's sync delivers
    /// it: a custom-list mode, a flat list, one custom list,
    /// the modes list and both cross-posting flags set.
    fn synced_status_privacy() -> wa::sync_action_value::StatusPrivacyAction {
        use wa::sync_action_value::status_privacy_action::{
            CustomList, StatusDistributionMode as Mode,
        };
        let mut action = wa::sync_action_value::StatusPrivacyAction::default();
        action.mode = Some(Mode::CUSTOM_LIST.into());
        action.user_jid = vec!["6281111111111@s.whatsapp.net".to_owned()];
        action.share_to_fb = Some(true);
        action.share_to_ig = Some(false);
        let mut list = CustomList::default();
        list.list_id = Some("friends".to_owned());
        list.name = Some("Friends".to_owned());
        list.is_selected = Some(true);
        list.user_jid = vec!["6283333333333@s.whatsapp.net".to_owned()];
        action.custom_lists = vec![list];
        action.modes = vec![Mode::CLOSE_FRIENDS.into(), Mode::CUSTOM_LIST.into()];
        action
    }

    /// A list edit changes the mode and the list and nothing
    /// else: the fields the editor does not offer (custom
    /// lists, the modes list, the cross-posting flags) ride
    /// through the write untouched, because the syncd Set
    /// replaces the record whole.
    #[test]
    fn status_privacy_write_preserves_untouched_fields() {
        let current = synced_status_privacy();
        let written = status_privacy_write(
            Some(&current),
            "except",
            &["6282222222222@s.whatsapp.net".to_owned()],
        )
        .expect("except is a known mode");
        assert_eq!(written.mode.map(|m| m.to_i32()), Some(1), "DENY_LIST");
        assert_eq!(written.user_jid, vec!["6282222222222@s.whatsapp.net".to_owned()]);
        assert_eq!(written.custom_lists, current.custom_lists);
        assert_eq!(written.modes, current.modes);
        assert_eq!(written.share_to_fb, Some(true));
        assert_eq!(written.share_to_ig, Some(false));
    }

    /// Switching to the contacts audience keeps the stored
    /// list, so switching back to a list mode still names the
    /// people it named before; with no record synced yet the
    /// write is the mode alone, and an unknown spelling
    /// writes nothing.
    #[test]
    fn status_privacy_write_contacts_keeps_the_list() {
        let current = synced_status_privacy();
        let written = status_privacy_write(Some(&current), "contacts", &[])
            .expect("contacts is a known mode");
        assert_eq!(written.mode.map(|m| m.to_i32()), Some(2), "CONTACTS");
        assert_eq!(written.user_jid, current.user_jid);
        let fresh = status_privacy_write(None, "share_with", &["6282@s.whatsapp.net".to_owned()])
            .expect("share_with is a known mode");
        assert_eq!(fresh.mode.map(|m| m.to_i32()), Some(0), "ALLOW_LIST");
        assert_eq!(fresh.user_jid, vec!["6282@s.whatsapp.net".to_owned()]);
        assert!(fresh.custom_lists.is_empty());
        assert!(status_privacy_write(Some(&current), "everyone", &[]).is_none());
    }

    /// The decode side of the round trip: a SyncActionData
    /// payload in the inbound shape (index
    /// `["status_privacy"]`, version 7, the value carrying the
    /// action in field 44) decodes to the full action, a list
    /// edit built on it preserves the untouched fields, and
    /// the written action encodes and decodes back identical,
    /// which is what the receiving devices' inbound path will
    /// persist.
    #[test]
    fn status_privacy_inbound_payload_decodes_and_write_round_trips() {
        fn field(out: &mut Vec<u8>, tag: &[u8], bytes: &[u8]) {
            out.extend_from_slice(tag);
            out.push(u8::try_from(bytes.len()).expect("test field fits one length byte"));
            out.extend_from_slice(bytes);
        }
        // The StatusPrivacyAction bytes, field by field:
        // mode (1) DENY_LIST, userJid (2) two members,
        // shareToFb (3) and shareToIg (4) on, one customList
        // (5), modes (6) CLOSE_FRIENDS and CUSTOM_LIST.
        let mut action = Vec::new();
        action.extend_from_slice(&[0x08, 0x01]);
        field(&mut action, &[0x12], b"6281111111111@s.whatsapp.net");
        field(&mut action, &[0x12], b"6282222222222@s.whatsapp.net");
        action.extend_from_slice(&[0x18, 0x01, 0x20, 0x01]);
        let mut list = Vec::new();
        field(&mut list, &[0x0A], b"friends");
        field(&mut list, &[0x12], b"Friends");
        list.extend_from_slice(&[0x20, 0x01]);
        field(&mut list, &[0x2A], b"6283333333333@s.whatsapp.net");
        field(&mut action, &[0x2A], &list);
        action.extend_from_slice(&[0x30, 0x03, 0x30, 0x04]);
        // The SyncActionValue carrying it in statusPrivacy
        // (44), and the SyncActionData around that: index (1),
        // value (2), version (4) 7.
        let mut value = Vec::new();
        field(&mut value, &[0xE2, 0x02], &action);
        let mut data = Vec::new();
        field(&mut data, &[0x0A], b"[\"status_privacy\"]");
        field(&mut data, &[0x12], &value);
        data.extend_from_slice(&[0x20, 0x07]);

        let decoded = whatsapp_rust::waproto::codec::sync_action_data_decode(&data)
            .expect("the inbound-shaped payload decodes");
        assert_eq!(decoded.version, Some(7));
        let value = decoded.value.as_option().expect("the value is present");
        let action = value.status_privacy.as_option().expect("the action is present");
        assert_eq!(action.mode.map(|m| m.to_i32()), Some(1), "DENY_LIST");
        assert_eq!(
            action.user_jid,
            vec![
                "6281111111111@s.whatsapp.net".to_owned(),
                "6282222222222@s.whatsapp.net".to_owned()
            ]
        );
        assert_eq!(action.share_to_fb, Some(true));
        assert_eq!(action.share_to_ig, Some(true));
        assert_eq!(action.custom_lists.len(), 1);
        assert_eq!(action.custom_lists[0].list_id.as_deref(), Some("friends"));
        assert_eq!(action.custom_lists[0].is_selected, Some(true));
        assert_eq!(
            action.modes.iter().map(|m| m.to_i32()).collect::<Vec<_>>(),
            vec![3, 4],
            "CLOSE_FRIENDS and CUSTOM_LIST"
        );

        let written = status_privacy_write(
            Some(action),
            "share_with",
            &["6284444444444@s.whatsapp.net".to_owned()],
        )
        .expect("share_with is a known mode");
        assert_eq!(written.mode.map(|m| m.to_i32()), Some(0), "ALLOW_LIST");
        assert_eq!(written.user_jid, vec!["6284444444444@s.whatsapp.net".to_owned()]);
        assert_eq!(written.custom_lists.len(), 1, "the custom list survives the edit");
        let bytes = whatsapp_rust::waproto::codec::status_privacy_action_to_vec(&written);
        let back = whatsapp_rust::waproto::codec::status_privacy_action_decode(&bytes)
            .expect("the written action decodes");
        assert_eq!(back, written, "the written action round-trips through the inbound codec");
    }
}
