//! The chat doodle background: a tileable field of small
//! outline glyphs (food, animals, objects, symbols,
//! weather, travel, music, faces) laid out the way chat
//! wallpapers lay them out: one glyph per cell of a
//! brick-offset grid, every glyph normalized to a shared
//! footprint and then scaled by a per-glyph weight that
//! equalizes how much ink it lays down, upright or a few
//! degrees off, with tiny circles, dots, plus and cross
//! marks scattered through the gaps. The kinds are dealt
//! from a shuffled bag, so no kind repeats on a fixed
//! rhythm. Drawn in the theme's doodle token so the whole
//! field sits only a few percent away from the chat
//! background. Painted by the message stream under the
//! bubbles when the Appearance setting is on. The glyphs
//! are our own simple line drawings of everyday subjects.

use egui::{Color32, Painter, Pos2, Rect, Stroke};

/// The pattern tile's side. Every glyph sits fully inside
/// the tile, so the field repeats without seams.
const TILE: f32 = 660.0;
const STROKE_W: f32 = 1.3;

/// The layout grid: one glyph stamp per cell.
const GRID: usize = 12;
const CELL: f32 = TILE / GRID as f32;

/// Every glyph is normalized so its largest dimension
/// lands on this shared footprint before its ink weight
/// is applied. The footprint is about three fifths of
/// the cell pitch, the proportion the reference
/// wallpaper keeps between a glyph and the space
/// around it.
const FOOTPRINT: f32 = 33.0;

/// One stamp in the tile: its center, scale, rotation in
/// radians, and which drawing to stamp.
#[derive(Clone, Copy)]
struct Stamp {
    x: f32,
    y: f32,
    scale: f32,
    rot: f32,
    kind: Glyph,
}

#[derive(Clone, Copy, PartialEq)]
enum Glyph {
    Star,
    Smiley,
    Music,
    Camera,
    Heart,
    Plane,
    Flower,
    Bolt,
    Squiggle,
    Ring,
    Sun,
    Moon,
    Cloud,
    Umbrella,
    Coffee,
    Cat,
    Fish,
    Anchor,
    Bell,
    Book,
    Gift,
    Key,
    Envelope,
    Phone,
    Headphones,
    Rocket,
    Balloon,
    IceCream,
    Pizza,
    Cherries,
    Leaf,
    Mountain,
    Wave,
    Snowflake,
    Crown,
    Diamond,
    Trophy,
    Kite,
    House,
    Tent,
    Raindrop,
    Glasses,
    Clock,
    Scissors,
    Pencil,
    Paperclip,
    Bulb,
    Globe,
    Pin,
    Chat,
    Plus,
    Note,
    TinyCircle,
    TinyDot,
    TinyPlus,
    TinyCross,
}

/// The 52 glyph kinds, in declaration order.
const KINDS: [Glyph; 52] = [
    Glyph::Star,
    Glyph::Smiley,
    Glyph::Music,
    Glyph::Camera,
    Glyph::Heart,
    Glyph::Plane,
    Glyph::Flower,
    Glyph::Bolt,
    Glyph::Squiggle,
    Glyph::Ring,
    Glyph::Sun,
    Glyph::Moon,
    Glyph::Cloud,
    Glyph::Umbrella,
    Glyph::Coffee,
    Glyph::Cat,
    Glyph::Fish,
    Glyph::Anchor,
    Glyph::Bell,
    Glyph::Book,
    Glyph::Gift,
    Glyph::Key,
    Glyph::Envelope,
    Glyph::Phone,
    Glyph::Headphones,
    Glyph::Rocket,
    Glyph::Balloon,
    Glyph::IceCream,
    Glyph::Pizza,
    Glyph::Cherries,
    Glyph::Leaf,
    Glyph::Mountain,
    Glyph::Wave,
    Glyph::Snowflake,
    Glyph::Crown,
    Glyph::Diamond,
    Glyph::Trophy,
    Glyph::Kite,
    Glyph::House,
    Glyph::Tent,
    Glyph::Raindrop,
    Glyph::Glasses,
    Glyph::Clock,
    Glyph::Scissors,
    Glyph::Pencil,
    Glyph::Paperclip,
    Glyph::Bulb,
    Glyph::Globe,
    Glyph::Pin,
    Glyph::Chat,
    Glyph::Plus,
    Glyph::Note,
];

/// SplitMix64, a tiny deterministic PRNG, so the field is
/// identical on every run and every machine.
struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A fraction in [0, 1).
    const fn frac(&mut self) -> f32 {
        ((self.next() >> 40) as f32) / ((1u64 << 24) as f32)
    }

    /// A value in [-1, 1).
    const fn signed(&mut self) -> f32 {
        self.frac() * 2.0 - 1.0
    }
}

/// Each glyph's natural largest dimension in its local
/// drawing box. The draw scale divides by this so every
/// glyph lands on the shared footprint.
fn extent(kind: Glyph) -> f32 {
    match kind {
        Glyph::Star => 28.0,
        Glyph::Smiley => 26.0,
        Glyph::Music => 28.5,
        Glyph::Camera => 26.0,
        Glyph::Heart => 27.0,
        Glyph::Plane => 27.0,
        Glyph::Flower => 28.0,
        Glyph::Bolt => 28.0,
        Glyph::Squiggle => 32.0,
        Glyph::Ring => 10.0,
        Glyph::Sun => 27.0,
        Glyph::Moon => 22.0,
        Glyph::Cloud => 28.0,
        Glyph::Umbrella => 27.0,
        Glyph::Coffee => 27.0,
        Glyph::Cat => 26.0,
        Glyph::Fish => 28.5,
        Glyph::Anchor => 25.0,
        Glyph::Bell => 26.5,
        Glyph::Book => 26.0,
        Glyph::Gift => 26.0,
        Glyph::Key => 25.5,
        Glyph::Envelope => 28.0,
        Glyph::Phone => 27.0,
        Glyph::Headphones => 29.5,
        Glyph::Rocket => 30.0,
        Glyph::Balloon => 30.0,
        Glyph::IceCream => 27.5,
        Glyph::Pizza => 34.0,
        Glyph::Cherries => 28.5,
        Glyph::Leaf => 27.0,
        Glyph::Mountain => 30.0,
        Glyph::Wave => 30.0,
        Glyph::Snowflake => 24.0,
        Glyph::Crown => 29.0,
        Glyph::Diamond => 26.0,
        Glyph::Trophy => 32.0,
        Glyph::Kite => 29.0,
        Glyph::House => 26.0,
        Glyph::Tent => 30.0,
        Glyph::Raindrop => 26.5,
        Glyph::Glasses => 32.0,
        Glyph::Clock => 24.0,
        Glyph::Scissors => 25.5,
        Glyph::Pencil => 23.0,
        Glyph::Paperclip => 27.0,
        Glyph::Bulb => 29.0,
        Glyph::Globe => 24.0,
        Glyph::Pin => 26.5,
        Glyph::Chat => 27.0,
        Glyph::Plus => 14.0,
        Glyph::Note => 22.0,
        Glyph::TinyCircle | Glyph::TinyDot | Glyph::TinyPlus | Glyph::TinyCross => 1.0,
    }
}

/// Per-glyph ink weight. Normalizing on the largest
/// dimension alone leaves glyphs with very different
/// amounts of line work: measured from the drawing
/// primitives, a snowflake lays down about nine times
/// the ink of a squiggle at the same footprint, and a
/// plain ring (a tiny natural extent blown up to the
/// full footprint) reads larger than everything around
/// it. Each weight scales its glyph toward the field's
/// median ink, by the square root of the ink ratio,
/// clamped so no glyph is distorted past recognition.
/// Plus is the one deliberate exception: two strokes
/// with a tiny natural extent make it a filler-class
/// mark, so it is held near half size instead of being
/// inflated into a full-size sign.
fn weight(kind: Glyph) -> f32 {
    match kind {
        Glyph::Star => 1.05,
        Glyph::Smiley => 0.91,
        Glyph::Music => 1.06,
        Glyph::Camera => 0.82,
        Glyph::Heart => 1.28,
        Glyph::Plane => 0.99,
        Glyph::Flower => 0.78,
        Glyph::Bolt => 1.19,
        Glyph::Squiggle => 1.28,
        Glyph::Ring => 0.78,
        Glyph::Sun => 1.18,
        Glyph::Moon => 1.05,
        Glyph::Cloud => 1.21,
        Glyph::Umbrella => 1.00,
        Glyph::Coffee => 0.95,
        Glyph::Cat => 0.80,
        Glyph::Fish => 1.00,
        Glyph::Anchor => 1.00,
        Glyph::Bell => 1.04,
        Glyph::Book => 0.89,
        Glyph::Gift => 0.78,
        Glyph::Key => 1.22,
        Glyph::Envelope => 0.93,
        Glyph::Phone => 1.07,
        Glyph::Headphones => 1.15,
        Glyph::Rocket => 1.02,
        Glyph::Balloon => 1.23,
        Glyph::IceCream => 0.98,
        Glyph::Pizza => 1.09,
        Glyph::Cherries => 0.98,
        Glyph::Leaf => 1.15,
        Glyph::Mountain => 1.11,
        Glyph::Wave => 1.28,
        Glyph::Snowflake => 0.78,
        Glyph::Crown => 0.90,
        Glyph::Diamond => 0.81,
        Glyph::Trophy => 1.02,
        Glyph::Kite => 1.05,
        Glyph::House => 0.82,
        Glyph::Tent => 0.90,
        Glyph::Raindrop => 1.21,
        Glyph::Glasses => 1.25,
        Glyph::Clock => 0.92,
        Glyph::Scissors => 1.00,
        Glyph::Pencil => 0.95,
        Glyph::Paperclip => 0.93,
        Glyph::Bulb => 1.17,
        Glyph::Globe => 0.78,
        Glyph::Pin => 1.01,
        Glyph::Chat => 0.93,
        Glyph::Plus => 0.55,
        Glyph::Note => 1.14,
        Glyph::TinyCircle | Glyph::TinyDot | Glyph::TinyPlus | Glyph::TinyCross => 1.0,
    }
}

/// The scale a stamp is actually drawn at: glyphs are
/// normalized onto the shared footprint and adjusted
/// by their ink weight, micro-fillers draw at their
/// literal scale.
fn eff_scale(stamp: &Stamp) -> f32 {
    match stamp.kind {
        Glyph::TinyCircle | Glyph::TinyDot | Glyph::TinyPlus | Glyph::TinyCross => stamp.scale,
        kind => stamp.scale * weight(kind) * FOOTPRINT / extent(kind),
    }
}

/// Glyph stamps plus two micro-filler layers. The
/// second filler layer only fills about half the cells,
/// so the array is sized for the worst case and unused
/// slots keep scale 0, which the painter skips.
const STAMP_COUNT: usize = 3 * GRID * GRID;

/// Toroidal distance squared between two points in the
/// tile, in pixels: the tile wraps, so a point near one
/// edge is close to a point near the opposite edge.
const fn dist2(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let mut dx = ax - bx;
    if dx < 0.0 {
        dx = -dx;
    }
    if dx > TILE / 2.0 {
        dx = TILE - dx;
    }
    let mut dy = ay - by;
    if dy < 0.0 {
        dy = -dy;
    }
    if dy > TILE / 2.0 {
        dy = TILE - dy;
    }
    dx * dx + dy * dy
}

/// Whether putting `kind` at stamp position `at` would
/// place it within the minimum separation of another
/// stamp of the same kind, ignoring the two slots a
/// swap is about to exchange. Kinds are compared by
/// discriminant: derived `PartialEq` is not callable
/// in a const context.
const fn conflicts(
    bag: &[Glyph; GRID * GRID],
    xs: &[f32; GRID * GRID],
    ys: &[f32; GRID * GRID],
    kind: Glyph,
    at: usize,
    skip_a: usize,
    skip_b: usize,
) -> bool {
    const MIN_SEP2: f32 = 118.0 * 118.0;
    let mut j = 0;
    while j < GRID * GRID {
        if j != at
            && j != skip_a
            && j != skip_b
            && bag[j] as u8 == kind as u8
            && dist2(xs[j], ys[j], xs[at], ys[at]) < MIN_SEP2
        {
            return true;
        }
        j += 1;
    }
    false
}

/// Builds the field. Glyph kinds are dealt from a bag
/// holding two full sets of the 52 kinds plus 40 more,
/// shuffled whole, then repaired so no kind sits within
/// two cells of itself; dealing from a bag kills the
/// fixed rhythm a repeating sequence would stamp across
/// the field. Glyphs sit one per cell on a brick-offset
/// grid (odd rows shifted half a cell), centered with a
/// few pixels of jitter, a tight scale band, and at most
/// a few degrees of rotation on a minority of stamps.
/// One micro-filler hugs each cell corner with real
/// jitter, and about half the cells get a second,
/// smaller filler on a random edge, so the gaps fill
/// the way the reference wallpaper fills them instead
/// of forming a second lattice.
const fn build_stamps() -> [Stamp; STAMP_COUNT] {
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    // The bag: two full sets of kinds in order, with the
    // last 40 slots replaced by the head of a shuffled
    // set, so every kind appears two or three times per
    // tile with no fixed order.
    let mut bag = [Glyph::Ring; GRID * GRID];
    let mut i = 0;
    while i < GRID * GRID {
        bag[i] = KINDS[i % KINDS.len()];
        i += 1;
    }
    let mut extra = KINDS;
    let mut i = KINDS.len() - 1;
    while i > 0 {
        let j = (rng.next() % (i as u64 + 1)) as usize;
        extra.swap(i, j);
        i -= 1;
    }
    let mut i = 0;
    while i < 40 {
        bag[2 * KINDS.len() + i] = extra[i];
        i += 1;
    }
    // Shuffle the whole bag.
    let mut i = GRID * GRID - 1;
    while i > 0 {
        let j = (rng.next() % (i as u64 + 1)) as usize;
        bag.swap(i, j);
        i -= 1;
    }
    // Glyph centers: one per cell, odd rows offset by
    // half a cell, wrapping at the tile edge.
    let mut xs = [0.0f32; GRID * GRID];
    let mut ys = [0.0f32; GRID * GRID];
    let mut idx = 0;
    let mut row = 0;
    while row < GRID {
        let mut col = 0;
        while col < GRID {
            let mut x = col as f32 * CELL + CELL / 2.0;
            if row % 2 == 1 {
                x += CELL / 2.0;
            }
            if x >= TILE {
                x -= TILE;
            }
            xs[idx] = x + rng.signed() * 4.5;
            ys[idx] = row as f32 * CELL + CELL / 2.0 + rng.signed() * 4.5;
            idx += 1;
            col += 1;
        }
        row += 1;
    }
    // Repair: a kind that landed within two cells of
    // itself swaps with another slot whose kind fits
    // here and which this kind fits in turn, both
    // checked against every other stamp, so a swap
    // never creates a new repeat. Any slot can be the
    // partner, including earlier ones and the slots
    // across the tile seam.
    let mut pass = 0;
    while pass < 8 {
        let mut changed = false;
        let mut i = 0;
        while i < GRID * GRID {
            if conflicts(&bag, &xs, &ys, bag[i], i, i, i) {
                let mut step = 1;
                while step < GRID * GRID {
                    let k = (i + step) % (GRID * GRID);
                    if bag[k] as u8 != bag[i] as u8
                        && !conflicts(&bag, &xs, &ys, bag[k], i, i, k)
                        && !conflicts(&bag, &xs, &ys, bag[i], k, i, k)
                    {
                        bag.swap(i, k);
                        changed = true;
                        break;
                    }
                    step += 1;
                }
            }
            i += 1;
        }
        if !changed {
            break;
        }
        pass += 1;
    }
    let blank = Stamp { x: 0.0, y: 0.0, scale: 0.0, rot: 0.0, kind: Glyph::TinyDot };
    let mut out = [blank; STAMP_COUNT];
    let mut idx = 0;
    while idx < GRID * GRID {
        let rot = if rng.frac() < 0.30 { rng.signed() * 0.10 } else { 0.0 };
        out[idx] =
            Stamp { x: xs[idx], y: ys[idx], scale: 0.95 + rng.frac() * 0.09, rot, kind: bag[idx] };
        idx += 1;
    }
    const FILLERS: [Glyph; 4] =
        [Glyph::TinyCircle, Glyph::TinyDot, Glyph::TinyPlus, Glyph::TinyCross];
    let mut fy = 0;
    while fy < GRID {
        let mut fx = 0;
        while fx < GRID {
            out[idx] = Stamp {
                x: fx as f32 * CELL + rng.signed() * 9.0,
                y: fy as f32 * CELL + rng.signed() * 9.0,
                scale: 0.40 + rng.frac() * 0.38,
                rot: 0.0,
                kind: FILLERS[(rng.next() % 4) as usize],
            };
            idx += 1;
            fx += 1;
        }
        fy += 1;
    }
    // A second, smaller filler on a random edge of
    // about half the cells, weighted toward the
    // smallest marks.
    const EDGE_FILLERS: [Glyph; 4] =
        [Glyph::TinyDot, Glyph::TinyCircle, Glyph::TinyDot, Glyph::TinyPlus];
    let mut cy = 0;
    while cy < GRID {
        let mut cx = 0;
        while cx < GRID {
            if rng.frac() < 0.5 {
                let edge = (rng.next() % 4) as usize;
                let along = rng.signed() * 13.0;
                let inward = 2.0 + rng.frac() * 7.0;
                let (x, y) = match edge {
                    0 => (cx as f32 * CELL + CELL / 2.0 + along, cy as f32 * CELL + inward),
                    1 => (cx as f32 * CELL + CELL - inward, cy as f32 * CELL + CELL / 2.0 + along),
                    2 => (cx as f32 * CELL + CELL / 2.0 + along, cy as f32 * CELL + CELL - inward),
                    _ => (cx as f32 * CELL + inward, cy as f32 * CELL + CELL / 2.0 + along),
                };
                out[idx] = Stamp {
                    x,
                    y,
                    scale: 0.35 + rng.frac() * 0.30,
                    rot: 0.0,
                    kind: EDGE_FILLERS[(rng.next() % 4) as usize],
                };
                idx += 1;
            }
            cx += 1;
        }
        cy += 1;
    }
    out
}

const STAMPS: &[Stamp] = &build_stamps();

/// Maps a glyph-local point (the glyphs are drawn in a
/// roughly 32 px box around the origin) into the tile.
fn xf(stamp: &Stamp, origin: Pos2, p: Pos2) -> Pos2 {
    let (sin, cos) = stamp.rot.sin_cos();
    let s = eff_scale(stamp);
    Pos2::new(
        origin.x + stamp.x + (p.x * cos - p.y * sin) * s,
        origin.y + stamp.y + (p.x * sin + p.y * cos) * s,
    )
}

/// Paints the doodle field over `rect`, clipped to it.
pub(crate) fn paint(painter: &Painter, rect: Rect, color: Color32) {
    let painter = painter.with_clip_rect(rect);
    let stroke = Stroke::new(STROKE_W, color);
    let x0 = (rect.left() / TILE).floor() * TILE;
    let y0 = (rect.top() / TILE).floor() * TILE;
    let mut ty = y0;
    while ty < rect.bottom() {
        let mut tx = x0;
        while tx < rect.right() {
            let origin = Pos2::new(tx, ty);
            for stamp in STAMPS {
                if stamp.scale > 0.0 {
                    draw_glyph(&painter, stamp, origin, stroke, color);
                }
            }
            tx += TILE;
        }
        ty += TILE;
    }
}

fn line(painter: &Painter, stamp: &Stamp, origin: Pos2, pts: &[Pos2], stroke: Stroke, close: bool) {
    let mut mapped: Vec<Pos2> = pts.iter().map(|p| xf(stamp, origin, *p)).collect();
    if close {
        if let Some(first) = mapped.first().copied() {
            mapped.push(first);
        }
    }
    if mapped.len() > 1 {
        painter.add(egui::Shape::line(mapped, stroke));
    }
}

fn circle(painter: &Painter, stamp: &Stamp, origin: Pos2, center: Pos2, r: f32, stroke: Stroke) {
    painter.circle_stroke(xf(stamp, origin, center), r * eff_scale(stamp), stroke);
}

fn dot(painter: &Painter, stamp: &Stamp, origin: Pos2, center: Pos2, r: f32, color: Color32) {
    painter.circle_filled(xf(stamp, origin, center), r * eff_scale(stamp), color);
}

/// Points along a circular arc, for glyph outlines built
/// from arc segments.
fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            Pos2::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Points around an axis-aligned ellipse.
fn ellipse_pts(cx: f32, cy: f32, rx: f32, ry: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Pos2::new(cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// Points along a quadratic bezier from `p0` to `p1` with
/// control point `c`.
fn bezier_pts(p0: Pos2, c: Pos2, p1: Pos2, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            Pos2::new(
                u * u * p0.x + 2.0 * u * t * c.x + t * t * p1.x,
                u * u * p0.y + 2.0 * u * t * c.y + t * t * p1.y,
            )
        })
        .collect()
}

/// Points around a rounded rectangle centered at `c`,
/// walking the outline corner by corner (top-right,
/// bottom-right, bottom-left, top-left) so consecutive
/// points connect into the full outline.
fn rrect_pts(c: Pos2, w: f32, h: f32, r: f32) -> Vec<Pos2> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let x0 = c.x - w / 2.0 + r;
    let x1 = c.x + w / 2.0 - r;
    let y0 = c.y - h / 2.0 + r;
    let y1 = c.y + h / 2.0 - r;
    let corners = [
        (x1, y0, -FRAC_PI_2, 0.0),
        (x1, y1, 0.0, FRAC_PI_2),
        (x0, y1, FRAC_PI_2, PI),
        (x0, y0, PI, 3.0 * FRAC_PI_2),
    ];
    let mut pts = Vec::new();
    for (cx, cy, a0, a1) in corners {
        pts.extend(arc_pts(cx, cy, r, a0, a1, 4));
    }
    pts
}

fn draw_glyph(painter: &Painter, stamp: &Stamp, origin: Pos2, stroke: Stroke, color: Color32) {
    use std::f32::consts::{PI, TAU};
    match stamp.kind {
        Glyph::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let r = if i % 2 == 0 { 14.0 } else { 6.0 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * PI / 5.0;
                pts.push(Pos2::new(r * a.cos(), r * a.sin()));
            }
            line(painter, stamp, origin, &pts, stroke, true);
        }
        Glyph::Smiley => {
            circle(painter, stamp, origin, Pos2::ZERO, 13.0, stroke);
            dot(painter, stamp, origin, Pos2::new(-5.0, -4.0), 1.8, color);
            dot(painter, stamp, origin, Pos2::new(5.0, -4.0), 1.8, color);
            let arc: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let a = PI * (0.15 + 0.7 * i as f32 / 8.0);
                    Pos2::new(7.5 * a.cos(), 7.5 * a.sin() - 1.0)
                })
                .collect();
            line(painter, stamp, origin, &arc, stroke, false);
        }
        Glyph::Music => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-3.0, 6.0),
                    Pos2::new(-3.0, -9.0),
                    Pos2::new(13.0, -12.0),
                    Pos2::new(13.0, 3.0),
                ],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(-7.0, 8.0), 4.2, stroke);
            circle(painter, stamp, origin, Pos2::new(9.0, 5.0), 4.2, stroke);
        }
        Glyph::Camera => {
            let corners: [Pos2; 4] = [
                Pos2::new(-13.0, -8.0),
                Pos2::new(13.0, -8.0),
                Pos2::new(13.0, 10.0),
                Pos2::new(-13.0, 10.0),
            ];
            line(painter, stamp, origin, &corners, stroke, true);
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-4.0, -8.0),
                    Pos2::new(-4.0, -12.0),
                    Pos2::new(2.0, -12.0),
                    Pos2::new(2.0, -8.0),
                ],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(0.0, 1.0), 5.5, stroke);
            dot(painter, stamp, origin, Pos2::new(9.0, -4.0), 1.3, color);
        }
        Glyph::Heart => {
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0 * TAU;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos()
                        - 5.0 * (2.0 * t).cos()
                        - 2.0 * (3.0 * t).cos()
                        - (4.0 * t).cos();
                    Pos2::new(x * 0.8, -y * 0.8)
                })
                .collect();
            line(painter, stamp, origin, &pts, stroke, true);
        }
        Glyph::Plane => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(14.0, -11.0),
                    Pos2::new(-13.0, 1.0),
                    Pos2::new(-4.0, 5.0),
                    Pos2::new(-6.0, 13.0),
                    Pos2::new(1.0, 6.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-4.0, 5.0), Pos2::new(14.0, -11.0)],
                stroke,
                false,
            );
        }
        Glyph::Flower => {
            circle(painter, stamp, origin, Pos2::ZERO, 3.5, stroke);
            for i in 0..5 {
                let a = i as f32 * TAU / 5.0;
                circle(
                    painter,
                    stamp,
                    origin,
                    Pos2::new(8.5 * a.cos(), 8.5 * a.sin()),
                    5.5,
                    stroke,
                );
            }
        }
        Glyph::Bolt => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(3.0, -14.0),
                    Pos2::new(-7.0, 2.0),
                    Pos2::new(-1.0, 2.0),
                    Pos2::new(-4.0, 14.0),
                    Pos2::new(8.0, -3.0),
                    Pos2::new(1.0, -3.0),
                ],
                stroke,
                true,
            );
        }
        Glyph::Squiggle => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let x = -16.0 + i as f32 * (32.0 / 12.0);
                    Pos2::new(x, 4.0 * (i as f32 * PI / 3.0).sin())
                })
                .collect();
            line(painter, stamp, origin, &pts, stroke, false);
        }
        Glyph::Ring => {
            circle(painter, stamp, origin, Pos2::ZERO, 5.0, stroke);
        }
        Glyph::Sun => {
            circle(painter, stamp, origin, Pos2::ZERO, 6.5, stroke);
            for i in 0..8 {
                let a = i as f32 * TAU / 8.0 + 0.39;
                line(
                    painter,
                    stamp,
                    origin,
                    &[
                        Pos2::new(9.5 * a.cos(), 9.5 * a.sin()),
                        Pos2::new(13.5 * a.cos(), 13.5 * a.sin()),
                    ],
                    stroke,
                    false,
                );
            }
        }
        Glyph::Moon => {
            // Crescent: an outer arc and an inner arc sharing
            // their tips at (-3, -10.5) and (-3, 10.5).
            let mut pts = arc_pts(-2.49, 0.0, 10.51, -1.62, -4.66, 14);
            pts.extend(arc_pts(-5.89, 0.0, 10.89, 1.30, -1.30, 12));
            line(painter, stamp, origin, &pts, stroke, false);
        }
        Glyph::Cloud => {
            let mut pts = arc_pts(-8.0, 7.0, 6.0, PI, PI * 1.61, 6);
            pts.extend(arc_pts(0.0, 0.0, 8.0, PI * 1.03, PI * 1.97, 8));
            pts.extend(arc_pts(8.0, 7.0, 6.0, PI * 1.39, TAU, 6));
            line(painter, stamp, origin, &pts, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(14.0, 7.0), Pos2::new(-14.0, 7.0)],
                stroke,
                false,
            );
        }
        Glyph::Umbrella => {
            let dome = arc_pts(0.0, 2.0, 13.0, PI, TAU, 12);
            line(painter, stamp, origin, &dome, stroke, false);
            for cx in [-8.7, 0.0, 8.7] {
                let scallop = arc_pts(cx, 2.0, 4.33, 0.0, PI, 5);
                line(painter, stamp, origin, &scallop, stroke, false);
            }
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -11.0), Pos2::new(0.0, -14.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, 2.0), Pos2::new(0.0, 10.0)],
                stroke,
                false,
            );
            let hook = arc_pts(3.2, 10.0, 3.2, PI, PI * 1.9, 6);
            line(painter, stamp, origin, &hook, stroke, false);
        }
        Glyph::Coffee => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-10.0, -3.0),
                    Pos2::new(10.0, -3.0),
                    Pos2::new(8.0, 8.0),
                    Pos2::new(-8.0, 8.0),
                ],
                stroke,
                true,
            );
            let handle = arc_pts(10.5, 2.0, 4.5, -PI / 2.5, PI / 2.5, 7);
            line(painter, stamp, origin, &handle, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-12.0, 12.0), Pos2::new(12.0, 12.0)],
                stroke,
                false,
            );
            for cx in [-4.0, 3.0] {
                let steam: Vec<Pos2> = (0..=6)
                    .map(|i| Pos2::new(cx + 1.6 * (i as f32 * 1.1).sin(), -14.0 + i as f32 * 1.4))
                    .collect();
                line(painter, stamp, origin, &steam, stroke, false);
            }
        }
        Glyph::Cat => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-10.0, -3.0), Pos2::new(-11.5, -12.5), Pos2::new(-3.5, -7.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(10.0, -3.0), Pos2::new(11.5, -12.5), Pos2::new(3.5, -7.5)],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(0.0, 2.0), 10.5, stroke);
            dot(painter, stamp, origin, Pos2::new(-4.5, 0.5), 1.6, color);
            dot(painter, stamp, origin, Pos2::new(4.5, 0.5), 1.6, color);
            dot(painter, stamp, origin, Pos2::new(0.0, 4.5), 1.3, color);
            for s in [-1.0, 1.0] {
                line(
                    painter,
                    stamp,
                    origin,
                    &[Pos2::new(s * 13.0, 3.5), Pos2::new(s * 6.5, 4.5)],
                    stroke,
                    false,
                );
                line(
                    painter,
                    stamp,
                    origin,
                    &[Pos2::new(s * 13.0, 7.5), Pos2::new(s * 6.5, 6.5)],
                    stroke,
                    false,
                );
            }
        }
        Glyph::Fish => {
            let body = ellipse_pts(0.0, 0.0, 12.5, 7.5, 20);
            line(painter, stamp, origin, &body, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(10.5, 0.0), Pos2::new(16.0, -7.0), Pos2::new(16.0, 7.0)],
                stroke,
                true,
            );
            dot(painter, stamp, origin, Pos2::new(-6.5, -1.5), 1.6, color);
            let gill = arc_pts(-2.0, 0.0, 5.0, -PI / 3.0, PI / 3.0, 6);
            line(painter, stamp, origin, &gill, stroke, false);
        }
        Glyph::Anchor => {
            circle(painter, stamp, origin, Pos2::new(0.0, -11.0), 3.0, stroke);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -8.0), Pos2::new(0.0, 11.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-7.0, -4.0), Pos2::new(7.0, -4.0)],
                stroke,
                false,
            );
            let arc = arc_pts(0.0, 3.0, 9.0, PI * 0.11, PI * 0.89, 10);
            line(painter, stamp, origin, &arc, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(8.46, 6.08), Pos2::new(11.5, 0.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-8.46, 6.08), Pos2::new(-11.5, 0.5)],
                stroke,
                false,
            );
        }
        Glyph::Bell => {
            let dome = arc_pts(0.0, 1.0, 9.0, PI, TAU, 10);
            line(painter, stamp, origin, &dome, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-9.0, 1.0),
                    Pos2::new(-11.0, 9.0),
                    Pos2::new(11.0, 9.0),
                    Pos2::new(9.0, 1.0),
                ],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(0.0, -10.0), 2.0, stroke);
            dot(painter, stamp, origin, Pos2::new(0.0, 12.5), 2.0, color);
        }
        Glyph::Book => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-13.0, -8.0),
                    Pos2::new(-1.5, -10.5),
                    Pos2::new(-1.5, 10.0),
                    Pos2::new(-13.0, 7.5),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(13.0, -8.0),
                    Pos2::new(1.5, -10.5),
                    Pos2::new(1.5, 10.0),
                    Pos2::new(13.0, 7.5),
                ],
                stroke,
                true,
            );
            for s in [-1.0, 1.0] {
                line(
                    painter,
                    stamp,
                    origin,
                    &[Pos2::new(s * 10.0, -3.0), Pos2::new(s * 4.5, -4.0)],
                    stroke,
                    false,
                );
                line(
                    painter,
                    stamp,
                    origin,
                    &[Pos2::new(s * 10.0, 2.0), Pos2::new(s * 4.5, 1.0)],
                    stroke,
                    false,
                );
            }
        }
        Glyph::Gift => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-11.0, -1.0),
                    Pos2::new(11.0, -1.0),
                    Pos2::new(11.0, 11.0),
                    Pos2::new(-11.0, 11.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-13.0, -8.0),
                    Pos2::new(13.0, -8.0),
                    Pos2::new(13.0, -1.0),
                    Pos2::new(-13.0, -1.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -8.0), Pos2::new(0.0, 11.0)],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(-4.0, -11.0), 2.8, stroke);
            circle(painter, stamp, origin, Pos2::new(4.0, -11.0), 2.8, stroke);
        }
        Glyph::Key => {
            circle(painter, stamp, origin, Pos2::new(-7.0, 0.0), 5.5, stroke);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-1.5, 0.0), Pos2::new(13.0, 0.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(8.0, 0.0), Pos2::new(8.0, 5.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(12.5, 0.0), Pos2::new(12.5, 6.5)],
                stroke,
                false,
            );
        }
        Glyph::Envelope => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-14.0, -9.0),
                    Pos2::new(14.0, -9.0),
                    Pos2::new(14.0, 9.0),
                    Pos2::new(-14.0, 9.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-14.0, -9.0), Pos2::new(0.0, 2.0), Pos2::new(14.0, -9.0)],
                stroke,
                false,
            );
        }
        Glyph::Phone => {
            let body = rrect_pts(Pos2::ZERO, 15.0, 27.0, 3.5);
            line(painter, stamp, origin, &body, stroke, true);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-3.0, -10.5), Pos2::new(3.0, -10.5)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::new(0.0, 10.5), 1.3, color);
        }
        Glyph::Headphones => {
            let band = arc_pts(0.0, 3.0, 12.0, PI, TAU, 12);
            line(painter, stamp, origin, &band, stroke, false);
            for s in [-1.0, 1.0] {
                let pad = rrect_pts(Pos2::new(s * 12.0, 7.0), 5.5, 10.0, 2.5);
                line(painter, stamp, origin, &pad, stroke, true);
            }
        }
        Glyph::Rocket => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(0.0, -15.0),
                    Pos2::new(-5.0, -6.0),
                    Pos2::new(-6.0, 4.0),
                    Pos2::new(-6.0, 7.0),
                    Pos2::new(6.0, 7.0),
                    Pos2::new(6.0, 4.0),
                    Pos2::new(5.0, -6.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-6.0, 2.0), Pos2::new(-11.0, 10.0), Pos2::new(-6.0, 10.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(6.0, 2.0), Pos2::new(11.0, 10.0), Pos2::new(6.0, 10.0)],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(0.0, -3.0), 3.2, stroke);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-2.5, 10.0), Pos2::new(0.0, 15.0), Pos2::new(2.5, 10.0)],
                stroke,
                false,
            );
        }
        Glyph::Balloon => {
            let body = ellipse_pts(0.0, -4.0, 9.0, 11.0, 18);
            line(painter, stamp, origin, &body, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-2.5, 6.5), Pos2::new(2.5, 6.5), Pos2::new(0.0, 10.0)],
                stroke,
                true,
            );
            let string: Vec<Pos2> =
                (0..=5).map(|i| Pos2::new(1.8 * (i as f32 * 1.2).sin(), 10.0 + i as f32)).collect();
            line(painter, stamp, origin, &string, stroke, false);
        }
        Glyph::IceCream => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-8.0, -1.0), Pos2::new(8.0, -1.0), Pos2::new(0.0, 14.0)],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-4.5, 4.0), Pos2::new(3.0, 4.0)],
                stroke,
                false,
            );
            let scoop = arc_pts(0.0, -1.0, 8.5, PI, TAU, 10);
            line(painter, stamp, origin, &scoop, stroke, false);
            for cx in [-4.5, 2.0] {
                let drip = arc_pts(cx, -1.0, 2.4, 0.0, PI, 4);
                line(painter, stamp, origin, &drip, stroke, false);
            }
            dot(painter, stamp, origin, Pos2::new(0.0, -11.5), 2.0, color);
        }
        Glyph::Pizza => {
            let crust = arc_pts(0.0, -9.0, 11.0, PI, TAU, 10);
            line(painter, stamp, origin, &crust, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-11.0, -9.0), Pos2::new(0.0, 14.0), Pos2::new(11.0, -9.0)],
                stroke,
                false,
            );
            circle(painter, stamp, origin, Pos2::new(-4.0, -2.0), 2.6, stroke);
            circle(painter, stamp, origin, Pos2::new(4.5, 1.0), 2.6, stroke);
            circle(painter, stamp, origin, Pos2::new(-0.5, 7.0), 2.6, stroke);
        }
        Glyph::Cherries => {
            let stem1 =
                bezier_pts(Pos2::new(-6.0, 3.0), Pos2::new(2.0, -8.0), Pos2::new(9.0, -11.0), 8);
            line(painter, stamp, origin, &stem1, stroke, false);
            let stem2 =
                bezier_pts(Pos2::new(7.0, 5.0), Pos2::new(10.0, -2.0), Pos2::new(9.0, -11.0), 8);
            line(painter, stamp, origin, &stem2, stroke, false);
            circle(painter, stamp, origin, Pos2::new(11.5, -10.0), 3.0, stroke);
            circle(painter, stamp, origin, Pos2::new(-6.0, 8.0), 5.5, stroke);
            circle(painter, stamp, origin, Pos2::new(7.0, 10.0), 5.0, stroke);
            dot(painter, stamp, origin, Pos2::new(-7.5, 6.0), 1.2, color);
        }
        Glyph::Leaf => {
            let mut pts =
                bezier_pts(Pos2::new(0.0, -12.0), Pos2::new(-12.0, -1.0), Pos2::new(0.0, 11.0), 10);
            pts.extend(bezier_pts(
                Pos2::new(0.0, 11.0),
                Pos2::new(12.0, -1.0),
                Pos2::new(0.0, -12.0),
                10,
            ));
            line(painter, stamp, origin, &pts, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -10.0), Pos2::new(0.0, 11.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, 11.0), Pos2::new(1.5, 15.0)],
                stroke,
                false,
            );
        }
        Glyph::Mountain => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-15.0, 11.0),
                    Pos2::new(-6.0, -5.0),
                    Pos2::new(-1.5, 1.5),
                    Pos2::new(4.0, -11.0),
                    Pos2::new(15.0, 11.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(1.5, -7.5), Pos2::new(4.0, -5.5), Pos2::new(6.5, -7.5)],
                stroke,
                false,
            );
        }
        Glyph::Wave => {
            for cy in [-5.0, 5.0] {
                let pts: Vec<Pos2> = (0..=14)
                    .map(|i| {
                        let x = -15.0 + i as f32 * (30.0 / 14.0);
                        Pos2::new(x, cy + 3.0 * ((x + 15.0) / 30.0 * TAU * 1.5).sin())
                    })
                    .collect();
                line(painter, stamp, origin, &pts, stroke, false);
            }
        }
        Glyph::Snowflake => {
            for i in 0..6 {
                let a = i as f32 * PI / 3.0;
                let d = Pos2::new(a.cos(), a.sin());
                let e = Pos2::new(12.0 * d.x, 12.0 * d.y);
                line(painter, stamp, origin, &[Pos2::new(-e.x, -e.y), e], stroke, false);
                let p = Pos2::new(-d.y, d.x);
                for s in [-1.0, 1.0] {
                    line(
                        painter,
                        stamp,
                        origin,
                        &[
                            Pos2::new(
                                e.x - 5.0 * d.x + s * 3.2 * p.x,
                                e.y - 5.0 * d.y + s * 3.2 * p.y,
                            ),
                            e,
                        ],
                        stroke,
                        false,
                    );
                }
            }
            circle(painter, stamp, origin, Pos2::ZERO, 1.6, stroke);
        }
        Glyph::Crown => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-13.0, 10.0),
                    Pos2::new(-13.0, -6.0),
                    Pos2::new(-6.5, 1.5),
                    Pos2::new(0.0, -10.0),
                    Pos2::new(6.5, 1.5),
                    Pos2::new(13.0, -6.0),
                    Pos2::new(13.0, 10.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-13.0, 5.5), Pos2::new(13.0, 5.5)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::new(-13.0, -8.5), 1.4, color);
            dot(painter, stamp, origin, Pos2::new(0.0, -12.5), 1.4, color);
            dot(painter, stamp, origin, Pos2::new(13.0, -8.5), 1.4, color);
        }
        Glyph::Diamond => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-9.0, -8.0),
                    Pos2::new(9.0, -8.0),
                    Pos2::new(13.0, -1.0),
                    Pos2::new(0.0, 13.0),
                    Pos2::new(-13.0, -1.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-13.0, -1.0), Pos2::new(13.0, -1.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-9.0, -8.0), Pos2::new(-5.0, -1.0), Pos2::new(0.0, 13.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(9.0, -8.0), Pos2::new(5.0, -1.0), Pos2::new(0.0, 13.0)],
                stroke,
                false,
            );
        }
        Glyph::Trophy => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-10.0, -11.0),
                    Pos2::new(10.0, -11.0),
                    Pos2::new(10.0, -3.0),
                    Pos2::new(4.0, 5.0),
                    Pos2::new(-4.0, 5.0),
                    Pos2::new(-10.0, -3.0),
                ],
                stroke,
                true,
            );
            let handle_l = arc_pts(-11.5, -7.0, 4.5, PI / 2.0, PI * 1.5, 7);
            line(painter, stamp, origin, &handle_l, stroke, false);
            let handle_r = arc_pts(11.5, -7.0, 4.5, -PI / 2.0, PI / 2.0, 7);
            line(painter, stamp, origin, &handle_r, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-2.5, 5.0), Pos2::new(-2.5, 9.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(2.5, 5.0), Pos2::new(2.5, 9.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-7.0, 9.0),
                    Pos2::new(7.0, 9.0),
                    Pos2::new(7.0, 12.5),
                    Pos2::new(-7.0, 12.5),
                ],
                stroke,
                true,
            );
        }
        Glyph::Kite => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(0.0, -14.0),
                    Pos2::new(8.0, -2.0),
                    Pos2::new(0.0, 9.0),
                    Pos2::new(-8.0, -2.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -14.0), Pos2::new(0.0, 9.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-8.0, -2.0), Pos2::new(8.0, -2.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, 9.0), Pos2::new(2.5, 12.0), Pos2::new(0.0, 15.0)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::new(2.5, 12.0), 1.2, color);
        }
        Glyph::House => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-10.0, 13.0),
                    Pos2::new(-10.0, -2.0),
                    Pos2::new(10.0, -2.0),
                    Pos2::new(10.0, 13.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-13.0, -2.0), Pos2::new(0.0, -12.0), Pos2::new(13.0, -2.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-3.0, 13.0),
                    Pos2::new(-3.0, 3.0),
                    Pos2::new(3.0, 3.0),
                    Pos2::new(3.0, 13.0),
                ],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-7.5, 3.0),
                    Pos2::new(-4.5, 3.0),
                    Pos2::new(-4.5, 6.0),
                    Pos2::new(-7.5, 6.0),
                ],
                stroke,
                true,
            );
        }
        Glyph::Tent => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-14.0, 12.0), Pos2::new(0.0, -12.0), Pos2::new(14.0, 12.0)],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-5.0, 12.0), Pos2::new(0.0, 1.0), Pos2::new(5.0, 12.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-15.0, 12.0), Pos2::new(15.0, 12.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -12.0), Pos2::new(0.0, -15.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -15.5), Pos2::new(5.0, -14.0), Pos2::new(0.0, -12.5)],
                stroke,
                true,
            );
        }
        Glyph::Raindrop => {
            let mut pts = vec![Pos2::new(0.0, -14.0)];
            pts.extend(arc_pts(0.0, 4.0, 8.5, -0.26, 3.40, 14));
            line(painter, stamp, origin, &pts, stroke, true);
        }
        Glyph::Glasses => {
            circle(painter, stamp, origin, Pos2::new(-7.5, 0.0), 5.8, stroke);
            circle(painter, stamp, origin, Pos2::new(7.5, 0.0), 5.8, stroke);
            let bridge = arc_pts(0.0, -1.0, 3.0, PI, TAU, 5);
            line(painter, stamp, origin, &bridge, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-13.3, 0.0), Pos2::new(-16.0, -3.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(13.3, 0.0), Pos2::new(16.0, -3.5)],
                stroke,
                false,
            );
        }
        Glyph::Clock => {
            circle(painter, stamp, origin, Pos2::ZERO, 12.0, stroke);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, 0.0), Pos2::new(0.0, -7.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, 0.0), Pos2::new(5.0, 2.5)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::ZERO, 1.5, color);
        }
        Glyph::Scissors => {
            circle(painter, stamp, origin, Pos2::new(-9.0, 6.5), 3.4, stroke);
            circle(painter, stamp, origin, Pos2::new(-9.0, -6.5), 3.4, stroke);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-6.0, 4.5), Pos2::new(13.0, -5.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-6.0, -4.5), Pos2::new(13.0, 5.5)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::new(-1.0, 0.0), 1.4, color);
        }
        Glyph::Pencil => {
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-10.0, 6.0),
                    Pos2::new(-6.0, 10.0),
                    Pos2::new(8.0, -4.0),
                    Pos2::new(4.0, -8.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(4.0, -8.0), Pos2::new(8.0, -4.0), Pos2::new(13.0, -9.0)],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-7.5, 3.5), Pos2::new(-3.5, 7.5)],
                stroke,
                false,
            );
            dot(painter, stamp, origin, Pos2::new(11.3, -7.3), 1.1, color);
        }
        Glyph::Paperclip => {
            let outer = rrect_pts(Pos2::ZERO, 13.0, 27.0, 6.0);
            line(painter, stamp, origin, &outer, stroke, true);
            let inner = rrect_pts(Pos2::new(0.0, 1.5), 7.0, 19.0, 3.5);
            line(painter, stamp, origin, &inner, stroke, true);
        }
        Glyph::Bulb => {
            circle(painter, stamp, origin, Pos2::new(0.0, -3.5), 8.0, stroke);
            line(
                painter,
                stamp,
                origin,
                &[
                    Pos2::new(-3.5, 4.0),
                    Pos2::new(3.5, 4.0),
                    Pos2::new(2.5, 9.0),
                    Pos2::new(-2.5, 9.0),
                ],
                stroke,
                true,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-2.5, 12.0), Pos2::new(2.5, 12.0)],
                stroke,
                false,
            );
            for a in [PI * 1.17, PI * 1.5, PI * 1.83] {
                line(
                    painter,
                    stamp,
                    origin,
                    &[
                        Pos2::new(11.0 * a.cos(), -3.5 + 11.0 * a.sin()),
                        Pos2::new(13.5 * a.cos(), -3.5 + 13.5 * a.sin()),
                    ],
                    stroke,
                    false,
                );
            }
        }
        Glyph::Globe => {
            circle(painter, stamp, origin, Pos2::ZERO, 12.0, stroke);
            let meridian = ellipse_pts(0.0, 0.0, 5.0, 12.0, 18);
            line(painter, stamp, origin, &meridian, stroke, false);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-11.5, 0.0), Pos2::new(11.5, 0.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-10.1, -6.5), Pos2::new(10.1, -6.5)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-10.1, 6.5), Pos2::new(10.1, 6.5)],
                stroke,
                false,
            );
        }
        Glyph::Pin => {
            let mut pts = vec![Pos2::new(0.0, 14.0)];
            pts.extend(arc_pts(0.0, -3.0, 9.5, 2.74, 6.68, 16));
            line(painter, stamp, origin, &pts, stroke, true);
            circle(painter, stamp, origin, Pos2::new(0.0, -3.0), 4.0, stroke);
        }
        Glyph::Chat => {
            let body = rrect_pts(Pos2::new(0.0, -1.5), 27.0, 21.0, 6.0);
            line(painter, stamp, origin, &body, stroke, true);
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-6.0, 8.0), Pos2::new(-10.0, 15.0), Pos2::new(2.0, 8.0)],
                stroke,
                true,
            );
        }
        Glyph::Plus => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-7.0, 0.0), Pos2::new(7.0, 0.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -7.0), Pos2::new(0.0, 7.0)],
                stroke,
                false,
            );
        }
        Glyph::Note => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(5.0, 4.0), Pos2::new(5.0, -13.0)],
                stroke,
                false,
            );
            let flag =
                bezier_pts(Pos2::new(5.0, -13.0), Pos2::new(11.0, -11.0), Pos2::new(10.5, -6.0), 7);
            line(painter, stamp, origin, &flag, stroke, false);
            let head = ellipse_pts(1.0, 5.5, 4.8, 3.5, 14);
            line(painter, stamp, origin, &head, stroke, false);
        }
        Glyph::TinyCircle => {
            circle(painter, stamp, origin, Pos2::ZERO, 4.0, stroke);
        }
        Glyph::TinyDot => {
            dot(painter, stamp, origin, Pos2::ZERO, 2.2, color);
        }
        Glyph::TinyPlus => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-4.0, 0.0), Pos2::new(4.0, 0.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(0.0, -4.0), Pos2::new(0.0, 4.0)],
                stroke,
                false,
            );
        }
        Glyph::TinyCross => {
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-3.0, -3.0), Pos2::new(3.0, 3.0)],
                stroke,
                false,
            );
            line(
                painter,
                stamp,
                origin,
                &[Pos2::new(-3.0, 3.0), Pos2::new(3.0, -3.0)],
                stroke,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_filler(kind: Glyph) -> bool {
        matches!(kind, Glyph::TinyCircle | Glyph::TinyDot | Glyph::TinyPlus | Glyph::TinyCross)
    }

    fn live() -> Vec<&'static Stamp> {
        STAMPS.iter().filter(|s| s.scale > 0.0).collect()
    }

    /// The shipped field once dealt kinds from one shuffled
    /// sequence repeated over the grid, so every stamp's
    /// successor 52 cells later (four rows down, four
    /// columns over) was the same kind: a fixed diagonal
    /// rhythm of repeats. The bag deal plus the separation
    /// repair must keep any kind at least two cells away
    /// from itself.
    #[test]
    fn glyph_kinds_never_repeat_close_by() {
        let glyphs: Vec<&Stamp> = live().into_iter().filter(|s| !is_filler(s.kind)).collect();
        assert_eq!(glyphs.len(), GRID * GRID);
        for a in 0..glyphs.len() {
            for b in a + 1..glyphs.len() {
                if glyphs[a].kind == glyphs[b].kind {
                    assert!(
                        dist2(glyphs[a].x, glyphs[a].y, glyphs[b].x, glyphs[b].y) >= 105.0 * 105.0,
                        "a kind repeats closer than 105 px"
                    );
                }
            }
        }
    }

    /// The shipped fillers sat exactly on the cell corners,
    /// a second visible lattice. The field must carry the
    /// denser two-layer filler count, scattered off the
    /// lattice.
    #[test]
    fn fillers_are_denser_and_off_the_lattice() {
        let fillers: Vec<&Stamp> = live().into_iter().filter(|s| is_filler(s.kind)).collect();
        assert!(fillers.len() >= 190, "expected the denser filler layers, got {}", fillers.len());
        let on_lattice = fillers
            .iter()
            .filter(|s| {
                let fx = (s.x / CELL).fract().abs();
                let fy = (s.y / CELL).fract().abs();
                (fx < 0.01 || fx > 0.99) && (fy < 0.01 || fy > 0.99)
            })
            .count();
        assert!(
            on_lattice < fillers.len() / 10,
            "fillers still sit on the corner lattice: {on_lattice} of {}",
            fillers.len()
        );
    }

    /// After footprint normalization and ink weighting,
    /// every glyph's drawn footprint stays in one band.
    /// Plus sits at the bottom of the band by design (see
    /// `weight`); the heaviest glyphs stay under the top.
    #[test]
    fn glyph_footprints_stay_in_one_band() {
        for s in live().into_iter().filter(|s| !is_filler(s.kind)) {
            let fp = FOOTPRINT * weight(s.kind) * s.scale;
            assert!((16.0..=46.0).contains(&fp), "footprint {fp} out of band");
        }
    }
}
