//! Typeset math in Meta AI message bodies.
//!
//! The assistant's answers carry LaTeX: inline formulas in
//! `$...$` (or `\(...\)`) and display formulas in `$$...$$` (or
//! `\[...\]`), and the reference client typesets them inside
//! the bubble. This module does the same for the Meta AI chat
//! path: [`segment`] splits a body into text and math segments,
//! each formula is typeset by latex-rust (a pure Rust TeX box
//! model over the STIX Two Math face) and rasterized once into
//! a cached egui texture, and [`body_layout`] flows the words
//! of the surrounding text around the formula images with
//! shared baselines, mirroring the line structure the markdown
//! body path produces (same block classification, same inline
//! styles, same leading). A body with no math yields `None`
//! and the caller keeps the ordinary galley path untouched.
//!
//! Behavior notes, by design:
//! - The message's stored text is never altered: copy and the
//!   context menu still work on the raw body, delimiters and
//!   all. Text selection highlighting is not registered for
//!   math bodies (the flow is not one galley); that is the
//!   accepted cost on this path, and only on this path.
//! - A formula latex-rust cannot typeset falls back to its raw
//!   source in the mono style: visibly code, never a fake
//!   render and never silently dropped.

use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

use crate::markdown::{self, BlockLine, Style};

/// One piece of a segmented body: a run of ordinary text, an
/// inline formula's TeX source, or a display formula's TeX
/// source (delimiters stripped in both math cases).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    Text(String),
    Inline(String),
    Display(String),
}

/// Whether a `$` at `open` (byte index of the dollar, with
/// `rest` the text after it) may open an inline formula: the
/// next character must exist and not be whitespace, the
/// currency guard that keeps "$5 and $10" prose.
fn inline_open_ok(rest: &str) -> bool {
    rest.chars().next().is_some_and(|c| !c.is_whitespace())
}

/// Whether the `$` ending a candidate inline formula may
/// close it: the character before it is not whitespace and
/// the character after it is not a digit (the other half of
/// the currency guard).
fn inline_close_ok(before: char, after: Option<char>) -> bool {
    !before.is_whitespace() && after.is_none_or(|c| !c.is_ascii_digit())
}

/// Finds the closing `$` for an inline formula whose content
/// starts at byte `from` in `text`, on the same line. Returns
/// the byte index of the closing dollar.
fn find_inline_close(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => return None,
            b'\\' => {
                // An escaped character inside the formula
                // (a `\$` is content, never the closer).
                i += 2;
                continue;
            }
            b'$' => {
                let before = text[..i].chars().next_back().unwrap_or(' ');
                let after = text[i + 1..].chars().next();
                if i > from && inline_close_ok(before, after) {
                    return Some(i);
                }
                return None;
            }
            _ => i += 1,
        }
    }
    None
}

/// Splits a body into text and math segments. Delimiters:
/// `$$...$$` and `\[...\]` are display, `$...$` and `\(...\)`
/// are inline; a `\$` is a literal dollar, never a delimiter.
/// An opener with no valid closer stays literal text, so a
/// stray dollar in prose renders as prose.
pub(crate) fn segment(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut out: Vec<Segment> = Vec::new();
    let mut cur = String::new();
    let mut i = 0usize;
    let flush = |out: &mut Vec<Segment>, cur: &mut String| {
        if !cur.is_empty() {
            out.push(Segment::Text(std::mem::take(cur)));
        }
    };
    while i < bytes.len() {
        // `\[...\]` display and `\(...\)` inline.
        if bytes[i] == b'\\' && i + 1 < bytes.len() && (bytes[i + 1] == b'[' || bytes[i + 1] == b'(')
        {
            let display = bytes[i + 1] == b'[';
            let closer = if display { "\\]" } else { "\\)" };
            if let Some(rel) = text[i + 2..].find(closer) {
                let content = &text[i + 2..i + 2 + rel];
                if !content.trim().is_empty() {
                    flush(&mut out, &mut cur);
                    out.push(if display {
                        Segment::Display(content.to_owned())
                    } else {
                        Segment::Inline(content.to_owned())
                    });
                    i += 2 + rel + 2;
                    continue;
                }
            }
            cur.push('\\');
            i += 1;
            continue;
        }
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'$' {
            cur.push('$');
            i += 2;
            continue;
        }
        if bytes[i] == b'$' {
            // `$$...$$` display first.
            if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                if let Some(rel) = text[i + 2..].find("$$") {
                    let content = &text[i + 2..i + 2 + rel];
                    if !content.trim().is_empty() {
                        flush(&mut out, &mut cur);
                        out.push(Segment::Display(content.to_owned()));
                        i += 2 + rel + 2;
                        continue;
                    }
                }
                cur.push('$');
                i += 1;
                continue;
            }
            let rest = &text[i + 1..];
            if inline_open_ok(rest) {
                if let Some(close) = find_inline_close(text, i + 1) {
                    let content = &text[i + 1..close];
                    flush(&mut out, &mut cur);
                    out.push(Segment::Inline(content.to_owned()));
                    i = close + 1;
                    continue;
                }
            }
            cur.push('$');
            i += 1;
            continue;
        }
        // Ordinary character: copy one full UTF-8 char.
        let ch_len = utf8_len(bytes[i]);
        cur.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    flush(&mut out, &mut cur);
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

/// Whether a body carries any math segment (outside fenced
/// code, which renders raw): the gate for the whole math path.
pub(crate) fn has_math(text: &str) -> bool {
    let mut in_fence = None;
    text.split('\n').any(|raw| {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match markdown::block_line(line, &mut in_fence) {
            Some(BlockLine::Text(l)) | Some(BlockLine::Item(_, l)) => {
                segment(l).iter().any(|s| !matches!(s, Segment::Text(_)))
            }
            _ => false,
        }
    })
}

// ----------------------------------------------------------------
// Typeset rendering: formula -> cached texture.

/// Raster supersampling: formulas render at three times the
/// point size and are drawn at the point size, so they stay
/// crisp on hidpi and merely downsampled at 1x.
const SUPER: f32 = 3.0;

/// The longest side, in pixels, one formula may rasterize
/// to (see [`render_math_uncached`]).
const MAX_MATH_RASTER_PX: f32 = 4096.0;

/// The most pixels, in total, one formula may rasterize to
/// (a 2048 by 2048 texture: 16 MiB of RGBA).
const MAX_MATH_RASTER_AREA_PX: f32 = 4_194_304.0;

struct Rendered {
    /// The texture handle stays owned here (in the cache, and
    /// in every layout that paints the formula): dropping it
    /// would free the texture under its painters.
    handle: egui::TextureHandle,
    /// Draw size in points.
    size: Vec2,
    /// Height above the baseline, in points.
    ascent: f32,
}

#[derive(PartialEq, Eq, Hash)]
struct MathKey {
    tex_hash: u64,
    display: bool,
    size_bits: u32,
    color: u32,
}

thread_local! {
    static MATH_CACHE: std::cell::RefCell<std::collections::HashMap<MathKey, Option<Arc<Rendered>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static MATH_FONT: std::cell::RefCell<Option<Option<latex_rust::MathFont>>> =
        const { std::cell::RefCell::new(None) };
}

const MATH_CACHE_CAP: usize = 128;

fn body_hash(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn dim_pt(dim: &latex_rust::Dim) -> f32 {
    match dim.as_ratio() {
        Some((num, den)) if den != 0 => num as f32 / den as f32,
        _ => 0.0,
    }
}

/// Typesets one formula, or returns None when latex-rust
/// rejects it (the caller falls back to the raw source).
/// Results, failures included, are cached per formula, style,
/// size and color.
fn render_math(
    ctx: &egui::Context,
    tex: &str,
    display: bool,
    size: f32,
    color: Color32,
) -> Option<Arc<Rendered>> {
    let key = MathKey {
        tex_hash: body_hash(tex),
        display,
        size_bits: size.to_bits(),
        color: u32::from_be_bytes(color.to_srgba_unmultiplied()),
    };
    if let Some(hit) = MATH_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let built = render_math_uncached(ctx, tex, display, size, color);
    MATH_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() >= MATH_CACHE_CAP {
            cache.clear();
        }
        cache.insert(key, built.clone());
    });
    built
}

fn render_math_uncached(
    ctx: &egui::Context,
    tex: &str,
    display: bool,
    size: f32,
    color: Color32,
) -> Option<Arc<Rendered>> {
    MATH_FONT.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(latex_rust::MathFont::stix_two_math().ok());
        }
        let font = slot.as_ref()?.as_ref()?;
        let size_dim = latex_rust::Dim::ratio((size * 1000.0) as i64, 1000);
        let style = if display {
            latex_rust::MathStyle::Display
        } else {
            latex_rust::MathStyle::Text
        };
        let ast = latex_rust::parse(tex).ok()?;
        let boxed = latex_rust::layout_with_em_size_pt(&ast, font, style, &size_dim).ok()?;
        // The box model measures in ems (a capital's height
        // comes back as a fraction of one em): points are the
        // em value times the em size. Cross-checked against
        // the raster's own pixel size at 72dpi * SUPER.
        let width = dim_pt(&boxed.width) * size;
        let height = dim_pt(&boxed.height) * size;
        let depth = dim_pt(&boxed.depth) * size;
        if width <= 0.0 || height + depth <= 0.0 {
            return None;
        }
        // The raster budget, in pixels at the render's
        // supersampling (three pixels per point): one
        // formula renders into a single RGBA texture, so
        // an unbounded layout (a very long flat formula,
        // a giant explicit space) would allocate and
        // rasterize an unbounded image on the layout path,
        // synchronously inside measure and paint. The
        // dependency bounds nesting depth but exposes no
        // raster-size limit of its own, so the bound lives
        // here: a formula past it falls back to its raw
        // source, the same fallback an unparseable formula
        // gets. A normal chat formula is orders of
        // magnitude inside the budget.
        let px_w = width * SUPER;
        let px_h = (height + depth) * SUPER;
        if !px_w.is_finite()
            || !px_h.is_finite()
            || px_w > MAX_MATH_RASTER_PX
            || px_h > MAX_MATH_RASTER_PX
            || px_w * px_h > MAX_MATH_RASTER_AREA_PX
        {
            return None;
        }
        let mut opts = latex_rust::PngOptions::new();
        opts.font_size_pt = size_dim;
        opts.dpi = latex_rust::Dim::from_i64((72.0 * SUPER) as i64);
        opts.display = display;
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        opts.color = latex_rust::Color::rgb(r, g, b);
        let png = latex_rust::latex_to_png(tex, font, &opts).ok()?;
        let decoded = image::load_from_memory(&png).ok()?.to_rgba8();
        let (px_w, px_h) = decoded.dimensions();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [px_w as usize, px_h as usize],
            decoded.as_raw(),
        );
        let handle = ctx.load_texture(
            format!("math-{}", body_hash(tex)),
            image,
            egui::TextureOptions::LINEAR,
        );
        Some(Arc::new(Rendered {
            handle,
            size: Vec2::new(width, height + depth),
            ascent: height,
        }))
    })
}

// ----------------------------------------------------------------
// Flow layout: words and formulas on shared baselines.

enum PaintKind {
    /// A text galley (one word, or one broken chunk of a long
    /// word) with its baseline measured from the galley top.
    Galley(Arc<egui::Galley>, f32),
    /// A typeset formula image: the render (which owns the
    /// texture), its draw size (the render's size, scaled down
    /// when the row forced a shrink), and its baseline
    /// measured from the image top, scaled with the size.
    Image(Arc<Rendered>, Vec2, f32),
}

struct PaintAtom {
    x: f32,
    kind: PaintKind,
}

struct PaintRow {
    height: f32,
    baseline: f32,
    atoms: Vec<PaintAtom>,
}

/// A laid-out math body: the rows the paint pass draws, the
/// total size (the measure pass's content size), and the last
/// row's width (the bubble's inline-meta decision reads it,
/// as it reads the body galley's last row on the plain path).
pub(crate) struct BodyLayout {
    pub size: Vec2,
    pub last_line_w: f32,
    rows: Vec<PaintRow>,
    color: Color32,
}

impl BodyLayout {
    pub(crate) fn paint(&self, painter: &egui::Painter, pos: Pos2) {
        let mut y = pos.y;
        for row in &self.rows {
            for atom in &row.atoms {
                match &atom.kind {
                    PaintKind::Galley(galley, baseline_from_top) => {
                        painter.galley(
                            Pos2::new(pos.x + atom.x, y + row.baseline - baseline_from_top),
                            galley.clone(),
                            self.color,
                        );
                    }
                    PaintKind::Image(rendered, size, ascent) => {
                        let rect = Rect::from_min_size(
                            Pos2::new(pos.x + atom.x, y + row.baseline - ascent),
                            *size,
                        );
                        painter.image(
                            rendered.handle.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
            }
            y += row.height;
        }
    }
}

/// One flow atom before placement: its box and what paints it.
struct Atom {
    width: f32,
    ascent: f32,
    descent: f32,
    /// Whitespace width that precedes the atom on its row
    /// (dropped when the atom starts a row).
    gap: f32,
    kind: PaintKind,
}

struct Flow {
    rows: Vec<PaintRow>,
    cur: Vec<PaintAtom>,
    cur_w: f32,
    cur_ascent: f32,
    cur_descent: f32,
    wrap: f32,
    leading: f32,
}

impl Flow {
    fn new(wrap: f32, leading: f32) -> Self {
        Flow { rows: Vec::new(), cur: Vec::new(), cur_w: 0.0, cur_ascent: 0.0, cur_descent: 0.0, wrap, leading }
    }

    fn flush(&mut self) {
        if self.cur.is_empty() {
            return;
        }
        let natural = self.cur_ascent + self.cur_descent;
        let height = natural.max(self.leading);
        let baseline = self.cur_ascent + (height - natural) * 0.35;
        self.rows.push(PaintRow {
            height,
            baseline,
            atoms: std::mem::take(&mut self.cur),
        });
        self.cur_w = 0.0;
        self.cur_ascent = 0.0;
        self.cur_descent = 0.0;
    }

    /// An empty row (a blank source line).
    fn blank(&mut self) {
        self.flush();
        self.rows.push(PaintRow { height: self.leading, baseline: self.leading * 0.55, atoms: Vec::new() });
    }

    fn place(&mut self, mut atom: Atom) {
        // An image wider than the whole row scales down to
        // fit rather than overflowing the bubble.
        if let PaintKind::Image(_, size, ascent) = &mut atom.kind {
            if atom.width > self.wrap && atom.width > 0.0 {
                let s = self.wrap / atom.width;
                atom.width *= s;
                atom.ascent *= s;
                atom.descent *= s;
                *size = Vec2::new(size.x * s, size.y * s);
                *ascent *= s;
            }
        }
        let gap = if self.cur.is_empty() { 0.0 } else { atom.gap };
        if !self.cur.is_empty() && self.cur_w + gap + atom.width > self.wrap {
            self.flush();
        }
        let gap = if self.cur.is_empty() { 0.0 } else { atom.gap };
        let x = self.cur_w + gap;
        self.cur_w = x + atom.width;
        self.cur_ascent = self.cur_ascent.max(atom.ascent);
        self.cur_descent = self.cur_descent.max(atom.descent);
        self.cur.push(PaintAtom { x, kind: atom.kind });
    }

    fn finish(mut self) -> Vec<PaintRow> {
        self.flush();
        self.rows
    }
}

/// Builds a single-section galley for one word (or one marker
/// run) in the given style.
#[allow(clippy::too_many_arguments)]
fn word_galley(
    ui: &egui::Ui,
    word: &str,
    style: Style,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        word,
        0.0,
        markdown::style_format(style, size, color, code_bg, mention_color, leading),
    );
    job.wrap.max_width = f32::INFINITY;
    job.wrap.break_anywhere = false;
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// The (width, baseline-from-top) of a one-row galley.
fn galley_metrics(galley: &egui::Galley) -> (f32, f32) {
    let baseline = galley
        .rows
        .first()
        .and_then(|row| row.row.glyphs.first().map(|g| row.pos.y + g.pos.y))
        .unwrap_or(galley.size().y);
    (galley.size().x, baseline)
}

/// Splits one styled text segment into word atoms. Runs of
/// spaces collapse into the following word's gap, measured in
/// the body's plain face (the face prose spaces are set in).
#[allow(clippy::too_many_arguments)]
fn push_words(
    flow: &mut Flow,
    ui: &egui::Ui,
    text: &str,
    style: Style,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    space_w: f32,
) {
    let mut pending_gap = 0.0f32;
    let mut rest = text;
    loop {
        let trimmed = rest.trim_start_matches(' ');
        pending_gap += (rest.len() - trimmed.len()) as f32 * space_w;
        if trimmed.is_empty() {
            break;
        }
        let word_end = trimmed.find(' ').unwrap_or(trimmed.len());
        let word = &trimmed[..word_end];
        let galley = word_galley(ui, word, style, size, color, code_bg, mention_color, leading);
        let (width, baseline) = galley_metrics(&galley);
        if width > flow.wrap {
            // A single unbreakable token wider than the row:
            // re-lay it with anywhere-breaking and file each
            // broken row as its own flow row (the galley path's
            // last-resort break, reproduced chunk by chunk).
            let mut job = egui::text::LayoutJob::default();
            job.append(
                word,
                0.0,
                markdown::style_format(style, size, color, code_bg, mention_color, leading),
            );
            job.wrap.max_width = flow.wrap;
            job.wrap.break_anywhere = true;
            let broken = ui.ctx().fonts_mut(|f| f.layout_job(job));
            flow.flush();
            let mut offset = 0usize;
            for row in &broken.rows {
                let count = row.row.glyphs.len();
                let chunk: String = word.chars().skip(offset).take(count).collect();
                offset += count;
                if chunk.is_empty() {
                    continue;
                }
                let chunk_galley =
                    word_galley(ui, &chunk, style, size, color, code_bg, mention_color, leading);
                let (cw, cb) = galley_metrics(&chunk_galley);
                flow.place(Atom {
                    width: cw,
                    ascent: cb,
                    descent: chunk_galley.size().y - cb,
                    gap: 0.0,
                    kind: PaintKind::Galley(chunk_galley, cb),
                });
                flow.flush();
            }
        } else {
            flow.place(Atom {
                width,
                ascent: baseline,
                descent: galley.size().y - baseline,
                gap: pending_gap,
                kind: PaintKind::Galley(galley, baseline),
            });
        }
        pending_gap = 0.0;
        rest = &trimmed[word_end..];
    }
}

/// The atoms of one math segment: the typeset image, or the
/// raw source as mono words when the typeset fails.
#[allow(clippy::too_many_arguments)]
fn push_math(
    flow: &mut Flow,
    ui: &egui::Ui,
    tex: &str,
    raw: String,
    display: bool,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    space_w: f32,
) {
    match render_math(ui.ctx(), tex, display, size, color) {
        Some(rendered) => {
            flow.place(Atom {
                width: rendered.size.x,
                ascent: rendered.ascent,
                descent: rendered.size.y - rendered.ascent,
                gap: space_w,
                kind: PaintKind::Image(rendered.clone(), rendered.size, rendered.ascent),
            });
        }
        None => {
            push_words(
                flow,
                ui,
                &raw,
                Style { mono: true, ..Style::default() },
                size,
                color,
                code_bg,
                mention_color,
                leading,
                space_w,
            );
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    msg_id: u64,
    body_hash: u64,
    size_bits: u32,
    color: u32,
    code_bg: u32,
    mention_color: u32,
    wrap_bits: u32,
    leading_bits: u32,
    spans_hash: u64,
}

thread_local! {
    static LAYOUT_CACHE: std::cell::RefCell<std::collections::HashMap<LayoutKey, Arc<BodyLayout>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

const LAYOUT_CACHE_CAP: usize = 128;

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

/// Lays out a message body that carries math (see
/// [`has_math`]), or returns `None` when the body has none
/// after all, so the caller keeps the ordinary galley path.
/// Cached per message and body, like the markdown job cache:
/// a steady frame re-flows nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn body_layout(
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
) -> Option<Arc<BodyLayout>> {
    let key = LayoutKey {
        msg_id,
        body_hash: body_hash(text),
        size_bits: size.to_bits(),
        color: u32::from_be_bytes(color.to_srgba_unmultiplied()),
        code_bg: u32::from_be_bytes(code_bg.to_srgba_unmultiplied()),
        mention_color: u32::from_be_bytes(mention_color.to_srgba_unmultiplied()),
        wrap_bits: wrap.to_bits(),
        leading_bits: leading.map_or(0, f32::to_bits),
        spans_hash: spans_hash(mention_spans),
    };
    if let Some(hit) = LAYOUT_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Some(hit);
    }
    let built = build_body_layout(ui, text, size, color, code_bg, mention_color, wrap, leading, mention_spans)?;
    LAYOUT_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() >= LAYOUT_CACHE_CAP {
            cache.clear();
        }
        cache.insert(key, built.clone());
    });
    Some(built)
}

#[allow(clippy::too_many_arguments)]
fn build_body_layout(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    wrap: f32,
    leading: Option<f32>,
    mention_spans: &[String],
) -> Option<Arc<BodyLayout>> {
    let leading_px = leading.unwrap_or(size * 1.2);
    // The width of one prose space, the gap unit between atoms.
    let space_galley = word_galley(
        ui,
        " ",
        Style::default(),
        size,
        color,
        code_bg,
        mention_color,
        leading,
    );
    let space_w = space_galley.size().x;
    let mut flow = Flow::new(wrap, leading_px);
    let mut any_math = false;
    let mut in_fence = None;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some(block) = markdown::block_line(line, &mut in_fence) else {
            continue;
        };
        match block {
            BlockLine::Code(code) => {
                // Fenced code renders raw: one mono galley for
                // the whole line, no math inside fences.
                if code.is_empty() {
                    flow.blank();
                } else {
                    let galley = word_galley(
                        ui,
                        code,
                        Style { mono: true, ..Style::default() },
                        size,
                        color,
                        code_bg,
                        mention_color,
                        leading,
                    );
                    let (width, baseline) = galley_metrics(&galley);
                    flow.place(Atom {
                        width,
                        ascent: baseline,
                        descent: galley.size().y - baseline,
                        gap: 0.0,
                        kind: PaintKind::Galley(galley, baseline),
                    });
                    flow.flush();
                }
            }
            BlockLine::Item(marker, item) => {
                let marker_galley = word_galley(
                    ui,
                    &marker,
                    Style::default(),
                    size,
                    color,
                    code_bg,
                    mention_color,
                    leading,
                );
                let (width, baseline) = galley_metrics(&marker_galley);
                flow.place(Atom {
                    width,
                    ascent: baseline,
                    descent: marker_galley.size().y - baseline,
                    gap: 0.0,
                    kind: PaintKind::Galley(marker_galley, baseline),
                });
                flow_segments(
                    &mut flow, ui, item, size, color, code_bg, mention_color, leading,
                    mention_spans, space_w, &mut any_math,
                );
                flow.flush();
            }
            BlockLine::Text(l) => {
                if l.is_empty() {
                    flow.blank();
                } else {
                    flow_segments(
                        &mut flow, ui, l, size, color, code_bg, mention_color, leading,
                        mention_spans, space_w, &mut any_math,
                    );
                    flow.flush();
                }
            }
        }
    }
    if !any_math {
        return None;
    }
    let rows = flow.finish();
    let height: f32 = rows.iter().map(|r| r.height).sum();
    let width = rows
        .iter()
        .map(|r| r.atoms.last().map_or(0.0, |a| a.x + atom_width(&a.kind)))
        .fold(0.0f32, f32::max);
    let last_line_w = rows
        .last()
        .and_then(|r| r.atoms.last().map(|a| a.x + atom_width(&a.kind)))
        .unwrap_or(0.0);
    Some(Arc::new(BodyLayout {
        size: Vec2::new(width.min(wrap), height),
        last_line_w,
        rows,
        color,
    }))
}

fn atom_width(kind: &PaintKind) -> f32 {
    match kind {
        PaintKind::Galley(galley, _) => galley.size().x,
        PaintKind::Image(_, size, _) => size.x,
    }
}

/// Flows one line's segments: text through the WhatsApp
/// inline parser into word atoms, math into formula atoms; a
/// display segment closes the current line, takes a centered
/// row of its own, and reopens the flow after it.
#[allow(clippy::too_many_arguments)]
fn flow_segments(
    flow: &mut Flow,
    ui: &egui::Ui,
    line: &str,
    size: f32,
    color: Color32,
    code_bg: Color32,
    mention_color: Color32,
    leading: Option<f32>,
    mention_spans: &[String],
    space_w: f32,
    any_math: &mut bool,
) {
    for seg in segment(line) {
        match seg {
            Segment::Text(text) => {
                for (piece, style) in markdown::parse_mentions(&text, mention_spans) {
                    push_words(
                        flow, ui, &piece, style, size, color, code_bg, mention_color, leading,
                        space_w,
                    );
                }
            }
            Segment::Inline(tex) => {
                *any_math = true;
                let raw = format!("${tex}$");
                push_math(
                    flow, ui, &tex, raw, false, size, color, code_bg, mention_color, leading,
                    space_w,
                );
            }
            Segment::Display(tex) => {
                *any_math = true;
                flow.flush();
                let mut solo = Flow::new(flow.wrap, flow.leading);
                let raw = format!("$${tex}$$");
                push_math(
                    &mut solo, ui, &tex, raw, true, size, color, code_bg, mention_color, leading,
                    space_w,
                );
                let mut rows = solo.finish();
                for row in &mut rows {
                    let row_w = row.atoms.last().map_or(0.0, |a| a.x + atom_width(&a.kind));
                    let shift = ((flow.wrap - row_w) / 2.0).max(0.0);
                    for atom in &mut row.atoms {
                        atom.x += shift;
                    }
                }
                flow.rows.extend(rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<&'static str> {
        segment(text)
            .iter()
            .map(|s| match s {
                Segment::Text(_) => "text",
                Segment::Inline(_) => "inline",
                Segment::Display(_) => "display",
            })
            .collect()
    }

    #[test]
    fn plain_text_is_one_text_segment() {
        assert_eq!(segment("hello world"), vec![Segment::Text("hello world".to_owned())]);
    }

    #[test]
    fn inline_math_splits_out_with_its_source() {
        let segs = segment("Bernoulli: $P + \\frac{1}{2}\\rho v^2$ tetap");
        assert_eq!(kinds("Bernoulli: $P + \\frac{1}{2}\\rho v^2$ tetap"), vec!["text", "inline", "text"]);
        assert_eq!(segs[1], Segment::Inline("P + \\frac{1}{2}\\rho v^2".to_owned()));
    }

    #[test]
    fn display_math_in_both_delimiter_forms() {
        assert_eq!(segment("$$E = mc^2$$"), vec![Segment::Display("E = mc^2".to_owned())]);
        assert_eq!(segment("\\[E = mc^2\\]"), vec![Segment::Display("E = mc^2".to_owned())]);
        assert_eq!(segment("\\(x+1\\)"), vec![Segment::Inline("x+1".to_owned())]);
    }

    #[test]
    fn currency_and_unclosed_dollars_stay_prose() {
        assert_eq!(kinds("It costs $5 and $10 total"), vec!["text"]);
        assert_eq!(kinds("a lone $ here"), vec!["text"]);
        assert_eq!(kinds("unclosed $x + y"), vec!["text"]);
        assert_eq!(kinds("price is $5"), vec!["text"]);
    }

    #[test]
    fn an_escaped_dollar_is_a_literal_dollar() {
        assert_eq!(segment("costs \\$5 flat"), vec![Segment::Text("costs $5 flat".to_owned())]);
    }

    #[test]
    fn adjacent_formulas_and_text_interleave() {
        assert_eq!(kinds("$x$ and $y$"), vec!["inline", "text", "inline"]);
        assert_eq!(kinds("$x$$y$"), vec!["inline", "inline"]);
    }

    #[test]
    fn has_math_gates_on_real_segments() {
        assert!(has_math("Pegas: $T = 2\\pi\\sqrt{m/k}$"));
        assert!(!has_math("no math here, just $5"));
        assert!(!has_math("```\n$x$\n```"));
    }

    /// A formula whose raster would exceed the per-formula
    /// budget falls back to raw source instead of allocating
    /// an unbounded texture on the layout path, while an
    /// ordinary formula of the same shape still renders.
    #[test]
    fn an_oversized_formula_falls_back_to_raw_source() {
        let ctx = egui::Context::default();
        let giant = "1+".repeat(2000) + "1";
        assert!(
            render_math(&ctx, &giant, false, 15.0, Color32::BLACK).is_none(),
            "a two-thousand-term sum must not rasterize"
        );
        assert!(
            render_math(&ctx, "1+1+1", false, 15.0, Color32::BLACK).is_some(),
            "the same shape at ordinary size still renders"
        );
    }
}
