#!/usr/bin/env python3
"""Regenerate layouts/emoji-*.txt and assets/emoji/*.svg from upstream.

Reads emoji-test.txt (Unicode's canonical emoji list) and a Twemoji
checkout. For each group it writes the layout file (literal emoji
characters, EMOJI_COLS per row) and copies the artwork each emoji
needs. Only fully-qualified sequences go in, and no skin-tone variants
— matching the pane's curated set. An emoji with no Twemoji artwork is
dropped: the shipped SVG is its icon, the font fallback renders blank.
"""
import re
import shutil
import sys
from pathlib import Path

COLS = 18
GROUPS = [  # emoji-test.txt group -> layout category, in EMOJI_CATS order
    ("Smileys & Emotion", "smileys"),
    ("People & Body", "people"),
    ("Animals & Nature", "animals"),
    ("Food & Drink", "food"),
    ("Activities", "activities"),
    ("Travel & Places", "travel"),
    ("Objects", "objects"),
    ("Symbols", "symbols"),
    ("Flags", "flags"),
]
TONE = re.compile(r"\b1F3F[B-F]\b")
HEADER = """\
# The emoji pane's {cat} section of the scroll grid: rows of
# {cols} cells; the last row is blank-padded to the boundary at load.
# Generated from emoji-test.txt {unicode_version} — install/update-emoji.py.
"""


def twemoji_name(char: str) -> str:
    # Twemoji's own convention: variation selectors stay in ZWJ
    # sequences but are dropped elsewhere (❤️ → 2764,
    # ❤️‍🔥 → 2764-fe0f-200d-1f525).
    cps = [ord(c) for c in char]
    if 0x200D not in cps:
        cps = [c for c in cps if c != 0xFE0F]
    return "-".join(f"{c:x}" for c in cps)


def ship_name(char: str) -> str:
    # icons.rs emoji_name(): every codepoint verbatim, so the daemon's
    # lookup never guesses (❤️ → 2764-fe0f).
    return "-".join(f"{ord(c):x}" for c in char) + ".svg"


def main() -> int:
    emoji_test, twemoji_dir, repo = map(Path, sys.argv[1:4])
    unicode_version = sys.argv[4] if len(sys.argv) > 4 else "unknown"
    groups: dict[str, list[str]] = {cat: [] for _, cat in GROUPS}
    group = None
    for line in emoji_test.read_text(encoding="utf-8").splitlines():
        if line.startswith("# group:"):
            group = line.split(":", 1)[1].strip()
        elif line.startswith("#") or not line.strip():
            continue
        else:
            cps, rest = line.split(";", 1)
            status, _, comment = rest.partition("#")
            if status.strip() != "fully-qualified" or group is None:
                continue
            if TONE.search(cps):
                continue
            cat = dict(GROUPS).get(group)
            if cat is None:
                continue
            groups[cat].append(comment.strip().split()[0])

    svg_dir = twemoji_dir / "assets" / "svg"
    layouts = repo / "layouts"
    out_dir = repo / "assets" / "emoji"
    for old in out_dir.glob("*.svg"):
        old.unlink()

    total = missing = 0
    for _, cat in GROUPS:
        kept = []
        for char in groups[cat]:
            src = svg_dir / (twemoji_name(char) + ".svg")
            if src.is_file():
                shutil.copyfile(src, out_dir / ship_name(char))
                kept.append(char)
            else:
                missing += 1
            total += 1
        with open(layouts / f"emoji-{cat}.txt", "w", encoding="utf-8") as f:
            f.write(HEADER.format(cat=cat, cols=COLS, unicode_version=unicode_version))
            f.write("\n")
            for i in range(0, len(kept), COLS):
                f.write(" ".join(kept[i : i + COLS]) + "\n")
        print(f"{cat}: {len(kept)} emoji")
    print(f"total {total}, dropped {missing} without artwork")
    return 0


if __name__ == "__main__":
    sys.exit(main())
