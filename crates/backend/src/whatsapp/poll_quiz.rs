//! Quiz poll creations: resolving a quiz's correct option
//! from its creation payload, and creating polls through
//! the library in quiz or regular mode.

/// The correct option of a quiz poll creation, as its index into
/// the poll's options. The creation carries the answer as an
/// option carrying both its name and the hex of its SHA-256 hash;
/// match on the name first and fall back to the hash, so a sender
/// that fills only one of the two still resolves. Anything that
/// is not a quiz, or whose answer names no option, yields `None`.
pub(super) fn quiz_correct_index(
    poll: &whatsapp_rust::prelude::wa::message::PollCreationMessage,
) -> Option<usize> {
    if poll.poll_type != Some(whatsapp_rust::prelude::wa::message::PollType::QUIZ) {
        return None;
    }
    let answer = poll.correct_answer.as_option()?;
    if let Some(name) = answer.option_name.as_deref().filter(|n| !n.is_empty()) {
        if let Some(idx) = poll.options.iter().position(|o| o.option_name.as_deref() == Some(name))
        {
            return Some(idx);
        }
    }
    let hash = answer.option_hash.as_deref().filter(|h| !h.is_empty())?;
    poll.options.iter().position(|o| {
        o.option_name.as_deref().is_some_and(|n| {
            whatsapp_rust::wacore::poll::compute_option_hash(n)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                == hash
        })
    })
}

/// The message kind a locally created poll's upsert
/// carries: every option at zero votes, plus the quiz's
/// correct index when the poll is one.
pub(super) fn created_poll_kind(
    question: &str,
    options: &[String],
    multiple: bool,
    correct: Option<usize>,
) -> crate::LiveMessageKind {
    crate::LiveMessageKind::Poll {
        question: question.to_owned(),
        options: options.iter().map(|o| (o.clone(), 0)).collect(),
        multiple,
        my_votes: Vec::new(),
        correct,
    }
}

/// Creates a poll through the library: a quiz when a
/// correct index is given (single-select, the library
/// fixes its selectable count), a regular poll otherwise.
pub(super) async fn create_poll(
    client: &whatsapp_rust::Client,
    jid: whatsapp_rust::Jid,
    question: &str,
    options: &[String],
    multiple: bool,
    correct: Option<usize>,
) -> Result<whatsapp_rust::CreatedPoll, whatsapp_rust::PollError> {
    let selectable = if multiple { u32::try_from(options.len()).unwrap_or(1).max(1) } else { 1 };
    match correct {
        Some(correct_index) => {
            client.polls().create_quiz(jid, question, options, correct_index).await
        }
        None => client.polls().create(jid, question, options, selectable).await,
    }
}
