//! The chat doodle background: a tileable field of small
//! outline glyphs (food, animals, objects, symbols,
//! weather, travel, music, faces) scattered the way chat
//! wallpapers scatter them: centers start one per cell,
//! take a jitter of up to half a cell on both axes, then
//! settle through a separation relaxation, so no row or
//! column survives and the field has neither clumps nor
//! voids. Every glyph is normalized to a shared footprint
//! and then scaled by a per-glyph weight that equalizes
//! how much ink it lays down, over a narrow scale band,
//! and tilted gently: the tilts follow a triangular
//! draw that keeps most glyphs near upright and none
//! past about thirty degrees, the way the reference
//! wallpaper holds its glyphs. The relaxation is
//! radius-aware: each pair's separation target is the
//! two drawn radii plus a clear gap, so glyphs keep
//! daylight between their edges instead of merely
//! keeping their centers apart, and no two glyphs
//! collide. Tiny circles, dots, plus and cross marks
//! fill the gaps, each placed only where it clears
//! every glyph edge and every other filler. The kinds
//! are dealt from a shuffled bag, so no kind repeats on
//! a fixed rhythm. Drawn in the theme's doodle token,
//! a clear step above the chat background and far
//! under any content color. Painted by the message stream
//! under the bubbles when the Appearance setting is
//! on. The glyphs are our own simple line drawings of
//! everyday subjects.

use egui::{Color32, Painter, Pos2, Rect, Stroke};

/// The pattern tile's side. Every glyph sits fully inside
/// the tile, so the field repeats without seams.
const TILE: f32 = 660.0;
const STROKE_W: f32 = 1.3;

/// The layout grid: glyph centers start one per cell
/// before the jitter and relaxation scatter them.
const GRID: usize = 12;
const CELL: f32 = TILE / GRID as f32;

/// The clear space two drawn glyph edges keep between
/// them, in pixels. The relaxation pushes any pair
/// whose edges would sit closer than this apart (each
/// pair's target is its two drawn radii plus GAP), so
/// the scattered field keeps an even density and no
/// two glyphs touch.
const GAP: f32 = 7.0;

/// A filler keeps at least this much clear space
/// beyond a glyph's drawn radius, and at least
/// FILLER_SEP from every other filler, so the micro
/// marks sit in the gaps instead of landing on glyph
/// strokes or piling onto each other.
const FILLER_CLEAR: f32 = 6.5;
const FILLER_SEP: f32 = 13.0;

/// Glyph centers stay at least this far inside the tile
/// edge. It exceeds the largest drawn glyph radius, so
/// every glyph still sits fully inside the tile and the
/// field repeats without seams even after the scatter.
const MARGIN: f32 = 30.0;

/// Every glyph is normalized so its largest dimension
/// lands on this shared footprint before its ink weight
/// is applied. The footprint is about three fifths of
/// the cell pitch, the proportion the reference
/// wallpaper keeps between a glyph and the space
/// around it.
const FOOTPRINT: f32 = 33.0;

/// The smallest footprint a glyph may draw at. The
/// scale draw clamps to it so the lightest glyphs
/// (Plus, weight 0.55) stay inside the shared
/// footprint band by construction instead of only
/// when the draw happens to land high.
const MIN_FOOTPRINT: f32 = 18.0;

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
const fn weight(kind: Glyph) -> f32 {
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

/// Clamps a glyph center into the margin band.
const fn clamp_pos(v: f32) -> f32 {
    if v < MARGIN {
        MARGIN
    } else if v > TILE - MARGIN {
        TILE - MARGIN
    } else {
        v
    }
}

/// One relaxation sweep over the glyph centers: every
/// pair whose drawn edges would sit closer than GAP
/// (measured toroidally, so the seam counts like any
/// other gap) pushes apart along the line between
/// them, and centers re-clamp into the margin band
/// after each move. Each pair's target distance is
/// its own: the two glyphs' drawn radii plus GAP, so
/// a large glyph claims more room than a small one
/// and edges, not centers, keep the separation. The
/// push factor uses the squared-distance ratio, which
/// tracks the exact factor near the target distance,
/// and is capped so a near-coincident pair cannot
/// fling its glyphs across the tile in a single pass.
/// Returns the largest push factor applied, so the
/// caller can stop once every violation is within a
/// hair of its target instead of sweeping forever.
const fn relax(
    xs: &mut [f32; GRID * GRID],
    ys: &mut [f32; GRID * GRID],
    rs: &[f32; GRID * GRID],
) -> f32 {
    let mut max_k = 0.0f32;
    let mut i = 0;
    while i < GRID * GRID {
        let mut j = i + 1;
        while j < GRID * GRID {
            let target = rs[i] + rs[j] + GAP;
            let mut dx = xs[j] - xs[i];
            if dx > TILE / 2.0 {
                dx -= TILE;
            }
            if dx < -TILE / 2.0 {
                dx += TILE;
            }
            let mut dy = ys[j] - ys[i];
            if dy > TILE / 2.0 {
                dy -= TILE;
            }
            if dy < -TILE / 2.0 {
                dy += TILE;
            }
            let mut d2 = dx * dx + dy * dy;
            if d2 < 4.0 {
                // Near-coincident: separate along a fixed
                // axis chosen by the pair's parity.
                if (i + j) % 2 == 0 {
                    dx = target * 0.5;
                    dy = 0.0;
                } else {
                    dx = 0.0;
                    dy = target * 0.5;
                }
                d2 = target * target * 0.25;
            }
            if d2 < target * target {
                let mut k = 0.22 * (target * target / d2 - 1.0);
                if k > 0.6 {
                    k = 0.6;
                }
                if k > max_k {
                    max_k = k;
                }
                xs[i] = clamp_pos(xs[i] - dx * k);
                ys[i] = clamp_pos(ys[i] - dy * k);
                xs[j] = clamp_pos(xs[j] + dx * k);
                ys[j] = clamp_pos(ys[j] + dy * k);
            }
            j += 1;
        }
        i += 1;
    }
    max_k
}

/// Sweeps the relaxation until every pair's push
/// factor drops under `tol` or the pass budget runs
/// out, whichever comes first.
const fn settle(
    xs: &mut [f32; GRID * GRID],
    ys: &mut [f32; GRID * GRID],
    rs: &[f32; GRID * GRID],
    max_passes: usize,
    tol: f32,
) {
    let mut pass = 0;
    while pass < max_passes {
        if relax(xs, ys, rs) < tol {
            break;
        }
        pass += 1;
    }
}

/// Whether a filler centered at (`x`, `y`) keeps its
/// clearance: at least FILLER_CLEAR beyond every
/// glyph's drawn radius, and at least FILLER_SEP from
/// every filler already placed. All distances are
/// toroidal, so a filler near one edge also clears
/// the glyphs and fillers across the seam.
#[allow(clippy::too_many_arguments)]
const fn filler_fits(
    x: f32,
    y: f32,
    xs: &[f32; GRID * GRID],
    ys: &[f32; GRID * GRID],
    rs: &[f32; GRID * GRID],
    fxs: &[f32; GRID * GRID * 2],
    fys: &[f32; GRID * GRID * 2],
    placed: usize,
) -> bool {
    let mut g = 0;
    while g < GRID * GRID {
        let need = rs[g] + FILLER_CLEAR;
        if dist2(x, y, xs[g], ys[g]) < need * need {
            return false;
        }
        g += 1;
    }
    let mut f = 0;
    while f < placed {
        if dist2(x, y, fxs[f], fys[f]) < FILLER_SEP * FILLER_SEP {
            return false;
        }
        f += 1;
    }
    true
}

/// Builds the field. Glyph kinds are dealt from a bag
/// holding two full sets of the 52 kinds plus 40 more,
/// shuffled whole, then repaired so no kind sits within
/// two cells of itself; dealing from a bag kills the
/// fixed rhythm a repeating sequence would stamp across
/// the field. Glyph centers start one per cell, take a
/// uniform jitter of up to half a cell on both axes so
/// no row or column survives, then settle through the
/// relaxation. Scales and tilts are drawn before the
/// relaxation, because each pair's separation target is
/// built from the two drawn radii: scales range over a
/// narrow band and tilts follow a triangular draw that
/// keeps glyphs near upright. The relaxation then
/// settles the scatter until every pair of glyph edges
/// keeps the GAP between them. Micro-fillers follow,
/// each accepted only at a spot that clears every
/// glyph edge and every filler already placed, so the
/// gaps fill the way the reference wallpaper fills them
/// instead of forming a second lattice or landing on
/// top of the glyphs.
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
    // Glyph centers: one per cell, then a uniform
    // jitter of up to half a cell on both axes breaks
    // every row and column, and the relaxation settles
    // the scatter so it keeps an even density.
    let mut xs = [0.0f32; GRID * GRID];
    let mut ys = [0.0f32; GRID * GRID];
    let mut idx = 0;
    let mut row = 0;
    while row < GRID {
        let mut col = 0;
        while col < GRID {
            xs[idx] = clamp_pos(col as f32 * CELL + CELL / 2.0 + rng.signed() * (CELL / 2.0));
            ys[idx] = clamp_pos(row as f32 * CELL + CELL / 2.0 + rng.signed() * (CELL / 2.0));
            idx += 1;
            col += 1;
        }
        row += 1;
    }
    // Scales and tilts are drawn before the relaxation:
    // each pair's separation target is the two drawn
    // radii plus GAP, so the relaxation needs every
    // glyph's radius up front. Scales range over a
    // narrow band (the ink weights already equalize how
    // large glyphs read; a wide random band on top of
    // them is what let a few glyphs swell to three
    // times the smallest). Tilts are the sum of two
    // signed draws, a triangular distribution inside
    // about thirty degrees: most glyphs sit near
    // upright, a few lean, none turn over.
    let mut scales = [0.0f32; GRID * GRID];
    let mut rots = [0.0f32; GRID * GRID];
    let mut rs = [0.0f32; GRID * GRID];
    let mut idx = 0;
    while idx < GRID * GRID {
        let kind = bag[idx];
        // The narrow scale range would let the lightest
        // glyphs fall under the footprint band; lift
        // their scale floor so the band holds for
        // every glyph, not just the lucky draws.
        let scale = (0.88 + rng.frac() * 0.24).max(MIN_FOOTPRINT / (FOOTPRINT * weight(kind)));
        scales[idx] = scale;
        rs[idx] = FOOTPRINT * weight(kind) * scale / 2.0 + STROKE_W;
        rots[idx] = (rng.signed() + rng.signed()) * 0.275;
        idx += 1;
    }
    settle(&mut xs, &mut ys, &rs, 160, 0.008);
    // Repair: a kind that landed within two cells of
    // itself trades places with another slot whose kind
    // fits here and which this kind fits in turn, both
    // checked against every other stamp, so a swap
    // never creates a new repeat. The two stamps trade
    // positions, not kinds: each stamp keeps the kind,
    // scale, and tilt it was drawn with, so the radii
    // the relaxation just settled stay attached to the
    // glyphs they were computed for. Any slot can be
    // the partner, including earlier ones and the slots
    // across the tile seam.
    let mut pass = 0;
    while pass < 16 {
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
                        xs.swap(i, k);
                        ys.swap(i, k);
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
    // The repair permuted positions among stamps of
    // different radii, which can leave a pair of large
    // glyphs nearer than their settled distance. A
    // short final settle at a tighter tolerance, with
    // each stamp's radius still attached to its glyph,
    // restores the edge clearance everywhere; the moves
    // are small, so the same-kind separations the
    // repair just established (118 px against a 105 px
    // floor) keep their headroom.
    settle(&mut xs, &mut ys, &rs, 120, 0.003);
    let blank = Stamp { x: 0.0, y: 0.0, scale: 0.0, rot: 0.0, kind: Glyph::TinyDot };
    let mut out = [blank; STAMP_COUNT];
    let mut idx = 0;
    while idx < GRID * GRID {
        out[idx] =
            Stamp { x: xs[idx], y: ys[idx], scale: scales[idx], rot: rots[idx], kind: bag[idx] };
        idx += 1;
    }
    // Micro-fillers, placed by rejection sampling over
    // the whole tile: a candidate spot is accepted only
    // when it clears every glyph's drawn edge by
    // FILLER_CLEAR and every placed filler by
    // FILLER_SEP, so the marks settle into the gaps the
    // way the reference's do, never on a glyph's stroke
    // and never piled together. A filler that finds no
    // clear spot in its tries is skipped; the field is
    // sparse enough that this is rare.
    const FILLERS: [Glyph; 4] =
        [Glyph::TinyCircle, Glyph::TinyDot, Glyph::TinyPlus, Glyph::TinyCross];
    let mut fxs = [0.0f32; GRID * GRID * 2];
    let mut fys = [0.0f32; GRID * GRID * 2];
    let mut placed = 0usize;
    let mut want = 0;
    while want < GRID * GRID {
        let kind = FILLERS[(rng.next() % 4) as usize];
        let scale = 0.40 + rng.frac() * 0.38;
        let rot = rng.signed() * 1.2;
        let mut tries = 0;
        while tries < 28 {
            let x = rng.frac() * TILE;
            let y = rng.frac() * TILE;
            if filler_fits(x, y, &xs, &ys, &rs, &fxs, &fys, placed) {
                fxs[placed] = x;
                fys[placed] = y;
                placed += 1;
                out[idx] = Stamp { x, y, scale, rot, kind };
                idx += 1;
                break;
            }
            tries += 1;
        }
        want += 1;
    }
    // A second, smaller filler in about three fifths
    // of the cells, weighted toward the smallest marks,
    // under the same clearance rule.
    const SPOT_FILLERS: [Glyph; 4] =
        [Glyph::TinyDot, Glyph::TinyCircle, Glyph::TinyDot, Glyph::TinyPlus];
    let mut want = 0;
    while want < GRID * GRID {
        if rng.frac() < 0.6 {
            let kind = SPOT_FILLERS[(rng.next() % 4) as usize];
            let scale = 0.35 + rng.frac() * 0.30;
            let rot = rng.signed() * 1.2;
            let mut tries = 0;
            while tries < 28 {
                let x = rng.frac() * TILE;
                let y = rng.frac() * TILE;
                if filler_fits(x, y, &xs, &ys, &rs, &fxs, &fys, placed) {
                    fxs[placed] = x;
                    fys[placed] = y;
                    placed += 1;
                    out[idx] = Stamp { x, y, scale, rot, kind };
                    idx += 1;
                    break;
                }
                tries += 1;
            }
        }
        want += 1;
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
    /// Scales now range narrowly, so the band is set by
    /// the ink weights: Plus still sits at the bottom by
    /// design (see `weight`) and the heaviest glyphs
    /// stay under the top instead of swelling to three
    /// times the smallest.
    #[test]
    fn glyph_footprints_stay_in_one_band() {
        for s in live().into_iter().filter(|s| !is_filler(s.kind)) {
            let fp = FOOTPRINT * weight(s.kind) * s.scale;
            assert!((18.0..=48.0).contains(&fp), "footprint {fp} out of band");
        }
    }

    /// The builder is a pure function of its fixed seed:
    /// two builds produce the identical field, so the
    /// tile renders the same on every run and machine.
    #[test]
    fn field_is_deterministic() {
        let a = build_stamps();
        let b = build_stamps();
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.kind as u8, y.kind as u8);
            assert_eq!((x.x, x.y, x.scale, x.rot), (y.x, y.y, y.scale, y.rot));
        }
    }

    /// The tidy field sat on its cell centers. After the
    /// half-cell jitter the average drift from the home
    /// centers must be a large fraction of the cell, and
    /// the share of glyphs whose coordinates still fall
    /// in the narrow band around the old center lines
    /// must stay far below the lattice value of one (a
    /// fully random scatter would give about 0.18; the
    /// one-per-cell coverage keeps some correlation).
    /// A handful of glyphs may sit near their home
    /// center where the margin clamp pins an edge cell's
    /// outward jitter back onto the band.
    #[test]
    fn glyphs_leave_the_lattice() {
        let glyphs: Vec<&Stamp> = live().into_iter().filter(|s| !is_filler(s.kind)).collect();
        let mut near_center = 0;
        let mut drift = 0.0f32;
        let mut band_x = 0;
        let mut band_y = 0;
        for (idx, s) in glyphs.iter().enumerate() {
            let cx = (idx % GRID) as f32 * CELL + CELL / 2.0;
            let cy = (idx / GRID) as f32 * CELL + CELL / 2.0;
            let d = ((s.x - cx) * (s.x - cx) + (s.y - cy) * (s.y - cy)).sqrt();
            if d < 2.0 {
                near_center += 1;
            }
            drift += d;
            if (22.5..=32.5).contains(&(s.x % CELL)) {
                band_x += 1;
            }
            if (22.5..=32.5).contains(&(s.y % CELL)) {
                band_y += 1;
            }
        }
        assert!(near_center <= 8, "{near_center} glyphs still sit on their cell centers");
        let mean = drift / glyphs.len() as f32;
        assert!(mean > 12.0, "mean drift from cell centers only {mean}");
        let n = glyphs.len() as f32;
        assert!(band_x as f32 / n < 0.40, "x coordinates still hug the center lines");
        assert!(band_y as f32 / n < 0.40, "y coordinates still hug the center lines");
    }

    /// Tilts stay gentle, the way the reference holds
    /// its glyphs: nothing leans past about thirty
    /// degrees and nothing turns over, but the field is
    /// not ramrod straight either: most glyphs carry a
    /// visible tilt and the average tilt is a handful of
    /// degrees, so the scatter still reads hand-placed
    /// rather than stamped on a grid.
    #[test]
    fn glyph_tilts_stay_gentle() {
        let glyphs: Vec<&Stamp> = live().into_iter().filter(|s| !is_filler(s.kind)).collect();
        let n = glyphs.len() as f32;
        let tilted = glyphs.iter().filter(|s| s.rot.abs() > 0.12).count() as f32 / n;
        let mean = glyphs.iter().map(|s| s.rot.abs()).sum::<f32>() / n;
        let max = glyphs.iter().fold(0.0f32, |m, s| m.max(s.rot.abs()));
        assert!(max <= 0.56, "steepest glyph leans {max} rad");
        assert!(tilted > 0.45, "only {tilted} of glyphs visibly tilted");
        assert!((0.08..=0.30).contains(&mean), "mean tilt {mean} rad");
    }

    /// The relaxation's promise, stated in drawn edges
    /// rather than centers: no two glyphs' bounding
    /// circles meet, and every pair keeps clear space
    /// between the edges (the target is GAP and the
    /// shipped field measures 6.9 px at its closest;
    /// the floor below leaves slack for the relaxation's
    /// stopping tolerance), measured toroidally so the
    /// seam counts like any other gap.
    #[test]
    fn glyph_edges_keep_their_clearance() {
        let glyphs: Vec<&Stamp> = live().into_iter().filter(|s| !is_filler(s.kind)).collect();
        let radius = |s: &Stamp| FOOTPRINT * weight(s.kind) * s.scale / 2.0 + STROKE_W;
        let mut worst = f32::MAX;
        for a in 0..glyphs.len() {
            for b in a + 1..glyphs.len() {
                let d = dist2(glyphs[a].x, glyphs[a].y, glyphs[b].x, glyphs[b].y).sqrt();
                let clearance = d - radius(glyphs[a]) - radius(glyphs[b]);
                if clearance < worst {
                    worst = clearance;
                }
            }
        }
        assert!(worst >= 5.0, "closest glyph edges only {worst} px apart");
    }

    /// Even density: a 4 by 4 cut of the tile holds
    /// roughly a sixteenth of the glyphs in every block,
    /// and no sampled point in the tile is far from the
    /// nearest glyph, so the scatter has neither clumps
    /// nor voids.
    #[test]
    fn glyph_density_has_no_clumps_or_voids() {
        let glyphs: Vec<&Stamp> = live().into_iter().filter(|s| !is_filler(s.kind)).collect();
        let block = TILE / 4.0;
        for by in 0..4 {
            for bx in 0..4 {
                let count = glyphs
                    .iter()
                    .filter(|s| {
                        s.x >= bx as f32 * block
                            && s.x < (bx + 1) as f32 * block
                            && s.y >= by as f32 * block
                            && s.y < (by + 1) as f32 * block
                    })
                    .count();
                assert!((3..=16).contains(&count), "block {bx},{by} holds {count} glyphs");
            }
        }
        let mut worst = 0.0f32;
        let mut sy = 11.0;
        while sy < TILE {
            let mut sx = 11.0;
            while sx < TILE {
                let mut best = f32::MAX;
                for s in &glyphs {
                    let d = dist2(sx, sy, s.x, s.y);
                    if d < best {
                        best = d;
                    }
                }
                if best.sqrt() > worst {
                    worst = best.sqrt();
                }
                sx += 22.0;
            }
            sy += 22.0;
        }
        assert!(worst <= 95.0, "a spot sits {worst} px from the nearest glyph");
    }

    /// Every glyph, at its widest drawn radius, still
    /// sits fully inside the tile, so the repeated field
    /// shows no seam.
    #[test]
    fn glyphs_stay_inside_the_tile() {
        for s in live().into_iter().filter(|s| !is_filler(s.kind)) {
            let r = FOOTPRINT * weight(s.kind) * s.scale / 2.0 + STROKE_W;
            assert!(s.x - r >= -1.0 && s.x + r <= TILE + 1.0, "glyph crosses the tile edge in x");
            assert!(s.y - r >= -1.0 && s.y + r <= TILE + 1.0, "glyph crosses the tile edge in y");
        }
    }
}
