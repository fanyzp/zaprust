//! WhatsApp-style inline formatting for message text.
//!
//! WhatsApp uses `*bold*`, `_italic_`, `~strikethrough~`, and `` `mono` ``
//! (plus triple-backtick blocks). This module parses that syntax into an
//! egui [`LayoutJob`] so bubbles can render it for real instead of
//! showing the raw markers. Deliberately small: no links, no headings,
//! no nesting beyond one level, matching what WhatsApp itself does.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontFamily, FontId, Galley, Stroke, TextFormat};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Style {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) strike: bool,
    pub(crate) mono: bool,
    pub(crate) mention: bool,
}

#[cfg(test)]
fn parse(text: &str) -> Vec<(String, Style)> {
    parse_mentions(text, &[])
}

/// Like [`parse`], with the message's resolved mention spans
/// (each the full display text of one mention, leading `@`
/// included, e.g. `@Fahri Maulana - IF'26` or `@+6281234567890`).
/// At an `@` boundary a known span wins by longest match, so a
/// multi-word display name highlights whole instead of only its
/// first word; text the spans do not cover keeps the plain
/// single-token and number-form rules.
pub(crate) fn parse_mentions(text: &str, spans: &[String]) -> Vec<(String, Style)> {
    let chars: Vec<char> = text.chars().collect();
    // Longest first, as char vectors for direct comparison
    // against the text's own char vector.
    let mut span_chars: Vec<Vec<char>> = spans.iter().map(|s| s.chars().collect()).collect();
    span_chars.sort_by_key(|s| std::cmp::Reverse(s.len()));
    span_chars.retain(|s| s.len() > 1 && s[0] == '@');
    let mut out: Vec<(String, Style)> = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    let flush = |out: &mut Vec<(String, Style)>, cur: &mut String, style: Style| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), style));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        // Mentions at a word boundary (WhatsApp highlights these).
        if c == '@' && (i == 0 || chars[i - 1].is_whitespace()) {
            // A resolved span for this message, longest match:
            // the whole display name is the mention, however
            // many words it has.
            let span_len = span_chars
                .iter()
                .find(|s| {
                    chars[i..].starts_with(s.as_slice())
                        && chars
                            .get(i + s.len())
                            .is_none_or(|next| !next.is_alphanumeric() && *next != '_')
                })
                .map(Vec::len);
            if let Some(len) = span_len {
                flush(&mut out, &mut cur, Style::default());
                out.push((
                    chars[i..i + len].iter().collect(),
                    Style { mention: true, ..Style::default() },
                ));
                i += len;
                continue;
            }
            // Number form: `@+<digits>`, the way a phone mention
            // is written and the way the display fallback formats
            // one. The `+` is part of the mention; without this
            // rule the token scan below stops before it starts
            // and the number paints as raw text.
            if i + 2 < chars.len() && chars[i + 1] == '+' && chars[i + 2].is_ascii_digit() {
                let mut j = i + 2;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                flush(&mut out, &mut cur, Style::default());
                out.push((
                    chars[i..j].iter().collect(),
                    Style { mention: true, ..Style::default() },
                ));
                i = j;
                continue;
            }
            // Single token: `@word`.
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '.')
            {
                j += 1;
            }
            if j > i + 1 {
                flush(&mut out, &mut cur, Style::default());
                out.push((
                    chars[i..j].iter().collect(),
                    Style { mention: true, ..Style::default() },
                ));
                i = j;
                continue;
            }
        }
        let marker = match c {
            '*' => Some((Style { bold: true, ..Style::default() }, '*')),
            '_' => Some((Style { italic: true, ..Style::default() }, '_')),
            '~' => Some((Style { strike: true, ..Style::default() }, '~')),
            '`' => Some((Style { mono: true, ..Style::default() }, '`')),
            _ => None,
        };
        if let Some((style, m)) = marker {
            // Find the closing marker with non-empty content between.
            if let Some(rel) = chars[i + 1..].iter().position(|&x| x == m) {
                let end = i + 1 + rel;
                let inner: String = chars[i + 1..end].iter().collect();
                if !inner.is_empty() && !inner.starts_with(' ') && !inner.ends_with(' ') {
                    flush(&mut out, &mut cur, Style::default());
                    out.push((inner, style));
                    i = end + 1;
                    continue;
                }
            }
        }
        cur.push(c);
        i += 1;
    }
    flush(&mut out, &mut cur, Style::default());
    out
}

/// The per-frame body path's job cache: a bubble
/// body is re-laid-out on every frame its row paints, and
/// building its LayoutJob re-parses the WhatsApp markers from
/// scratch each time. The job is a pure function of the body
/// text and the style inputs, so jobs are cached under
/// (message ID, body hash, style inputs) and reused while the
/// message's text stands. The cache is bounded: at the cap it
/// clears wholesale rather than evicting entry by entry,
/// because a full cache means the working set has moved on
/// (a long scroll) and the stale entries are worthless anyway.
/// Thread-local because layout happens on the UI thread only.
const JOB_CACHE_CAP: usize = 256;

#[derive(PartialEq, Eq, Hash)]
struct JobCacheKey {
    msg_id: u64,
    body_hash: u64,
    size_bits: u32,
    color: u32,
    code_bg: u32,
    mention_color: u32,
    leading_bits: u32,
    /// The resolved mention spans the job was built with:
    /// two bodies with the same text but different spans lay
    /// out differently, so the spans ride in the key.
    spans_hash: u64,
}

/// FNV fold of a mention span set, for [`JobCacheKey`].
fn spans_hash(spans: &[String]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for span in spans {
        for b in span.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

thread_local! {
    static JOB_CACHE: std::cell::RefCell<std::collections::HashMap<JobCacheKey, egui::text::LayoutJob>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn body_hash(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The cached twin of [`job`]: same output, but a repeat call
/// for the same message and unchanged body returns the stored
/// job instead of re-parsing.
#[allow(clippy::too_many_arguments)]
fn job_cached(
    msg_id: u64,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    mention_spans: &[String],
) -> egui::text::LayoutJob {
    let key = JobCacheKey {
        msg_id,
        body_hash: body_hash(text),
        size_bits: size.to_bits(),
        color: u32::from_be_bytes(color.to_srgba_unmultiplied()),
        code_bg: u32::from_be_bytes(code_bg.to_srgba_unmultiplied()),
        mention_color: u32::from_be_bytes(mention_color.to_srgba_unmultiplied()),
        leading_bits: leading.map_or(0, f32::to_bits),
        spans_hash: spans_hash(mention_spans),
    };
    JOB_CACHE.with(|cache| {
        if let Some(job) = cache.borrow().get(&key) {
            return job.clone();
        }
        let built = job_mentions(text, size, color, code_bg, mention_color, leading, mention_spans);
        let mut cache = cache.borrow_mut();
        if cache.len() >= JOB_CACHE_CAP {
            cache.clear();
        }
        cache.insert(key, built.clone());
        built
    })
}

/// The block structure of one line: WhatsApp's block syntax is
/// line-based (a fenced code block opens and closes on its own
/// line, a list item starts its line), so the job builder
/// classifies each line before the inline parser sees it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BlockLine<'a> {
    /// A normal line: inline formatting applies.
    Text(&'a str),
    /// One line inside a fenced code block: mono, no inline
    /// parsing, no marker characters.
    Code(&'a str),
    /// A list item: the marker to paint (a bullet, or the item's
    /// own number) and the item text, which still parses inline.
    Item(String, &'a str),
}

/// Classifies one line, tracking the fence state across lines.
/// A fence delimiter line (three or more backticks at the line's
/// start, an optional language tag after them) opens or closes
/// the state and renders nothing itself. The state records the
/// opening run's length: only a run at least that long closes
/// the block, so a three-backtick line inside a four-backtick
/// block stays literal code instead of ending the block early
/// (and letting the math gate read the lines after it as
/// formulas).
pub(crate) fn block_line<'a>(line: &'a str, in_fence: &mut Option<usize>) -> Option<BlockLine<'a>> {
    let trimmed = line.trim_start();
    let run = trimmed.bytes().take_while(|b| *b == b'`').count();
    if run >= 3 {
        match *in_fence {
            // A shorter run inside the block is code, not a
            // closing fence.
            Some(open) if run < open => {}
            Some(_) => {
                *in_fence = None;
                return None;
            }
            None => {
                // The run is stored whole: narrowing it to
                // a byte would wrap a 260-backtick opener
                // to 4, and a four-backtick line would then
                // close a block the opener never ended.
                *in_fence = Some(run);
                return None;
            }
        }
    }
    if in_fence.is_some() {
        return Some(BlockLine::Code(line));
    }
    for marker in ["- ", "• "] {
        if let Some(item) = trimmed.strip_prefix(marker) {
            return Some(BlockLine::Item("•  ".to_owned(), item));
        }
    }
    // An ordered item: one to three digits, a dot, a space.
    let digits = trimmed.len() - trimmed.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=3).contains(&digits) {
        if let Some(item) = trimmed[digits..].strip_prefix(". ") {
            return Some(BlockLine::Item(format!("{}  ", &trimmed[..digits + 1]), item));
        }
    }
    Some(BlockLine::Text(line))
}

fn job(
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
) -> egui::text::LayoutJob {
    job_mentions(text, size, color, code_bg, mention_color, leading, &[])
}

/// Like [`job`], with the message's resolved mention spans
/// (see [`parse_mentions`]).
#[allow(clippy::too_many_arguments)]
fn job_mentions(
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    mention_spans: &[String],
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = FontId::proportional(size);
    let mut in_fence = None;
    // Rows are separated by appending the newline before each
    // rendered line after the first, so a fence delimiter (which
    // renders nothing) never leaves a blank row behind, wherever
    // it sits.
    let mut started = false;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some(block) = block_line(line, &mut in_fence) else { continue };
        if started {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: plain.clone(),
                    color,
                    line_height: leading,
                    ..Default::default()
                },
            );
        }
        started = true;
        match block {
            BlockLine::Code(code) => {
                job.append(
                    code,
                    0.0,
                    TextFormat {
                        font_id: FontId::monospace(size - 1.0),
                        color,
                        background: code_bg,
                        line_height: leading,
                        ..Default::default()
                    },
                );
            }
            BlockLine::Item(marker, item) => {
                job.append(
                    &marker,
                    0.0,
                    TextFormat {
                        font_id: plain.clone(),
                        color,
                        line_height: leading,
                        ..Default::default()
                    },
                );
                append_inline(
                    &mut job,
                    item,
                    size,
                    color,
                    code_bg,
                    mention_color,
                    leading,
                    mention_spans,
                );
            }
            BlockLine::Text(line) => {
                append_inline(
                    &mut job,
                    line,
                    size,
                    color,
                    code_bg,
                    mention_color,
                    leading,
                    mention_spans,
                );
            }
        }
    }
    // Direction arrives handled: callers pass the display
    // form of their text (core::bidi: Arabic reshaped into
    // contextual forms, paragraphs reordered into visual
    // order), so this job lays out strictly left to right
    // like every other. An earlier right-alignment shortcut
    // for RTL text lived here; it double-applied direction
    // once the real transform existed and broke the bubble
    // geometry, so it is gone.
    job
}

/// Appends one line's inline-parsed segments to the job.
#[allow(clippy::too_many_arguments)]
fn append_inline(
    job: &mut egui::text::LayoutJob,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    mention_spans: &[String],
) {
    for (segment, style) in parse_mentions(text, mention_spans) {
        job.append(&segment, 0.0, style_format(style, size, color, code_bg, mention_color, leading));
    }
}

/// The text format one parsed style paints with: the single
/// mapping the inline parser's segments render through, shared
/// with the math body layout (see `crate::latex`), which flows
/// the same segments around typeset formulas.
#[allow(clippy::too_many_arguments)]
pub(crate) fn style_format(
    style: Style,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
) -> TextFormat {
    if style.mention {
        TextFormat {
            font_id: FontId::new(size, FontFamily::Name("bold".into())),
            color: mention_color,
            line_height: leading,
            ..Default::default()
        }
    } else if style.mono {
        TextFormat {
            font_id: FontId::monospace(size - 1.0),
            color,
            background: code_bg,
            line_height: leading,
            ..Default::default()
        }
    } else if style.bold {
        TextFormat {
            font_id: FontId::new(size, FontFamily::Name("bold".into())),
            color,
            line_height: leading,
            ..Default::default()
        }
    } else if style.italic {
        TextFormat {
            font_id: FontId::new(size, FontFamily::Name("oblique".into())),
            color,
            line_height: leading,
            ..Default::default()
        }
    } else if style.strike {
        TextFormat {
            font_id: FontId::proportional(size),
            color,
            strikethrough: Stroke::new(1.0_f32, color),
            line_height: leading,
            ..Default::default()
        }
    } else {
        TextFormat {
            font_id: FontId::proportional(size),
            color,
            line_height: leading,
            ..Default::default()
        }
    }
}

/// Lays out `text` with WhatsApp formatting, wrapped at `wrap` pixels.
pub(crate) fn galley(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    wrap: f32,
) -> Arc<Galley> {
    galley_leading(ui, text, size, color, code_bg, mention_color, wrap, None)
}

/// Like [`galley`], with an explicit line height (in points) for
/// every row: the bubble body text passes about 1.5x its font
/// size for the airier rounded-modern reading rhythm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn galley_leading(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    wrap: f32,
    leading: Option<f32>,
) -> Arc<Galley> {
    let mut layout = job(text, size, color, code_bg, mention_color, leading);
    layout.wrap.max_width = wrap;
    // Rows break at word boundaries (then dashes, then
    // punctuation), never inside a word that fits whole on a
    // line of its own: a mid-word split with no hyphen reads
    // as corruption. A single unbroken token longer than the
    // wrap (a long link, a pasted hash) still breaks, through
    // the break candidates' last-resort fallback, so it wraps
    // inside the bubble instead of overflowing it.
    layout.wrap.break_anywhere = false;
    ui.ctx().fonts_mut(|f| f.layout_job(layout))
}

/// Like [`galley_leading`], for a bubble body on the
/// per-frame paint path: the layout job comes from the
/// bounded cache in [`job_cached`], keyed by the message's ID
/// and body hash, so a steady frame does not re-parse a body
/// it has already laid out.
#[allow(clippy::too_many_arguments)]
pub(crate) fn galley_leading_for(
    ui: &egui::Ui,
    msg_id: u64,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    wrap: f32,
    leading: Option<f32>,
) -> Arc<Galley> {
    galley_leading_for_mentions(
        ui,
        msg_id,
        text,
        size,
        color,
        code_bg,
        mention_color,
        wrap,
        leading,
        &[],
    )
}

/// Like [`galley_leading_for`], with the message's resolved
/// mention spans (see [`parse_mentions`]): the bubble body
/// path passes the spans its message resolved to, so a
/// multi-word display name highlights whole.
#[allow(clippy::too_many_arguments)]
pub(crate) fn galley_leading_for_mentions(
    ui: &egui::Ui,
    msg_id: u64,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    wrap: f32,
    leading: Option<f32>,
    mention_spans: &[String],
) -> Arc<Galley> {
    let mut layout =
        job_cached(msg_id, text, size, color, code_bg, mention_color, leading, mention_spans);
    layout.wrap.max_width = wrap;
    layout.wrap.break_anywhere = false;
    ui.ctx().fonts_mut(|f| f.layout_job(layout))
}

/// The single-line width of one message's formatted body,
/// measured with the message's resolved mention spans: the
/// measure must parse with the same spans the paint pass
/// uses, or the two would disagree on the body's width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure_for_mentions(
    ui: &egui::Ui,
    msg_id: u64,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    mention_spans: &[String],
) -> f32 {
    galley_leading_for_mentions(
        ui,
        msg_id,
        text,
        size,
        color,
        code_bg,
        mention_color,
        f32::INFINITY,
        None,
        mention_spans,
    )
    .size()
    .x
}

#[cfg(test)]
mod tests {
    use super::block_line;
    use super::job;
    use super::parse;
    use super::parse_mentions;
    use super::BlockLine;
    use super::Style;
    use eframe::egui::{Color32, FontFamily};

    /// The body of the demo showcase message (showcase chat):
    /// one bubble mixing every WhatsApp span, `*bold*`, `` `mono` ``
    /// and `~strike~`.
    fn showcase_body() -> String {
        for chat in core::model::demo_chats() {
            if let Some(msg) = core::model::demo_messages_for(chat.id)
                .into_iter()
                .find(|m| m.body.contains("probably"))
            {
                return msg.body;
            }
        }
        panic!("the demo showcase message exists");
    }

    #[test]
    fn showcase_message_parses_to_the_intended_spans() {
        let body = showcase_body();
        let parts = parse(&body);
        let styled: Vec<(&str, Style)> = parts
            .iter()
            .map(|(t, s)| (t.as_str(), *s))
            .filter(|(_, s)| *s != Style::default())
            .collect();
        assert!(styled.contains(&("gift exchange", Style { bold: true, ..Style::default() })));
        assert!(styled.contains(&("300k", Style { mono: true, ..Style::default() })));
        assert!(styled.contains(&("probably", Style { strike: true, ..Style::default() })));
        // The spans tile the plain text exactly: no marker
        // characters survive, and no character is dropped,
        // doubled or reordered.
        let plain: String = parts.iter().map(|(t, _)| t.as_str()).collect();
        let expected: String = body.chars().filter(|c| !matches!(c, '*' | '`' | '~')).collect();
        assert_eq!(plain, expected);
    }

    /// The union of the solid triangles of one colour in a row
    /// mesh. Backgrounds and strike/underline lines tessellate
    /// as solid (single-uv) triangles, unlike textured glyph
    /// quads, so this isolates exactly what is painted for them.
    fn solid_union(
        mesh: &eframe::egui::Mesh,
        color: eframe::egui::Color32,
    ) -> Option<eframe::egui::Rect> {
        let mut union: Option<eframe::egui::Rect> = None;
        for tri in mesh.indices.as_chunks::<3>().0 {
            let vs = [
                mesh.vertices[tri[0] as usize],
                mesh.vertices[tri[1] as usize],
                mesh.vertices[tri[2] as usize],
            ];
            if vs.iter().all(|v| v.color == color && v.uv == vs[0].uv) {
                for v in vs {
                    match &mut union {
                        None => union = Some(eframe::egui::Rect::from_min_max(v.pos, v.pos)),
                        Some(r) => r.extend_with(v.pos),
                    }
                }
            }
        }
        union
    }

    /// The struck word in the showcase message
    /// must not render overlapped: the layout contract
    /// that keeps it clean is pinned here at the two widths the
    /// bubble paints this body at on a 1440x900 desktop (the
    /// measure-pass cap and the final inner width once the
    /// bubble hugs its rows): glyphs never advance over a
    /// neighbour, the strike is a single thin band spanning
    /// exactly the struck word and sitting in the middle of its
    /// line box, and the mono background covers exactly its own
    /// span.
    #[test]
    fn showcase_strike_band_covers_exactly_the_struck_word() {
        let body = showcase_body();
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let text_color = eframe::egui::Color32::WHITE;
        let code_bg = eframe::egui::Color32::from_gray(60);
        let mut checked = 0;
        let mut out = ctx.run_pass(input, |ctx| {
            eframe::egui::Area::new(eframe::egui::Id::unique("markdown-layout-test")).show(ctx, |ui| {
                for wrap in [602.0, 585.0] {
                    let galley = super::galley_leading(
                        ui,
                        &body,
                        crate::theme::TEXT_BODY,
                        text_color,
                        code_bg,
                        eframe::egui::Color32::BLUE,
                        wrap,
                        Some(crate::theme::TEXT_BODY * 1.5),
                    );
                    assert_eq!(galley.rows.len(), 2, "showcase wraps to two rows at {wrap}");
                    for row in &galley.rows {
                        for pair in row.glyphs.windows(2) {
                            let end = pair[0].pos.x + pair[0].advance_width;
                            assert!(
                                pair[1].pos.x >= end - 1.01,
                                "glyph {:?} starts at {:.2}, over the advance of {:?} ending at {:.2}",
                                pair[1].chr,
                                pair[1].pos.x,
                                pair[0].chr,
                                end
                            );
                        }
                    }
                    let row =
                        galley.rows.iter().find(|r| r.text().contains("probably")).expect("row with the struck word");
                    // The whole message is ASCII, so the byte
                    // offset of the word is its glyph offset.
                    let text: String = row.glyphs.iter().map(|g| g.chr).collect();
                    let start = text.find("probably").expect("word in row");
                    let word = &row.glyphs[start..start + "probably".len()];
                    let span = (word[0].pos.x, word[word.len() - 1].max_x());
                    let band = solid_union(&row.visuals.mesh, text_color).expect("strike band tessellated");
                    assert!(
                        (band.left() - span.0).abs() <= 2.0,
                        "band starts at {:.1}, word at {:.1}",
                        band.left(),
                        span.0
                    );
                    assert!(
                        (band.right() - span.1).abs() <= 2.0,
                        "band ends at {:.1}, word at {:.1}",
                        band.right(),
                        span.1
                    );
                    assert!(band.height() <= 2.0, "strike band is one thin line, got {:.1} tall", band.height());
                    let (top, bottom) = word.iter().fold((f32::MAX, f32::MIN), |(t, b), g| {
                        let r = g.logical_rect();
                        (t.min(r.top()), b.max(r.bottom()))
                    });
                    let mid = band.center().y;
                    assert!(
                        mid >= top + (bottom - top) * 0.25 && mid <= top + (bottom - top) * 0.75,
                        "strike at {mid:.1} sits in the middle of the word's line box {top:.1}..{bottom:.1}"
                    );
                    let first = &galley.rows[0];
                    let text0: String = first.glyphs.iter().map(|g| g.chr).collect();
                    let mstart = text0.find("300k").expect("mono span in first row");
                    let mono = &first.glyphs[mstart..mstart + "300k".len()];
                    let mspan = (mono[0].pos.x, mono[mono.len() - 1].max_x());
                    let bg = solid_union(&first.visuals.mesh, code_bg).expect("mono background tessellated");
                    assert!(
                        (bg.left() - mspan.0).abs() <= 2.5 && (bg.right() - mspan.1).abs() <= 2.5,
                        "mono background {:.1}..{:.1} covers its span {:.1}..{:.1}",
                        bg.left(),
                        bg.right(),
                        mspan.0,
                        mspan.1
                    );
                    checked += 1;
                }
            });
        });
        out.textures_delta.clear();
        assert_eq!(checked, 2);
    }

    /// The job cache key's body hash must be stable for the
    /// same body and move for a different one, or the cache
    /// would serve one message's layout for another's text.
    #[test]
    fn body_hash_is_stable_and_text_sensitive() {
        assert_eq!(super::body_hash("hello *world*"), super::body_hash("hello *world*"));
        assert_ne!(super::body_hash("hello *world*"), super::body_hash("hello *there*"));
        assert_ne!(super::body_hash(""), super::body_hash("x"));
    }

    #[test]
    fn parses_mentions() {
        let parts = parse("@everyone meeting on *Thursday* ok");
        assert_eq!(parts[0].0, "@everyone");
        assert!(parts[0].1.mention);
        assert!(parts.iter().any(|p| p.1.bold && p.0 == "Thursday"));
        // An @ inside a word (email-like) is not a mention.
        let parts = parse("send it to a@b.id please");
        assert!(parts.iter().all(|p| !p.1.mention));
    }

    /// The owner evidence, end to end at this layer: the
    /// substituted body of a group message whose mentions
    /// resolved to multi-word display names (suffix and
    /// punctuation included) plus one number-form mention.
    /// Every mention highlights whole; the trailing plain word
    /// does not.
    #[test]
    fn parses_full_multiword_mention_spans() {
        let spans = vec![
            "@Fahri Maulana - IF'26".to_owned(),
            "@Rizky Banyu - IF'26".to_owned(),
            "@+6285196519731".to_owned(),
        ];
        let parts = parse_mentions(
            "@Fahri Maulana - IF'26 @+6285196519731 @Rizky Banyu - IF'26 wokk",
            &spans,
        );
        let mentions: Vec<&str> =
            parts.iter().filter(|p| p.1.mention).map(|p| p.0.as_str()).collect();
        assert_eq!(
            mentions,
            vec!["@Fahri Maulana - IF'26", "@+6285196519731", "@Rizky Banyu - IF'26"]
        );
        // The whole message is one number-form mention.
        let parts = parse_mentions("@+6285196519731", &spans);
        assert_eq!(parts.len(), 1);
        assert!(parts[0].1.mention);
    }

    /// Longest match wins when one resolved name prefixes
    /// another, and a span only matches where it stands whole:
    /// a name that merely prefixes the text's next word does
    /// not swallow it.
    #[test]
    fn mention_spans_match_longest_and_whole() {
        let spans = vec!["@Rizky".to_owned(), "@Rizky Banyu".to_owned()];
        let parts = parse_mentions("@Rizky Banyu ok", &spans);
        assert_eq!(parts[0].0, "@Rizky Banyu");
        assert!(parts[0].1.mention);
        let parts = parse_mentions("@RizkyBanyu ok", &spans);
        assert_eq!(parts[0].0, "@RizkyBanyu");
    }

    /// A number-form mention highlights with no span knowledge
    /// at all: the `@+<digits>` form is how a phone mention is
    /// written, and it used to paint as raw text because the
    /// token scan rejected the `+`.
    #[test]
    fn parses_number_form_mentions() {
        let parts = parse("@+6285196519731");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].0, "@+6285196519731");
        assert!(parts[0].1.mention);
        let parts = parse("cc @+6285196519731 wokk");
        assert!(parts.iter().any(|p| p.1.mention && p.0 == "@+6285196519731"));
        // A bare `+` or an @ inside a word is still not a mention.
        let parts = parse("a+b and a@b.id");
        assert!(parts.iter().all(|p| !p.1.mention));
    }

    /// Without recorded spans, a multi-word name is NOT
    /// extended: only the first token tags, exactly as before.
    /// Multi-word highlighting is earned by a recorded
    /// participant mention, never guessed from the text.
    #[test]
    fn unrecorded_multiword_text_is_not_extended() {
        let parts = parse("@Fahri Maulana - IF'26 wokk");
        let mentions: Vec<&str> =
            parts.iter().filter(|p| p.1.mention).map(|p| p.0.as_str()).collect();
        assert_eq!(mentions, vec!["@Fahri"]);
    }

    #[test]
    fn parses_whatsapp_markers() {
        let parts = parse("hello *world* and _italic_ ~strike~ `code` plain");
        let texts: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(
            texts,
            vec!["hello ", "world", " and ", "italic", " ", "strike", " ", "code", " plain"]
        );
        assert!(parts[1].1.bold);
        assert!(parts[3].1.italic);
        assert!(parts[5].1.strike);
        assert!(parts[7].1.mono);
    }

    #[test]
    fn unclosed_or_empty_markers_stay_literal() {
        let parts = parse("2 * 3 = 6 and *not closed");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].1, Style::default());
    }

    fn section_text(
        job: &eframe::egui::text::LayoutJob,
        section: &eframe::egui::text::LayoutSection,
    ) -> String {
        job.text[section.byte_range.start.0..section.byte_range.end.0].to_string()
    }

    fn job_text(job: &eframe::egui::text::LayoutJob) -> String {
        job.sections.iter().map(|section| section_text(job, section)).collect()
    }

    #[test]
    fn block_lines_classify_lists_and_fences() {
        let mut in_fence = None;
        assert_eq!(
            block_line("- milk", &mut in_fence),
            Some(BlockLine::Item("•  ".to_owned(), "milk"))
        );
        assert_eq!(
            block_line("• bread", &mut in_fence),
            Some(BlockLine::Item("•  ".to_owned(), "bread"))
        );
        assert_eq!(
            block_line("1. first", &mut in_fence),
            Some(BlockLine::Item("1.  ".to_owned(), "first"))
        );
        assert_eq!(
            block_line("12. twelfth", &mut in_fence),
            Some(BlockLine::Item("12.  ".to_owned(), "twelfth"))
        );
        assert_eq!(
            block_line("1.5 not a list", &mut in_fence),
            Some(BlockLine::Text("1.5 not a list"))
        );
        assert_eq!(block_line("-5 degrees", &mut in_fence), Some(BlockLine::Text("-5 degrees")));
        assert_eq!(block_line("plain", &mut in_fence), Some(BlockLine::Text("plain")));
        assert_eq!(block_line("```", &mut in_fence), None);
        assert!(in_fence.is_some());
        // Inside a fence, list markers are literal code.
        assert_eq!(
            block_line("- not a list", &mut in_fence),
            Some(BlockLine::Code("- not a list"))
        );
        assert_eq!(block_line("```rust", &mut in_fence), None);
        assert!(in_fence.is_none());
    }

    /// A shorter fence inside a longer block stays code: a
    /// three-backtick line inside a four-backtick block does
    /// not close it, so the lines after it (a `$x$` among
    /// them) still render as literal code, never as math.
    #[test]
    fn shorter_fences_stay_code_inside_a_longer_block() {
        let mut in_fence = None;
        assert_eq!(block_line("````", &mut in_fence), None);
        assert_eq!(in_fence, Some(4));
        assert_eq!(
            block_line("```", &mut in_fence),
            Some(BlockLine::Code("```")),
            "three backticks do not close a four-backtick block"
        );
        assert_eq!(
            block_line("$x$ stays literal", &mut in_fence),
            Some(BlockLine::Code("$x$ stays literal"))
        );
        assert_eq!(block_line("````", &mut in_fence), None);
        assert!(in_fence.is_none(), "the matching run closes the block");
        assert_eq!(
            block_line("$x$ is math again", &mut in_fence),
            Some(BlockLine::Text("$x$ is math again"))
        );
        // A longer run closes too: the close needs at least
        // the opening length, not exactly it.
        let mut in_fence = None;
        assert_eq!(block_line("```", &mut in_fence), None);
        assert_eq!(block_line("`````", &mut in_fence), None);
        assert!(in_fence.is_none());
    }

    /// A very long opener keeps its whole length: a
    /// 260-backtick opener narrowed to a byte would wrap
    /// to 4, and a four-backtick line would then close a
    /// block the opener never ended, letting the math gate
    /// read the lines after it as formulas.
    #[test]
    fn a_very_long_opener_keeps_its_whole_length() {
        let opener = "`".repeat(260);
        let mut in_fence = None;
        assert_eq!(block_line(&opener, &mut in_fence), None);
        assert_eq!(in_fence, Some(260));
        assert_eq!(
            block_line("````", &mut in_fence),
            Some(BlockLine::Code("````")),
            "four backticks do not close a 260-backtick block"
        );
        assert_eq!(
            block_line("$x$ stays literal", &mut in_fence),
            Some(BlockLine::Code("$x$ stays literal"))
        );
        assert_eq!(block_line(&opener, &mut in_fence), None);
        assert!(in_fence.is_none(), "the matching run closes the block");
        assert_eq!(
            block_line("$x$ is math again", &mut in_fence),
            Some(BlockLine::Text("$x$ is math again"))
        );
    }

    #[test]
    fn job_renders_lists_and_code_blocks() {
        let text = "groceries:\n- milk\n- *fresh* bread\n2. eggs\n```\nlet x = -1;\n```\ndone";
        let job =
            job(text, 14.0, Color32::WHITE, Color32::from_gray(40), Color32::LIGHT_BLUE, None);
        assert_eq!(
            job_text(&job),
            "groceries:\n•  milk\n•  fresh bread\n2.  eggs\nlet x = -1;\ndone"
        );
        // The code line is one monospace section on the code
        // background; the fence delimiters never appear.
        let code = job
            .sections
            .iter()
            .find(|s| section_text(&job, s) == "let x = -1;")
            .expect("code section");
        assert_eq!(code.format.font_id.family, FontFamily::Monospace);
        assert_eq!(code.format.background, Color32::from_gray(40));
        // Inline formatting still applies inside list items.
        let fresh =
            job.sections.iter().find(|s| section_text(&job, s) == "fresh").expect("bold section");
        assert_eq!(fresh.format.font_id.family, FontFamily::Name("bold".into()));
    }

    #[test]
    fn job_fence_at_the_edges_leaves_no_blank_rows() {
        let fenced = job(
            "```\ncode\n```",
            14.0,
            Color32::WHITE,
            Color32::from_gray(40),
            Color32::LIGHT_BLUE,
            None,
        );
        assert_eq!(job_text(&fenced), "code");
        let plain = job(
            "plain\ntext",
            14.0,
            Color32::WHITE,
            Color32::from_gray(40),
            Color32::LIGHT_BLUE,
            None,
        );
        assert_eq!(job_text(&plain), "plain\ntext");
    }

    /// Lays out `body` the way a bubble paints it (same size,
    /// same leading, same wrap) inside a throwaway pass.
    fn bubble_galley(body: &str, wrap: f32) -> std::sync::Arc<eframe::egui::Galley> {
        let ctx = eframe::egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let mut galley = None;
        let mut out = ctx.run_pass(input, |ctx| {
            eframe::egui::Area::new(eframe::egui::Id::unique("wrap-test")).show(ctx, |ui| {
                galley = Some(super::galley_leading(
                    ui,
                    body,
                    crate::theme::TEXT_BODY,
                    eframe::egui::Color32::WHITE,
                    eframe::egui::Color32::from_gray(60),
                    eframe::egui::Color32::BLUE,
                    wrap,
                    Some(crate::theme::TEXT_BODY * 1.5),
                ));
            });
        });
        out.textures_delta.clear();
        galley.expect("galley laid out")
    }

    /// The shipped bubble split "install" across rows
    /// ("inst" / "all") because the wrap allowed a break at any
    /// character. Rows must break at word boundaries: joining
    /// the trailing fragment of one row with the leading
    /// fragment of the next must never rebuild a word that
    /// would have fitted whole inside the wrap.
    #[test]
    fn wrapping_never_splits_a_word_that_fits() {
        let body = showcase_body();
        for wrap in [602.0, 585.0, 300.0, 190.0] {
            let galley = bubble_galley(&body, wrap);
            let rows: Vec<String> =
                galley.rows.iter().map(|r| r.glyphs.iter().map(|g| g.chr).collect()).collect();
            assert!(rows.len() >= 2, "showcase wraps at {wrap}");
            for pair in rows.windows(2) {
                let tail: String = pair[0]
                    .chars()
                    .rev()
                    .take_while(|c| c.is_alphanumeric())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                let head: String = pair[1].chars().take_while(|c| c.is_alphanumeric()).collect();
                if tail.is_empty() || head.is_empty() {
                    continue;
                }
                let rejoined = format!("{tail}{head}");
                let width = bubble_galley(&rejoined, f32::INFINITY).size().x;
                assert!(
                    width > wrap,
                    "rows split the word {rejoined:?} at wrap {wrap}: {:?} / {:?}",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    /// The other half of the wrap contract: a token longer
    /// than the bubble (a link, a hash) must still break
    /// across rows instead of overflowing, and every row it
    /// produces stays inside the wrap.
    #[test]
    fn overlong_token_still_breaks_inside_the_wrap() {
        let token = "a".repeat(90);
        let body = format!("see {token} end");
        let galley = bubble_galley(&body, 200.0);
        assert!(galley.rows.len() >= 4, "the token breaks across rows: {}", galley.rows.len());
        for row in &galley.rows {
            let width = row.glyphs.iter().map(|g| g.max_x()).fold(0.0_f32, f32::max);
            assert!(width <= 200.5, "row stays inside the wrap, got {width}");
        }
    }

    /// Paint layer: the row mesh is what the tessellator
    /// copies verbatim into the frame's triangles, so a glyph
    /// that paints twice would show up
    /// here as extra vertices. Every glyph of the showcase
    /// body, styled or plain, owns exactly one textured quad
    /// (four vertices) whose corners are its atlas cell rect, and
    /// spaces own none. Solid geometry (the mono background,
    /// the strike band) tessellates as single-uv triangles and
    /// is not counted as glyph paint.
    #[test]
    fn every_glyph_paints_as_exactly_one_quad() {
        let body = showcase_body();
        let galley = bubble_galley(&body, 585.0);
        for row in &galley.rows {
            let mesh = &row.visuals.mesh;
            let textured_glyphs = row.glyphs.iter().filter(|g| g.chr != ' ').count();
            let mut textured_tris = 0;
            for tri in mesh.indices.as_chunks::<3>().0 {
                let vs: Vec<_> = tri.iter().map(|&i| mesh.vertices[i as usize]).collect();
                if !(vs[0].uv == vs[1].uv && vs[1].uv == vs[2].uv) {
                    textured_tris += 1;
                }
            }
            assert_eq!(
                textured_tris,
                textured_glyphs * 2,
                "one textured quad (two triangles) per glyph in row {:?}",
                row.text()
            );
            for (i, glyph) in row.glyphs.iter().enumerate() {
                let start = glyph.first_vertex as usize;
                // The next glyph's first vertex bounds this
                // glyph's range; the last glyph is followed
                // only by solid geometry, so its own quad is
                // the first four vertices of its range.
                let end =
                    row.glyphs.get(i + 1).map(|n| n.first_vertex as usize).unwrap_or(usize::MAX);
                if glyph.chr == ' ' {
                    // A trailing space has no next glyph to
                    // bound it; the triangle count above already
                    // proves it painted nothing.
                    if i + 1 < row.glyphs.len() {
                        assert_eq!(end, start, "a space paints no quad");
                    }
                    continue;
                }
                let verts = &mesh.vertices[start..(start + 4).min(mesh.vertices.len())];
                assert_eq!(verts.len(), 4, "glyph {:?} has a quad", glyph.chr);
                if i + 1 < row.glyphs.len() {
                    assert_eq!(end, start + 4, "glyph {:?} owns exactly four vertices", glyph.chr);
                }
                // The quad a glyph paints is its atlas cell
                // placed at the glyph's position plus the
                // cell's bearing offset.
                let rect = eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::new(
                        glyph.pos.x + glyph.uv_rect.offset[0],
                        glyph.pos.y + glyph.uv_rect.offset[1],
                    ),
                    eframe::egui::Vec2::new(glyph.uv_rect.size[0], glyph.uv_rect.size[1]),
                );
                let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
                let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
                for v in verts {
                    min_x = min_x.min(v.pos.x);
                    min_y = min_y.min(v.pos.y);
                    max_x = max_x.max(v.pos.x);
                    max_y = max_y.max(v.pos.y);
                }
                assert!(
                    (min_x - rect.min.x).abs() <= 0.01
                        && (min_y - rect.min.y).abs() <= 0.01
                        && (max_x - rect.max.x).abs() <= 0.01
                        && (max_y - rect.max.y).abs() <= 0.01,
                    "glyph {:?} quad covers its atlas cell rect",
                    glyph.chr
                );
            }
        }
    }
}
