use super::{
    bot_reply_id, bot_reply_payload, bot_reply_should_file, structured_text, BotReplyTracker,
};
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

// The filing book's rules, over the stream the
// `a_streamed_reply_files_under_one_id` test models:
// the first chunk creates the answer, later chunks
// edit it, and the newest text wins.

/// A stale chunk delivered after a newer one never
/// files: the transcript keeps the newer body, and the
/// final chunk still lands.
#[test]
fn a_stale_chunk_never_overwrites_a_newer_one() {
    let mut tracker = BotReplyTracker::default();
    assert!(tracker.accept("867051314767696@bot", "REPLY1", false, 10), "creation files");
    assert!(tracker.accept("867051314767696@bot", "REPLY1", true, 12), "a newer chunk files");
    assert!(
        !tracker.accept("867051314767696@bot", "REPLY1", true, 11),
        "an older chunk delivered late is refused"
    );
    assert!(
        tracker.accept("867051314767696@bot", "REPLY1", true, 13),
        "the final chunk still files"
    );
}

/// An edit whose target no chunk created here files
/// nothing: a chunk must not carry insert-or-replace
/// authority under an arbitrary message's ID.
#[test]
fn an_edit_target_no_stream_created_is_refused() {
    let mut tracker = BotReplyTracker::default();
    assert!(
        !tracker.accept("867051314767696@bot", "SOMEONE_ELSES_ID", true, 10),
        "an unknown edit target files nothing"
    );
    assert!(
        tracker.accept("867051314767696@bot", "SOMEONE_ELSES_ID", false, 10),
        "the creation of that ID is a stream of its own"
    );
    assert!(
        tracker.accept("867051314767696@bot", "SOMEONE_ELSES_ID", true, 11),
        "its edits file once the creation landed"
    );
}

/// Streams are scoped to their chat: the same answer ID
/// in another bot chat is another stream.
#[test]
fn streams_are_scoped_to_their_chat() {
    let mut tracker = BotReplyTracker::default();
    assert!(tracker.accept("111@bot", "REPLY1", false, 10));
    assert!(!tracker.accept("222@bot", "REPLY1", true, 11), "another chat's stream is unknown");
    assert!(tracker.accept("222@bot", "REPLY1", false, 11), "its own creation files");
}

/// A textless creation still registers its stream: the
/// first chunk of an answer can carry no text parts yet
/// (the rich response opens before its text arrives), and
/// the text edit that follows it must file instead of
/// being refused as an unknown target. The creation
/// itself files nothing: no empty bubble appears.
#[test]
fn a_textless_creation_registers_the_stream_for_its_text_edit() {
    let chat = "867051314767696@bot";
    let mut tracker = BotReplyTracker::default();
    assert!(
        !bot_reply_should_file(&mut tracker, chat, None, "REPLY1", 10, false),
        "a textless creation files nothing"
    );
    assert!(
        bot_reply_should_file(&mut tracker, chat, Some("REPLY1"), "REPLY2", 11, true),
        "the text edit that follows the textless creation files"
    );
    assert!(
        !bot_reply_should_file(&mut tracker, chat, Some("NOPE"), "REPLY3", 12, true),
        "an edit of a stream no chunk created still files nothing"
    );
}

/// A textless edit of a known stream files nothing but
/// leaves the stream open: the text edit after it still
/// files.
#[test]
fn a_textless_edit_of_a_known_stream_files_nothing_and_keeps_it_open() {
    let chat = "867051314767696@bot";
    let mut tracker = BotReplyTracker::default();
    assert!(bot_reply_should_file(&mut tracker, chat, None, "REPLY1", 10, true));
    assert!(
        !bot_reply_should_file(&mut tracker, chat, Some("REPLY1"), "REPLY2", 11, false),
        "a textless edit files nothing"
    );
    assert!(
        bot_reply_should_file(&mut tracker, chat, Some("REPLY1"), "REPLY3", 12, true),
        "the stream still files after its textless edit"
    );
}
