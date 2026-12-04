#!/usr/bin/env python3
"""Build the WhatsApp WDS icon fonts bundled with the app.

The glyphs are WhatsApp's own WDS icons: the SVG files in
packaging/wds/ are stored verbatim (owner-supplied from WhatsApp
Web, or extracted from WhatsApp Web's publicly served bundles) and
this script compiles them into two TrueType fonts,
crates/ui-kit/assets/fonts/wds.ttf (resting / outline variants) and
wds-filled.ttf (hovered and selected / filled variants), mirroring
the Material pipeline in packaging/material-icons.py. No path data
is authored here: the script only converts the WDS SVG geometry.

Conversion notes:
- SVG space is a 24 x 24 viewBox, y down. The fonts use the same
  metrics as the bundled Material subset (unitsPerEm 960, ascent
  1056, descent -96, advance 960) and the map x -> 40x,
  y -> 960 - 40y, so a WDS glyph occupies exactly the region of
  the em its Material siblings occupy and egui centres both
  identically.
- Arcs are decomposed to cubic Beziers by fontTools' SVG path
  parser. WDS paths lean on fill-rule="evenodd" (the status
  centre rings, the channels knockouts); TrueType fills nonzero,
  so every contour is reoriented by nesting depth (even depth
  counter-clockwise, odd depth clockwise, in font space), which
  makes nonzero winding reproduce the even-odd result for the
  disjoint-or-nested contour layouts these icons use.
- A slot whose filled variant has not been sourced yet gets its
  resting outline in both fonts and is printed as UNVERIFIED;
  the glyph is still pure WDS path data in both states.

Usage: python3 packaging/wds-icons.py
Requires: fonttools (pip install fonttools).
"""

import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SVG_DIR = REPO_ROOT / "packaging" / "wds"
OUT_PATH = REPO_ROOT / "crates" / "ui-kit" / "assets" / "fonts" / "wds.ttf"
OUT_PATH_FILLED = REPO_ROOT / "crates" / "ui-kit" / "assets" / "fonts" / "wds-filled.ttf"

UNITS_PER_EM = 960
ASCENT = 1056
DESCENT = -96
ADVANCE = 960
SCALE = UNITS_PER_EM / 24.0

# Icon slot -> (resting svg title, filled svg title, codepoint).
# The titles are the WDS names (<title> inside each verbatim SVG,
# also its file stem). Codepoints are private use, local to these
# two fonts; icons.rs carries the same table.
SLOTS = [
    ("Status", "wds-ic-status", "wds-ic-status-filled", 0xE001),
    ("Channel", "wds-ic-channels", "wds-ic-channels-filled", 0xE002),
    ("Communities", "wds-ic-communities", "wds-ic-communities-filled", 0xE003),
    ("ChatPlus", "wds-ic-new-chat", "wds-ic-new-chat-filled", 0xE004),
    ("ChatLines", "wds-ic-chat", "wds-ic-chat-filled", 0xE005),
    # The Meta AI logo and the verified badge ship in WA Web in a
    # single variant (the glyph itself is the filled mark), so
    # both font states carry the same sourced path data.
    ("MetaAi", "wds-ic-logo-meta-ai", "wds-ic-logo-meta-ai", 0xE006),
    ("Verified", "wds-ic-verified", "wds-ic-verified", 0xE007),
    ("CalendarSearch", "wds-ic-calendar-search", "wds-ic-calendar-search", 0xE008),
]


def load_svg_paths(path):
    """Return the list of path `d` strings of a verbatim WDS SVG."""
    tree = ET.parse(path)
    ds = []
    for el in tree.getroot().iter():
        if el.tag.rsplit("}", 1)[-1] == "path":
            d = el.get("d")
            if d:
                ds.append(d)
    if not ds:
        raise RuntimeError(f"no <path> data in {path}")
    return ds


class ContourPen:
    """Collects contours (lists of segments) in font space."""

    def __init__(self):
        self.contours = []
        self.current = None

    def _point(self, pt):
        x, y = pt
        return (x * SCALE, UNITS_PER_EM - y * SCALE)

    def moveTo(self, pt):
        self.current = [("move", self._point(pt))]
        self.contours.append(self.current)

    def lineTo(self, pt):
        self.current.append(("line", self._point(pt)))

    def curveTo(self, *pts):
        self.current.append(("curve", tuple(self._point(p) for p in pts)))

    def qCurveTo(self, *pts):
        self.current.append(("qcurve", tuple(self._point(p) for p in pts)))

    def closePath(self):
        if self.current is not None:
            self.current.append(("close",))
        self.current = None

    def endPath(self):
        self.current = None

    def addComponent(self, glyphName, transformation):
        raise RuntimeError("components are not expected in WDS icons")


def flatten_contour(contour, steps=16):
    """Sample a contour's segments into a dense point list: the
    outline a renderer actually fills. The orientation helpers
    below must judge this outline, never the on-curve skeleton
    (segment endpoints only): a circle drawn as two arcs has a
    two-point skeleton, whose shoelace area is zero and whose
    ray cast is degenerate, so skeleton judging silently skips
    the reorientation of exactly the nested contours the
    even-odd conversion exists for (the status centre rings)."""
    pts = []
    current = None
    start = None
    for seg in contour:
        if seg[0] == "move":
            current = seg[1]
            start = seg[1]
            pts.append(current)
        elif seg[0] == "line":
            current = seg[1]
            pts.append(current)
        elif seg[0] == "curve":
            p0 = current
            p1, p2, p3 = seg[1]
            for i in range(1, steps + 1):
                t = i / steps
                mt = 1 - t
                pts.append(
                    (
                        mt**3 * p0[0]
                        + 3 * mt * mt * t * p1[0]
                        + 3 * mt * t * t * p2[0]
                        + t**3 * p3[0],
                        mt**3 * p0[1]
                        + 3 * mt * mt * t * p1[1]
                        + 3 * mt * t * t * p2[1]
                        + t**3 * p3[1],
                    )
                )
            current = p3
        elif seg[0] == "qcurve":
            p0 = current
            p1, p2 = seg[1][0], seg[1][-1]
            for i in range(1, steps + 1):
                t = i / steps
                mt = 1 - t
                pts.append(
                    (
                        mt * mt * p0[0] + 2 * mt * t * p1[0] + t * t * p2[0],
                        mt * mt * p0[1] + 2 * mt * t * p1[1] + t * t * p2[1],
                    )
                )
            current = p2
        elif seg[0] == "close":
            current = start
    return pts


def signed_area(contour):
    """Shoelace area of the contour's flattened outline."""
    pts = flatten_contour(contour)
    area = 0.0
    for i, (x1, y1) in enumerate(pts):
        x2, y2 = pts[(i + 1) % len(pts)]
        area += x1 * y2 - x2 * y1
    return area / 2.0


def point_in_contour(pt, contour):
    """Even-odd ray cast against the contour's flattened outline."""
    pts = flatten_contour(contour)
    x, y = pt
    inside = False
    n = len(pts)
    for i in range(n):
        x1, y1 = pts[i]
        x2, y2 = pts[(i + 1) % n]
        if (y1 > y) != (y2 > y):
            xin = x1 + (y - y1) * (x2 - x1) / (y2 - y1)
            if x < xin:
                inside = not inside
    return inside


def orient_contours(contours):
    """Reorient each contour by nesting depth so nonzero winding
    reproduces the source's even-odd fill: even depth contours run
    counter-clockwise (positive area in font space), odd depth
    clockwise. Returns a new contour list."""
    out = []
    for i, contour in enumerate(contours):
        probe = next(
            (seg[1] for seg in contour if seg[0] in ("move", "line")),
            None,
        )
        depth = 0
        if probe is not None:
            for j, other in enumerate(contours):
                if i != j and point_in_contour(probe, other):
                    depth += 1
        area = signed_area(contour)
        want_positive = depth % 2 == 0
        if (area > 0) != want_positive and area != 0:
            contour = reverse_contour(contour)
        out.append(contour)
    return out


def reverse_contour(contour):
    """Reverse a contour's direction via fontTools'
    ReverseContourPen, replaying the stored segments through it
    into a fresh recorder (identity transform)."""
    from fontTools.pens.reverseContourPen import ReverseContourPen

    recorder = ContourPen()
    recorder._point = lambda pt: pt  # already in font space
    rpen = ReverseContourPen(recorder)
    closed = False
    for seg in contour:
        if seg[0] == "move":
            rpen.moveTo(seg[1])
        elif seg[0] == "line":
            rpen.lineTo(seg[1])
        elif seg[0] == "curve":
            rpen.curveTo(*seg[1])
        elif seg[0] == "qcurve":
            rpen.qCurveTo(*seg[1])
        elif seg[0] == "close":
            closed = True
    # ContourFilterPen flushes on the terminator; exactly one.
    if closed:
        rpen.closePath()
    else:
        rpen.endPath()
    return recorder.contours[0] if recorder.contours else contour


def build_glyph(ds_list):
    """Parse SVG path data into oriented font-space contours."""
    from fontTools.svgLib.path import parse_path

    pen = ContourPen()
    for d in ds_list:
        parse_path(d, pen)
    # Drop degenerate contours (a bare move with nothing drawn);
    # the TrueType glyph pen cannot represent them.
    contours = [
        c
        for c in pen.contours
        if any(seg[0] in ("line", "curve", "qcurve") for seg in c)
    ]
    return orient_contours(contours)


def _cubic_split(p0, p1, p2, p3, n):
    """Split a cubic Bezier into n sub-cubics (de Casteljau)."""
    def lerp(a, b, t):
        return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)

    def split(c, t):
        a, b, d = lerp(c[0], c[1], t), lerp(c[1], c[2], t), lerp(c[2], c[3], t)
        e, f = lerp(a, b, t), lerp(b, d, t)
        g = lerp(e, f, t)
        return (c[0], a, e, g), (g, f, d, c[3])

    out = []
    rest = (p0, p1, p2, p3)
    for i in range(n):
        if i == n - 1:
            out.append(rest)
        else:
            head, rest = split(rest, 1.0 / (n - i))
            out.append(head)
    return out


def _cubic_to_quads(ttpen, current, p1, p2, p3):
    """Approximate one cubic by quadratics: split into 6 and fit
    each sub-cubic with the quadratic that matches it at its
    midpoint (control = (-P0 + 3C1 + 3C2 - P3) / 4). At 960 upem
    the residual error is well under one unit."""
    for q0, c1, c2, q3 in _cubic_split(current, p1, p2, p3, 6):
        qc = (
            (-q0[0] + 3 * c1[0] + 3 * c2[0] - q3[0]) / 4.0,
            (-q0[1] + 3 * c1[1] + 3 * c2[1] - q3[1]) / 4.0,
        )
        ttpen.qCurveTo(qc, q3)


def draw_contours(ttpen, contours):
    for contour in contours:
        current = None
        start = None
        for seg in contour:
            if seg[0] == "move":
                ttpen.moveTo(seg[1])
                current = seg[1]
                start = seg[1]
            elif seg[0] == "line":
                ttpen.lineTo(seg[1])
                current = seg[1]
            elif seg[0] == "curve":
                _cubic_to_quads(ttpen, current, *seg[1])
                current = seg[1][-1]
            elif seg[0] == "qcurve":
                ttpen.qCurveTo(*seg[1])
                current = seg[1][-1]
            elif seg[0] == "close":
                ttpen.closePath()
                current = start
        if contour[-1][0] != "close":
            ttpen.endPath()


def build_font(out_path, family, glyphs):
    """glyphs: {glyph_name: contours}. Writes a TTF with the same
    metrics as the bundled Material subset."""
    from fontTools.fontBuilder import FontBuilder
    from fontTools.pens.ttGlyphPen import TTGlyphPen

    fb = FontBuilder(UNITS_PER_EM, isTTF=True)
    names = [".notdef"] + sorted(glyphs)
    fb.setupGlyphOrder(names)
    cmap = {}
    for slot, _rest, _fill, cp in SLOTS:
        if slot in glyphs:
            cmap[cp] = slot
    fb.setupCharacterMap(cmap)
    glyf = {}
    metrics = {}
    for name in names:
        pen = TTGlyphPen(None)
        if name in glyphs:
            draw_contours(pen, glyphs[name])
        glyf[name] = pen.glyph()
        metrics[name] = (ADVANCE, 0)
    fb.setupGlyf(glyf)
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=ASCENT, descent=DESCENT)
    fb.setupOS2(sTypoAscender=ASCENT, sTypoDescender=DESCENT, usWinAscent=ASCENT, usWinDescent=-DESCENT)
    fb.setupNameTable(
        {
            "familyName": family,
            "styleName": "Regular",
            "uniqueFontIdentifier": f"{family} 1.000",
            "fullName": f"{family} Regular",
            "psName": re.sub(r"[^A-Za-z0-9]", "", family) + "-Regular",
            "version": "Version 1.000",
        }
    )
    fb.setupPost()
    fb.setupMaxp()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    fb.save(out_path)


def verify(path, expect):
    from fontTools.ttLib import TTFont

    font = TTFont(path)
    cmap = font.getBestCmap()
    missing = [f"U+{cp:04X}" for cp in expect if cp not in cmap]
    if missing:
        raise RuntimeError(f"codepoints missing from {path}: {missing}")


def main():
    try:
        import fontTools  # noqa: F401
    except ImportError:
        sys.exit("fonttools is required: pip install fonttools")

    resting = {}
    filled = {}
    unverified = []
    report = []
    for slot, rest_title, fill_title, cp in SLOTS:
        rest_file = SVG_DIR / f"{rest_title}.svg"
        fill_file = SVG_DIR / f"{fill_title}.svg"
        if not rest_file.exists() and not fill_file.exists():
            unverified.append(f"{slot}: neither {rest_title}.svg nor {fill_title}.svg SOURCED")
            continue
        if rest_file.exists():
            resting[slot] = build_glyph(load_svg_paths(rest_file))
        if fill_file.exists():
            filled[slot] = build_glyph(load_svg_paths(fill_file))
        if slot in resting and slot in filled:
            state = "both states sourced"
        elif slot in resting:
            filled[slot] = resting[slot]
            unverified.append(
                f"{slot}: filled source {fill_title}.svg NOT SOURCED, resting outline used in both states"
            )
            state = "resting only (filled UNVERIFIED)"
        else:
            resting[slot] = filled[slot]
            unverified.append(
                f"{slot}: resting source {rest_title}.svg NOT SOURCED, filled variant used in both states"
            )
            state = "filled only (resting UNVERIFIED)"
        report.append(f"  {slot:<12} U+{cp:04X}  {rest_title} / {fill_title}  {state}")

    if not resting:
        sys.exit(f"no WDS glyphs built: no slot SVGs found in {SVG_DIR}")

    build_font(OUT_PATH, "WhatsHeaven WDS", resting)
    build_font(OUT_PATH_FILLED, "WhatsHeaven WDS Filled", filled)
    verify(OUT_PATH, [cp for s, _, _, cp in SLOTS if s in resting])
    verify(OUT_PATH_FILLED, [cp for s, _, _, cp in SLOTS if s in filled])

    print(f"output: {OUT_PATH} ({OUT_PATH.stat().st_size} bytes)")
    print(f"output: {OUT_PATH_FILLED} ({OUT_PATH_FILLED.stat().st_size} bytes)")
    print("slot -> codepoint -> sources:")
    print("\n".join(report))
    for line in unverified:
        print(f"UNVERIFIED: {line}")


if __name__ == "__main__":
    main()
