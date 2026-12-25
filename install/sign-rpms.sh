#!/bin/bash
# Sign every *.rpm under the given directories, in place. Runs inside a
# distro container with rpm-sign + gnupg2 installed; NK_REPO_GPG_KEY
# (armored private key) and optionally NK_REPO_GPG_PASSPHRASE come from
# the environment. Quiet no-op without a key so unsigned dev runs work.
set -euo pipefail
[ -n "${NK_REPO_GPG_KEY:-}" ] || exit 0

export GNUPGHOME="$(mktemp -d)"
chmod 700 "$GNUPGHOME"
gpg --batch --import <<<"$NK_REPO_GPG_KEY" >/dev/null
key_id="$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^sec/{print $5; exit}')"
cat > "$HOME/.rpmmacros" <<EOF
%_gpg_name $key_id
%_gpg_digest_algo sha256
EOF
# rpmsign's gpg call can't prompt: preload the agent instead.
if [ -n "${NK_REPO_GPG_PASSPHRASE:-}" ]; then
    echo allow-preset-passphrase >> "$GNUPGHOME/gpg-agent.conf"
    gpg-connect-agent reloadagent /bye >/dev/null 2>&1 || true
    keygrip="$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^grp/{print $10; exit}')"
    /usr/libexec/gpg-preset-passphrase --preset "$keygrip" <<<"$NK_REPO_GPG_PASSPHRASE"
fi
for dir in "$@"; do
    for rpm in "$dir"/*.rpm; do
        [ -e "$rpm" ] || continue
        rpmsign --resign "$rpm"
    done
done
