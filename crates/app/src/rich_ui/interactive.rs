//! Interactive messages: answering a received one with
//! the chosen button or row. Composing one is not offered:
//! interactive messages are a WhatsApp Business Platform
//! (API) feature that no official client composes, so the
//! composer carries no builder for them; received ones
//! still render and can be answered. Received carousels
//! are a separate kind: they render display-only and
//! cannot be answered.

use super::*;

impl App {
    /// Answers a received interactive message with the
    /// chosen button or row (row 19): the response command
    /// names the original message and the choice's wire id,
    /// and the answer echoes locally as a text message, the
    /// way WhatsApp shows it.
    pub(crate) fn answer_interactive(
        &mut self,
        msg_id: u64,
        is_list: bool,
        choice_id: String,
        choice_text: String,
    ) {
        if !self.session.live_mode {
            return;
        }
        let chat_id = self.chatlist.selected_chat;
        let (Some(jid), Some(proto)) = (
            self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned()),
            self.session.protocol_ids.get(&msg_id).cloned(),
        ) else {
            return;
        };
        let sender_jid = self.session.sender_jids.get(&msg_id).cloned();
        let proto_id = backend::mint_message_id();
        let echo_id = crate::live::message_id(&jid, &proto_id);
        let dispatched = self.send_backend_outcome(BackendCommand::SendInteractiveResponse {
            chat_jid: jid.clone(),
            send_id: Some(proto_id.clone()),
            message_id: proto,
            sender_jid,
            from_me: false,
            is_list,
            choice_id,
            choice_text: choice_text.clone(),
        });
        self.conversation.sent_counter += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let echo = Message {
            delivery: Some(if dispatched {
                core::model::Delivery::Sending
            } else {
                core::model::Delivery::Failed
            }),
            ..Message::mine(echo_id, choice_text.clone(), "…")
        };
        self.session.protocol_ids.insert(echo_id, proto_id.clone());
        self.push_local_message(chat_id, now, echo);
        if let Some(session) = &mut self.session.live {
            if let Some(store) = &session.store {
                let mut archived =
                    backend::LiveMessage::text(proto_id, jid, None, choice_text, now, true);
                archived.delivery = Some(if dispatched {
                    backend::DeliveryState::Sending
                } else {
                    backend::DeliveryState::Failed
                });
                let _ = store.upsert_message(&archived, 0);
            }
        }
        self.sync_conversation();
    }
}
