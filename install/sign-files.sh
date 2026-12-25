#!/bin/bash
# Write a detached <file>.sig next to every package/archive under the
# given directories (.deb, .pkg.tar.zst, .tar.gz — formats that sign
# detached rather than embedded). Any container with gnupg;
# NK_REPO_GPG_KEY (armored private key) and optionally
# NK_REPO_GPG_PASSPHRASE come from the environment. Quiet no-op without
# a key so unsigned dev runs work.
set -euo pipefail
[ -n "${NK_REPO_GPG_KEY:-}" ] || exit 0

export GNUPGHOME="$(mktemp -d)"
chmod 700 "$GNUPGHOME"
gpg --batch --import <<<"$NK_REPO_GPG_KEY" >/dev/null
key_id="$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^sec/{print $5; exit}')"
for dir in "$@"; do
    for f in "$dir"/*.deb "$dir"/*.pkg.tar.zst "$dir"/*.tar.gz; do
        [ -e "$f" ] || continue
        gpg --batch --yes --pinentry-mode loopback \
            ${NK_REPO_GPG_PASSPHRASE:+--passphrase "$NK_REPO_GPG_PASSPHRASE"} \
            --default-key "$key_id" --detach-sign -o "$f.sig" "$f"
    done
done
