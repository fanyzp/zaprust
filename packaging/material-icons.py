#!/usr/bin/env python3
"""Build the Material icon font bundled with the app.

Downloads Google's Material Symbols Rounded variable font from the
google/material-design-icons GitHub repo, pins two static instances
that differ only on the FILL axis (0 and 1; GRAD 0, opsz 24, wght 500,
the friendly outline look at a medium weight), subsets both to just
the codepoints the app uses and writes the results to
crates/ui-kit/assets/fonts/material-symbols.ttf (resting glyphs) and
material-symbols-filled.ttf (hovered and selected glyphs).

Every codepoint is resolved at run time from the font's own
.codepoints file shipped in the same repo, never from a hand written
table, so the map printed at the end is guaranteed to match the font.

If the Rounded (variable font) route fails for any reason, the
script falls back to the classic MaterialIcons-Regular.ttf and its
.codepoints file from the font/ directory of the same repo. Classic
icons have no "database" glyph, so that variant uses "storage"
there; the printed map shows exactly what was used.

Verification at the end reopens both output fonts and checks
them against the renderer's own map in
crates/ui-kit/src/icons.rs, not just against the table the
route resolved from. The classic table predates Material
Symbols, so the classic route fails that check and the build
stops instead of shipping a font whose glyphs the app cannot
draw.

Usage: python3 packaging/material-icons.py
Requires: fonttools (pip install fonttools) and network access.
"""

import io
import re
import sys
import tempfile
import urllib.request
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_PATH = REPO_ROOT / "crates" / "ui-kit" / "assets" / "fonts" / "material-symbols.ttf"
OUT_PATH_FILLED = (
    REPO_ROOT / "crates" / "ui-kit" / "assets" / "fonts" / "material-symbols-filled.ttf"
)

ICONS_RS = REPO_ROOT / "crates" / "ui-kit" / "src" / "icons.rs"

RAW = "https://raw.githubusercontent.com/google/material-design-icons/master"
ROUNDED_BASE = RAW + "/variablefont/MaterialSymbolsRounded%5BFILL%2CGRAD%2Copsz%2Cwght%5D"
CLASSIC_BASE = RAW + "/font/MaterialIcons-Regular"

# Icon enum variant -> candidate Material names, most preferred first.
# The first candidate present in the source font's codepoints file
# wins; the script reports which one it used.
WANTED = [
    ("Chat", ["chat_bubble"]),
    ("ChatLines", ["chat"]),
    ("Megaphone", ["campaign"]),
    ("Users", ["group"]),
    ("Blocks", ["extension", "widgets"]),
    ("Settings", ["settings"]),
    ("Attach", ["attach_file"]),
    ("Search", ["search"]),
    ("Plus", ["add"]),
    ("Minus", ["remove"]),
    ("Videocam", ["videocam"]),
    ("Link", ["link"]),
    ("Smile", ["sentiment_satisfied", "emoji_emotions"]),
    ("Mic", ["mic"]),
    ("MicOff", ["mic_off"]),
    ("Phone", ["call"]),
    ("Video", ["videocam"]),
    ("X", ["close"]),
    ("Contrast", ["contrast"]),
    ("Bell", ["notifications"]),
    ("Shield", ["shield"]),
    ("Key", ["key"]),
    ("AccountCircle", ["account_circle"]),
    ("Help", ["help"]),
    ("Database", ["database", "storage"]),
    ("Info", ["info"]),
    ("Check", ["check"]),
    ("Block", ["block"]),
    ("CheckCircle", ["check_circle"]),
    ("Verified", ["verified"]),
    ("ChevronLeft", ["chevron_left"]),
    ("ChevronRight", ["chevron_right"]),
    ("Sparkles", ["auto_awesome"]),
    ("Group", ["groups"]),
    ("Play", ["play_arrow"]),
    ("Pause", ["pause"]),
    ("ChevronDown", ["expand_more", "keyboard_arrow_down"]),
    ("ChevronUp", ["expand_less", "keyboard_arrow_up"]),
    ("CalendarMonth", ["calendar_month"]),
    ("Reply", ["reply"]),
    ("OpenInNew", ["open_in_new"]),
    ("ListBulleted", ["format_list_bulleted"]),
    ("Copy", ["content_copy"]),
    ("Edit", ["edit"]),
    ("Delete", ["delete"]),
    ("Forward", ["forward"]),
    ("Star", ["star"]),
    ("Pin", ["push_pin"]),
    ("Bookmark", ["bookmark"]),
    ("Download", ["download"]),
    ("Poll", ["poll"]),
    ("Schedule", ["schedule"]),
    ("React", ["add_reaction", "sentiment_satisfied"]),
    ("Person", ["person"]),
    ("Archive", ["archive"]),
    ("MoreVert", ["more_vert"]),
    ("Menu", ["menu"]),
    ("Image", ["image"]),
    ("PhotoCamera", ["photo_camera"]),
    ("GridView", ["grid_view"]),
    ("FilterList", ["filter_list"]),
    ("Dialpad", ["dialpad"]),
    ("VideoCall", ["video_call"]),
    ("Mail", ["mail"]),
    ("Document", ["description", "insert_drive_file"]),
    ("LocationOn", ["location_on"]),
    ("Stop", ["stop"]),
    ("LooksOne", ["looks_one"]),
    ("BellOff", ["notifications_off"]),
    ("Status", ["donut_large", "trip_origin", "radio_button_checked"]),
    ("AddCall", ["add_call"]),
    ("CallMade", ["call_made"]),
    ("CallReceived", ["call_received"]),
    ("CallMissed", ["call_missed"]),
    ("CallEnd", ["call_end"]),
    ("VolumeUp", ["volume_up"]),
    ("LogOut", ["logout"]),
    ("Send", ["send"]),
    ("ArrowUp", ["arrow_upward"]),
    ("Lock", ["lock"]),
    ("Keyboard", ["keyboard"]),
    ("Done", ["done"]),
    ("DoneAll", ["done_all"]),
    ("Label", ["label"]),
    ("Storefront", ["storefront"]),
    ("Bolt", ["bolt"]),
    ("Receipt", ["receipt_long", "receipt"]),
    ("VideocamOff", ["videocam_off"]),
    ("BackHand", ["back_hand"]),
    ("ScreenShare", ["screen_share"]),
    ("GroupAdd", ["group_add"]),
    ("Eye", ["visibility"]),
    ("PersonAdd", ["person_add"]),
    ("Heart", ["favorite_border"]),
    ("Share", ["share"]),
    ("Cancel", ["cancel"]),
    ("RemoveCircleOutline", ["remove_circle_outline"]),
    ("Timer", ["timer"]),
    ("ArrowBack", ["arrow_back"]),
    ("AtSign", ["alternate_email"]),
    ("AddPhoto", ["add_a_photo"]),
]

# Variable font axes pinned for the Rounded route; the two
# instances differ only on the FILL axis.
def axes(fill):
    return {"FILL": fill, "GRAD": 0, "opsz": 24, "wght": 500}


def fetch(url):
    req = urllib.request.Request(url, headers={"User-Agent": "whatsheaven-icon-build"})
    with urllib.request.urlopen(req, timeout=300) as resp:
        return resp.read()


def parse_codepoints(text):
    """Parse a .codepoints file ('name hex' per line) into a dict."""
    table = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2:
            table[parts[0]] = int(parts[1], 16)
    return table


def resolve(table):
    """Map every wanted variant to (material name, codepoint)."""
    resolved = {}
    for variant, candidates in WANTED:
        for name in candidates:
            if name in table:
                resolved[variant] = (name, table[name])
                break
        else:
            raise KeyError(
                f"no candidate for {variant} found in codepoints file: {candidates}"
            )
    return resolved


def subset_font(font, codepoints):
    """Subset `font` in place to the given unicode codepoints."""
    from fontTools import subset

    opts = subset.Options()
    # Icons are addressed by codepoint, not by ligature text, so no
    # layout features are needed. Hinting is dropped too: egui's
    # rasterizer does not use TrueType instructions.
    opts.layout_features = []
    opts.hinting = False
    opts.desubroutinize = True
    opts.name_IDs = []
    opts.name_languages = []
    opts.notdef_outline = True
    subsetter = subset.Subsetter(options=opts)
    subsetter.populate(unicodes=sorted(codepoints))
    subsetter.subset(font)


def build_rounded(workdir):
    """Preferred route: Material Symbols Rounded, two pinned instances."""
    from fontTools import ttLib
    from fontTools.varLib import instancer

    table = parse_codepoints(fetch(ROUNDED_BASE + ".codepoints").decode("utf-8"))
    resolved = resolve(table)
    raw = fetch(ROUNDED_BASE + ".ttf")
    tmps = []
    for fill in (0, 1):
        font = ttLib.TTFont(io.BytesIO(raw))
        instancer.instantiateVariableFont(font, axes(fill), inplace=True)
        subset_font(font, [cp for _, cp in resolved.values()])
        tmp = workdir / f"rounded-{fill}.ttf"
        font.save(tmp)
        tmps.append(tmp)
    return tmps, resolved, "Material Symbols Rounded (variable, pinned FILL=0/1 GRAD=0 opsz=24 wght=500)"


def build_classic(workdir):
    """Fallback route: classic MaterialIcons-Regular.ttf (no FILL axis,
    so both state fonts carry the same classic glyphs)."""
    from fontTools import ttLib

    table = parse_codepoints(fetch(CLASSIC_BASE + ".codepoints").decode("utf-8"))
    resolved = resolve(table)
    raw = fetch(CLASSIC_BASE + ".ttf")
    font = ttLib.TTFont(io.BytesIO(raw))
    subset_font(font, [cp for _, cp in resolved.values()])
    tmp = workdir / "classic.ttf"
    font.save(tmp)
    return [tmp, tmp], resolved, "Material Icons classic (MaterialIcons-Regular.ttf)"


def parse_app_codepoints():
    """Parse the renderer's own variant -> codepoint map.

    The source of truth for what the app draws is the `glyph`
    function in crates/ui-kit/src/icons.rs; parse its match
    arms (`Icon::Variant => '\\u{hex}'`) so verification
    compares the font against the app, not against whichever
    table the font happened to be built from.
    """
    text = ICONS_RS.read_text()
    fn = re.search(r"pub fn glyph\(icon: Icon\) -> char \{(.*?)\n\}", text, re.S)
    if fn is None:
        raise RuntimeError(f"could not find the glyph function in {ICONS_RS}")
    table = {}
    for variant, hexcp in re.findall(
        r"Icon::(\w+) => '\\u\{([0-9a-fA-F]+)\}'", fn.group(1)
    ):
        table[variant] = int(hexcp, 16)
    if not table:
        raise RuntimeError(f"no glyph entries parsed from {ICONS_RS}")
    return table


def verify(path, resolved):
    """Reopen the written font and check every codepoint survived.

    Two maps are checked: the `resolved` map this route built
    from, and the renderer's own map parsed from
    crates/ui-kit/src/icons.rs. The second check is the one
    that matters to the app: a font can contain every
    codepoint its own source table promised and still lack
    the ones the app actually draws. That is the classic
    fallback route, whose table predates Material Symbols;
    it fails here on purpose instead of passing silently.
    """
    from fontTools import ttLib

    font = ttLib.TTFont(path)
    cmap = font.getBestCmap()
    missing = [
        f"{variant} U+{cp:04X}"
        for variant, (_, cp) in resolved.items()
        if cp not in cmap
    ]
    if missing:
        raise RuntimeError(f"codepoints missing from output font: {missing}")
    missing = [
        f"{variant} U+{cp:04X}"
        for variant, cp in parse_app_codepoints().items()
        if cp not in cmap
    ]
    if missing:
        raise RuntimeError(
            "codepoints from crates/ui-kit/src/icons.rs missing "
            f"from output font: {missing}"
        )


def main():
    try:
        from fontTools import ttLib  # noqa: F401
    except ImportError:
        sys.exit("fonttools is required: pip install fonttools")

    with tempfile.TemporaryDirectory() as td:
        workdir = Path(td)
        try:
            built, resolved, source = build_rounded(workdir)
        except Exception as exc:
            print(f"Rounded route failed ({exc}); falling back to classic icons")
            built, resolved, source = build_classic(workdir)
        datas = [path.read_bytes() for path in built]

    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    OUT_PATH.write_bytes(datas[0])
    OUT_PATH_FILLED.write_bytes(datas[1])
    verify(OUT_PATH, resolved)
    verify(OUT_PATH_FILLED, resolved)

    print(f"source font: {source}")
    print(f"output: {OUT_PATH} ({len(datas[0])} bytes)")
    print(f"output: {OUT_PATH_FILLED} ({len(datas[1])} bytes)")
    print("variant -> material name -> codepoint:")
    for variant, _ in WANTED:
        name, cp = resolved[variant]
        print(f"  {variant:<13} {name:<20} U+{cp:04X}")
    substituted = [
        f"{variant} uses {resolved[variant][0]}"
        for variant, candidates in WANTED
        if resolved[variant][0] != candidates[0]
    ]
    if substituted:
        print("substitutions: " + "; ".join(substituted))


if __name__ == "__main__":
    main()
