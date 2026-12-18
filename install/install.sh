#!/bin/bash
# Install PointKeys for the current user.
# If KWin's virtual keyboard slot (System Settings > Virtual Keyboard) is empty,
# a distro default, or already PointKeys, it takes the slot. If another keyboard or input method
# (Fcitx5, Maliit, ...) is there, it leaves it alone and starts at login instead.
#   ./install/install.sh                        install for this user
#   ./install/install.sh --no-input-method      never take the slot; start at login instead
#   sudo ./install/install.sh --system          install the uinput permission rule
#                                               (only needed if KWin doesn't offer fake input)
#   ./install/install.sh --uninstall            remove the per-user install
#   sudo ./install/install.sh --system --uninstall   remove the uinput rule
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"

system=false
uninstall=false
use_slot=auto
for arg in "$@"; do
    case "$arg" in
        --system) system=true ;;
        --uninstall) uninstall=true ;;
        --no-input-method) use_slot=false ;;
        *) echo "usage: $0 [--system] [--uninstall] [--no-input-method]" >&2; exit 2 ;;
    esac
done

# Give KWin's virtual keyboard slot back to the distribution's default
# (Plasma Keyboard on Fedora and Bazzite, which the lock screen needs on a
# system without a physical keyboard). An empty value, or kwriteconfig6
# --delete (which writes a "deleted" marker), in the user's kwinrc would hide
# that default. So: tell KWin to switch to the default now (it doesn't reload
# a key that was removed), then remove our lines from the file.
release_slot() {
    local file="$config_dir/kwinrc"
    local im enabled empty
    # Read the defaults with an empty user config folder. It has to exist and
    # be writable: otherwise kreadconfig6 shows an error dialog and waits.
    empty="$(mktemp -d)"
    im="$(XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
    enabled="$(XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
    rm -rf "$empty"
    kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod ""
    # Give KWin a moment to see the change (see take_slot).
    sleep 1
    kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$im"
    kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$enabled"
    if [[ -f "$file" ]]; then
        sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;/^VirtualKeyboardEnabled[=[]/d}' "$file"
    fi
}

rules=/etc/udev/rules.d/70-pointkeys-uinput.rules
modules=/etc/modules-load.d/pointkeys-uinput.conf
# PointKeys was called vboard-rs until 0.3.0.
old_rules=/etc/udev/rules.d/70-vboard-rs-uinput.rules
old_modules=/etc/modules-load.d/vboard-rs-uinput.conf

if $system; then
    rm -f "$old_rules" "$old_modules"
    if $uninstall; then
        rm -f "$rules" "$modules"
        udevadm control --reload-rules
        udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle
        echo "uinput rule removed."
    else
        install -m 0644 "$here/install/70-pointkeys-uinput.rules" "$rules"
        echo uinput > "$modules"
        modprobe uinput
        udevadm control --reload-rules
        udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle
        echo "uinput rule installed."
    fi
    exit 0
fi

# An XDG base directory: $1 if it is an absolute path, else the default $2.
# The spec says to ignore an empty or relative value, and PointKeys does too.
xdg_dir() { if [[ "$1" == /* ]]; then printf '%s\n' "$1"; else printf '%s\n' "$2"; fi; }

bin_dest="$HOME/.local/bin/pointkeys"
# PointKeys reads its word lists from here, and Plasma looks for the desktop
# file here.
data_home="$(xdg_dir "${XDG_DATA_HOME-}" "$HOME/.local/share")"
data_dir="$data_home/pointkeys"
desktop="$data_home/applications/pointkeys.desktop"
# Before 0.5.1 the desktop file always went here, even with XDG_DATA_HOME set.
earlier_desktop="$HOME/.local/share/applications/pointkeys.desktop"
config_dir="$(xdg_dir "${XDG_CONFIG_HOME-}" "$HOME/.config")"
autostart="$config_dir/autostart/pointkeys.desktop"
# Whether desktop file $1 (such as KWin's input method setting) is PointKeys
# from this install or an earlier one, which may have used another
# XDG_DATA_HOME, in the home folder or not: one of ours runs $bin_dest. A
# package's (/usr/bin/pointkeys) or another program's is left alone.
ours() {
    [[ "$1" == "$desktop" || "$1" == "$earlier_desktop" || "$1" == "$HOME"/*/applications/pointkeys.desktop ]] && return 0
    [[ "${1##*/}" == pointkeys.desktop && -f "$1" ]] && grep -qxF "Exec=$bin_dest --show" "$1"
}

# Whether this install's PointKeys is running, as KWin or a login starts it.
running() {
    local pattern
    pattern="$(printf '%s --show' "$bin_dest" | sed 's/[][\\.*^$+?(){}|]/\\&/g')"
    pgrep -u "$(id -u)" -x -f "$pattern" >/dev/null
}

# Point KWin's virtual keyboard at PointKeys, and have KWin start the new
# binary. KWin reads its config when told it changed, so of several writes
# made with no pause it may see only the last: the setting it already runs,
# and it keeps the old copy running. So quit the running copy, turn the
# setting off, give KWin a moment, turn it back on, and check that PointKeys
# runs. Returns non-zero if KWin hasn't started it after two tries.
take_slot() {
    local try
    "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do running || break; sleep 0.1; done
    for try in 1 2; do
        kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod ""
        kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled false
        sleep 1
        kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$desktop"
        kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled true
        for _ in {1..30}; do running && return 0; sleep 0.1; done
    done
    return 1
}

# Find or build the binary, and make sure it runs here, before changing
# anything: a binary that can't start (built against a newer glibc than this
# system has) must not take KWin's keyboard slot or replace a working install.
if ! $uninstall; then
    # A release tarball ships a prebuilt binary next to install/; a checkout builds one.
    if [[ -x "$here/pointkeys" ]]; then
        bin="$here/pointkeys"
    else
        (cd "$here" && cargo build --release)
        bin="$here/target/release/pointkeys"
    fi
    if ! err="$("$bin" --help 2>&1 >/dev/null)"; then
        echo "install: $bin does not run on this system:" >&2
        echo "${err:-(no error message)}" >&2
        echo "Nothing was changed." >&2
        if [[ "$err" == *"cannot open shared object file"* ]]; then
            # A library it needs isn't installed (libxkbcommon, normally there with Plasma).
            lib="$(sed -n 's/.*: \([^:]*\): cannot open shared object file.*/\1/p' <<< "$err" | head -1)"
            echo "Install ${lib:-the missing library} with your package manager, then run this again." >&2
        else
            echo "Build PointKeys from source instead:" >&2
            echo "  https://github.com/dlnkd/pointkeys#from-source" >&2
        fi
        exit 1
    fi
fi

# Remove an install from before the rename (vboard-rs, until 0.3.0). PointKeys
# moves its settings and learned words over when it starts.
old_bin="$HOME/.local/bin/vboard-rs"
old_desktop="$HOME/.local/share/applications/vboard-rs.desktop"
old_autostart="$config_dir/autostart/vboard-rs.desktop"
old_data="$HOME/.local/share/vboard-rs"
if [[ -e "$old_bin" || -e "$old_desktop" || -e "$old_autostart" ]]; then
    # Free the slot first, so KWin doesn't restart the old program.
    if [[ "$(kreadconfig6 --file kwinrc --group Wayland --key InputMethod)" == "$old_desktop" ]]; then
        release_slot
    fi
    "$old_bin" --quit 2>/dev/null || true
    for _ in {1..20}; do pgrep -x vboard-rs >/dev/null || break; sleep 0.1; done
    pkill -x vboard-rs 2>/dev/null || true
    rm -f "$old_bin" "$old_desktop" "$old_autostart" "$old_data/words.txt" "$old_data/next.txt"
    echo "Removed vboard-rs, the old name of PointKeys. Your settings and learned words move over."
fi

current_im="$(kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# What the user chose themselves: a distro default (Fedora sets Plasma's own
# keyboard in /usr/share/kde-settings) is not a choice, so it may be replaced.
user_im="$(XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# Decided now, while their desktop files are still there to check.
current_ours=false user_ours=false
if ours "$current_im"; then current_ours=true; fi
if ours "$user_im"; then user_ours=true; fi

if $uninstall; then
    # Hand the input method back first, so KWin doesn't restart PointKeys.
    # Only if the slot is ours: another input method stays as it is.
    if $current_ours; then
        release_slot
        rm -f "$current_im"
    fi
    if [[ -x "$bin_dest" ]]; then
        "$bin_dest" --quit 2>/dev/null || true
    fi
    rm -f "$bin_dest" "$desktop" "$earlier_desktop" "$autostart" "$data_dir/words.txt" "$data_dir/next.txt"
    rmdir --ignore-fail-on-non-empty "$data_dir" 2>/dev/null || true
    echo "Uninstalled."
    echo "Kept your settings and learned words; to delete them too:"
    printf '  rm -r %q %q\n' "$config_dir/pointkeys" "$data_dir"
    if [[ -e "$rules" ]]; then
        echo "To remove the uinput rule: sudo $0 --system --uninstall"
    fi
    exit 0
fi

install -Dm 0755 "$bin" "$bin_dest"
install -Dm 0644 "$here/data/words.txt" "$data_dir/words.txt"
install -Dm 0644 "$here/data/next.txt" "$data_dir/next.txt"
install -Dm 0644 /dev/stdin "$desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=PointKeys
Comment=On-screen keyboard for mouse and touch
Exec=$bin_dest --show
Icon=input-keyboard-virtual
Categories=Utility;Accessibility;
X-KDE-Wayland-VirtualKeyboard=true
X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input
DESKTOP
# A desktop file from an earlier install somewhere else: this one replaces it.
for other in "$earlier_desktop" "$current_im"; do
    if [[ "$other" != "$desktop" ]] && ours "$other"; then
        rm -f "$other"
    fi
done

if [[ "$use_slot" == auto ]]; then
    if [[ -z "$user_im" ]] || $user_ours; then
        use_slot=true
    else
        use_slot=false
    fi
fi

if $use_slot; then
    rm -f "$autostart"
    if take_slot; then
        echo "Installed. KWin now runs PointKeys as its virtual keyboard."
    else
        echo "Installed, and set as KWin's virtual keyboard, but KWin hasn't started PointKeys yet."
        echo "If the keyboard doesn't show, log out and back in."
    fi
    echo "To switch back, use System Settings > Keyboard > Virtual Keyboard."
else
    if $current_ours; then
        # --no-input-method on a system where the slot was ours: free it.
        release_slot
    fi
    install -Dm 0644 "$desktop" "$autostart"
    # Restart a running copy so the new binary is used.
    "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do pgrep -x pointkeys >/dev/null || break; sleep 0.1; done
    setsid -f "$bin_dest" --show >/dev/null 2>&1 < /dev/null
    echo "Installed. PointKeys now starts when you log in."
    if [[ -n "$user_im" ]] && ! $user_ours; then
        echo "KWin's virtual keyboard is set to $(basename "$user_im" .desktop), so PointKeys left it alone."
    fi
    echo "Without the virtual keyboard slot, PointKeys types everything as key presses,"
    echo "and it can't tell password fields from others, so it doesn't learn from your typing."
    echo "To use the slot, choose PointKeys in System Settings > Keyboard > Virtual Keyboard."
fi
