#!/bin/bash
# Install NebulaKeys, for the current user or system-wide.
# If KWin's virtual keyboard slot (System Settings > Virtual Keyboard) is empty,
# a distro default, or already NebulaKeys, it takes the slot. If another keyboard or input method
# (Fcitx5, Maliit, ...) is there, it leaves it alone and starts at login instead.
#   ./install/install.sh                        install system-wide (asks sudo where needed)
#   ./install/install.sh --user                 install for this user only
#   ./install/install.sh --system               install system-wide (asks sudo where needed)
#   ./install/install.sh --no-input-method      never take the slot; start at login instead
#   ./install/install.sh --no-kcm               skip the System Settings page
#   ./install/install.sh --uninstall            remove the install (add --system for system-wide)
#   ./install/install.sh --udev                 just the uinput rule (add --uninstall to remove it)
#   ./install/install.sh --login-screen         use NebulaKeys on the login screen (Plasma Login Manager)
#   ./install/install.sh --login-screen --uninstall   put the greeter's keyboard back
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"

user=false
system=false
uninstall=false
udev_only=false
use_slot=auto
build_kcm=true
login_screen=false
for arg in "$@"; do
    case "$arg" in
        --user) user=true ;;
        --system) system=true ;;
        --uninstall) uninstall=true ;;
        --udev) udev_only=true ;;
        --login-screen) login_screen=true ;;
        --no-input-method) use_slot=false ;;
        --no-kcm) build_kcm=false ;;
        *) echo "usage: $0 [--user | --system | --udev | --login-screen] [--uninstall] [--no-input-method] [--no-kcm]" >&2; exit 2 ;;
    esac
done
# The greeter helper: the installed copy when there is one, else ours.
login_helper() {
    for path in /usr/libexec/nebulakeys-login-screen /usr/local/libexec/nebulakeys-login-screen "$here/install/nebulakeys-login-screen"; do
        [ -x "$path" ] && { echo "$path"; return; }
    done
    return 1
}
# --login-screen is its own action (with --uninstall to revert): enable
# or restore the greeter's keyboard, then stop — no install runs too.
if $login_screen; then
    helper="$(login_helper)" || { echo "install: the login-screen helper is missing" >&2; exit 1; }
    root=()
    [ "$(id -u)" != 0 ] && root=(sudo)
    if $uninstall; then "${root[@]}" "$helper" off; else "${root[@]}" "$helper" on; fi
    exit $?
fi
# --udev only combines with --uninstall; everything else is an install scope.
if ($user && $system) || ($udev_only && ($user || $system || ! $build_kcm || [[ $use_slot == false ]])); then
    echo "usage: $0 [--user | --system | --udev] [--uninstall] [--no-input-method] [--no-kcm]" >&2
    exit 2
fi

# The session user KWin is configured for: ourselves, or whoever ran sudo
# when the script itself runs as root. Their kwinrc, autostart folder,
# running NebulaKeys and D-Bus session are what slot handling touches.
sess_uid="$(id -u)"
sess_home="$HOME"
as_user=()
if [ "$sess_uid" = 0 ] && [ -n "${SUDO_USER-}" ] && [ "$SUDO_USER" != root ]; then
    sess_uid="$SUDO_UID"
    sess_home="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
    rt="/run/user/$sess_uid"
    as_user=(sudo -u "$SUDO_USER" "XDG_RUNTIME_DIR=$rt" "DBUS_SESSION_BUS_ADDRESS=unix:path=$rt/bus")
fi
run_as_user() { "${as_user[@]}" "$@"; }

# NEBULAKEYS_SYSROOT is a test hook: it moves the system paths somewhere
# writable. It is not meant for real installs.
sys_root="${NEBULAKEYS_SYSROOT-}"
rules="$sys_root/etc/udev/rules.d/70-nebulakeys-uinput.rules"
modules="$sys_root/etc/modules-load.d/nebulakeys-uinput.conf"

# Writes under $sys_root go through sudo unless we already are root; writes
# under the user's folders go through run_as_user (a no-op normally). as_root
# is set again after the scope decision, which can still pick --system.
as_root=()
$udev_only && [ "$(id -u)" != 0 ] && as_root=(sudo)
as_target() { if $system; then "${as_root[@]}" "$@"; else run_as_user "$@"; fi; }

# The uinput permission rule, needed only when KWin doesn't offer fake input.
install_udev() {
    "${as_root[@]}" install -Dm 0644 "$here/install/70-nebulakeys-uinput.rules" "$rules"
    local src
    src="$(mktemp)"
    echo uinput > "$src"
    chmod 0644 "$src"
    "${as_root[@]}" install -Dm 0644 "$src" "$modules"
    rm -f "$src"
    "${as_root[@]}" modprobe uinput || echo "install: could not modprobe uinput; it loads at boot" >&2
    "${as_root[@]}" udevadm control --reload-rules
    "${as_root[@]}" udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle || true
}
remove_udev() {
    "${as_root[@]}" rm -f "$rules" "$modules"
    "${as_root[@]}" udevadm control --reload-rules
    "${as_root[@]}" udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle || true
}

if $udev_only; then
    if $uninstall; then
        remove_udev
        echo "uinput rule removed."
    else
        install_udev
        echo "uinput rule installed."
    fi
    exit 0
fi

# Decide the scope. No flag means system-wide — matching what the
# distribution packages do — with --user as the opt-in. For
# --uninstall, a flagless call removes whichever exists, or the
# per-user copy when only that one does.
if ! $system && ! $user; then
    if $uninstall && [ ! -e "${NEBULAKEYS_SYSROOT-}/usr/local/bin/nebulakeys" ] && [ -e "$sess_home/.local/bin/nebulakeys" ]; then
        user=true
    else
        system=true
    fi
fi
$system && [ "$(id -u)" != 0 ] && as_root=(sudo)

# An XDG base directory: $1 if it is an absolute path, else the default $2.
# The spec says to ignore an empty or relative value, and NebulaKeys does too.
xdg_dir() { if [[ "$1" == /* ]]; then printf '%s\n' "$1"; else printf '%s\n' "$2"; fi; }

data_home="$(xdg_dir "${XDG_DATA_HOME-}" "$sess_home/.local/share")"
config_dir="$(xdg_dir "${XDG_CONFIG_HOME-}" "$sess_home/.config")"
autostart="$config_dir/autostart/nebulakeys.desktop"
# The settings page for a per-user install needs a QT_PLUGIN_PATH hint.
env_script="$config_dir/plasma-workspace/env/nebulakeys.sh"
if $system; then
    bin_dest="$sys_root/usr/local/bin/nebulakeys"
    data_dir="$sys_root/usr/local/share/nebulakeys"
    desktop="$sys_root/usr/local/share/applications/nebulakeys.desktop"
    kcm_prefix="$sys_root/usr/local"
    earlier_desktop=/nonexistent # an old per-user file is not ours to remove
else
    bin_dest="$sess_home/.local/bin/nebulakeys"
    data_dir="$data_home/nebulakeys"
    desktop="$data_home/applications/nebulakeys.desktop"
    # Before 0.5.1 the desktop file always went here, even with XDG_DATA_HOME set.
    earlier_desktop="$sess_home/.local/share/applications/nebulakeys.desktop"
    kcm_prefix="$sess_home/.local"
fi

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
    empty="$(run_as_user mktemp -d)"
    im="$(run_as_user env XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
    enabled="$(run_as_user env XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
    rm -rf "$empty"
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod ""
    # Give KWin a moment to see the change (see take_slot).
    sleep 1
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$im"
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$enabled"
    if [[ -f "$file" ]]; then
        run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;/^VirtualKeyboardEnabled[=[]/d}' "$file"
    fi
}

# Whether desktop file $1 (such as KWin's input method setting) is NebulaKeys
# from this install or an earlier one, which may have used another
# XDG_DATA_HOME, in the home folder or not: one of ours runs $bin_dest, also
# after an edit (an environment variable before it, say). A package's
# (/usr/bin/nebulakeys) or another program's is left alone.
ours() {
    local line
    [[ "${1##*/}" == nebulakeys.desktop ]] || return 1
    if [[ ! -f "$1" ]]; then
        # Gone, so there is nothing to protect: ours if one of ours went there.
        [[ "$1" == "$desktop" || "$1" == "$earlier_desktop" || "$1" == "$sess_home"/*/applications/nebulakeys.desktop ]]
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
    pgrep -u "$sess_uid" -x -f "$pattern"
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
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$1" || return 1
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$2" || return 1
}

slot_matches() {
    local im enabled
    im="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key InputMethod)" || return 1
    enabled="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)" || return 1
    [[ "$im" == "$1" && "$enabled" == "$2" ]]
}

# Point KWin's virtual keyboard at NebulaKeys, and have KWin start the new
# binary. KWin reads its config when told it changed, so of several writes
# made with no pause it may see only the last: the setting it already runs,
# and it keeps the old copy running. So quit the running copy, turn the
# setting off, give KWin a moment, turn it back on, and check that NebulaKeys
# runs. Return 1 when startup is unverified, 2 on a settings failure.
take_slot() {
    local try
    run_as_user "$bin_dest" --quit 2>/dev/null || true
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
    run_as_user env XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key "$1" --default @inherited@
}

# Notify KWin of the old values, then remove only the entries that had
# been inherited. As in release_slot, --delete would mask the defaults.
restore_slot() {
    local file="$config_dir/kwinrc" im enabled
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$current_im" || true
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$old_enabled" || true
    if [[ -f "$file" ]]; then
        if [[ "$old_user_im" == @inherited@ ]]; then
            run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;}' "$file" || return 1
        fi
        if [[ "$old_user_enabled" == @inherited@ ]]; then
            run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^VirtualKeyboardEnabled[=[]/d;}' "$file" || return 1
        fi
    fi
    im="$(user_setting InputMethod)" || return 1
    enabled="$(user_setting VirtualKeyboardEnabled)" || return 1
    [[ "$im" == "$old_user_im" && "$enabled" == "$old_user_enabled" ]] || return 1
    slot_matches "$current_im" "$old_enabled"
}

# The settings page's plugin files, wherever the last build put them.
kcm_files() { find "$kcm_prefix" -name 'kcm_nebulakeys*' 2>/dev/null; }
kcm_plugin() { find "$kcm_prefix" -name 'kcm_nebulakeys.so' -print -quit 2>/dev/null; }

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
    if [[ -x "$here/nebulakeys" ]]; then
        bin="$here/nebulakeys"
    else
        (cd "$here" && run_as_user cargo build --release)
        bin="$here/target/release/nebulakeys"
    fi
    if ! err="$(run_as_user "$bin" --help 2>&1 >/dev/null)"; then
        echo "install: $bin does not run on this system:" >&2
        echo "${err:-(no error message)}" >&2
        echo "Nothing was changed." >&2
        if [[ "$err" == *"cannot open shared object file"* ]]; then
            # A library it needs isn't installed (libxkbcommon, normally there with Plasma).
            lib="$(sed -n 's/.*: \([^:]*\): cannot open shared object file.*/\1/p' <<< "$err" | head -1)"
            echo "Install ${lib:-the missing library} with your package manager, then run this again." >&2
        else
            echo "Build NebulaKeys from source instead:" >&2
            echo "  https://github.com/GraphicHealer/NebulaKeys#from-source" >&2
        fi
        exit 1
    fi
fi

current_im="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# What the user chose themselves: a distro default (Fedora sets Plasma's own
# keyboard in /usr/share/kde-settings) is not a choice, so it may be replaced.
user_im="$(run_as_user env XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# Decided now, while their desktop files are still there to check.
current_ours=false user_ours=false
if ours "$current_im"; then current_ours=true; fi
if ours "$user_im"; then user_ours=true; fi

if $uninstall; then
    # Hand the input method back first, so KWin doesn't restart NebulaKeys.
    # Only if the slot is ours: another input method stays as it is.
    if $current_ours; then
        release_slot
        as_target rm -f "$current_im"
    fi
    if [[ -x "$bin_dest" ]]; then
        run_as_user "$bin_dest" --quit 2>/dev/null || true
    fi
    for path in "$desktop" "$earlier_desktop"; do
        if ours "$path"; then as_target rm -f "$path"; fi
    done
    if ours "$autostart"; then run_as_user rm -f "$autostart"; fi
    as_target rm -f "$bin_dest" "$data_dir/words.txt" "$data_dir/next.txt"
    for layout in "$here"/layouts/*.txt; do as_target rm -f "$data_dir/layouts/$(basename "$layout")"; done
    as_target rmdir --ignore-fail-on-non-empty "$data_dir/layouts" 2>/dev/null || true
    for icon in "$here"/assets/emoji/*.svg; do as_target rm -f "$data_dir/emoji/$(basename "$icon")"; done
    as_target rm -f "$data_dir/emoji/NOTICE.txt"
    as_target rmdir --ignore-fail-on-non-empty "$data_dir/emoji" 2>/dev/null || true
    as_target rmdir --ignore-fail-on-non-empty "$data_dir" 2>/dev/null || true
    kcm_files | while read -r f; do as_target rm -f "$f"; done
    if $system; then
        remove_udev
        if helper="$(login_helper)"; then
            "${as_root[@]}" "$helper" off 2>/dev/null || true
        else
            "${as_root[@]}" rm -f /etc/systemd/user/plasma-login-kwin_wayland.service.d/nebulakeys.conf /var/lib/nebulakeys/login-screen
        fi
        as_target rm -f "$sys_root/usr/local/libexec/nebulakeys-login-screen" \
            "$sys_root/usr/local/share/polkit-1/actions/com.graphichealer.NebulaKeys.policy"
    else
        run_as_user rm -f "$env_script"
        if [[ -e "$rules" ]]; then
            echo "The uinput rule stays; to remove it: $0 --system --uninstall"
        fi
    fi
    echo "Uninstalled."
    echo "Kept your settings and learned words; to delete them too:"
    printf '  rm -r %q %q\n' "$config_dir/nebulakeys" "$data_home/nebulakeys"
    exit 0
fi

as_target install -Dm 0755 "$bin" "$bin_dest"
as_target install -Dm 0644 "$here/data/words.txt" "$data_dir/words.txt"
as_target install -Dm 0644 "$here/data/next.txt" "$data_dir/next.txt"
for layout in "$here"/layouts/*.txt; do
    [ -e "$layout" ] || continue
    as_target install -Dm 0644 "$layout" "$data_dir/layouts/$(basename "$layout")"
done
as_target rm -f "$data_dir/layouts/emoji.txt" # superseded by the scrollable emoji pane
as_target rm -f "$data_dir"/layouts/emoji-*-*.txt # old paged layout files
for icon in "$here"/assets/emoji/*.svg "$here"/assets/emoji/NOTICE.txt; do
    [ -e "$icon" ] || continue
    as_target install -Dm 0644 "$icon" "$data_dir/emoji/$(basename "$icon")"
done
desktop_src="$(mktemp)"
chmod 0644 "$desktop_src"
cat > "$desktop_src" <<DESKTOP
[Desktop Entry]
Type=Application
Name=NebulaKeys
Comment=On-screen keyboard for mouse and touch
Exec=$bin_dest --show
Icon=input-keyboard-virtual
Categories=Utility;Accessibility;
X-KDE-Wayland-VirtualKeyboard=true
X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input
DESKTOP
as_target install -Dm 0644 "$desktop_src" "$desktop"
rm -f "$desktop_src"
if $system; then
    # The login-screen toggle's privileged helper + its polkit action.
    # The action pins the helper path pkexec may run, so rewrite it for
    # the /usr/local prefix.
    as_target install -Dm 0755 "$here/install/nebulakeys-login-screen" "$sys_root/usr/local/libexec/nebulakeys-login-screen"
    sed 's|/usr/libexec/nebulakeys-login-screen|/usr/local/libexec/nebulakeys-login-screen|' \
        "$here/install/com.graphichealer.NebulaKeys.policy" |
        as_target install -Dm 0644 /dev/stdin "$sys_root/usr/local/share/polkit-1/actions/com.graphichealer.NebulaKeys.policy"
    # On a real system install the greeter gets NebulaKeys out of the
    # box — we have root here, so no pkexec round-trip. The helper
    # records the old --inputmethod so 'off' (or uninstall) restores
    # the packaged default. Skipped under a staged sysroot; non-fatal
    # where Plasma Login Manager isn't installed (SDDM systems).
    if [ -z "$sys_root" ]; then
        if "${as_root[@]}" /usr/local/libexec/nebulakeys-login-screen on 2>/dev/null; then
            echo "Login screen: enabled (off in Settings → Advanced, or '$0 --login-screen --uninstall')."
        else
            echo "Login screen: no Plasma Login Manager greeter found — skipped."
        fi
    fi
fi

if [[ "$use_slot" == auto ]]; then
    if [[ -z "$user_im" ]] || $user_ours; then
        use_slot=true
    else
        use_slot=false
    fi
fi

if $use_slot; then
    old_enabled="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
    old_user_im="$(user_setting InputMethod)"
    old_user_enabled="$(user_setting VirtualKeyboardEnabled)"
    if take_slot; then
        echo "Installed. NebulaKeys is running and selected as KWin's virtual keyboard."
    elif [[ $? == 1 ]]; then
        echo "Installed and configured, but couldn't confirm the new NebulaKeys is running."
        echo "Log out and back in, then check About in the NebulaKeys tray menu."
    else
        echo "install: couldn't set NebulaKeys as KWin's virtual keyboard." >&2
        # Retain the old desktop file and autostart entry on failure.
        if ! restore_slot; then
            echo "Couldn't restore the previous settings. Check System Settings > Keyboard > Virtual Keyboard." >&2
        fi
        exit 1
    fi
    run_as_user rm -f "$autostart"
    echo "To switch back, use System Settings > Keyboard > Virtual Keyboard."
else
    if $current_ours; then
        # --no-input-method on a system where the slot was ours: free it.
        release_slot
    fi
    run_as_user install -Dm 0644 "$desktop" "$autostart"
    # Restart a running copy so the new binary is used.
    run_as_user "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do pgrep -u "$sess_uid" -x nebulakeys >/dev/null || break; sleep 0.1; done
    run_as_user setsid -f "$bin_dest" --show >/dev/null 2>&1 < /dev/null
    echo "Installed. NebulaKeys now starts when you log in."
    if [[ -n "$user_im" ]] && ! $user_ours; then
        echo "KWin's virtual keyboard is set to $(basename "$user_im" .desktop), so NebulaKeys left it alone."
    fi
    echo "Without the virtual keyboard slot, NebulaKeys types everything as key presses,"
    echo "and it can't tell password fields from others, so it doesn't learn from your typing."
    echo "To use the slot, choose NebulaKeys in System Settings > Keyboard > Virtual Keyboard."
fi

# A desktop file from an earlier install somewhere else: this one replaces it.
for other in "$earlier_desktop" "$current_im"; do
    # Different spellings (a trailing slash in XDG_DATA_HOME or a
    # symlinked directory) can name the file we just installed.
    if [[ "$other" != "$desktop" && ! "$other" -ef "$desktop" ]] && ours "$other"; then
        run_as_user rm -f "$other"
    fi
done

# System-wide installs also get the uinput permission rule. It is only needed
# when KWin doesn't offer fake input (it does for its own virtual keyboard),
# but it costs nothing and covers the autostart fallback.
if $system; then
    install_udev
fi

# The System Settings page is C++/QML. Build and install it when cmake and
# the KDE development packages are here; skip it quietly when they aren't.
if $build_kcm && [[ -f "$here/kcm/CMakeLists.txt" ]] && command -v cmake > /dev/null 2>&1; then
    kcm_build="$(mktemp -d)"
    if cmake -S "$here/kcm" -B "$kcm_build" -DCMAKE_BUILD_TYPE=Release "-DCMAKE_INSTALL_PREFIX=$kcm_prefix" > "$kcm_build/out" 2>&1 \
        && cmake --build "$kcm_build" >> "$kcm_build/out" 2>&1 \
        && as_target cmake --install "$kcm_build" >> "$kcm_build/out" 2>&1; then
        echo "Installed the System Settings page (Settings > Keyboard > NebulaKeys)."
        if ! $system; then
            # Plasma looks for KCM plugins on QT_PLUGIN_PATH: point it at the
            # per-user prefix with an env script, picked up at the next login.
            plugin="$(kcm_plugin)"
            if [[ -n "$plugin" ]]; then
                plugins_root="${plugin%/plasma/kcms/systemsettings/*}"
                script="$(mktemp)"
                chmod 0644 "$script"
                printf 'export QT_PLUGIN_PATH="%s${QT_PLUGIN_PATH:+:$QT_PLUGIN_PATH}"\n' "$plugins_root" > "$script"
                run_as_user install -Dm 0644 "$script" "$env_script"
                rm -f "$script"
                echo "Log out and back in for the page to appear."
            fi
        fi
    else
        echo "The System Settings page was skipped:" >&2
        tail -5 "$kcm_build/out" >&2 || true
        echo "It needs cmake, a C++ compiler, extra-cmake-modules and the KF6/Qt6 development packages." >&2
    fi
    rm -rf "$kcm_build"
fi
