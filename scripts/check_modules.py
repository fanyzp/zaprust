#!/usr/bin/env python3
"""Module boundary fences for the WhatsHeaven workspace.

Enforces, mechanically, the rules in MODULES.md:

  1. File length ceilings (production and test), with a shrink-only
     legacy manifest for files that predate the ceilings.
  2. No new `impl App` blocks outside the legacy manifest.
  3. No new fields on the root `App` struct outside the baseline
     field list (state ownership fence; domain partitions arrive
     with the state partition step and get their own baselines).
  4. No new oversize functions outside the legacy manifest
     (brace-count measurement; clippy too_many_lines and
     cognitive_complexity are the precise backstop, configured in
     clippy.toml and denied via the workspace lint table).
  5. Dependency direction: the ui-kit seed set (widgets, icons,
     doodle, emoji_font, anim, motion) must not reference app state,
     session, shell, or feature modules; once crates/ui-kit exists,
     its dependency list is restricted to the allowlist in
     module-fences.conf.
  6. Locale domains (active from modularization step 1): the
     locale directory holds exactly the per-domain files; every
     key's first segment must belong to its file's domain, and no
     key may be defined twice.

Usage:
  check_modules.py              run all fences against the tree
  check_modules.py --ratchet REF
                                additionally verify that no limit in
                                module-fences.conf, clippy.toml, or
                                the manifest has loosened versus REF
  check_modules.py --write-manifest
                                regenerate the manifest from the
                                current tree (step 0 bootstrap only;
                                afterwards the manifest is edited by
                                hand and may only shrink)

Exit code 0 means every fence holds. The limits live in
scripts/module-fences.conf and scripts/module-fences-manifest.txt.
RATCHET RULE: those numbers may only ever decrease. Loosening any
of them requires the repository owner's explicit approval.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONF_PATH = ROOT / "scripts" / "module-fences.conf"
MANIFEST_PATH = ROOT / "scripts" / "module-fences-manifest.txt"
CLIPPY_PATH = ROOT / "clippy.toml"

FN_START = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:const\s+)?"
    r"fn\s+([A-Za-z_0-9]+)"
)
FIELD_RE = re.compile(r"^\s+pub(?:\([^)]*\))?\s+([A-Za-z_0-9]+)\s*:")
IMPL_APP_RE = re.compile(r"^\s*impl\s+(?:[A-Za-z_0-9]+::)*App\b", re.M)


def load_conf(text=None):
    conf = {}
    raw = text if text is not None else CONF_PATH.read_text()
    for line in raw.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, _, value = line.partition("=")
        conf[key.strip()] = value.strip()
    return conf


def load_manifest(text=None):
    entries = {
        "file": {},
        "implapp": set(),
        "appfield": set(),
        "statefield": set(),
        "bigfn": {},
        "uidep": set(),
    }
    raw = text if text is not None else MANIFEST_PATH.read_text()
    for line in raw.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if parts[0] == "file" and len(parts) == 3:
            entries["file"][parts[1]] = int(parts[2])
        elif parts[0] == "implapp" and len(parts) == 2:
            entries["implapp"].add(parts[1])
        elif parts[0] == "appfield" and len(parts) == 2:
            entries["appfield"].add(parts[1])
        elif parts[0] == "statefield" and len(parts) == 3:
            entries["statefield"].add((parts[1], parts[2]))
        elif parts[0] == "bigfn" and len(parts) == 4:
            entries["bigfn"][(parts[1], parts[2])] = int(parts[3])
        elif parts[0] == "uidep" and len(parts) == 3:
            entries["uidep"].add((parts[1], parts[2]))
    return entries


def is_test_file(rel):
    parts = rel.split("/")
    base = parts[-1]
    return (
        "tests" in parts[:-1]
        or base.endswith("_test.rs")
        or base.endswith("_tests.rs")
        or base.startswith("test_")
        or base == "tests.rs"
    )


def rs_files():
    out = []
    for path in sorted((ROOT / "crates").rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        if "/target/" not in rel:
            out.append((rel, path))
    return out


def measure_functions(lines):
    """Yield (name, length) per function via brace counting.

    Approximation shared by manifest generation and checking, so the
    fence is self-consistent; clippy is the precise instrument.
    """
    results = []
    i = 0
    n = len(lines)
    while i < n:
        m = FN_START.match(lines[i])
        if not m:
            i += 1
            continue
        start = i
        j = i
        brace_line = None
        while j < n and j <= i + 4:
            if "{" in lines[j]:
                brace_line = j
                break
            j += 1
        if brace_line is None:
            i += 1
            continue
        depth = 0
        k = brace_line
        while k < n:
            depth += lines[k].count("{") - lines[k].count("}")
            if k > brace_line and depth <= 0:
                break
            k += 1
        results.append((m.group(1), k - start + 1))
        i = k + 1
    return results


def struct_fields_in(path, struct_name):
    """Field names of `struct <struct_name>` in the given file."""
    if not path.exists():
        return None
    lines = path.read_text(errors="ignore").splitlines()
    for idx, line in enumerate(lines):
        if re.search(r"\bstruct\s+" + struct_name + r"\s*\{", line):
            fields = []
            depth = 0
            for j in range(idx, len(lines)):
                depth += lines[j].count("{") - lines[j].count("}")
                if j > idx and depth <= 0:
                    return fields
                fm = FIELD_RE.match(lines[j])
                if fm:
                    fields.append(fm.group(1))
            return fields
    return None


def app_struct_fields():
    """Field names of the root App struct (state.rs or state/mod.rs)."""
    for cand in ("crates/app/src/state.rs", "crates/app/src/state/mod.rs"):
        fields = struct_fields_in(ROOT / cand, "App")
        if fields is not None:
            return fields
    return None


# Domain state structs of the App partition (step 3) and the file
# each lives in. The statefield manifest freezes their field sets
# exactly like the root App freeze: a domain struct may not grow a
# field the manifest does not list.
STATE_STRUCT_FILES = {
    "SessionState": "crates/app/src/state/session.rs",
    "Services": "crates/app/src/state/services.rs",
    "ChatListState": "crates/app/src/state/chatlist.rs",
    "ConversationState": "crates/app/src/state/conversation.rs",
    "PanelState": "crates/app/src/state/panels.rs",
    "CallState": "crates/app/src/state/calls.rs",
    "SettingsState": "crates/app/src/state/settings.rs",
    "MediaState": "crates/app/src/state/media.rs",
    "ShellState": "crates/app/src/state/shell.rs",
}


UIKIT_SEED_FILES = {
    "crates/ui-kit/src/icons.rs",
    "crates/ui-kit/src/doodle.rs",
    "crates/ui-kit/src/emoji_font.rs",
    "crates/ui-kit/src/anim.rs",
    "crates/ui-kit/src/motion.rs",
    "crates/ui-kit/src/theme.rs",
}
UIKIT_SEED_DIRS = ("crates/ui-kit/src/widgets/",)
UIKIT_FORBIDDEN = (
    "crate::state",
    "crate::live",
    "crate::shell",
    "crate::conversation",
    "crate::chat_list",
    "crate::settings",
    "crate::profile",
    "crate::calls",
    "crate::call_ui",
    "crate::updates",
    "crate::community",
)


LOCALE_DOMAINS = {
    "common": {"common", "time", "error", "e2ee", "notice", "presence"},
    "shell": {"nav", "connect", "crash", "lockscreen", "shortcuts", "account", "sync"},
    "chatlist": {"chats", "chats_page", "labels", "search"},
    "conversation": {
        "conversation", "chat", "composer", "attach", "emoji", "viewer",
        "photo", "video", "voice", "poll", "view_once", "stickers",
        "editor", "pickers", "picker", "forward", "menu", "event",
        "message", "export",
    },
    "calls": {"call", "calls"},
    "panels": {
        "updates", "channels", "community", "communities", "group",
        "groups", "starred", "profile", "business", "locked", "empty",
    },
    "settings": {
        "settings", "appearance", "privacy", "notifications", "storage",
        "account_page", "help_page",
    },
}
LOCALE_KEY_RE = re.compile(r'^"([^"]+)"')


def locale_problems():
    problems = []
    locdir = ROOT / "crates" / "app" / "locales"
    files = sorted(locdir.glob("*.toml")) if locdir.exists() else []
    names = {p.stem for p in files}
    if names != set(LOCALE_DOMAINS):
        problems.append(
            f"LOCALE FILES: expected exactly {sorted(LOCALE_DOMAINS)}, "
            f"found {sorted(names)}; locale strings stay split per "
            "domain (MODULES.md rule 5)"
        )
    seen = {}
    for path in files:
        dom = path.stem
        if dom not in LOCALE_DOMAINS:
            continue
        for line in path.read_text(errors="ignore").splitlines():
            m = LOCALE_KEY_RE.match(line.strip())
            if not m:
                continue
            key = m.group(1)
            prefix = key.split(".", 1)[0]
            if prefix not in LOCALE_DOMAINS[dom]:
                problems.append(
                    f"LOCALE DOMAIN {path.name}: key {key} belongs to "
                    "another domain; a key lives in its owning "
                    "domain's file (MODULES.md rule 5)"
                )
            if key in seen:
                problems.append(
                    f"LOCALE DUPLICATE {key}: defined in {seen[key]} "
                    f"and {path.name}; the loader merge would shadow"
                )
            seen[key] = path.name
    return problems


def resolved_package_name(key, entry, manifest_dir):
    """The package name Cargo resolves for one dependency entry.

    The local key is only the name the dependency is imported
    under: a `package = "X"` rename makes Cargo resolve X, and
    a path dependency resolves to the package name declared
    by the target crate's own manifest. A dependency fence
    must judge that resolved name, not the key.
    """
    m = re.search(r'package\s*=\s*"([^"]+)"', entry)
    if m:
        return m.group(1)
    m = re.search(r'path\s*=\s*"([^"]+)"', entry)
    if m:
        target = manifest_dir / m.group(1) / "Cargo.toml"
        if target.exists():
            in_package = False
            for line in target.read_text().splitlines():
                s = line.strip()
                if s.startswith("["):
                    in_package = s == "[package]"
                    continue
                if in_package:
                    nm = re.match(r'name\s*=\s*"([^"]+)"', s)
                    if nm:
                        return nm.group(1)
    return key


def run_checks():
    conf = load_conf()
    manifest = load_manifest()
    prod_limit = int(conf["PROD_FILE_LIMIT"])
    test_limit = int(conf["TEST_FILE_LIMIT"])
    fn_limit = int(conf["FN_LINE_LIMIT"])
    problems = []

    seen_files = set()
    for rel, path in rs_files():
        seen_files.add(rel)
        text = path.read_text(errors="ignore")
        lines = text.splitlines()
        limit = test_limit if is_test_file(rel) else prod_limit
        legacy_max = manifest["file"].get(rel)
        if legacy_max is not None:
            if len(lines) <= limit:
                problems.append(
                    f"STALE file entry {rel}: now {len(lines)} lines, within "
                    f"the {limit} ceiling; remove the manifest entry"
                )
            elif len(lines) > legacy_max:
                problems.append(
                    f"FILE GREW {rel}: {len(lines)} lines > legacy ceiling "
                    f"{legacy_max} (ratchet: legacy ceilings only shrink)"
                )
        elif len(lines) > limit:
            problems.append(
                f"FILE TOO LONG {rel}: {len(lines)} lines > ceiling {limit}"
            )
        if IMPL_APP_RE.search(text) and rel not in manifest["implapp"]:
            problems.append(
                f"NEW impl App in {rel}: impl App blocks are frozen to the "
                "legacy manifest; put feature logic on the domain state "
                "struct or in free functions (MODULES.md rule 3)"
            )
        for name, length in measure_functions(lines):
            if length > fn_limit:
                allowed = manifest["bigfn"].get((rel, name))
                if allowed is None:
                    problems.append(
                        f"NEW OVERSIZE FUNCTION {rel}::{name}: {length} "
                        f"lines > limit {fn_limit} and not in the legacy "
                        "manifest; split the function"
                    )
                elif length > allowed:
                    problems.append(
                        f"FUNCTION GREW {rel}::{name}: {length} lines > "
                        f"legacy ceiling {allowed}"
                    )
        if rel in UIKIT_SEED_FILES or rel.startswith(UIKIT_SEED_DIRS):
            for pat in UIKIT_FORBIDDEN:
                if pat in text and (rel, pat) not in manifest["uidep"]:
                    problems.append(
                        f"DEPENDENCY DIRECTION {rel}: ui-kit seed code "
                        f"references {pat}; ui-kit draws from data, it "
                        "never reaches into app state or features"
                    )

    for rel in manifest["file"]:
        if rel not in seen_files:
            problems.append(f"STALE file entry {rel}: file no longer exists")
    for rel in manifest["implapp"]:
        if rel not in seen_files:
            problems.append(f"STALE implapp entry {rel}: file no longer exists")

    fields = app_struct_fields()
    if fields is None:
        problems.append("STATE FENCE: root App struct not found")
    else:
        for name in fields:
            if name not in manifest["appfield"]:
                problems.append(
                    f"NEW App FIELD {name}: the root App field set is "
                    "frozen; add the field to the owning domain state "
                    "partition instead (MODULES.md rule 1)"
                )

    for struct_name, rel in STATE_STRUCT_FILES.items():
        path = ROOT / rel
        if not path.exists():
            continue
        sfields = struct_fields_in(path, struct_name)
        if sfields is None:
            problems.append(
                f"STATE FENCE: struct {struct_name} not found in {rel}"
            )
            continue
        for name in sfields:
            if (struct_name, name) not in manifest["statefield"]:
                problems.append(
                    f"NEW {struct_name} FIELD {name}: the domain "
                    "state field sets are frozen in the manifest; "
                    "a new field needs the same review as a new "
                    "root App field (MODULES.md rule 1)"
                )

    problems += locale_problems()

    uikit_manifest = ROOT / "crates" / "ui-kit" / "Cargo.toml"
    if uikit_manifest.exists():
        allowed = {
            d.strip()
            for d in conf.get("UIKIT_ALLOWED_DEPS", "").split(",")
            if d.strip()
        }
        in_deps = False
        for line in uikit_manifest.read_text().splitlines():
            s = line.strip()
            if s.startswith("[") and "dependencies" in s:
                in_deps = True
                continue
            if s.startswith("[") and "dependencies" not in s:
                in_deps = False
            if in_deps:
                m = re.match(r"([A-Za-z_0-9-]+)\s*=", s)
                if m:
                    name = resolved_package_name(
                        m.group(1), s, uikit_manifest.parent
                    )
                    if name not in allowed:
                        problems.append(
                            f"UI-KIT DEPENDENCY {name}: not in the "
                            "allowlist in module-fences.conf; ui-kit may only "
                            "use core, egui, and listed support crates"
                        )
    return problems


def git_show(ref, relpath):
    res = subprocess.run(
        ["git", "show", f"{ref}:{relpath}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        return None
    return res.stdout


def clippy_thresholds(text):
    out = {}
    for key in ("too-many-lines-threshold", "cognitive-complexity-threshold"):
        m = re.search(rf"{key}\s*=\s*(\d+)", text or "")
        out[key] = int(m.group(1)) if m else None
    return out


def run_ratchet(ref):
    problems = []
    base_conf_text = git_show(ref, "scripts/module-fences.conf")
    base_manifest_text = git_show(ref, "scripts/module-fences-manifest.txt")
    base_clippy_text = git_show(ref, "clippy.toml")
    if base_conf_text is None:
        return [f"RATCHET: {ref} has no scripts/module-fences.conf"]
    base_conf = load_conf(base_conf_text)
    conf = load_conf()
    for key in ("PROD_FILE_LIMIT", "TEST_FILE_LIMIT", "FN_LINE_LIMIT"):
        if int(conf[key]) > int(base_conf[key]):
            problems.append(
                f"RATCHET LOOSENED {key}: {base_conf[key]} -> {conf[key]}; "
                "limits may only tighten without owner approval"
            )
    base_clippy = clippy_thresholds(base_clippy_text)
    cur_clippy = clippy_thresholds(CLIPPY_PATH.read_text())
    for key, base_val in base_clippy.items():
        if base_val is not None and cur_clippy[key] is not None:
            if cur_clippy[key] > base_val:
                problems.append(
                    f"RATCHET LOOSENED clippy {key}: {base_val} -> "
                    f"{cur_clippy[key]}"
                )
    if base_manifest_text is not None:
        base_m = load_manifest(base_manifest_text)
        cur_m = load_manifest()
        for rel, val in base_m["file"].items():
            if rel in cur_m["file"] and cur_m["file"][rel] > val:
                problems.append(f"RATCHET LOOSENED file {rel}: {val} -> {cur_m['file'][rel]}")
        for key, val in base_m["bigfn"].items():
            if key in cur_m["bigfn"] and cur_m["bigfn"][key] > val:
                problems.append(f"RATCHET LOOSENED bigfn {key}: {val} -> {cur_m['bigfn'][key]}")
        for rel in cur_m["file"].keys() - base_m["file"].keys():
            problems.append(f"RATCHET: new file entry {rel} versus {ref}")
        for rel, name in cur_m["bigfn"].keys() - base_m["bigfn"].keys():
            problems.append(f"RATCHET: new bigfn entry {rel}::{name} versus {ref}")
        for rel in cur_m["implapp"] - base_m["implapp"]:
            problems.append(f"RATCHET: new implapp entry {rel} versus {ref}")
        for name in cur_m["appfield"] - base_m["appfield"]:
            problems.append(f"RATCHET: new appfield entry {name} versus {ref}")
        base_structs = {s for s, _ in base_m["statefield"]}
        for struct_name, name in cur_m["statefield"] - base_m["statefield"]:
            if struct_name in base_structs:
                problems.append(
                    f"RATCHET: new statefield entry {struct_name}::{name} "
                    f"versus {ref}"
                )
        for entry in cur_m["uidep"] - base_m["uidep"]:
            problems.append(f"RATCHET: new uidep entry {entry} versus {ref}")
    return problems


def write_manifest():
    conf = load_conf()
    prod_limit = int(conf["PROD_FILE_LIMIT"])
    test_limit = int(conf["TEST_FILE_LIMIT"])
    fn_limit = int(conf["FN_LINE_LIMIT"])
    file_entries = {}
    implapp = set()
    bigfn = {}
    uidep = set()
    for rel, path in rs_files():
        text = path.read_text(errors="ignore")
        lines = text.splitlines()
        limit = test_limit if is_test_file(rel) else prod_limit
        if len(lines) > limit:
            file_entries[rel] = len(lines)
        if IMPL_APP_RE.search(text):
            implapp.add(rel)
        for name, length in measure_functions(lines):
            if length > fn_limit:
                key = (rel, name)
                bigfn[key] = max(bigfn.get(key, 0), length)
        if rel in UIKIT_SEED_FILES or rel.startswith(UIKIT_SEED_DIRS):
            for pat in UIKIT_FORBIDDEN:
                if pat in text:
                    uidep.add((rel, pat))
    fields = app_struct_fields() or []
    out = [
        "# Legacy manifest for scripts/check_modules.py.",
        "# RATCHET RULE: entries may only shrink or disappear. Adding an",
        "# entry, or raising a ceiling, requires the repository owner's",
        "# explicit approval. Generated once at modularization step 0;",
        "# afterwards edited by hand as split steps shrink the debt.",
        "",
        "# Oversize files: path, current line count (its ceiling).",
    ]
    for rel in sorted(file_entries):
        out.append(f"file {rel} {file_entries[rel]}")
    out.append("")
    out.append("# Files allowed to contain `impl App` (frozen set).")
    for rel in sorted(implapp):
        out.append(f"implapp {rel}")
    out.append("")
    out.append("# Root App struct fields (frozen set; new state goes to")
    out.append("# the owning domain partition, never to root App).")
    for name in fields:
        out.append(f"appfield {name}")
    out.append("")
    out.append("# Oversize functions: path, name, current line count.")
    for (rel, name) in sorted(bigfn):
        out.append(f"bigfn {rel} {name} {bigfn[(rel, name)]}")
    out.append("")
    out.append("# Legacy ui-kit seed dependency references: path, pattern.")
    out.append("# Removed at step 4 (ui-kit extraction).")
    for (rel, pat) in sorted(uidep):
        out.append(f"uidep {rel} {pat}")
    MANIFEST_PATH.write_text("\n".join(out) + "\n")
    print(
        f"manifest written: {len(file_entries)} files, {len(implapp)} "
        f"impl App files, {len(fields)} App fields, {len(bigfn)} big "
        f"functions, {len(uidep)} uidep entries"
    )


def main(argv):
    if "--write-manifest" in argv:
        write_manifest()
        return 0
    problems = run_checks()
    for idx, arg in enumerate(argv):
        if arg == "--ratchet" and idx + 1 < len(argv):
            problems += run_ratchet(argv[idx + 1])
    if problems:
        print("MODULE FENCES FAILED:")
        for p in problems:
            print(f"  - {p}")
        return 1
    print("module fences: all checks pass")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
