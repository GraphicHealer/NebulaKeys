#!/bin/bash
# Refresh the emoji pane's layouts and artwork from the newest Twemoji
# release and Unicode emoji list. Needs curl, tar and python3; run from
# anywhere — it edits the checkout it lives in. Prints a summary; the
# caller decides whether the diff is worth a commit.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Latest jdecked/twemoji release — the maintained Twemoji fork, whose
# assets/svg/ holds the artwork the NOTICE names.
tag="$(curl -fsSL https://api.github.com/repos/jdecked/twemoji/releases/latest | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p')"
[ -n "$tag" ] || { echo "emoji: could not read the latest twemoji tag" >&2; exit 1; }
curl -fsSL "https://github.com/jdecked/twemoji/archive/refs/tags/$tag.tar.gz" -o "$work/twemoji.tar.gz"
mkdir "$work/twemoji"
tar xzf "$work/twemoji.tar.gz" -C "$work/twemoji" --strip-components=1

# Unicode's canonical emoji list. /latest/ tracks the newest release;
# fall back to a known version if it ever goes away.
for ver in latest 16.0 15.1; do
    curl -fsSL "https://unicode.org/Public/emoji/$ver/emoji-test.txt" -o "$work/emoji-test.txt" 2>/dev/null && break
done
[ -s "$work/emoji-test.txt" ] || { echo "emoji: could not fetch emoji-test.txt" >&2; exit 1; }

python3 "$here/install/update-emoji.py" "$work/emoji-test.txt" "$work/twemoji" "$here" "$ver"
echo "emoji: synced from twemoji $tag"
