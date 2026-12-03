//! Composer spell checking: a pure-Rust Hunspell
//! engine (spellbook) over two bundled dictionaries, English
//! (en_US) and Indonesian (id_ID), whose sources and licenses
//! live beside them in `assets/dicts/`. A word passes when
//! either dictionary accepts it: the app's users write both
//! languages, often in one message, and flagging the other
//! language's words would make the feature noise.
//!
//! The checker never flags: tokens touching digits, tokens
//! fused into a URL, email, handle or path (see
//! `address_fused` for the exact test), all-caps acronyms,
//! the user's personal words, names the session knows
//! (contacts and chat titles), and the word currently being
//! typed (the caret's word is unfinished by definition).

use std::collections::HashSet;
use std::ops::Range;

const EN_AFF: &str = include_str!("../assets/dicts/en_US.aff");
const EN_DIC: &str = include_str!("../assets/dicts/en_US.dic");
const ID_AFF: &str = include_str!("../assets/dicts/id_ID.aff");
const ID_DIC: &str = include_str!("../assets/dicts/id_ID.dic");

/// The spell checker: both dictionaries plus the user's own
/// word sets. Built once per app run; the dictionaries are
/// large but parse in well under a frame's budget at startup.
pub(crate) struct SpellChecker {
    en: spellbook::Dictionary,
    id: spellbook::Dictionary,
    personal: HashSet<String>,
    known_names: HashSet<String>,
}

impl SpellChecker {
    /// Builds the checker from the bundled dictionaries and
    /// the user's personal words. A dictionary that fails to
    /// parse is a build defect, so this returns `None` and
    /// the composer simply shows no underlines (the settings
    /// toggle stays honest: no engine, no marks, and the
    /// failure is logged).
    pub(crate) fn new(personal_words: &[String]) -> Option<Self> {
        let en = match spellbook::Dictionary::new(EN_AFF, EN_DIC) {
            Ok(dict) => dict,
            Err(error) => {
                tracing::warn!("en_US dictionary failed to parse: {error}");
                return None;
            }
        };
        let id = match spellbook::Dictionary::new(ID_AFF, ID_DIC) {
            Ok(dict) => dict,
            Err(error) => {
                tracing::warn!("id_ID dictionary failed to parse: {error}");
                return None;
            }
        };
        Some(Self {
            en,
            id,
            personal: personal_words.iter().map(|w| w.to_lowercase()).collect(),
            known_names: HashSet::new(),
        })
    }

    /// Replaces the personal word set (the Settings editor
    /// saves through here).
    pub(crate) fn set_personal(&mut self, words: &[String]) {
        self.personal = words.iter().map(|w| w.to_lowercase()).collect();
    }

    /// Adds session-known names (contact names, chat titles,
    /// group member names) as known words: a name the user
    /// talks to is never a misspelling.
    pub(crate) fn add_names<I: IntoIterator<Item = String>>(&mut self, names: I) {
        for name in names {
            for token in tokenize(&name) {
                let word = &name[token];
                if word.chars().count() > 1 {
                    self.known_names.insert(word.to_lowercase());
                }
            }
        }
    }

    /// Whether one word is spelled correctly: either
    /// dictionary, the personal set, or the known names.
    /// Capitalization is tried as written, lowercased, and
    /// sentence-cased, because Hunspell's case handling for
    /// proper nouns differs between the two dictionaries.
    pub(crate) fn accepts(&self, word: &str) -> bool {
        if word.chars().count() < 2 {
            return true;
        }
        let lower = word.to_lowercase();
        if self.personal.contains(&lower) || self.known_names.contains(&lower) {
            return true;
        }
        if self.en.check(word) || self.id.check(word) {
            return true;
        }
        if self.en.check(&lower) || self.id.check(&lower) {
            return true;
        }
        let mut chars = lower.chars();
        if let Some(first) = chars.next() {
            let titled: String = first.to_uppercase().chain(chars).collect();
            if self.en.check(&titled) || self.id.check(&titled) {
                return true;
            }
        }
        false
    }

    /// The byte ranges of `text` that are misspelled. The
    /// token containing `caret` (a byte offset, when the
    /// caller knows it) is never flagged: it is the word
    /// being typed.
    pub(crate) fn misspellings(&self, text: &str, caret: Option<usize>) -> Vec<Range<usize>> {
        let bytes = text.as_bytes();
        // The whitespace-delimited chunks and their `@` marks,
        // computed once for the whole text: the fusion test
        // below consults them per token, and rescanning to the
        // chunk boundaries for every token made one long
        // unspaced string quadratic work.
        let chunks = fused_chunks(bytes);
        let mut chunk_idx = 0usize;
        let mut out = Vec::new();
        for range in tokenize(text) {
            while chunk_idx + 1 < chunks.len() && chunks[chunk_idx].1 <= range.start {
                chunk_idx += 1;
            }
            let chunk = chunks.get(chunk_idx).copied().unwrap_or((0, 0, false));
            let word = &text[range.clone()];
            if let Some(caret) = caret {
                if range.contains(&caret) || caret == range.end {
                    continue;
                }
            }
            // A token fused to a digit (abc123, H2O split as
            // H and O) is a code or a formula, not prose.
            let before = range.start.checked_sub(1).map(|i| bytes[i]);
            let after = bytes.get(range.end).copied();
            if before.is_some_and(|b| b.is_ascii_digit())
                || after.is_some_and(|b| b.is_ascii_digit())
            {
                continue;
            }
            // URLs, emails, handles and paths: a token fused
            // into an address-like string is not prose. The
            // fusion test looks at both sides of the token
            // (see `address_fused`): a sentence-final word in
            // front of a full stop is prose and is checked.
            if address_fused(bytes, &range, chunk) {
                continue;
            }
            // All-caps runs are acronyms and initialisms.
            if word.chars().count() > 1 && word.chars().all(|c| !c.is_lowercase()) {
                continue;
            }
            if !self.accepts(word) {
                out.push(range);
            }
        }
        out
    }
}

/// Whether the token at `range` is fused into an address-like
/// string (a URL, an email, a handle, a path, a file name):
/// text the checker must leave alone. Two shapes count. An
/// `@` anywhere in the token's whitespace-delimited chunk
/// marks an email or a handle, whichever side of it the token
/// sits on. Otherwise the token must be joined through `.`,
/// `/` or `:` to more address characters: punctuation directly
/// beside the token that leads, through more of the same
/// punctuation, to a letter or a digit (example.com,
/// host/path, scheme://host). A sentence-final word fails
/// both tests: its full stop leads to a space or to the end
/// of the text, so the word is checked like any other.
/// Address characters are ASCII by
/// definition, so the scan runs on bytes.
/// The whitespace-delimited chunks of `bytes`, each with
/// whether it contains an `@`: the chunk-level half of the
/// fusion test, computed once per text so the per-token test
/// never rescans to the boundaries.
fn fused_chunks(bytes: &[u8]) -> Vec<(usize, usize, bool)> {
    let mut chunks = Vec::new();
    let mut start: Option<usize> = None;
    let mut has_at = false;
    for (i, b) in bytes.iter().enumerate() {
        if b.is_ascii_whitespace() {
            if let Some(lo) = start.take() {
                chunks.push((lo, i, has_at));
                has_at = false;
            }
        } else {
            if start.is_none() {
                start = Some(i);
            }
            has_at = has_at || *b == b'@';
        }
    }
    if let Some(lo) = start {
        chunks.push((lo, bytes.len(), has_at));
    }
    chunks
}

fn address_fused(bytes: &[u8], range: &Range<usize>, chunk: (usize, usize, bool)) -> bool {
    const PUNCT: &[u8] = b"./:";
    if chunk.2 {
        return true;
    }
    // Fused forward: the punctuation after the token leads to
    // a letter or a digit before anything else intervenes.
    let mut i = range.end;
    if i < bytes.len() && PUNCT.contains(&bytes[i]) {
        while i < bytes.len() && PUNCT.contains(&bytes[i]) {
            i += 1;
        }
        if i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            return true;
        }
    }
    // Fused backward: the mirror image in front of the token.
    let mut j = range.start;
    if j > 0 && PUNCT.contains(&bytes[j - 1]) {
        while j > 0 && PUNCT.contains(&bytes[j - 1]) {
            j -= 1;
        }
        if j > 0 && bytes[j - 1].is_ascii_alphanumeric() {
            return true;
        }
    }
    false
}

/// Word tokens in `text`: maximal runs of letters with
/// internal apostrophes kept (don't, l'amour) and
/// surrounding apostrophes trimmed ('besok', users'),
/// returned as byte ranges. Anything else separates.
fn tokenize(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (index, ch) in text.char_indices() {
        let part = ch.is_alphabetic() || ch == '\'' || ch == '\u{2019}';
        match (part, start) {
            (true, None) => start = Some(index),
            (false, Some(begin)) => {
                out.push(begin..index);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(begin) = start {
        out.push(begin..text.len());
    }
    // Surrounding apostrophes are punctuation, not part of
    // the word: a leading one ('besok' -> besok, a quoted
    // word checked as itself) and a trailing one (users' ->
    // users) are trimmed from every token. Internal
    // apostrophes stay (don't, l'amour).
    for range in &mut out {
        while range.start < range.end {
            let head = &text[range.start..range.end];
            let Some(first) = head.chars().next() else { break };
            if first == '\'' || first == '\u{2019}' {
                range.start += first.len_utf8();
            } else {
                break;
            }
        }
        while range.end > range.start {
            let tail = &text[range.start..range.end];
            let Some(last) = tail.chars().next_back() else { break };
            if last == '\'' || last == '\u{2019}' {
                range.end -= last.len_utf8();
            } else {
                break;
            }
        }
    }
    out.retain(|range| !range.is_empty());
    out
}

impl crate::state::App {
    /// Paints the spell-check underlines for the composer
    /// draft: the checker is built lazily on first
    /// use and seeded with the names this session knows (chat
    /// titles and the live name directory, refreshed when the
    /// open chat changes). Underlines come from the edit's
    /// own galley, so they sit exactly under the painted
    /// words through wrapping and scrolling.
    pub(crate) fn paint_spell_underlines(
        &mut self,
        ui: &mut egui::Ui,
        output: &egui::text_edit::TextEditOutput,
        t: core::theme::Tokens,
    ) {
        if self.settings.spell_checker.is_none() {
            self.settings.spell_checker = SpellChecker::new(&self.settings.spell_personal);
        }
        if self.settings.spell_names_chat != Some(self.chatlist.selected_chat) {
            self.settings.spell_names_chat = Some(self.chatlist.selected_chat);
            let mut names: Vec<String> =
                self.chatlist.chats.iter().map(|c| c.title.clone()).collect();
            if let Some(session) = &self.session.live {
                names.extend(session.names.values().cloned());
            }
            if let Some(checker) = &mut self.settings.spell_checker {
                checker.add_names(names);
            }
        }
        let Some(checker) = &self.settings.spell_checker else {
            return;
        };
        let draft = self.conversation.composer.draft.clone();
        let caret = output.cursor_range.and_then(|range| {
            let char_index: usize = range.primary.index.into();
            draft.char_indices().nth(char_index).map(|(byte, _)| byte).or(Some(draft.len()))
        });
        let ranges = checker.misspellings(&draft, caret);
        if ranges.is_empty() {
            return;
        }
        let color = crate::theme::rgb(t.danger).gamma_multiply(0.85);
        let painter =
            ui.painter().clone().with_clip_rect(output.text_clip_rect.intersect(ui.clip_rect()));
        let origin = output.galley_pos;
        // The char span of every range, from one forward pass
        // over the draft: the ranges arrive in text order, so
        // a single cursor counts each character once instead
        // of recounting every range's prefix from the start.
        let mut spans: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        let mut counted = 0usize;
        let mut chars_seen = 0usize;
        for range in &ranges {
            chars_seen += draft[counted..range.start].chars().count();
            let start_char = chars_seen;
            let end_char = start_char + draft[range.clone()].chars().count();
            spans.push((start_char, end_char));
            counted = range.end;
            chars_seen = end_char;
        }
        for segments in underline_segments_all(&output.galley, &spans, origin) {
            for (x0, x1, y) in segments {
                let mut points = Vec::new();
                let mut x = x0;
                let mut up = false;
                while x < x1 {
                    points.push(egui::pos2(x, if up { y - 1.3 } else { y }));
                    x += 2.0;
                    up = !up;
                }
                points.push(egui::pos2(x1, y));
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, color)));
            }
        }
    }
}

/// The underline segments for one character span in a
/// galley: one (x0, x1, y) per row the span touches, in
/// screen coordinates. Glyphs are walked in order, which is
/// the text's character order for the left-to-right
/// languages the bundled dictionaries cover.
#[cfg(test)]
fn underline_segments(
    galley: &egui::Galley,
    start_char: usize,
    end_char: usize,
    origin: egui::Pos2,
) -> Vec<(f32, f32, f32)> {
    underline_segments_all(galley, &[(start_char, end_char)], origin)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// The underline segments for every character span in a
/// galley, resolved in one walk over the glyphs: the glyph
/// positions are visited once per paint, not once per span,
/// and each span collects the same per-row segments
/// [`underline_segments`] would give it on its own. The
/// spans arrive in text order, as the checker's ranges do.
fn underline_segments_all(
    galley: &egui::Galley,
    spans: &[(usize, usize)],
    origin: egui::Pos2,
) -> Vec<Vec<(f32, f32, f32)>> {
    let mut out: Vec<Vec<(f32, f32, f32)>> = spans.iter().map(|_| Vec::new()).collect();
    // One open segment per span on the current row.
    let mut open: Vec<Option<(f32, f32)>> = spans.iter().map(|_| None).collect();
    let mut char_index = 0usize;
    for row in &galley.rows {
        for slot in open.iter_mut() {
            *slot = None;
        }
        for glyph in &row.glyphs {
            let index = char_index;
            char_index += 1;
            if glyph.chr == '\n' {
                continue;
            }
            let x0 = glyph.pos.x;
            let x1 = glyph.pos.x + glyph.size().x;
            for (slot, &(start_char, end_char)) in open.iter_mut().zip(spans.iter()) {
                if index >= start_char && index < end_char {
                    *slot = Some(match *slot {
                        None => (x0, x1),
                        Some((lo, hi)) => (lo.min(x0), hi.max(x1)),
                    });
                }
            }
        }
        let y = origin.y + row.rect().bottom() - 1.0;
        for (segments, slot) in out.iter_mut().zip(open.iter()) {
            if let Some((x0, x1)) = slot {
                segments.push((origin.x + x0, origin.x + x1, y));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker() -> SpellChecker {
        SpellChecker::new(&[]).expect("the bundled dictionaries parse")
    }

    #[test]
    fn english_words_pass_and_typos_flag() {
        let checker = checker();
        assert!(checker.accepts("hello"));
        assert!(checker.accepts("message"));
        assert!(checker.accepts("don't"));
        assert!(!checker.accepts("helo"));
        assert!(!checker.accepts("mesage"));
    }

    #[test]
    fn indonesian_affixed_words_pass() {
        // The affix rules are the whole point of bundling the
        // real dictionary: prefixes and suffixes must resolve.
        let checker = checker();
        for word in [
            "menggunakan",
            "diketahui",
            "pembelajaran",
            "memperbaiki",
            "kebersamaan",
            "terima",
            "kasih",
            "besok",
            "rapat",
        ] {
            assert!(checker.accepts(word), "Indonesian word rejected: {word}");
        }
        assert!(!checker.accepts("menggunakann"));
        assert!(!checker.accepts("pembelajran"));
    }

    #[test]
    fn both_languages_pass_in_one_text() {
        let checker = checker();
        let text = "Besok pagi kita meeting di kantor, jangan lupa membawa laptop";
        assert!(
            checker.misspellings(text, None).is_empty(),
            "mixed text flagged: {:?}",
            checker.misspellings(text, None)
        );
    }

    #[test]
    fn addresses_and_codes_are_never_flagged() {
        let checker = checker();
        for text in [
            "lihat https://example.com/path ya",
            "kirim ke rifan@example.id besok",
            "kode OTP1234 dan H2O",
            "tanya @fanyzp nanti",
            "buka file spell.rs dan laporan.pdf ya",
            "lihat example.com dulu",
            "rapat jam 12:30 besok",
        ] {
            assert!(
                checker.misspellings(text, None).is_empty(),
                "address-like text flagged: {text}"
            );
        }
    }

    #[test]
    fn sentence_final_typos_are_flagged() {
        // The old address rule exempted any token touching
        // a full stop, so the last word of every sentence
        // escaped the checker. All three typos in the draft
        // below must flag, in both languages, and a correctly
        // spelled sentence-final word still passes.
        let checker = checker();
        let text = "Helo, the mesage is redy.";
        let flagged: Vec<&str> =
            checker.misspellings(text, None).iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(flagged, ["Helo", "mesage", "redy"]);
        let text = "Kita mulai pembelajran.";
        let flagged: Vec<&str> =
            checker.misspellings(text, None).iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(flagged, ["pembelajran"]);
        assert!(checker.misspellings("This message is ready.", None).is_empty());
        assert!(checker.misspellings("Kita akan menggunakan ini besok.", None).is_empty());
    }

    #[test]
    fn single_quoted_words_are_checked_as_themselves() {
        // Tokenize kept a
        // leading apostrophe in the token, so a correctly
        // spelled word in single quotes ('besok') matched
        // neither dictionary and was falsely underlined. A
        // quoted word is checked as itself now: a correct
        // one passes in both languages, a misspelled one
        // still flags with the quotes outside the flagged
        // range. Intra-word apostrophes are untouched:
        // don't and users' behave exactly as before, and a
        // token of nothing but apostrophes vanishes.
        let checker = checker();
        assert!(checker.misspellings("kata dia 'besok' ya", None).is_empty());
        assert!(checker.misspellings("he said 'hello' twice", None).is_empty());
        assert!(checker.misspellings("kata dia \u{2019}besok\u{2019} ya", None).is_empty());
        let text = "kata dia 'besko' ya";
        let flagged: Vec<&str> =
            checker.misspellings(text, None).iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(flagged, ["besko"]);
        let text = "he said 'helo' twice";
        let flagged: Vec<&str> =
            checker.misspellings(text, None).iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(flagged, ["helo"]);
        assert!(checker.misspellings("we don't know", None).is_empty());
        assert!(checker.misspellings("the users' group chat", None).is_empty());
        assert!(checker.misspellings("an '' mark", None).is_empty());
    }

    #[test]
    fn the_caret_word_is_never_flagged() {
        let checker = checker();
        let text = "saya sedang mengetik mesag";
        let caret = text.len();
        assert!(checker.misspellings(text, Some(caret)).is_empty());
        assert_eq!(checker.misspellings(text, None).len(), 1);
    }

    #[test]
    fn personal_words_and_names_pass() {
        let mut checker = SpellChecker::new(&["zaprust".to_owned()]).unwrap();
        checker.add_names(["Rifan Saputra".to_owned()]);
        assert!(checker.accepts("zaprust"));
        assert!(checker.accepts("Rifan"));
        assert!(checker.accepts("Saputra"));
    }

    #[test]
    fn acronyms_are_never_flagged() {
        let checker = checker();
        assert!(checker.misspellings("API dan USB serta HDMI", None).is_empty());
    }

    /// The one-walk resolver must give every span exactly
    /// the segments the per-span resolver gives it, on a
    /// galley with wrapping, a newline, and spans that touch
    /// several rows.
    #[test]
    fn underline_segments_all_matches_per_span_walks() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let text = "helo wrld this is a mesage\nand anothr one here".to_owned();
        let mut galley = None;
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                galley = Some(ui.fonts_mut(|f| {
                    f.layout(
                        text.clone(),
                        egui::FontId::proportional(15.0),
                        egui::Color32::WHITE,
                        120.0,
                    )
                }));
            });
        });
        // No renderer will ever apply this frame's texture
        // deltas; clear them so dropping the output is quiet.
        frame.textures_delta.clear();
        let galley = galley.expect("the layout produced a galley");
        let origin = egui::pos2(10.0, 20.0);
        let spans = [(0, 4), (5, 9), (21, 27), (28, 34), (40, 44), (0, 44)];
        let all = underline_segments_all(&galley, &spans, origin);
        assert_eq!(all.len(), spans.len());
        for (segments, &(start, end)) in all.iter().zip(spans.iter()) {
            assert_eq!(
                *segments,
                underline_segments(&galley, start, end, origin),
                "span {start}..{end} resolves identically in one walk"
            );
            assert!(!segments.is_empty(), "span {start}..{end} paints at least one segment");
        }
    }
}
