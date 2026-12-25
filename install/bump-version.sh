#!/bin/sh
# Set the project version everywhere it appears, from one argument.
# The release workflow runs this on the tag checkout before packaging,
# so the tag IS the version — no version edits by hand before tagging.
# Idempotent: re-running with the same version is a no-op.
set -e
cd "$(dirname "$0")/.."

v="${1#v}"
case "$v" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "usage: bump-version.sh <version>   (e.g. 0.8.0)" >&2; exit 1 ;;
esac

if [ "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)" = "$v" ]; then
  echo "already at $v"
  exit 0
fi

# Rust crate — Cargo.toml plus its entry in the lock file. The lock has
# the crate's own [[package]] block; bump only the version right under
# name = "nebulakeys".
sed -i "s/^version = \".*\"/version = \"$v\"/" Cargo.toml
python3 - "$v" <<'EOF'
import re, sys
v = sys.argv[1]
p = "Cargo.lock"
s = open(p).read()
s, n = re.subn(r'(name = "nebulakeys"\nversion = ")[^"]*(")', rf"\g<1>{v}\g<2>", s)
open(p, "w").write(s)
if n != 1:
    sys.exit(f"Cargo.lock: expected 1 nebulakeys entry, found {n}")
EOF

# Package metadata
sed -i "s/^Version:.*/Version:        $v/" packaging/rpm/nebulakeys.spec
sed -i "s/^pkgver=.*/pkgver=$v/" packaging/arch/PKGBUILD

# Debian changelog gets a fresh entry; keep the old ones as history.
cat > /tmp/nk-chlog-new <<EOF
nebulakeys ($v-1) unstable; urgency=medium

  * Release $v.

 -- GraphicHealer <noreply@graphichealer.com>  $(date -R)

EOF
cat packaging/debian/changelog >> /tmp/nk-chlog-new
mv /tmp/nk-chlog-new packaging/debian/changelog

# AppStream release entry (skip if this version is already listed).
grep -q "<release version=\"$v\"" packaging/nebulakeys.metainfo.xml ||
  sed -i "s|<releases>|<releases>\n    <release version=\"$v\" date=\"$(date +%F)\"/>|" packaging/nebulakeys.metainfo.xml

# Docs and README name the release tarball in their install examples.
sed -i "s|releases/download/v[0-9][0-9.]*|releases/download/v$v|g" docs/index.html
sed -i "s/nebulakeys-[0-9][0-9.]*\([-_]\)/nebulakeys-$v\1/g" docs/index.html
sed -i "s/nebulakeys-[0-9][0-9.]*-x86_64-linux/nebulakeys-$v-x86_64-linux/g" docs/index.html README.md
sed -i "s/Download NebulaKeys [0-9][0-9.]*/Download NebulaKeys $v/g" docs/index.html
sed -i "s/\(the HTML has \)[0-9][0-9.]*/\1$v/" docs/index.html

echo "bumped to $v"
