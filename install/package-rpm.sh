#!/bin/bash
# Build the RPM into dist/ inside a Fedora container. The spec's Source0
# points at the release tag's tarball; for a local or CI build a source
# tarball is packed from the worktree into the container's SOURCES dir.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
image="docker.io/library/fedora:43"
command -v podman >/dev/null || { echo "package-rpm: needs podman" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/SOURCES"

# Source tarball shaped like the GitHub tag archive: <name>-<ver>/...
git ls-files -z -c -o --exclude-standard |
    grep -zEv '^(kcm-build|debian)/' |
    tar czf "$work/SOURCES/nebulakeys-$version.tar.gz" --null -T - \
        --transform "s|^|nebulakeys-$version/|"

podman run --rm --pull=missing -v "$work:/src:Z" -v "$here:/nebulakeys:Z" \
    -v "$here/dist:/dist:Z" -v nebulakeys-cargo-registry:/root/.cargo/registry \
    -w /nebulakeys "$image" bash -ec '
        dnf install -q -y rust cargo rpm-build cmake extra-cmake-modules \
            gcc-c++ qt6-qtbase-devel qt6-qtdeclarative-devel \
            kf6-kcmutils-devel kf6-kconfig-devel kf6-kcoreaddons-devel \
            kf6-ki18n-devel libxkbcommon-devel breeze-icon-theme >/dev/null
        rpmdev-setuptree 2>/dev/null || mkdir -p ~/rpmbuild/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
        cp /src/SOURCES/*.tar.gz ~/rpmbuild/SOURCES/
        cp /nebulakeys/packaging/rpm/nebulakeys.spec ~/rpmbuild/SPECS/
        rpmbuild -ba ~/rpmbuild/SPECS/nebulakeys.spec
        cp ~/rpmbuild/RPMS/*/nebulakeys-[0-9]*.rpm /dist/
    '

rpm="$(ls -t dist/nebulakeys-"$version"-*.rpm | head -1)"
echo "$rpm"
