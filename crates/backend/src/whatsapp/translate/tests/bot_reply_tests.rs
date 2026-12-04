use super::{bot_reply_id, bot_reply_payload, structured_text};
use whatsapp_rust::prelude::wa;
use whatsapp_rust::prelude::MessageField;

/// Builds one bot-reply chunk payload: a MESSAGE_EDIT protocol
/// message whose edited message is an AI rich response with
/// the given text parts, keyed to the prompt message.
fn rich_chunk(parts: &[&str]) -> wa::message::ProtocolMessage {
    let mut rich = wa::AIRichResponseMessage::default();
    rich.submessages = parts
        .iter()
        .map(|text| {
            let mut sub = wa::AIRichResponseSubMessage::default();
            sub.message_text = Some((*text).to_owned());
            sub
        })
        .collect();
    let mut edited = wa::Message::default();
    edited.rich_response_message = MessageField::some(rich);
    let mut key = wa::MessageKey::default();
    key.id = Some("PROMPT1".to_owned());
    key.remote_jid = Some("867051314767696@bot".to_owned());
    let mut protocol = wa::message::ProtocolMessage::default();
    protocol.r#type = Some(wa::message::protocol_message::Type::MESSAGE_EDIT);
    protocol.key = MessageField::some(key);
    protocol.edited_message = MessageField::some(edited);
    protocol
}

/// A streamed answer files under one ID across its chunks:
/// the first chunk under its own stanza ID, every later chunk
/// under the stream's edit target (the first chunk's ID), and
/// each chunk's flattened text is the answer's whole body as
/// it stands, so the last chunk leaves the complete text.
#[test]
fn a_streamed_reply_files_under_one_id_with_the_final_text_last() {
    let chunks = [
        (rich_chunk(&["Photosynthesis is"]), None, "REPLY1"),
        (rich_chunk(&["Photosynthesis is", "how plants"]), Some("REPLY1"), "REPLY2"),
        (
            rich_chunk(&["Photosynthesis is", "how plants", "make food."]),
            Some("REPLY1"),
            "REPLY3",
        ),
    ];
    let mut filed: Vec<(String, String)> = Vec::new();
    for (protocol, edit_target, chunk_id) in &chunks {
        let edited = bot_reply_payload(protocol).expect("a rich-response edit is a bot chunk");
        let text = structured_text(edited).expect("the chunk carries text");
        filed.push((bot_reply_id(*edit_target, chunk_id).to_owned(), text));
    }
    assert_eq!(filed[0].0, "REPLY1");
    assert_eq!(filed[1].0, "REPLY1");
    assert_eq!(filed[2].0, "REPLY1");
    assert_eq!(filed[0].1, "Photosynthesis is");
    assert_eq!(filed[2].1, "Photosynthesis is\nhow plants\nmake food.");
}

/// A person's ordinary edit (a plain text edited message) is
/// not a bot chunk: it falls through to the generic edit arm.
#[test]
fn a_plain_text_edit_is_not_a_bot_chunk() {
    let mut edited = wa::Message::default();
    edited.conversation = Some("fixed wording".to_owned());
    let mut protocol = wa::message::ProtocolMessage::default();
    protocol.r#type = Some(wa::message::protocol_message::Type::MESSAGE_EDIT);
    protocol.edited_message = MessageField::some(edited);
    assert!(bot_reply_payload(&protocol).is_none());
}

/// A revoke carrying a rich response (a shape the wire never
/// produces for a bot answer) is not a bot chunk either: only
/// MESSAGE_EDIT payloads are.
#[test]
fn a_non_edit_protocol_payload_is_not_a_bot_chunk() {
    let mut protocol = rich_chunk(&["text"]);
    protocol.r#type = Some(wa::message::protocol_message::Type::REVOKE);
    assert!(bot_reply_payload(&protocol).is_none());
}

/// A rich response with no text parts is still a bot chunk
/// (it is consumed, never reported as an edit), it just files
/// no text yet.
#[test]
fn a_textless_rich_chunk_is_consumed_without_text() {
    let protocol = rich_chunk(&[]);
    let edited = bot_reply_payload(&protocol).expect("a rich-response edit is a bot chunk");
    assert_eq!(structured_text(edited), None);
}
