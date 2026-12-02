//! Call translation: library call events become call records.

use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore::types::events::Event;

use crate::{
    BackendEvent, EventSink, LiveChat, LiveChatKind, LiveMessage, LiveMessageKind, LivePreview,
    ReceiptKind,
};

use super::*;

/// Builds the app's call record from one wire call-log record
/// (the pairing-time history and app-state mutations share the
/// record shape). Direction comes from the event's own creator
/// comparison (`from_me`), never from the record's `is_incoming`
/// flag, which the library documents as unreliable in both
/// directions. Records without a call ID are skipped: history
/// chunks replay, and an ID-less record could not be told apart
/// from its own replay.
pub(in super::super) fn call_record_of(
    record: &whatsapp_rust::prelude::wa::CallLogRecord,
    call_id_override: Option<String>,
    from_me: Option<bool>,
    creator_jid: Option<String>,
    fallback_started_at: Option<i64>,
) -> Option<crate::CallRecord> {
    use whatsapp_rust::prelude::wa::call_log_record::CallResult;
    let call_id = call_id_override
        .filter(|id| !id.is_empty())
        .or_else(|| record.call_id.clone().filter(|id| !id.is_empty()))?;
    let creator = creator_jid
        .filter(|j| !j.is_empty())
        .or_else(|| record.call_creator_jid.clone().filter(|j| !j.is_empty()));
    let outgoing = from_me.unwrap_or(false);
    let chat_jid = record.group_jid.clone().filter(|j| !j.is_empty()).or_else(|| {
        if outgoing {
            // The chat is the other party: the first
            // participant who is not the creator.
            record
                .participants
                .iter()
                .filter_map(|p| p.user_jid.clone())
                .find(|jid| Some(jid) != creator.as_ref())
                .or_else(|| creator.clone())
        } else {
            creator.clone()
        }
    })?;
    let missed = !outgoing && record.call_result == Some(CallResult::Missed);
    Some(crate::CallRecord {
        id: 0,
        call_id,
        chat_jid,
        video: record.is_video.unwrap_or(false),
        outgoing,
        missed,
        duration_secs: u32::try_from(record.duration.unwrap_or(0).max(0)).unwrap_or(0),
        started_at: record.start_time.filter(|t| *t > 0).or(fallback_started_at).unwrap_or(0),
    })
}
