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
# XDG_DATA_HOME, in the home folder or not: one of ours runs $bin_dest, also
# after an edit (an environment variable before it, say). A package's
# (/usr/bin/pointkeys) or another program's is left alone.
ours() {
    local line
    [[ "${1##*/}" == pointkeys.desktop ]] || return 1
    if [[ ! -f "$1" ]]; then
        # Gone, so there is nothing to protect: ours if one of ours went there.
        [[ "$1" == "$desktop" || "$1" == "$earlier_desktop" || "$1" == "$HOME"/*/applications/pointkeys.desktop ]]
        return
    fi
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" == Exec=* ]] || continue
        line=" ${line#Exec=} "
        [[ "${line//\"/ }" == *" $bin_dest "* ]] && return 0
    done < "$1"
    return 1
}

# Before restarting, wait for the old process with this command line.
matching_pids() {
    local pattern
    pattern="$(printf '%s --show' "$bin_dest" | sed 's/[][\\.*^$+?(){}|]/\\&/g')"
    pgrep -u "$(id -u)" -x -f "$pattern"
}

# The old and new commands look identical. After install replaces the file,
# a surviving old process still refers to the previous device/inode pair.
current_build_running() {
    local pid actual expected
    expected="$(stat -Lc '%d:%i' -- "$bin_dest")" || return 1
    while IFS= read -r pid; do
        [[ "$pid" =~ ^[0-9]+$ ]] || continue
        actual="$(stat -Lc '%d:%i' -- "/proc/$pid/exe" 2>/dev/null)" || continue
        [[ "$actual" == "$expected" ]] && return 0
    done < <(matching_pids)
    return 1
}

# take_slot runs inside an if, so errexit cannot catch write failures.
set_slot() {
    kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$1" || return 1
    kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$2" || return 1
}

slot_matches() {
    local im enabled
    im="$(kreadconfig6 --file kwinrc --group Wayland --key InputMethod)" || return 1
    enabled="$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)" || return 1
    [[ "$im" == "$1" && "$enabled" == "$2" ]]
}

# Point KWin's virtual keyboard at PointKeys, and have KWin start the new
# binary. KWin reads its config when told it changed, so of several writes
# made with no pause it may see only the last: the setting it already runs,
# and it keeps the old copy running. So quit the running copy, turn the
# setting off, give KWin a moment, turn it back on, and check that PointKeys
# runs. Return 1 when startup is unverified, 2 on a settings failure.
take_slot() {
    local try
    "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do matching_pids >/dev/null || break; sleep 0.1; done
    for try in 1 2; do
        set_slot "" false || continue
        sleep 1
        set_slot "$desktop" true || continue
        slot_matches "$desktop" true || continue
        for _ in {1..30}; do current_build_running && return 0; sleep 0.1; done
    done
    slot_matches "$desktop" true || return 2
    return 1
}

# A missing entry and a user who explicitly chose "None" can both read
# as empty. Keep the distinction for each key, even with no distro default.
user_setting() {
    XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key "$1" --default @inherited@
}

# Notify KWin of the old values, then remove only the entries that had
# been inherited. As in release_slot, --delete would mask the defaults.
restore_slot() {
    local file="$config_dir/kwinrc" im enabled
    kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$current_im" || true
    kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$old_enabled" || true
    if [[ -f "$file" ]]; then
        if [[ "$old_user_im" == @inherited@ ]]; then
            sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;}' "$file" || return 1
        fi
        if [[ "$old_user_enabled" == @inherited@ ]]; then
            sed -i '/^\[Wayland\]/,/^\[/{/^VirtualKeyboardEnabled[=[]/d;}' "$file" || return 1
        fi
    fi
    im="$(user_setting InputMethod)" || return 1
    enabled="$(user_setting VirtualKeyboardEnabled)" || return 1
    [[ "$im" == "$old_user_im" && "$enabled" == "$old_user_enabled" ]] || return 1
    slot_matches "$current_im" "$old_enabled"
}

# Find or build the binary, and make sure it runs here, before changing
# anything: a binary that can't start (built against a newer glibc than this
# system has) must not take KWin's keyboard slot or replace a working install.
if ! $uninstall; then
    for path in "$desktop" "$autostart"; do
        if [[ -e "$path" ]] && ! ours "$path"; then
            echo "install: $path starts another program, not $bin_dest." >&2
            echo "Rename or remove it, then run this again. Nothing was changed." >&2
            exit 1
        fi
    done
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
    for path in "$desktop" "$earlier_desktop" "$autostart"; do
        if ours "$path"; then rm -f "$path"; fi
    done
    rm -f "$bin_dest" "$data_dir/words.txt" "$data_dir/next.txt"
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

if [[ "$use_slot" == auto ]]; then
    if [[ -z "$user_im" ]] || $user_ours; then
        use_slot=true
    else
        use_slot=false
    fi
fi

if $use_slot; then
    old_enabled="$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
    old_user_im="$(user_setting InputMethod)"
    old_user_enabled="$(user_setting VirtualKeyboardEnabled)"
    if take_slot; then
        echo "Installed. PointKeys is running and selected as KWin's virtual keyboard."
    elif [[ $? == 1 ]]; then
        echo "Installed and configured, but couldn't confirm the new PointKeys is running."
        echo "Log out and back in, then check About in the PointKeys tray menu."
    else
        echo "install: couldn't set PointKeys as KWin's virtual keyboard." >&2
        # Retain the old desktop file and autostart entry on failure.
        if ! restore_slot; then
            echo "Couldn't restore the previous settings. Check System Settings > Keyboard > Virtual Keyboard." >&2
        fi
        exit 1
    fi
    rm -f "$autostart"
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

# A desktop file from an earlier install somewhere else: this one replaces it.
for other in "$earlier_desktop" "$current_im"; do
    # Different spellings (a trailing slash in XDG_DATA_HOME or a
    # symlinked directory) can name the file we just installed.
    if [[ "$other" != "$desktop" && ! "$other" -ef "$desktop" ]] && ours "$other"; then
        rm -f "$other"
    fi
done
