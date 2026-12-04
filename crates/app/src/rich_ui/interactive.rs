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
    /// in the answer proto of the family the original
    /// arrived as, and the answer echoes locally as a text
    /// message quoting the original, the way WhatsApp shows
    /// it (the picked label under the original's name and
    /// words).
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
        // The original message, for the answer's flavor and
        // the echo's quote: the flavor picks the answer
        // proto, a template answer also names the button's
        // index, and the quote names the original's sender
        // (the chat's title in a DM, where messages carry no
        // sender name of their own) over its body.
        let original = self.conversation.conversation.iter().find(|m| m.id == msg_id);
        let (flavor, choice_index, quoted_sender, quoted_body) = match original {
            Some(orig) => {
                let (flavor, index) = match &orig.kind {
                    core::model::MessageKind::Buttons { buttons, flavor, .. } => {
                        let picked = buttons
                            .iter()
                            .find(|b| b.id == choice_id)
                            .or_else(|| buttons.iter().find(|b| b.text == choice_text));
                        // A template answer names the button
                        // by its wire index, which the button
                        // carries from translation: the
                        // position among the surviving buttons
                        // is wrong whenever translation dropped
                        // one (an unknown kind, an empty
                        // label) ahead of the pick.
                        let index = match picked {
                            Some(button) => button.index,
                            None => 0,
                        };
                        (*flavor, index)
                    }
                    _ => (core::model::ButtonsFlavor::Buttons, 0),
                };
                let sender = orig.sender.clone().or_else(|| {
                    self.chatlist.chats.iter().find(|c| c.id == chat_id).map(|c| c.title.clone())
                });
                (flavor, index, sender, Some(orig.body.clone()))
            }
            None => (core::model::ButtonsFlavor::Buttons, 0, None, None),
        };
        let wire_flavor = match flavor {
            core::model::ButtonsFlavor::Buttons => backend::LiveButtonsFlavor::Buttons,
            core::model::ButtonsFlavor::Template => backend::LiveButtonsFlavor::Template,
            core::model::ButtonsFlavor::Interactive => backend::LiveButtonsFlavor::Interactive,
        };
        let sender_jid = self.session.sender_jids.get(&msg_id).cloned();
        let proto_id = backend::mint_message_id();
        let echo_id = crate::live::message_id(&jid, &proto_id);
        // The echo renders as plain text, so the answer's
        // wire spec is retained under its ID: a failed
        // answer's retry re-dispatches the answer from this
        // record instead of resending the label as text.
        self.session.interactive_answers.insert(
            echo_id,
            crate::state::InteractiveAnswer {
                message_id: proto.clone(),
                sender_jid: sender_jid.clone(),
                is_list,
                flavor: wire_flavor,
                choice_index,
                choice_id: choice_id.clone(),
                choice_text: choice_text.clone(),
            },
        );
        let dispatched = self.send_backend_outcome(BackendCommand::SendInteractiveResponse {
            chat_jid: jid.clone(),
            send_id: Some(proto_id.clone()),
            message_id: proto,
            sender_jid,
            from_me: false,
            is_list,
            flavor: wire_flavor,
            choice_index,
            choice_id,
            choice_text: choice_text.clone(),
        });
        self.conversation.sent_counter += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let mut echo = Message {
            delivery: Some(if dispatched {
                core::model::Delivery::Sending
            } else {
                core::model::Delivery::Failed
            }),
            ..Message::mine(echo_id, choice_text.clone(), "…")
        };
        echo.quoted_sender = quoted_sender.clone();
        echo.quoted_body = quoted_body.clone();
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
                archived.quoted_sender = quoted_sender;
                archived.quoted_body = quoted_body;
                let _ = store.upsert_message(&archived, 0);
            }
        }
        self.sync_conversation();
    }
}
