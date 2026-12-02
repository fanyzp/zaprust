//! Group extras over the library's group facade: sharing
//! recent history with new members, the account's own
//! member label and the admin report surface.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore::iq::groups::ParticipantChangeResponse;

use super::util::{error_words, parse_address};
use crate::{BackendEvent, EventSink, HistoryMessageRecord, HistoryShareReport};

/// Prepared history shares kept for a retry, keyed by group
/// JID. The library's retry token is opaque and cannot cross
/// the backend contract, so it lives here, in the session,
/// and a retry command consumes it in place. A reconnect
/// drops the map with the session, which the retry answer
/// says plainly.
pub(super) type HistoryRetries = Arc<Mutex<HashMap<String, whatsapp_rust::GroupHistoryRetryToken>>>;

/// A fresh, empty retry store for one session.
pub(super) fn new_history_retries() -> HistoryRetries {
    Arc::new(Mutex::new(HashMap::new()))
}

/// Rebuilds one wire history record from the app's archived
/// plain-text message. The status states what the archive
/// knows: an outgoing message's persisted delivery state, and
/// read for an incoming message this device holds. The
/// library re-checks eligibility (acknowledged plain text,
/// inside the window) on its side; a record it drops is
/// simply not in the bundle.
pub(super) fn history_record_to_proto(chat_jid: &str, record: &HistoryMessageRecord) -> wa::WebMessageInfo {
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(chat_jid.to_owned());
    key.id = Some(record.id.clone());
    key.from_me = Some(record.from_me);
    if !record.from_me {
        key.participant = record.author_jid.clone();
    }
    let mut message = wa::Message::default();
    if record.mentions.is_empty() {
        message.conversation = Some(record.body.clone());
    } else {
        let mut extended = wa::message::ExtendedTextMessage::default();
        extended.text = Some(record.body.clone());
        let mut context = wa::ContextInfo::default();
        context.mentioned_jid.clone_from(&record.mentions);
        extended.context_info = MessageField::some(context);
        message.extended_text_message = MessageField::some(extended);
    }
    let status = if record.from_me {
        match record.delivery {
            Some(crate::DeliveryState::Read) => wa::web_message_info::Status::READ,
            Some(crate::DeliveryState::Delivered) => wa::web_message_info::Status::DELIVERY_ACK,
            _ => wa::web_message_info::Status::SERVER_ACK,
        }
    } else {
        wa::web_message_info::Status::READ
    };
    let mut info = wa::WebMessageInfo::default();
    info.key = MessageField::some(key);
    info.message = MessageField::some(message);
    info.message_timestamp = Some(record.timestamp.max(0) as u64);
    info.status = Some(status);
    info
}

/// The skip reasons in words the app can show as they are.
pub(super) fn skip_reason_words(reason: whatsapp_rust::GroupHistorySkipReason) -> String {
    use whatsapp_rust::GroupHistorySkipReason as Reason;
    match reason {
        Reason::NoOptedInSuccessfulRecipients => {
            "none of the added members could receive history".to_owned()
        }
        Reason::SenderNotAuthorized => {
            "you do not have permission to share history in this group".to_owned()
        }
        Reason::UnsupportedGroup => "this kind of group cannot receive history".to_owned(),
        Reason::AccountPropsUnavailable => {
            "history sharing is not ready on this connection yet".to_owned()
        }
        Reason::GroupMetadataUnavailable => "the group's details could not be verified".to_owned(),
        Reason::GroupPropsUnavailable => {
            "history sharing is not ready for this group yet".to_owned()
        }
        Reason::InvalidProperties => "the history sharing settings are not usable".to_owned(),
        Reason::SharingDisabled => "history sharing is turned off for this group".to_owned(),
        Reason::NoEligibleMessages => "there are no recent text messages to share".to_owned(),
        _ => "history sharing was skipped".to_owned(),
    }
}

/// One refused participant change in words the app can show
/// as it is. The server answers participant changes per
/// participant with an error code (the library's
/// `ParticipantChangeResponse`): a refusal for one participant
/// does not fail the whole change, so the words name what
/// happened to that one participant. Codes this build does
/// not know pass through raw, like the history share's
/// fallback reasons.
pub(super) fn participant_refusal_words(op: crate::ParticipantOp, code: &str) -> String {
    use crate::ParticipantOp as Op;
    match (op, code) {
        (Op::Add, "403") => "their privacy settings do not allow adding them directly".to_owned(),
        (Op::Add, "404") => "not on WhatsApp".to_owned(),
        (Op::Add, "409") => "already a member".to_owned(),
        (_, "403") => "you do not have permission to make that change".to_owned(),
        (_, "404") => "not a member of this group".to_owned(),
        (_, "409") => "the server reported a conflict".to_owned(),
        _ => code.to_owned(),
    }
}

/// The refused half of a participant change's per-participant
/// results: (participant JID, refusal words) pairs for every
/// change the server refused, in result order. An empty vec
/// means the change landed for everyone.
pub(super) fn participant_refusals(
    op: crate::ParticipantOp,
    results: &[ParticipantChangeResponse],
) -> Vec<(String, String)> {
    results
        .iter()
        .filter(|change| !change.is_ok())
        .map(|change| {
            let code = change
                .error
                .clone()
                .or_else(|| change.status.clone())
                .unwrap_or_else(|| "refused".to_owned());
            (change.jid.to_string(), participant_refusal_words(op, &code))
        })
        .collect()
}

/// Maps the library's share outcome onto the contract report.
/// A retryable failure's token moves into the session store
/// so the retry command can resume the prepared share; the
/// report itself carries only the fact and the words.
pub(super) fn share_report(
    outcome: whatsapp_rust::GroupHistoryShareOutcome,
    retries: &HistoryRetries,
    chat_jid: &str,
) -> HistoryShareReport {
    use whatsapp_rust::GroupHistoryShareOutcome as Outcome;
    let keep = |token: whatsapp_rust::GroupHistoryRetryToken| {
        if let Ok(mut map) = retries.lock() {
            map.insert(chat_jid.to_owned(), token);
        }
    };
    let failed = |error: String, retryable: bool| HistoryShareReport::Failed { error, retryable };
    match outcome {
        Outcome::Shared { message_count, .. } => {
            HistoryShareReport::Shared { messages: message_count }
        }
        Outcome::NotRequested => HistoryShareReport::NotRequested,
        Outcome::Skipped(reason) => {
            HistoryShareReport::Skipped { reason: skip_reason_words(reason) }
        }
        Outcome::PreparationFailed { error } => failed(error, false),
        Outcome::UploadFailed { error, retry } => {
            keep(retry);
            failed(error, true)
        }
        Outcome::BundleNotSent { error, retry, .. } => {
            keep(retry);
            failed(error, true)
        }
        Outcome::BundleRejected { error, .. } => failed(
            error.unwrap_or_else(|| "the server rejected the history bundle".to_owned()),
            false,
        ),
        Outcome::BundleRetryableRejection { error, retry, .. } => {
            keep(retry);
            failed(
                error.unwrap_or_else(|| "the server rejected the history bundle".to_owned()),
                true,
            )
        }
        Outcome::BundleIndeterminate { retry, .. } => {
            keep(retry);
            failed("the server did not confirm the history bundle".to_owned(), true)
        }
        Outcome::BundlePartialFanout { encrypted_devices, addressed_devices, retry, .. } => {
            keep(retry);
            failed(
                format!(
                    "the history bundle reached {encrypted_devices} of {addressed_devices} devices"
                ),
                true,
            )
        }
        Outcome::NoticeNotSent { error, retry, .. } => {
            keep(retry);
            failed(format!("the history was shared, but its announcement failed: {error}"), true)
        }
        Outcome::NoticeRejected { error, .. } => failed(
            match error {
                Some(error) => {
                    format!("the history was shared, but its announcement was rejected: {error}")
                }
                None => "the history was shared, but its announcement was rejected".to_owned(),
            },
            false,
        ),
        Outcome::NoticeRetryableRejection { error, retry, .. } => {
            keep(retry);
            failed(
                match error {
                    Some(error) => {
                        format!(
                            "the history was shared, but its announcement was rejected: {error}"
                        )
                    }
                    None => "the history was shared, but its announcement was rejected".to_owned(),
                },
                true,
            )
        }
        Outcome::NoticeIndeterminate { retry, .. } => {
            keep(retry);
            failed(
                "the history was shared, but its announcement was not confirmed".to_owned(),
                true,
            )
        }
        _ => {
            failed("the history share ended in a state this build does not know".to_owned(), false)
        }
    }
}

/// The add-with-history command: add the members, then let
/// the library prepare and deliver the bundle built from the
/// app's archived records. The two outcomes are reported
/// separately, as the library returns them.
pub(super) async fn add_participants_with_history(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    retries: &HistoryRetries,
    chat_jid: &str,
    participants: &[String],
    history: &[HistoryMessageRecord],
) {
    let parsed = (
        chat_jid.parse::<Jid>(),
        participants.iter().map(|p| parse_address(p)).collect::<Result<Vec<Jid>, String>>(),
    );
    let (jid, parts) = match parsed {
        (Ok(jid), Ok(parts)) => (jid, parts),
        (Err(e), _) => {
            events.emit(BackendEvent::Error {
                message: format!("Invalid group address: {}", error_words(&e)),
            });
            return;
        }
        (_, Err(e)) => {
            events.emit(BackendEvent::Error { message: e });
            return;
        }
    };
    let records: Vec<wa::WebMessageInfo> =
        history.iter().map(|record| history_record_to_proto(chat_jid, record)).collect();
    match client.groups().add_participants_with_history(jid, &parts, &parts, &records).await {
        Ok(result) => {
            let mut added = Vec::new();
            let mut refused = Vec::new();
            for change in &result.participants {
                if change.is_ok() {
                    added.push(change.jid.to_string());
                } else {
                    refused.push((
                        change.jid.to_string(),
                        change
                            .error
                            .clone()
                            .or_else(|| change.status.clone())
                            .unwrap_or_else(|| "refused".to_owned()),
                    ));
                }
            }
            let report = share_report(result.history_share, retries, chat_jid);
            events.emit(BackendEvent::GroupHistoryReported {
                chat_jid: chat_jid.to_owned(),
                added,
                refused,
                report,
            });
        }
        Err(e) => events.emit(BackendEvent::Error {
            message: format!("That group change failed: {}", error_words(&e)),
        }),
    }
}

/// The retry command: resume the prepared share the session
/// kept. Without a kept share the answer says so instead of
/// pretending (a reconnect drops the prepared bundle with
/// the session that made it).
pub(super) async fn retry_history_share(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    retries: &HistoryRetries,
    chat_jid: &str,
) {
    let token = retries.lock().ok().and_then(|mut map| map.remove(chat_jid));
    match token {
        Some(token) => {
            let outcome = client.groups().retry_group_history(&token).await;
            let report = share_report(outcome, retries, chat_jid);
            events.emit(BackendEvent::GroupHistoryReported {
                chat_jid: chat_jid.to_owned(),
                added: Vec::new(),
                refused: Vec::new(),
                report,
            });
        }
        None => events.emit(BackendEvent::GroupHistoryReported {
            chat_jid: chat_jid.to_owned(),
            added: Vec::new(),
            refused: Vec::new(),
            report: HistoryShareReport::Failed {
                error: "the prepared share did not survive; add the members again to share history"
                    .to_owned(),
                retryable: false,
            },
        }),
    }
}

/// The own-member-label command.
pub(super) async fn set_own_member_label(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    label: &str,
) {
    match chat_jid.parse::<Jid>() {
        Ok(jid) => match client.groups().update_member_label(jid, label).await {
            Ok(()) => events.emit(BackendEvent::MemberLabelSet {
                chat_jid: chat_jid.to_owned(),
                label: label.to_owned(),
            }),
            Err(e) => events.emit(BackendEvent::MemberLabelFailed {
                chat_jid: chat_jid.to_owned(),
                message: format!("Setting your label failed: {}", error_words(&e)),
            }),
        },
        Err(e) => events.emit(BackendEvent::MemberLabelFailed {
            chat_jid: chat_jid.to_owned(),
            message: format!("Invalid group address: {}", error_words(&e)),
        }),
    }
}

/// The report-to-admins command.
pub(super) async fn report_message_to_admins(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
    message_id: &str,
) {
    let fail = |message: String| {
        events.emit(BackendEvent::ReportToAdminsFailed {
            chat_jid: chat_jid.to_owned(),
            message_id: message_id.to_owned(),
            message,
        });
    };
    match chat_jid.parse::<Jid>() {
        Ok(jid) => {
            match client.groups().report_messages_to_admins(jid, &[message_id.to_owned()]).await {
                Ok(()) => events.emit(BackendEvent::MessageReportedToAdmins {
                    chat_jid: chat_jid.to_owned(),
                    message_id: message_id.to_owned(),
                }),
                Err(e) => fail(format!("Reporting to the admins failed: {}", error_words(&e))),
            }
        }
        Err(e) => fail(format!("Invalid group address: {}", error_words(&e))),
    }
}

/// The admin side: fetch the outstanding reports.
pub(super) async fn fetch_reported_messages(
    client: &whatsapp_rust::Client,
    events: &EventSink,
    chat_jid: &str,
) {
    let fail = |message: String| {
        events
            .emit(BackendEvent::ReportedMessagesFailed { chat_jid: chat_jid.to_owned(), message });
    };
    match chat_jid.parse::<Jid>() {
        Ok(jid) => match client.groups().get_reported_messages(jid).await {
            Ok(reported) => {
                let reports = reported
                    .reports
                    .iter()
                    .map(|report| crate::ReportedMessageEntry {
                        message_id: report.message_id.clone(),
                        reporters: report.reporters.iter().map(|r| r.jid.to_string()).collect(),
                    })
                    .collect();
                events.emit(BackendEvent::ReportedMessages {
                    chat_jid: chat_jid.to_owned(),
                    reports,
                });
            }
            Err(e) => fail(format!("Fetching the reports failed: {}", error_words(&e))),
        },
        Err(e) => fail(format!("Invalid group address: {}", error_words(&e))),
    }
}

#[cfg(test)]
mod tests {
    use super::{participant_refusal_words, participant_refusals, ParticipantChangeResponse};
    use crate::ParticipantOp as Op;
    use whatsapp_rust::wacore::protocol::ProtocolNode;
    use whatsapp_rust::wacore_binary::builder::NodeBuilder;

    // Builds a response value the way it arrives: parsed from
    // the wire-shaped participant node, like the library's own
    // parser tests do.
    fn response(jid: &str, error: Option<&str>) -> ParticipantChangeResponse {
        let mut builder = NodeBuilder::new("participant").attr("jid", jid);
        if let Some(error) = error {
            builder = builder.attr("error", error);
        }
        ParticipantChangeResponse::try_from_node(&builder.build()).unwrap()
    }

    #[test]
    fn refusals_keep_only_the_failed_participants() {
        let responses = [
            response("628111@s.whatsapp.net", None),
            response("628222@s.whatsapp.net", Some("403")),
            response("628333@s.whatsapp.net", Some("404")),
        ];
        assert_eq!(
            participant_refusals(Op::Add, &responses),
            vec![
                (
                    "628222@s.whatsapp.net".to_string(),
                    "their privacy settings do not allow adding them directly".to_string(),
                ),
                ("628333@s.whatsapp.net".to_string(), "not on WhatsApp".to_string(),),
            ]
        );
        assert!(participant_refusals(Op::Add, &responses[..1]).is_empty());
    }

    #[test]
    fn add_refusals_name_the_privacy_and_existence_cases() {
        assert_eq!(
            participant_refusal_words(Op::Add, "403"),
            "their privacy settings do not allow adding them directly"
        );
        assert_eq!(participant_refusal_words(Op::Add, "404"), "not on WhatsApp");
        assert_eq!(participant_refusal_words(Op::Add, "409"), "already a member");
    }

    #[test]
    fn change_refusals_name_permission_and_membership() {
        for op in [Op::Remove, Op::Promote, Op::Demote] {
            assert_eq!(
                participant_refusal_words(op, "403"),
                "you do not have permission to make that change"
            );
            assert_eq!(participant_refusal_words(op, "404"), "not a member of this group");
            assert_eq!(participant_refusal_words(op, "409"), "the server reported a conflict");
        }
    }

    #[test]
    fn unknown_refusal_codes_pass_through_raw() {
        assert_eq!(participant_refusal_words(Op::Add, "601"), "601");
        assert_eq!(participant_refusal_words(Op::Remove, "refused"), "refused");
    }
}

pub(super) async fn try_handle_groups(ctx: &mut super::session::SessionCtx<'_>, cmd: BackendCommand) -> Result<(), BackendCommand> {
    match cmd {
        BackendCommand::CreateGroup { name, participants } => {
            let jids: Result<Vec<Jid>, String> =
                participants.iter().map(|p| parse_address(p)).collect();
            match jids {
                Ok(jids) => {
                    let options = whatsapp_rust::GroupCreateOptions::new(name.clone())
                        .with_participants(
                            jids.into_iter()
                                .map(whatsapp_rust::GroupParticipantOptions::new)
                                .collect(),
                        );
                    match ctx.client.groups().create_group(options).await {
                        Ok(result) => {
                            let meta = result.metadata;
                            ctx.events.emit(BackendEvent::ChatUpsert(LiveChat {
                                jid: meta.id.to_string(),
                                title: name,
                                kind: LiveChatKind::Group,
                                preview: "Group created".to_owned(),
                                preview_sender: None,
                                timestamp: unix_now(),
                                unread: 0,
                                unread_reported: false,
                                archived: false,
                                locked: false,
                                pinned: false,
                                ephemeral_secs: 0,
                                muted: false,
                                mute_until: 0,
                                parent_jid: None,
                                is_parent: false,
                                from_history: false,
                            }));
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Creating the group failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error { message: e }),
            }
        }
        BackendCommand::GroupParticipants { chat_jid, participants, op } => {
            let parsed = (
                chat_jid.parse::<Jid>(),
                participants
                    .iter()
                    .map(|p| parse_address(p))
                    .collect::<Result<Vec<Jid>, String>>(),
            );
            match parsed {
                (Ok(jid), Ok(parts)) => {
                    let groups = ctx.client.groups();
                    let result = match op {
                        ParticipantOp::Add => groups.add_participants(jid, &parts).await,
                        ParticipantOp::Remove => {
                            groups.remove_participants(jid, &parts).await
                        }
                        ParticipantOp::Promote => {
                            groups.promote_participants(jid, &parts).await
                        }
                        ParticipantOp::Demote => {
                            groups.demote_participants(jid, &parts).await
                        }
                    };
                    match result {
                        Ok(changes) => {
                            // The server answers per
                            // participant: a refusal for
                            // one does not fail the rest,
                            // and the refused half is
                            // reported by name, like the
                            // add-with-history outcome.
                            // The member refresh the app
                            // already runs shows the half
                            // that landed.
                            let refused = super::groups::participant_refusals(op, &changes);
                            if !refused.is_empty() {
                                ctx.events.emit(BackendEvent::ParticipantsRefused {
                                    chat_jid: chat_jid.clone(),
                                    op,
                                    refused,
                                });
                            }
                        }
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "That group change failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                (Err(e), _) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
                (_, Err(e)) => ctx.events.emit(BackendEvent::Error { message: e }),
            }
        }
        BackendCommand::AddGroupParticipantsWithHistory {
            chat_jid,
            participants,
            history,
        } => {
            super::groups::add_participants_with_history(
                &ctx.client,
                &ctx.events,
                &ctx.history_retries,
                &chat_jid,
                &participants,
                &history,
            )
            .await;
        }
        BackendCommand::RetryGroupHistoryShare { chat_jid } => {
            super::groups::retry_history_share(
                &ctx.client,
                &ctx.events,
                &ctx.history_retries,
                &chat_jid,
            )
            .await;
        }
        BackendCommand::SetOwnMemberLabel { chat_jid, label } => {
            super::groups::set_own_member_label(&ctx.client, &ctx.events, &chat_jid, &label).await;
        }
        BackendCommand::ReportMessageToAdmins { chat_jid, message_id } => {
            super::groups::report_message_to_admins(
                &ctx.client,
                &ctx.events,
                &chat_jid,
                &message_id,
            )
            .await;
        }
        BackendCommand::FetchReportedMessages { chat_jid } => {
            super::groups::fetch_reported_messages(&ctx.client, &ctx.events, &chat_jid).await;
        }
        BackendCommand::SetGroupInfo { chat_jid, subject, description } => {
            // The two fields are separate server calls
            // and can fail independently. Both are
            // attempted; the command answers with exactly
            // one outcome event: GroupInfoSaved only when
            // every carried field landed, GroupInfoFailed
            // with the first failure otherwise. The app
            // claims nothing (and changes no title) until
            // one of them arrives.
            let mut failure: Option<String> = None;
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if let Some(subject) = subject {
                        match whatsapp_rust::GroupSubject::new(subject) {
                            Ok(subject) => {
                                if let Err(e) =
                                    ctx.client.groups().set_subject(jid.clone(), subject).await
                                {
                                    failure = Some(format!(
                                        "Renaming the group failed: {}",
                                        error_words(&e)
                                    ));
                                }
                            }
                            Err(e) => {
                                failure = Some(format!(
                                    "That group name is not allowed: {}",
                                    error_words(&e)
                                ));
                            }
                        }
                    }
                    if let Some(description) = description {
                        // Empty means an intentional clear;
                        // anything else must VALIDATE. A
                        // validation failure is an error,
                        // never a silent clear (that wiped
                        // descriptions before).
                        let parsed = if description.is_empty() {
                            Ok(None)
                        } else {
                            whatsapp_rust::GroupDescription::new(description)
                                .map(Some)
                                .map_err(|e| {
                                    format!(
                                        "That description is not allowed: {}",
                                        error_words(&e)
                                    )
                                })
                        };
                        match parsed {
                            Ok(description) => {
                                if let Err(e) = ctx.client
                                    .groups()
                                    .set_description(
                                        jid,
                                        description,
                                        whatsapp_rust::PreviousDescription::Resolve,
                                    )
                                    .await
                                {
                                    failure.get_or_insert_with(|| {
                                        format!(
                                            "Changing the description failed: {}",
                                            error_words(&e)
                                        )
                                    });
                                }
                            }
                            Err(message) => {
                                failure.get_or_insert(message);
                            }
                        }
                    }
                }
                Err(e) => {
                    failure = Some(format!("Invalid group address: {}", error_words(&e)));
                }
            }
            match failure {
                Some(message) => ctx.events.emit(BackendEvent::GroupInfoFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                }),
                None => {
                    ctx.events.emit(BackendEvent::GroupInfoSaved { chat_jid: chat_jid.clone() })
                }
            }
        }
        BackendCommand::FetchGroupMembers { chat_jid } => match chat_jid.parse::<Jid>() {
            Ok(jid) => match ctx.client.groups().fetch_metadata(&jid).await {
                Ok(meta) => {
                    let members = member_rows(&meta);
                    // My own role comes from the same
                    // metadata: my addresses (phone form
                    // and LID form) against the admin
                    // participants. The app gates its
                    // admin-only actions on this and never
                    // guesses a role itself.
                    let own_admin =
                        [ctx.client.pn(), ctx.client.lid()].into_iter().flatten().any(|own| {
                            let own = own.to_non_ad().to_string();
                            meta.participants.iter().any(|p| {
                                p.is_admin() && p.jid.to_non_ad().to_string() == own
                            })
                        });
                    let own_label = own_label_of(&ctx.client, &members);
                    ctx.events.emit(BackendEvent::GroupMembers {
                        chat_jid: chat_jid.clone(),
                        members,
                        own_admin,
                        own_label,
                    });
                    // The same metadata is the group's
                    // identity source: its subject heals a
                    // raw group title, and its participant
                    // names heal raw sender labels, under
                    // the host's monotonic guards.
                    if let Some(subject) =
                        meta.subject.clone().filter(|s| !s.trim().is_empty())
                    {
                        ctx.events.emit(BackendEvent::ChatRenamed {
                            chat_jid: chat_jid.clone(),
                            title: subject,
                            authoritative: false,
                        });
                    }
                    for participant in &meta.participants {
                        let name = participant_name(participant);
                        if !name.is_empty() {
                            ctx.events.emit(BackendEvent::SenderNamed {
                                sender_jid: participant.jid.to_string(),
                                name,
                            });
                        }
                    }
                    ctx.events.emit(BackendEvent::GroupApprovalState {
                        chat_jid: chat_jid.clone(),
                        enabled: meta.membership_approval,
                    });
                    ctx.events.emit(BackendEvent::GroupModesState {
                        chat_jid: chat_jid.clone(),
                        announce: meta.is_announcement,
                        locked: meta.is_locked,
                    });
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Could not load the member list: {}", error_words(&e)),
                }),
            },
            Err(e) => ctx.events.emit(BackendEvent::Error {
                message: format!("Invalid group address: {}", error_words(&e)),
            }),
        },
        BackendCommand::FetchGroupInviteLink { chat_jid, reset } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => match ctx.client.groups().get_invite_link(jid, reset).await {
                    Ok(link) => ctx.events.emit(BackendEvent::GroupInviteLink {
                        chat_jid: chat_jid.clone(),
                        link,
                    }),
                    Err(e) => ctx.events.emit(BackendEvent::Error {
                        message: format!(
                            "Could not load the invite link: {}",
                            error_words(&e)
                        ),
                    }),
                },
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::SetMembershipApproval { chat_jid, enabled } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    let mode = if enabled {
                        whatsapp_rust::MembershipApprovalMode::On
                    } else {
                        whatsapp_rust::MembershipApprovalMode::Off
                    };
                    match ctx.client.groups().set_membership_approval(jid, mode).await {
                        Ok(()) => ctx.events.emit(BackendEvent::GroupApprovalState {
                            chat_jid: chat_jid.clone(),
                            enabled,
                        }),
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Changing the approval setting failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::FetchJoinRequests { chat_jid } => match chat_jid.parse::<Jid>() {
            Ok(jid) => match ctx.client.groups().get_membership_requests(jid).await {
                Ok(list) => {
                    let requests = request_rows(&list);
                    ctx.events.emit(BackendEvent::JoinRequests {
                        chat_jid: chat_jid.clone(),
                        requests,
                    });
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Could not load the requests: {}", error_words(&e)),
                }),
            },
            Err(e) => ctx.events.emit(BackendEvent::Error {
                message: format!("Invalid group address: {}", error_words(&e)),
            }),
        },
        BackendCommand::ReviewJoinRequest { chat_jid, participant, approve } => {
            let parsed = (chat_jid.parse::<Jid>(), parse_address(&participant));
            match parsed {
                (Ok(jid), Ok(who)) => {
                    let groups = ctx.client.groups();
                    let result = if approve {
                        groups
                            .approve_membership_requests(jid.clone(), &[who])
                            .await
                            .map(|_| ())
                    } else {
                        groups
                            .reject_membership_requests(jid.clone(), &[who])
                            .await
                            .map(|_| ())
                    };
                    match result {
                        Ok(()) => match groups.get_membership_requests(jid).await {
                            Ok(list) => {
                                let requests = request_rows(&list);
                                ctx.events.emit(BackendEvent::JoinRequests {
                                    chat_jid: chat_jid.clone(),
                                    requests,
                                });
                            }
                            Err(e) => ctx.events.emit(BackendEvent::Error {
                                message: format!(
                                    "Could not reload the requests: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "That review did not go through: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                (Err(e), _) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
                (_, Err(e)) => ctx.events.emit(BackendEvent::Error { message: e }),
            }
        }
        BackendCommand::SetGroupAnnounce { chat_jid, announce } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    match ctx.client.groups().set_announce(jid.clone(), announce).await {
                        Ok(()) => match ctx.client.groups().fetch_metadata(&jid).await {
                            Ok(meta) => ctx.events.emit(BackendEvent::GroupModesState {
                                chat_jid: chat_jid.clone(),
                                announce: meta.is_announcement,
                                locked: meta.is_locked,
                            }),
                            Err(e) => ctx.events.emit(BackendEvent::Error {
                                message: format!(
                                    "Could not reload the group modes: {}",
                                    error_words(&e)
                                ),
                            }),
                        },
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Changing who can send messages failed: {}",
                                error_words(&e)
                            ),
                        }),
                    }
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::SetGroupLocked { chat_jid, locked } => {
            match chat_jid.parse::<Jid>() {
                Ok(jid) => match ctx.client.groups().set_locked(jid.clone(), locked).await {
                    Ok(()) => match ctx.client.groups().fetch_metadata(&jid).await {
                        Ok(meta) => ctx.events.emit(BackendEvent::GroupModesState {
                            chat_jid: chat_jid.clone(),
                            announce: meta.is_announcement,
                            locked: meta.is_locked,
                        }),
                        Err(e) => ctx.events.emit(BackendEvent::Error {
                            message: format!(
                                "Could not reload the group modes: {}",
                                error_words(&e)
                            ),
                        }),
                    },
                    Err(e) => ctx.events.emit(BackendEvent::Error {
                        message: format!(
                            "Changing who can edit the group failed: {}",
                            error_words(&e)
                        ),
                    }),
                },
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Invalid group address: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::JoinGroupByLink { link } => {
            match ctx.client.groups().join_with_invite_code(&link).await {
                Ok(whatsapp_rust::JoinGroupResult::PendingApproval(_)) => {
                    // Not a member yet: no chat row
                    // may appear until an admin approves.
                    // A pending approval is a successful
                    // outcome with its own event, never an
                    // error.
                    ctx.events.emit(BackendEvent::JoinRequestPending);
                }
                Ok(joined) => {
                    let group_jid = joined.group_jid().clone();
                    let jid = group_jid.to_string();
                    let title = ctx.client
                        .groups()
                        .fetch_metadata(&group_jid)
                        .await
                        .ok()
                        .and_then(|m| m.subject.as_ref().map(|s| s.as_str().to_owned()))
                        .unwrap_or_else(|| "Group".to_owned());
                    ctx.events.emit(BackendEvent::ChatUpsert(crate::LiveChat {
                        jid,
                        title,
                        kind: crate::LiveChatKind::Group,
                        preview: "Group joined".to_owned(),
                        preview_sender: None,
                        timestamp: 0,
                        unread: 0,
                        unread_reported: false,
                        archived: false,
                        locked: false,
                        pinned: false,
                        ephemeral_secs: 0,
                        muted: false,
                        mute_until: 0,
                        parent_jid: None,
                        is_parent: false,
                        from_history: false,
                    }));
                }
                Err(e) => ctx.events.emit(BackendEvent::Error {
                    message: format!("Joining that group failed: {}", error_words(&e)),
                }),
            }
        }
        BackendCommand::LeaveGroup { chat_jid } => {
            let fail = |message: String| {
                ctx.events.emit(BackendEvent::LeaveGroupFailed {
                    chat_jid: chat_jid.clone(),
                    message,
                });
            };
            match chat_jid.parse::<Jid>() {
                Ok(jid) => {
                    if let Err(e) = ctx.client.groups().leave(jid).await {
                        fail(format!("Leaving the group failed: {}", error_words(&e)));
                    }
                }
                Err(e) => fail(format!("Invalid group address: {}", error_words(&e))),
            }
        }
        BackendCommand::SetGroupPicture { chat_jid, image } => {
            // Group picture write (see the command's
            // docs). Runs as its own task like the other
            // picture operations.
            let client = ctx.client.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                match super::profile::set_group_picture(&ctx.client, &chat_jid, image).await {
                    Ok(()) => {
                        ctx.events.emit(BackendEvent::GroupPictureChanged { chat_jid });
                    }
                    Err(message) => {
                        ctx.events.emit(BackendEvent::GroupPictureFailed { chat_jid, message });
                    }
                }
            });
        }
        _ => return Err(cmd),
    }
    Ok(())
}

/// The member rows a `GroupMembers` answer carries: address,
/// server-rendered name, admin flag, and the member's own
/// label in this group when they have set one.
pub(super) fn member_rows(meta: &whatsapp_rust::GroupMetadata) -> Vec<crate::GroupMemberRow> {
    meta.participants
        .iter()
        .map(|p| {
            let label = p
                .details
                .as_ref()
                .and_then(|d| d.participant_label.as_ref())
                .map(|label| label.to_string())
                .filter(|label| !label.trim().is_empty());
            (p.jid.to_string(), participant_name(p), p.is_admin(), label)
        })
        .collect()
}

/// Emits the `GroupMembers` answer for one group from a fresh
/// metadata fetch: the same member rows and own-role computation
/// [`BackendCommand::FetchGroupMembers`] answers with, reused
/// after a community participant removal so the community home
/// re-renders from server truth.
/// The account's own member label in a member row set: the
/// row whose address is one of the account's own addresses
/// (phone form or LID form).
pub(super) fn own_label_of(
    client: &whatsapp_rust::Client,
    members: &[(String, String, bool, Option<String>)],
) -> Option<String> {
    let own: Vec<String> = [client.pn(), client.lid()]
        .into_iter()
        .flatten()
        .map(|jid| jid.to_non_ad().to_string())
        .collect();
    members
        .iter()
        .find(|(jid, ..)| own.iter().any(|mine| mine == jid))
        .and_then(|(_, _, _, label)| label.clone())
}

pub(super) async fn emit_group_members(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    chat_jid: &str,
) {
    let Ok(jid) = chat_jid.parse::<Jid>() else { return };
    let Ok(meta) = client.groups().fetch_metadata(&jid).await else { return };
    let members = member_rows(&meta);
    let own_admin = [client.pn(), client.lid()].into_iter().flatten().any(|own| {
        let own = own.to_non_ad().to_string();
        meta.participants.iter().any(|p| p.is_admin() && p.jid.to_non_ad().to_string() == own)
    });
    let own_label = own_label_of(client, &members);
    events.emit(BackendEvent::GroupMembers {
        chat_jid: chat_jid.to_owned(),
        members,
        own_admin,
        own_label,
    });
}

use super::session::SessionCtx;

use crate::{BackendCommand, ParticipantOp};
use crate::{LiveChat, LiveChatKind};
use super::translate::participant_name;
use super::util::unix_now;
use super::session_helpers::request_rows;
