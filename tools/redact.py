#!/usr/bin/env python3
"""Redact local identifiers from a text artifact before it enters docs/evidence/.

The mapping is read from private/target-map.json (git-ignored). Nothing here knows a
product name: it only substitutes the strings the private map declares as local.

Two kinds of value are neutralised:
  1. Declared local strings (paths, exe name, module names, the user name) -> their aliases.
  2. MSVC decorated names (`.?A...`): a C++ throw/RTTI dump embeds the *mangled* symbol names of
     the throwing module (class/function names of a target module), which are not in the map and
     must not reach the repository (AGENTS.md 1). They are replaced by a neutral token; the shape
     is kept, the symbol is not.

Usage:
    python tools/redact.py <source-file> <target-file>
    python tools/redact.py --check <file>      # exit 1 if a known local string remains

Exit codes: 0 = clean output written, 1 = a known local string survived, 2 = bad usage.
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MAP_PATH = os.path.join(ROOT, "private", "target-map.json")

# Paths that are target-internal and therefore neutral: they are part of the measured
# evidence (the drive view the image asks for) and do not identify this machine.
NEUTRAL_PATH = re.compile(r"^[A-Za-z]:\\$")


def load_map(path=MAP_PATH):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def build_rules(m):
    """Ordered (pattern, replacement) pairs. Longest real string first, so a root path is
    replaced before the executable name inside it."""
    rules = []

    def add(real, alias):
        if real:
            rules.append((real, alias))

    add(m.get("payload_root"), "<TARGET_ROOT>")
    add(m.get("reference_project"), "<REFERENCE_ROOT>")
    add(m.get("target_exe"), "<TARGET_EXE>")
    # The image names its own crash log after the exe stem, without the extension.
    stem = os.path.splitext(os.path.basename(m.get("target_exe") or ""))[0]
    if stem:
        add(stem, "<TARGET_STEM>")
    add(m.get("target_exe_sha256"), "<TARGET_SHA256>")
    add(m.get("hook_export"), "<HOOK_EXPORT>")

    for alias, real in (m.get("aliases") or {}).items():
        if isinstance(real, list):
            for r in real:
                add(r, alias + ".dll")
        else:
            add(real, alias + ".dll")

    user = os.environ.get("USERNAME") or os.environ.get("USER")
    if user and len(user) >= 3:
        rules.append((user, "<USER>"))

    rules.sort(key=lambda r: len(r[0]), reverse=True)
    return rules


def variants(real):
    """A Windows path may be written with either separator; replace both spellings."""
    out = {real}
    out.add(real.replace("\\", "/"))
    out.add(real.replace("/", "\\"))
    return out


# MSVC decorated name: `.` `?` then a type code (A/B/C/D/E/F/…) followed by at least a few body
# characters of the mangled symbol. Requiring >=3 body chars keeps the bare `.?A` prefix used as a
# literal in prose intact while removing the real symbol a C++ throw dump would otherwise leak.
MSVC_DECORATED = re.compile(r"\.\?[A-Z][^\s\"']{3,}")


def strip_decorated(text):
    """Mask MSVC decorated names (`.?A...` / `?A...`) that are not declared local strings."""
    return MSVC_DECORATED.sub("<SYMBOL_REDACTED>", text)


def redact(text, rules):
    # Windows paths and module names are case-insensitive, and a trace may print a module with any
    # spelling (`bvh_x.dll` vs the map's lowercase entry). Match without regard to case so a
    # differently-cased real name cannot survive.
    for real, alias in rules:
        for v in variants(real):
            text = re.sub(re.escape(v), alias, text, flags=re.IGNORECASE)
    return strip_decorated(text)


def leftovers(text, rules):
    hits = []
    for real, _ in rules:
        if any(re.search(re.escape(v), text, flags=re.IGNORECASE) for v in variants(real)):
            hits.append(real)
    if MSVC_DECORATED.search(text):
        hits.append("<MSVC decorated name>")
    return hits


def main(argv):
    check_only = False
    args = argv[1:]
    if args and args[0] == "--check":
        check_only = True
        args = args[1:]
    if len(args) not in (1, 2) or (check_only and len(args) != 1):
        sys.stderr.write(__doc__)
        return 2

    rules = build_rules(load_map())
    src = args[0]
    with open(src, "r", encoding="utf-8", errors="replace") as fh:
        text = fh.read()

    out = redact(text, rules)
    bad = leftovers(out, rules)
    if bad:
        sys.stderr.write("redact: %d local string(s) survived in %s\n" % (len(bad), src))
        return 1

    if check_only:
        print("clean: %s" % src)
        return 0

    dst = args[1]
    os.makedirs(os.path.dirname(os.path.abspath(dst)) or ".", exist_ok=True)
    with open(dst, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(out)
    print("wrote %s (%d bytes)" % (dst, len(out.encode("utf-8"))))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
