#!/bin/bash
# Build an Arch .pkg.tar.zst into dist/ inside an archlinux container.
# The PKGBUILD normally builds the tagged release tarball; for local
# verification a source tarball is packed from the worktree instead and
# the copied PKGBUILD's checksum is updated — the committed sha256sums
# is only fixed once the tag exists.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
image="docker.io/library/archlinux:base-devel"
command -v podman >/dev/null || { echo "package-pacman: needs podman" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp packaging/arch/PKGBUILD packaging/arch/nebulakeys.install "$work/"

# Source tarball shaped like the GitHub tag archive: <name>-<ver>/...
# The gitignore'd build dirs and VCS data are left out.
# Scratch dirs left by the other package builds must not ship.
git ls-files -z -c -o --exclude-standard |
    grep -zEv '^(kcm-build|debian|kcm-build-debian)/' |
    tar czf "$work/nebulakeys-$version.tar.gz" --null -T - --transform "s|^|nebulakeys-$version/|"
sha="$(sha256sum "$work/nebulakeys-$version.tar.gz" | cut -d' ' -f1)"
sed -i "s/^sha256sums=.*/sha256sums=('$sha')/" "$work/PKGBUILD"

podman run --rm --pull=missing -v "$work:/pkg:Z" -v "$here/dist:/dist:Z" \
    -v nebulakeys-cargo-registry:/home/builder/.cargo/registry \
    "$image" bash -ec '
        pacman -Sy --noconfirm --needed \
            cargo cmake extra-cmake-modules qt6-base qt6-declarative \
            kcmutils kconfig kcoreaddons ki18n breeze-icons libxkbcommon \
            fontconfig >/dev/null
        useradd -m builder
        cp /pkg/* /home/builder/ && chown -R builder:builder /home/builder
        # --nodeps: plasma-workspace+kwin are runtime deps, a whole KDE
        # stack not needed to compile — same call as the rpm --nodeps.
        sudo -u builder bash -c "cd /home/builder && makepkg --noconfirm --nodeps"
        cp /home/builder/nebulakeys-*.pkg.tar.zst /dist/
    '

pkg="$(ls -t dist/nebulakeys-"$version"-*.pkg.tar.zst | head -1)"
echo "$pkg"
