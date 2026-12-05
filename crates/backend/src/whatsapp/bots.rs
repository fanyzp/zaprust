//! The Meta AI bot directory: which first-party AI bot the
//! server offers this account, learned once per connect from
//! the library's bot directory (`Client::bots().list()`), and
//! the persona a send to that bot must carry.
//!
//! Availability is the server's decision, per account and
//! region: the directory either names the bot or it does not,
//! and this module never invents one. The session records the
//! offer as a chat-JID to persona-ID map (the send queues read
//! it to stamp outgoing bot messages; see
//! [`super::send::stamp_bot_persona`]) and reports it to the
//! app as [`crate::BackendEvent::MetaAiOffered`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use whatsapp_rust::{BotDefault, BotList, BotListEntry};

/// The session's bot offers: chat JID to persona ID, filled by
/// the connect-time directory fetch and read by the send path.
/// Behind the same mutex discipline as the session's other
/// shared books. The generation is the connect that recorded
/// the book's contents: each connect bumps it, and a fetch
/// records only while its generation is still current, so a
/// slow fetch from a superseded connection can neither clear
/// nor replace the newer connection's offer.
pub(super) struct BotOfferBook {
    personas: HashMap<String, String>,
    generation: u64,
}

/// The session's bot offers, with the generation of the
/// connect that recorded them (see [`BotOfferBook`]).
pub(super) type BotPersonas = Arc<Mutex<BotOfferBook>>;

/// A fresh, empty offer book for one session.
pub(super) fn new_bot_personas() -> BotPersonas {
    Arc::new(Mutex::new(BotOfferBook { personas: HashMap::new(), generation: 0 }))
}

/// Opens a directory fetch for the connection now
/// connecting: bumps the book's generation and returns
/// it, so the fetch's result records only while this
/// connection is still the newest one.
pub(super) fn begin_offer_fetch(personas: &BotPersonas) -> u64 {
    let mut book = personas.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    book.generation += 1;
    book.generation
}

/// The well-known service address of Meta's assistant. The bot
/// directory is the source of truth for whether THIS account is
/// offered the bot and under which persona; the address only
/// names which directory entry is the assistant (the same
/// address the reference clients single out).
const META_AI_BOT_USER: &str = "867051314767696";

/// Picks the Meta AI offer out of a bot directory listing, as
/// (chat JID, persona ID). The assistant's own entry wins
/// wherever it appears (the default slot or any section); with
/// no such entry, the directory's default bot is the offer:
/// the default slot is the one bot the server presents for the
/// rail, and on WhatsApp that bot is Meta AI. A listing with
/// neither offers this account no bot.
pub(super) fn meta_ai_offer(list: &BotList) -> Option<(String, String)> {
    offer_from(&list.flatten(), list.default_bot.as_ref())
}

/// The offer decision over a directory's flattened entries
/// and its default slot, split from [`meta_ai_offer`] so the
/// decision is testable with the entry types' own constructors
/// (the listing type itself has none).
fn offer_from(
    entries: &[BotListEntry],
    default: Option<&BotDefault>,
) -> Option<(String, String)> {
    if let Some(entry) = entries.iter().find(|e| e.jid.user.as_str() == META_AI_BOT_USER) {
        return Some((entry.jid.to_string(), entry.persona_id.clone()));
    }
    default.map(|default| (default.jid.to_string(), default.persona_id.clone()))
}

/// Records a connect-time directory fetch's offer in the
/// session's offer book, returning the offered chat JID:
/// an offer inserts (or replaces) its chat's persona; no
/// offer clears the book, so a reconnect that loses the
/// offer never leaves the previous connect's persona
/// stamping sends to that chat. The book holds only the
/// Meta AI offer (see [`meta_ai_offer`]), so clearing it
/// on `None` removes nothing else.
///
/// The fetch records only when `generation` is still the
/// book's current one, checked under the same lock as the
/// update: a fetch from a superseded connection returns
/// `None` and changes nothing, so its late `None` cannot
/// clear the newer connection's persona (and its late offer
/// cannot replace it either). Returns `Some(offered chat
/// JID)` for a recorded offer, `Some(None)` for a recorded
/// no-offer, and `None` when the fetch was superseded.
pub(super) fn record_offer(
    personas: &BotPersonas,
    generation: u64,
    offer: Option<(String, String)>,
) -> Option<Option<String>> {
    let mut book = personas.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if generation != book.generation {
        return None;
    }
    match offer {
        Some((jid, persona)) => {
            book.personas.insert(jid.clone(), persona);
            Some(Some(jid))
        }
        None => {
            book.personas.clear();
            Some(None)
        }
    }
}

/// The persona a send to `chat_jid` must carry, when the
/// directory offered that chat as a bot.
pub(super) fn persona_for(personas: &BotPersonas, chat_jid: &str) -> Option<String> {
    personas
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .personas
        .get(chat_jid)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::prelude::Jid;

    fn entry(user: &str, persona: &str) -> BotListEntry {
        BotListEntry::new(
            format!("{user}@bot").parse::<Jid>().expect("bot jid"),
            persona.to_owned(),
        )
    }

    fn default(user: &str, persona: &str) -> BotDefault {
        BotDefault::new(
            format!("{user}@bot").parse::<Jid>().expect("bot jid"),
            persona.to_owned(),
        )
    }

    #[test]
    fn the_assistants_own_entry_wins_over_the_default() {
        let entries = vec![entry("867051314767696", "867051314767696$760019659443059")];
        let default = default("1807055946647697", "1807055946647697$1");
        let offer = offer_from(&entries, Some(&default));
        assert_eq!(
            offer,
            Some((
                "867051314767696@bot".to_owned(),
                "867051314767696$760019659443059".to_owned()
            ))
        );
    }

    #[test]
    fn the_default_bot_is_the_offer_when_no_assistant_entry_exists() {
        let default = default("867051314767696", "867051314767696$760019659443059");
        let offer = offer_from(&[], Some(&default));
        assert_eq!(
            offer,
            Some((
                "867051314767696@bot".to_owned(),
                "867051314767696$760019659443059".to_owned()
            ))
        );
    }

    #[test]
    fn an_empty_directory_offers_nothing() {
        assert_eq!(offer_from(&[], None), None);
    }

    /// A reconnect whose directory names no bot clears the
    /// previous connect's persona: the send path must not
    /// keep stamping a persona the server no longer offers.
    #[test]
    fn a_reconnect_with_no_offer_clears_the_previous_persona() {
        let personas = new_bot_personas();
        let generation = begin_offer_fetch(&personas);
        let offered = record_offer(
            &personas,
            generation,
            Some(("867051314767696@bot".to_owned(), "persona-1".to_owned())),
        );
        assert_eq!(offered, Some(Some("867051314767696@bot".to_owned())));
        assert_eq!(persona_for(&personas, "867051314767696@bot").as_deref(), Some("persona-1"));
        assert_eq!(record_offer(&personas, generation, None), Some(None));
        assert_eq!(
            persona_for(&personas, "867051314767696@bot"),
            None,
            "no offer leaves no persona to stamp"
        );
    }

    /// A directory fetch from a superseded connection
    /// records nothing: its late no-offer must not clear
    /// the newer connection's persona, and its late offer
    /// must not replace it either. A no-offer from the
    /// current connection still clears.
    #[test]
    fn a_superseded_fetch_records_nothing() {
        let personas = new_bot_personas();
        let chat = "867051314767696@bot";
        let first = begin_offer_fetch(&personas);
        assert_eq!(
            record_offer(&personas, first, Some((chat.to_owned(), "persona-1".to_owned()))),
            Some(Some(chat.to_owned()))
        );
        let second = begin_offer_fetch(&personas);
        assert_eq!(
            record_offer(&personas, second, Some((chat.to_owned(), "persona-2".to_owned()))),
            Some(Some(chat.to_owned()))
        );
        assert_eq!(persona_for(&personas, chat).as_deref(), Some("persona-2"));
        assert_eq!(
            record_offer(&personas, first, None),
            None,
            "a superseded no-offer records nothing"
        );
        assert_eq!(
            persona_for(&personas, chat).as_deref(),
            Some("persona-2"),
            "the newer connection's persona stands"
        );
        assert_eq!(
            record_offer(&personas, first, Some((chat.to_owned(), "persona-1".to_owned()))),
            None,
            "a superseded offer records nothing either"
        );
        assert_eq!(persona_for(&personas, chat).as_deref(), Some("persona-2"));
        assert_eq!(record_offer(&personas, second, None), Some(None));
        assert_eq!(persona_for(&personas, chat), None, "a current no-offer still clears");
    }

    #[test]
    fn persona_lookup_reads_the_recorded_offer() {
        let personas = new_bot_personas();
        personas
            .lock()
            .expect("lock")
            .personas
            .insert("867051314767696@bot".to_owned(), "867051314767696$1".to_owned());
        assert_eq!(
            persona_for(&personas, "867051314767696@bot"),
            Some("867051314767696$1".to_owned())
        );
        assert_eq!(persona_for(&personas, "10000000001@s.whatsapp.net"), None);
    }
}
