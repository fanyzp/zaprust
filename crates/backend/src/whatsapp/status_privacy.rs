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

#[allow(clippy::result_large_err)]
pub(super) async fn try_handle_status_privacy(
    ctx: &mut super::session::SessionCtx<'_>,
    cmd: BackendCommand,
) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::SetStatusPrivacy { mode, jids } => {
            use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
            // The audience record the phone edits: mode
            // plus, for the two list modes, the list
            // itself in the record's user_jid field.
            let distribution = match mode.as_str() {
                "contacts" => Some(Mode::CONTACTS),
                "except" => Some(Mode::DENY_LIST),
                "share_with" => Some(Mode::ALLOW_LIST),
                _ => None,
            };
            match distribution {
                Some(distribution) => {
                    // The record stores the list in the
                    // saved set's canonical JID forms, so
                    // a pick the editor offered under a
                    // contact's other form still names the
                    // person the audience computation
                    // compares against, on this device and
                    // on the phone.
                    let jids = {
                        let book =
                            ctx.identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        let mut seen = std::collections::HashSet::new();
                        jids.iter()
                            .map(|jid| book.canonical_key(jid))
                            .filter(|jid| seen.insert(jid.clone()))
                            .collect::<Vec<String>>()
                    };
                    let mut action = wa::sync_action_value::StatusPrivacyAction::default();
                    action.mode = Some(distribution.into());
                    if mode != "contacts" {
                        action.user_jid = jids;
                    }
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
                            let retained = super::privacy::status_audience_map(
                                &ctx.client,
                                &ctx.identities,
                            );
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
