//! Global message search over the archive.

use super::*;

/// One hit of the global message search (design standard
/// section 25): an archived message whose visible text matched
/// the query, with the context the result list renders. The
/// body is the message's own text or its media caption; for an
/// unsupported message it is the payload label, the only text
/// that message has.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    /// JID of the chat the message belongs to.
    pub chat_jid: String,
    /// The message's id inside its chat.
    pub message_id: String,
    /// The sender's display name as archived.
    pub sender: String,
    /// The matched text (message body or media caption).
    pub body: String,
    /// Unix seconds.
    pub timestamp: i64,
    /// Whether the account owner sent the message.
    pub from_me: bool,
}

impl Store {
    /// Global message search over the archive (design standard
    /// section 25): every message, in any chat, whose visible
    /// text contains `query` as a case-insensitive substring,
    /// newest first, at most `limit` hits.
    ///
    /// Only text a reader of the conversation can see counts,
    /// mirroring core's one matcher (`visible_text`): a plain
    /// text message's body, a photo or video's caption, or a
    /// document's file name (a nameless document reads as
    /// "Document", the name the app conversion gives it). Every
    /// other media kind (audio, voice, sticker) has no
    /// searchable text: an audio file's caption slot carries
    /// its format label, not content, and a document never
    /// matches by its caption or body fallback. An unsupported
    /// message is the one exception: its body is its payload
    /// label and that label is the whole of what the message
    /// can say, so it matches on it. Deleted rows and
    /// view-once rows never match either.
    ///
    /// The match runs in SQL over the `search_text` column,
    /// which stores each row's lowercased searchable text from
    /// write time (see `searchable_text`), using `instr` for
    /// exact substring semantics: a zero-hit search decodes no
    /// payloads at all. Only candidate rows are decoded, to
    /// apply the deleted and view-once rules and to build the
    /// hit; a candidate whose payload does not decode is
    /// corrupt and is skipped, like every other reader skips
    /// it, never matched by its body column. Candidates are
    /// walked in result order until `limit` valid hits are
    /// collected or they run out.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT chat_jid, id, sender, body, timestamp, from_me, flags, data
             FROM messages
             WHERE instr(search_text, ?1) > 0
             ORDER BY timestamp DESC, id DESC, chat_jid DESC",
        )?;
        let rows = stmt.query_map(params![needle], |row| {
            let data_text: Option<String> = row.get(7)?;
            let sender: Option<String> = row.get(2)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                sender.unwrap_or_default(),
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)? != 0,
                row.get::<_, i64>(6)?,
                data_text,
            ))
        })?;
        let mut hits = Vec::new();
        for row in rows {
            let (chat_jid, message_id, sender, body, timestamp, from_me, flags, data_text) = row?;
            if flags & FLAG_DELETED != 0 {
                continue;
            }
            let data: MessageData = match data_text.as_deref() {
                None => MessageData::default(),
                Some(text) => match serde_json::from_str(text) {
                    Ok(data) => data,
                    Err(_) => continue,
                },
            };
            if data.view_once {
                continue;
            }
            // A document hit reports its file name as the
            // hit text: that is the text that matched, and
            // the snippet is built from it.
            let hit_body = match &data.kind {
                Some(backend::LiveMessageKind::Media {
                    media: backend::MediaKind::Document,
                    ..
                }) => searchable_text(&body, &data).unwrap_or(body),
                _ => body,
            };
            hits.push(SearchHit {
                chat_jid,
                message_id,
                sender,
                body: hit_body,
                timestamp,
                from_me,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }
}
