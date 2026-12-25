#!/bin/bash
# Regenerate docs/repo/ — the static dnf/apt/pacman repositories served
# by GitHub Pages — from the packages in dist/. All three repo formats
# are plain generated metadata over static files, so Pages can host them.
#
# Each format is built with its own distro's tools in a container, so
# the host needs only podman.
#
# Signing: export NK_REPO_GPG_KEY (an ASCII-armored private key) and
# optionally NK_REPO_GPG_PASSPHRASE. Without a key the metadata is still
# generated, unsigned — a warning marks it so.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"
command -v podman >/dev/null || { echo "repo: needs podman" >&2; exit 1; }
[ -d dist ] || { echo "repo: nothing in dist/" >&2; exit 1; }
mkdir -p docs/repo

gen="$(mktemp -d)"
trap 'rm -rf "$gen"' EXIT

# GPG setup shared by the three format scripts. When a key is present it
# is imported into a scratch home inside the repo dir; sign/detach then
# work the same everywhere.
cat > "$gen/gpg-prelude.sh" <<'PRELUDE'
key_id=""
if [ -n "${NK_REPO_GPG_KEY:-}" ]; then
    export GNUPGHOME
    GNUPGHOME="$(mktemp -d)"
    chmod 700 "$GNUPGHOME"
    gpg --batch --import <<<"$NK_REPO_GPG_KEY" >/dev/null
    key_id="$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^sec/{print $5; exit}')"
    gpg_sign() { # gpg_sign <in> <out> — clearsign
        gpg --batch --yes --pinentry-mode loopback \
            ${NK_REPO_GPG_PASSPHRASE:+--passphrase "$NK_REPO_GPG_PASSPHRASE"} \
            --default-key "$key_id" --clearsign -o "$2" "$1"
    }
    gpg_detach() { # gpg_detach <file> — makes <file>.asc
        gpg --batch --yes --pinentry-mode loopback \
            ${NK_REPO_GPG_PASSPHRASE:+--passphrase "$NK_REPO_GPG_PASSPHRASE"} \
            --default-key "$key_id" --armor --detach-sign -o "$1.asc" "$1"
    }
    gpg --batch --export -a "$key_id" > /repo/nebulakeys-repo.asc
    # The site shows this fingerprint next to the repo instructions, so
    # users can check the key their package manager asks them to trust.
    gpg --batch --with-colons --list-keys "$key_id" |
        awk -F: '/^fpr/{print $10; exit}' |
        sed 's/.\{4\}/& /g; s/ $//' > /repo/key-fingerprint.txt
else
    echo "repo: NK_REPO_GPG_KEY is not set — UNSIGNED metadata" >&2
fi
PRELUDE

run() { # run <image> <packages> <script-file>
    podman run --rm --pull=missing \
        -v "$here/dist:/dist:ro,Z" -v "$here/docs/repo:/repo:Z" \
        ${NK_REPO_GPG_KEY:+-e NK_REPO_GPG_KEY} \
        ${NK_REPO_GPG_PASSPHRASE:+-e NK_REPO_GPG_PASSPHRASE} \
        -v "$gen/gpg-prelude.sh:/gpg-prelude.sh:ro,Z" \
        -v "$here/install:/sign:ro,Z" \
        -v "$gen/$3:/work.sh:ro,Z" \
        "$1" bash -ec "{ $2; } >/dev/null && source /gpg-prelude.sh && source /work.sh"
}

# --- dnf: one directory per $basearch, createrepo_c --------------------
cat > "$gen/rpm.sh" <<'INNER'
mkdir -p /repo/rpm
# Sign the packages themselves (dnf's gpgcheck=1 wants them), then the
# metadata — before createrepo_c, since signing changes the file.
for arch in x86_64 aarch64; do
    dir="/repo/rpm/$arch"
    mkdir -p "$dir"
    for rpm in /dist/*.rpm; do
        [ -e "$rpm" ] || continue
        case "$rpm" in *".$arch.rpm") cp "$rpm" "$dir/";; esac
    done
    find "$dir" -name "*.rpm" ! -name "*.$arch.rpm" -delete
    ls "$dir"/*.rpm >/dev/null 2>&1 || { rmdir "$dir"; continue; }
    bash /sign/sign-rpms.sh "$dir"
    createrepo_c "$dir" >/dev/null
    [ -z "$key_id" ] || gpg_detach "$dir/repodata/repomd.xml"
done
INNER
run docker.io/library/fedora:43 "dnf install -q -y createrepo_c gnupg2 rpm-sign" rpm.sh

# --- apt: flat repo, used as `deb <url> ./` ----------------------------
cat > "$gen/deb.sh" <<'INNER'
mkdir -p /repo/deb
cp /dist/*.deb /repo/deb/ 2>/dev/null || true
ls /repo/deb/*.deb >/dev/null 2>&1 || exit 0
cd /repo/deb
# Detached .sig for each package before the indexes — signing changes
# nothing inside the .deb, but keep it before the index pass anyway.
bash /sign/sign-files.sh /repo/deb
dpkg-scanpackages -m . /dev/null > Packages 2>/dev/null
gzip -9cn Packages > Packages.gz
cat > release.conf <<'CONF'
APT::FTPArchive::Release::Origin "NebulaKeys";
APT::FTPArchive::Release::Label "NebulaKeys";
APT::FTPArchive::Release::Suite "stable";
APT::FTPArchive::Release::Codename "nebulakeys";
APT::FTPArchive::Release::Architectures "amd64 arm64";
APT::FTPArchive::Release::Components "main";
CONF
apt-ftparchive -c release.conf release . > Release
rm release.conf
if [ -n "$key_id" ]; then
    gpg_sign Release InRelease
    gpg_detach Release
fi
INNER
run docker.io/library/debian:trixie "apt-get update -qq && apt-get install -qq -y --no-install-recommends dpkg-dev apt-utils gnupg" deb.sh

# --- pacman: one db; package file names carry the arch ----------------
cat > "$gen/arch.sh" <<'INNER'
mkdir -p /repo/arch
cp /dist/*.pkg.tar.zst /repo/arch/ 2>/dev/null || true
cd /repo/arch
ls ./*.pkg.tar.zst >/dev/null 2>&1 || exit 0
rm -f nebulakeys.db* nebulakeys.files* *.pkg.tar.zst.sig
if [ -n "$key_id" ]; then
    for pkg in *.pkg.tar.zst; do
        gpg --batch --yes --pinentry-mode loopback \
            ${NK_REPO_GPG_PASSPHRASE:+--passphrase "$NK_REPO_GPG_PASSPHRASE"} \
            --default-key "$key_id" --detach-sign -o "$pkg.sig" "$pkg"
    done
    repo-add -s -k "$key_id" nebulakeys.db.tar.gz *.pkg.tar.zst
else
    repo-add nebulakeys.db.tar.gz *.pkg.tar.zst
fi
INNER
run docker.io/library/archlinux:base-devel "pacman -Sy --noconfirm --needed gnupg" arch.sh

# Refresh the fingerprint hardcoded on the install page — the page also
# fills it from key-fingerprint.txt at load, but this keeps the no-JS
# fallback right after a key rotation.
if [ -s docs/repo/key-fingerprint.txt ]; then
    fp="$(cat docs/repo/key-fingerprint.txt)"
    sed -i "s/\b\([0-9A-F]\{4\} \)\{9\}[0-9A-F]\{4\}\b/$fp/g" docs/index.html
fi

echo "repo: metadata generated under docs/repo/"
