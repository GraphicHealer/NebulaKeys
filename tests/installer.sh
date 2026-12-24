#!/bin/bash
# Tests for install/install.sh, run from a release-style folder in a
# temporary home. Stand-ins for kreadconfig6 and kwriteconfig6 keep a real
# kwinrc there, plus a "distribution default" kwinrc, so nothing touches
# the desktop this runs on. Usage: bash tests/installer.sh
set -uo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

pass() { echo "  ok: $1"; }
fail() { echo "  FAIL: $1"; failures=$((failures + 1)); }
check() { if eval "$2"; then pass "$1"; else fail "$1"; fi; }

# ---------- stand-ins on PATH ----------
fake="$work/bin"
mkdir -p "$fake"
cat > "$fake/kreadconfig6" <<'EOF'
#!/bin/bash
# kreadconfig6 --file F --group G --key K [--default D]: the user's file,
# then the distribution's (not with XDG_CONFIG_DIRS=/nonexistent), then D.
file= group= key= default=
while [ $# -gt 0 ]; do
    case $1 in --file) file=$2; shift ;; --group) group=$2; shift ;; --key) key=$2; shift ;; --default) default=$2; shift ;; esac
    shift
done
get() {
    [ -f "$1" ] && awk -v g="[$group]" -v k="$key" '
        $0 == g { s = 1; next } /^\[/ { s = 0 }
        s && index($0, k "=") == 1 { print substr($0, length(k) + 2); f = 1 }
        END { exit !f }' "$1"
}
get "${XDG_CONFIG_HOME:-$HOME/.config}/$file" && exit 0
if [ "${XDG_CONFIG_DIRS:-}" != /nonexistent ] && get "$FAKE_SYSTEM_CONFIG/$file"; then exit 0; fi
printf '%s\n' "$default"
EOF
cat > "$fake/kwriteconfig6" <<'EOF'
#!/bin/bash
# kwriteconfig6 [--notify] --file F --group G --key K VALUE
file= group= key= value=
while [ $# -gt 0 ]; do
    case $1 in --notify) ;; --file) file=$2; shift ;; --group) group=$2; shift ;; --key) key=$2; shift ;; *) value=$1 ;; esac
    shift
done
if [[ "$key" == InputMethod && "$value" == *"${FAKE_REJECT_IM:-no such path}"* ]]; then
    exit 1
fi
path="${XDG_CONFIG_HOME:-$HOME/.config}/$file"
mkdir -p "$(dirname "$path")"
touch "$path"
awk -v g="[$group]" -v k="$key" -v v="$value" '
    $0 == g { print; s = 1; seen = 1; next }
    /^\[/ { if (s && !done) { print k "=" v; done = 1 } s = 0 }
    s && index($0, k "=") == 1 { if (!done) print k "=" v; done = 1; next }
    { print }
    END { if (!seen) print g; if (!done) print k "=" v }' "$path" > "$path.new" && mv "$path.new" "$path"
EOF
# KWin, as far as the installer can tell. It reads its config only when it
# gets a turn: at each sleep, and after the installer has finished. So of
# several writes made with no pause it sees only the last. When the virtual
# keyboard setting changed since its last turn, it stops NebulaKeys, then
# starts the binary the desktop file names if the setting is on. It doesn't
# restart a program that quit.
cat > "$fake/sleep" <<'EOF2'
#!/bin/bash
[ -n "${FAKE_KWIN_OFF:-}" ] && exit 0
f="${XDG_CONFIG_HOME:-$HOME/.config}/kwinrc"
val() { [ -f "$f" ] && awk -v k="$1" '/^\[/ { s = ($0 == "[Wayland]") } s && index($0, k "=") == 1 { print substr($0, length(k) + 2) }' "$f"; }
now="$(val InputMethod)|$(val VirtualKeyboardEnabled)"
[ "$now" = "$(cat "$FAKE_KWIN/seen" 2>/dev/null)" ] && exit 0
echo "$now" > "$FAKE_KWIN/seen"
rm -f "$FAKE_KWIN/running" "$FAKE_KWIN/exe"
im="${now%|*}"
if [ "${now#*|}" = true ] && [ -f "$im" ]; then
    exe="$(sed -n 's/^Exec=\(.*\) --show$/\1/p' "$im")"
    if [ -x "$exe" ]; then
        sha256sum < "$exe" > "$FAKE_KWIN/running"
        # Keep the old inode alive across install, just like a running process.
        ln "$exe" "$FAKE_KWIN/exe"
    fi
fi
exit 0
EOF2
# Nothing else is running here, whatever runs on the machine itself: only
# the NebulaKeys that KWin started, if any.
cat > "$fake/pgrep" <<'EOF2'
#!/bin/bash
[[ "${*: -1}" == *nebulakeys*--show ]] && [ -f "$FAKE_KWIN/running" ] && echo 90000001
EOF2
REAL_STAT="$(command -v stat)"
export REAL_STAT
cat > "$fake/stat" <<'EOF2'
#!/bin/bash
if [[ "${!#}" == /proc/90000001/exe ]]; then
    exec "$REAL_STAT" "${@:1:$#-1}" "$FAKE_KWIN/exe"
fi
exec "$REAL_STAT" "$@"
EOF2
printf '#!/bin/sh\nexit 1\n' > "$fake/pkill"
# A checkout with no binary builds one; here that build fails.
printf '#!/bin/sh\necho "error: could not compile" >&2\nexit 101\n' > "$fake/cargo"
# --system installs need no real root here: sudo runs its command as-is, and
# udev/modprobe are silent successes. cmake is absent, so the settings page
# build is skipped.
printf '#!/bin/sh\nexec "$@"\n' > "$fake/sudo"
printf '#!/bin/sh\nexit 0\n' > "$fake/modprobe"
printf '#!/bin/sh\nexit 0\n' > "$fake/udevadm"
printf '#!/bin/sh\nexit 1\n' > "$fake/cmake"
chmod +x "$fake"/*
export PATH="$fake:$PATH"
if [ "$(command -v kwriteconfig6)" != "$fake/kwriteconfig6" ]; then
    echo "the kwriteconfig6 stand-in isn't first on PATH; not running" >&2
    exit 2
fi

# A binary that runs ($2 makes one build differ from another), and one built
# for a newer glibc. --quit stops the copy KWin runs.
good_bin() {
    printf '#!/bin/sh\n# %s\ncase "$1" in --help) echo usage ;; --quit) [ -z "${FAKE_STUCK:-}" ] && [ -f "$FAKE_KWIN/running" ] && rm "$FAKE_KWIN/running" && exit 0; exit 1 ;; esac\nexit 0\n' "${2:-}" > "$1"
    chmod +x "$1"
}
bad_bin() {
    printf '#!/bin/sh\necho "%s: /lib/libc.so.6: version GLIBC_2.43 not found" >&2\nexit 1\n' "$1" > "$1"
    chmod +x "$1"
}

# A fresh release folder, home and distribution config for each case.
# $1: good, bad or none (no binary in the folder).
setup() {
    pkg="$work/pkg"
    rm -rf "$pkg" "$work/home" "$work/system"
    mkdir -p "$pkg/data" "$pkg/install" "$pkg/layouts" "$pkg/assets/emoji" "$work/home" "$work/system"
    cp "$repo/install/install.sh" "$repo/install/70-nebulakeys-uinput.rules" "$repo/install/nebulakeys-login-screen" \
        "$repo/install/com.graphichealer.NebulaKeys.policy" "$repo/install/plasma-login-nebulakeys.conf" "$pkg/install/"
    echo "hello 100" > "$pkg/data/words.txt"
    echo "how are:1" > "$pkg/data/next.txt"
    # install.sh globs these — empty folders make `install` fail.
    echo "test" > "$pkg/layouts/symbols.txt"
    echo "test" > "$pkg/assets/emoji/1f600.svg"
    echo "test" > "$pkg/assets/emoji/NOTICE.txt"
    case $1 in good) good_bin "$pkg/nebulakeys" ;; bad) bad_bin "$pkg/nebulakeys" ;; esac
    export HOME="$work/home" FAKE_SYSTEM_CONFIG="$work/system" FAKE_KWIN="$work/kwin"
    unset FAKE_KWIN_OFF FAKE_STUCK FAKE_REJECT_IM NEBULAKEYS_SYSROOT
    rm -rf "$work/sysroot" && mkdir -p "$work/sysroot"
    rm -rf "$FAKE_KWIN" && mkdir -p "$FAKE_KWIN"
    unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CONFIG_DIRS
    kwinrc="$HOME/.config/kwinrc"
    desktop="$HOME/.local/share/applications/nebulakeys.desktop"
}
# Run the installer (stdin closed, so no install-scope prompt), then give
# KWin its turn. These checks are all user installs: --system is the new
# default, so pass --user on plain installs. Uninstalls auto-detect the
# scope, and --udev/--login-screen take none.
install_sh() {
    case " $* " in
        *" --system "*|*" --user "*|*" --uninstall "*|*" --udev "*|*" --login-screen "*) ;;
        *) set -- "$@" --user ;;
    esac
    "$pkg/install/install.sh" "$@" < /dev/null > "$work/out" 2>&1; local status=$?; sleep 0; return $status;
}
# Whether KWin runs the installed binary.
kwin_runs_installed() { [ -f "$FAKE_KWIN/running" ] && [ "$(cat "$FAKE_KWIN/running")" = "$(sha256sum < "$HOME/.local/bin/nebulakeys")" ]; }
im() { kreadconfig6 --file kwinrc --group Wayland --key InputMethod; }
user_im() { XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key InputMethod; }
# Every path in the home folder, and every file's contents.
snapshot() { (cd "$HOME" && find . | sort && find . -type f -exec sha256sum {} + | sort); }

echo "Empty slot: install takes it"
setup good
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "binary installed" '[ -x "$HOME/.local/bin/nebulakeys" ]'
check "word lists installed" '[ -f "$HOME/.local/share/nebulakeys/words.txt" ] && [ -f "$HOME/.local/share/nebulakeys/next.txt" ]'
check "desktop file installed" '[ -f "$desktop" ]'
check "KWin slot is NebulaKeys" '[ "$(im)" = "$desktop" ]'
check "virtual keyboard enabled" '[ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = true ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/nebulakeys.desktop" ]'
check "KWin runs it" 'kwin_runs_installed'
check "says KWin runs it" 'grep -q "NebulaKeys is running and selected" "$work/out"'

echo "Upgrade in the slot: KWin runs the new binary, not the old copy"
good_bin "$pkg/nebulakeys" "a newer build"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin runs the new binary" 'kwin_runs_installed'

echo "Upgrade when the old process ignores quit and KWin misses the change"
export FAKE_STUCK=1 FAKE_KWIN_OFF=1
good_bin "$pkg/nebulakeys" "the third build"
install_sh; status=$?
check "files installed but old process still running" '[ $status = 0 ] && [ -f "$FAKE_KWIN/running" ] && ! kwin_runs_installed'
check "does not confirm an old process" '! grep -q "NebulaKeys is running and selected" "$work/out"'
check "reports unverified startup" 'grep -q "confirm the new NebulaKeys" "$work/out"'

echo "KWin setting cannot be written"
setup good
export FAKE_REJECT_IM=nebulakeys.desktop
install_sh; status=$?
check "fails when configuration fails" '[ $status != 0 ]'
check "no startup claim for failed configuration" '! grep -q "Installed" "$work/out"'
check "reports a configuration problem" 'grep -q "set NebulaKeys as KWin" "$work/out"'

echo "KWin setting cannot be written: what was there before comes back"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
export FAKE_REJECT_IM=nebulakeys.desktop
install_sh
check "the distribution's default is still not a choice of the user's" '[ "$(im)" = /usr/share/applications/default.desktop ] && [ -z "$(user_im)" ]'
unset FAKE_REJECT_IM
install_sh
check "so the next install takes the slot" '[ "$(im)" = "$desktop" ]'
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod ""
kwriteconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled false
export FAKE_REJECT_IM=nebulakeys.desktop
install_sh
check "None, chosen by the user, stays None" '[ -z "$(im)" ] && [ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = false ]'

echo "A failed setup restores each setting independently"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
kwriteconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled false
export FAKE_REJECT_IM=nebulakeys.desktop
install_sh; status=$?
check "mixed settings: the installer reported failure" '[ "$status" != 0 ]'
check "the default launcher is still inherited" '[ "$(im)" = /usr/share/applications/default.desktop ] && [ -z "$(user_im)" ]'
check "the user still has the keyboard disabled" 'grep -qx "VirtualKeyboardEnabled=false" "$kwinrc"'
check "the settings were successfully restored" '! grep -q "restore the previous settings" "$work/out"'

setup good
export FAKE_REJECT_IM=nebulakeys.desktop
install_sh
printf '[Wayland]\nInputMethod=/usr/share/applications/new.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
check "a later distro default still takes effect" '[ "$(im)" = /usr/share/applications/new.desktop ]'
check "a later enable setting still takes effect" '[ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = true ]'

echo "NebulaKeys' own desktop file, edited: still ours"
for exec in "env QT_SCALE_FACTOR=1 BIN --show" '"BIN" --show' "BIN"; do
    setup good
    install_sh
    sed -i "s|^Exec=.*|Exec=${exec/BIN/$HOME/.local/bin/nebulakeys}|" "$desktop"
    good_bin "$pkg/nebulakeys" "a newer build"
    install_sh; status=$?
    check "upgrade works ($exec)" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kwin_runs_installed'
    sed -i "s|^Exec=.*|Exec=${exec/BIN/$HOME/.local/bin/nebulakeys}|" "$desktop"
    install_sh --uninstall
    check "uninstall frees the slot and removes it ($exec)" '[ -z "$(im)" ] && [ ! -e "$desktop" ]'
done

echo "Another program's launcher where ours goes: nothing changes"
setup good
mkdir -p "${desktop%/*}"
printf '[Desktop Entry]\nExec=%s-old --show\n' "$HOME/.local/bin/nebulakeys" > "$desktop"
before="$(snapshot)"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "nothing changed" '[ "$(snapshot)" = "$before" ]'
check "says what to do" 'grep -q "Rename or remove it" "$work/out"'

echo "Slot set to a desktop file of ours that is gone: still freed"
setup good
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$HOME/data/applications/nebulakeys.desktop"
install_sh; status=$?
check "install takes the slot" '[ $status = 0 ] && [ "$(im)" = "$desktop" ]'

echo "Custom launcher in a different directory under HOME"
setup good
other="$HOME/other/share/applications/nebulakeys.desktop"
mkdir -p "${other%/*}"
printf '[Desktop Entry]\nExec=/usr/bin/nebulakeys --show\n' > "$other"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$other"
install_sh; status=$?
check "other launcher preserved" '[ $status = 0 ] && [ "$(im)" = "$other" ] && [ -f "$other" ]'
install_sh --uninstall
check "uninstall keeps that launcher" '[ "$(im)" = "$other" ] && [ -f "$other" ]'

echo "KWin doesn't start it: the installer says so"
setup good
export FAKE_KWIN_OFF=1
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "says startup could not be verified" 'grep -q "confirm the new NebulaKeys" "$work/out"'
unset FAKE_KWIN_OFF

echo "Upgrade: learned words and settings stay"
echo "hello 3" > "$HOME/.local/share/nebulakeys/learned.txt"
mkdir -p "$HOME/.config/nebulakeys" && echo "theme = light" > "$HOME/.config/nebulakeys/config"
echo "old words" > "$HOME/.local/share/nebulakeys/words.txt"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "learned words kept" '[ "$(cat "$HOME/.local/share/nebulakeys/learned.txt")" = "hello 3" ]'
check "settings kept" '[ "$(cat "$HOME/.config/nebulakeys/config")" = "theme = light" ]'
check "word list replaced" '[ "$(cat "$HOME/.local/share/nebulakeys/words.txt")" = "hello 100" ]'

echo "Uninstall: files go, learned words and settings stay, slot freed"
install_sh --uninstall; status=$?
check "exits 0" '[ $status = 0 ]'
check "binary removed" '[ ! -e "$HOME/.local/bin/nebulakeys" ]'
check "desktop file removed" '[ ! -e "$desktop" ]'
check "word lists removed" '[ ! -e "$HOME/.local/share/nebulakeys/words.txt" ] && [ ! -e "$HOME/.local/share/nebulakeys/next.txt" ]'
check "learned words kept" '[ -f "$HOME/.local/share/nebulakeys/learned.txt" ]'
check "settings kept" '[ -f "$HOME/.config/nebulakeys/config" ]'
check "slot no longer NebulaKeys" '[ "$(im)" != "$desktop" ]'
check "no InputMethod line left in kwinrc" '! grep -q "^InputMethod" "$kwinrc"'

echo "Distribution default in the slot: install takes it, uninstall gives it back"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/org.kde.plasma.keyboard.desktop\n' > "$work/system/kwinrc"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot is NebulaKeys" '[ "$(im)" = "$desktop" ]'
install_sh --uninstall
check "default is back" '[ "$(im)" = /usr/share/applications/org.kde.plasma.keyboard.desktop ]'
check "nothing in the user kwinrc hides it" '[ -z "$(user_im)" ]'

echo "Another input method chosen: install leaves it, starts at login"
setup good
mkdir -p "$HOME/.config"
printf '[Wayland]\nInputMethod=/usr/share/applications/fcitx5-wayland-launcher.desktop\n' > "$kwinrc"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot unchanged" '[ "$(im)" = /usr/share/applications/fcitx5-wayland-launcher.desktop ]'
check "autostart entry" '[ -f "$HOME/.config/autostart/nebulakeys.desktop" ]'
check "says it left the slot alone" 'grep -q "left it alone" "$work/out"'
install_sh --uninstall
check "uninstall leaves the slot alone" '[ "$(im)" = /usr/share/applications/fcitx5-wayland-launcher.desktop ]'
check "autostart entry removed" '[ ! -e "$HOME/.config/autostart/nebulakeys.desktop" ]'

echo "--no-input-method: slot untouched"
setup good
install_sh --no-input-method; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot still empty" '[ -z "$(im)" ]'
check "autostart entry" '[ -f "$HOME/.config/autostart/nebulakeys.desktop" ]'

echo "Custom XDG_DATA_HOME: word lists go there and come back out"
setup good
export XDG_DATA_HOME="$work/home/data"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "word lists in XDG_DATA_HOME" '[ -f "$XDG_DATA_HOME/nebulakeys/words.txt" ]'
check "desktop file in XDG_DATA_HOME" '[ -f "$XDG_DATA_HOME/applications/nebulakeys.desktop" ]'
check "KWin slot points there" '[ "$(im)" = "$XDG_DATA_HOME/applications/nebulakeys.desktop" ]'
check "nothing in ~/.local/share" '[ ! -e "$HOME/.local/share" ]'
echo "hello 3" > "$XDG_DATA_HOME/nebulakeys/learned.txt"
install_sh --uninstall
check "word lists removed there" '[ ! -e "$XDG_DATA_HOME/nebulakeys/words.txt" ]'
check "desktop file removed there" '[ ! -e "$XDG_DATA_HOME/applications/nebulakeys.desktop" ]'
check "learned words kept there" '[ -f "$XDG_DATA_HOME/nebulakeys/learned.txt" ]'
check "slot released" '[ -z "$(im)" ]'
check "names the folders to delete" 'grep -qF "rm -r $HOME/.config/nebulakeys $XDG_DATA_HOME/nebulakeys" "$work/out"'
unset XDG_DATA_HOME

echo "XDG_DATA_HOME set after an install: the desktop file and slot move"
setup good
install_sh
export XDG_DATA_HOME="$work/home/data"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "earlier desktop file removed" '[ ! -e "$desktop" ]'
check "KWin slot points to the new one" '[ "$(im)" = "$XDG_DATA_HOME/applications/nebulakeys.desktop" ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/nebulakeys.desktop" ]'
unset XDG_DATA_HOME
install_sh
export XDG_DATA_HOME="$work/home/data"
install_sh --uninstall
check "uninstall with XDG_DATA_HOME set frees a slot from before" '[ -z "$(im)" ] && [ ! -e "$desktop" ]'
unset XDG_DATA_HOME

echo "XDG_DATA_HOME unset after an install with it: still ours"
setup good
export XDG_DATA_HOME="$work/home/data"
install_sh
unset XDG_DATA_HOME
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot points to the default desktop file" '[ "$(im)" = "$desktop" ]'
check "no autostart entry (no second copy at login)" '[ ! -e "$HOME/.config/autostart/nebulakeys.desktop" ]'
check "the other desktop file removed" '[ ! -e "$work/home/data/applications/nebulakeys.desktop" ]'
export XDG_DATA_HOME="$work/home/data"
install_sh
unset XDG_DATA_HOME
install_sh --uninstall
check "uninstall frees that slot too" '[ -z "$(im)" ] && [ ! -e "$work/home/data/applications/nebulakeys.desktop" ]'

echo "XDG_DATA_HOME outside the home folder, then unset: still ours"
setup good
outside="$work/outside/data"
rm -rf "$work/outside"
export XDG_DATA_HOME="$outside"
install_sh
unset XDG_DATA_HOME
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot points to the default desktop file" '[ "$(im)" = "$desktop" ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/nebulakeys.desktop" ]'
check "the outside desktop file removed" '[ ! -e "$outside/applications/nebulakeys.desktop" ]'
export XDG_DATA_HOME="$outside"
install_sh
unset XDG_DATA_HOME
install_sh --uninstall
check "uninstall frees that slot too" '[ -z "$(im)" ] && [ ! -e "$outside/applications/nebulakeys.desktop" ]'

echo "Aliases for the default data directory"
setup good
export XDG_DATA_HOME="$HOME/.local/share/"
install_sh; status=$?
check "trailing slash: the selected launcher survives cleanup" '[ "$status" = 0 ] && [ -f "$(im)" ] && [ "$(im)" -ef "$desktop" ]'
ln -s "$HOME/.local/share" "$HOME/data"
export XDG_DATA_HOME="$HOME/data"
install_sh; status=$?
check "symlinked upgrade: old and new paths still open the launcher" '[ "$status" = 0 ] && [ -f "$(im)" ] && [ "$(im)" -ef "$desktop" ]'
unset XDG_DATA_HOME
install_sh; status=$?
check "switching back to the default keeps the new launcher" '[ "$status" = 0 ] && [ "$(im)" = "$desktop" ] && [ -f "$desktop" ]'

echo "Empty or relative XDG_DATA_HOME: the default, as NebulaKeys reads it"
for value in "" "data"; do
    setup good
    # From the scratch folder: a relative path must not land anywhere real.
    (cd "$work" && XDG_DATA_HOME="$value" install_sh); status=$?
    check "exits 0 ('$value')" '[ $status = 0 ]'
    check "desktop file and word lists in ~/.local/share ('$value')" '[ -f "$desktop" ] && [ -f "$HOME/.local/share/nebulakeys/words.txt" ]'
    check "KWin slot points there ('$value')" '[ "$(im)" = "$desktop" ]'
done

echo "A packaged nebulakeys.desktop in the slot is not ours"
setup good
packaged="$work/system/applications/nebulakeys.desktop"
mkdir -p "${packaged%/*}"
printf '[Desktop Entry]\nExec=/usr/bin/nebulakeys --show\n' > "$packaged"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$packaged"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot left to the package" '[ "$(im)" = "$packaged" ]'
check "packaged desktop file kept" '[ -f "$packaged" ]'
check "starts at login instead" '[ -f "$HOME/.config/autostart/nebulakeys.desktop" ]'
install_sh --uninstall
check "uninstall leaves it alone too" '[ "$(im)" = "$packaged" ] && [ -f "$packaged" ]'

echo "Binary that can't run here: nothing changes"
setup good
install_sh
before="$(snapshot)"
bad_bin "$pkg/nebulakeys"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "says why" 'grep -q "does not run on this system" "$work/out" && grep -q GLIBC "$work/out"'
check "points to the source build" 'grep -q "#from-source" "$work/out"'
check "home and kwinrc unchanged" '[ "$(snapshot)" = "$before" ]'

echo "No binary, and the build fails: nothing changes"
setup none
before="$(snapshot)"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "home and kwinrc unchanged" '[ "$(snapshot)" = "$before" ]'

echo "--system: system paths, udev rule, slot points at the system file"
setup good
export NEBULAKEYS_SYSROOT="$work/sysroot"
install_sh --system; status=$?
check "exits 0" '[ $status = 0 ]'
check "system binary installed" '[ -x "$work/sysroot/usr/local/bin/nebulakeys" ]'
check "system word lists installed" '[ -f "$work/sysroot/usr/local/share/nebulakeys/words.txt" ]'
sys_desktop="$work/sysroot/usr/local/share/applications/nebulakeys.desktop"
check "system desktop file installed" '[ -f "$sys_desktop" ]'
check "udev rule installed" '[ -f "$work/sysroot/etc/udev/rules.d/70-nebulakeys-uinput.rules" ] && grep -qx uinput "$work/sysroot/etc/modules-load.d/nebulakeys-uinput.conf"'
check "nothing in ~/.local/bin" '[ ! -e "$HOME/.local/bin/nebulakeys" ]'
check "KWin slot is the system file" '[ "$(im)" = "$sys_desktop" ]'
check "KWin runs it" '[ -f "$FAKE_KWIN/running" ]'

echo "--system --uninstall: files, rule and slot all go"
install_sh --system --uninstall; status=$?
check "exits 0" '[ $status = 0 ]'
check "system binary removed" '[ ! -e "$work/sysroot/usr/local/bin/nebulakeys" ]'
check "system desktop file removed" '[ ! -e "$sys_desktop" ]'
check "udev rule removed" '[ ! -e "$work/sysroot/etc/udev/rules.d/70-nebulakeys-uinput.rules" ] && [ ! -e "$work/sysroot/etc/modules-load.d/nebulakeys-uinput.conf" ]'
check "slot freed" '[ -z "$(im)" ]'

echo "Uninstall without a flag finds the system install"
setup good
export NEBULAKEYS_SYSROOT="$work/sysroot"
install_sh --system
install_sh --uninstall; status=$?
check "auto-detected system scope" '[ $status = 0 ] && [ ! -e "$work/sysroot/usr/local/bin/nebulakeys" ]'
check "slot freed" '[ -z "$(im)" ]'

echo "--system when a per-user install owns the slot: both can leave"
setup good
install_sh; status=$?
check "user install took the slot" '[ $status = 0 ] && [ "$(im)" = "$desktop" ]'
export NEBULAKEYS_SYSROOT="$work/sysroot"
install_sh --system --uninstall
check "system uninstall leaves the user's slot" '[ "$(im)" = "$desktop" ]'
install_sh --uninstall
check "user uninstall frees the slot" '[ -z "$(im)" ]'

echo "--user and --system together: usage error"
setup good
install_sh --user --system; status=$?
check "exits non-zero" '[ $status != 0 ]'

echo "--udev: just the rule, nothing else"
setup good
export NEBULAKEYS_SYSROOT="$work/sysroot"
install_sh --udev; status=$?
check "exits 0" '[ $status = 0 ]'
check "udev rule installed" '[ -f "$work/sysroot/etc/udev/rules.d/70-nebulakeys-uinput.rules" ] && grep -qx uinput "$work/sysroot/etc/modules-load.d/nebulakeys-uinput.conf"'
check "nothing else installed" '[ ! -e "$HOME/.local/bin/nebulakeys" ] && [ ! -e "$work/sysroot/usr/local/bin/nebulakeys" ]'
check "says rule installed" 'grep -q "uinput rule installed" "$work/out"'
install_sh --udev --uninstall; status=$?
check "udev uninstall exits 0" '[ $status = 0 ]'
check "udev rule removed" '[ ! -e "$work/sysroot/etc/udev/rules.d/70-nebulakeys-uinput.rules" ] && [ ! -e "$work/sysroot/etc/modules-load.d/nebulakeys-uinput.conf" ]'

echo
if [ "$failures" = 0 ]; then
    echo "All installer tests passed."
else
    echo "$failures installer test(s) failed."
    exit 1
fi
