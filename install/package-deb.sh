#!/bin/bash
# Build a .deb into dist/ inside a Debian container: rust comes from the
# image (rustup), the KF6/Qt6 build deps from apt.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
image="docker.io/library/rust:1.89-trixie" # Debian 13, rustup toolchain
command -v podman >/dev/null || { echo "package-deb: needs podman" >&2; exit 1; }

podman run --rm --pull=missing \
    -v "$here:/nebulakeys:Z" -v nebulakeys-cargo-registry:/usr/local/cargo/registry \
    -w /nebulakeys -e CARGO_TARGET_DIR=/nebulakeys/target/dist \
    "$image" sh -ec '
        apt-get update -qq
        apt-get install -qq -y --no-install-recommends \
            debhelper cmake extra-cmake-modules g++ pkg-config breeze-icon-theme \
            libxkbcommon-dev qt6-base-dev qt6-declarative-dev \
            libkf6kcmutils-dev libkf6config-dev libkf6coreaddons-dev libkf6i18n-dev >/dev/null
        cp -r packaging/debian debian
        chmod +x debian/rules
        # the copied rules dir is scratch — gone whether the build wins or not
        trap "rm -rf debian" EXIT
        # -d: rust is the image'"'"'s rustup toolchain, not a .deb package.
        dpkg-buildpackage -us -uc -d -b
        mkdir -p /nebulakeys/dist
        mv /nebulakeys_*_*.deb /nebulakeys/dist/
    '

deb="$(ls -t dist/nebulakeys_*_*.deb | head -1)"
mv "$deb" "dist/nebulakeys-${version}_${deb##*_}"
echo "dist/nebulakeys-${version}_${deb##*_}"
