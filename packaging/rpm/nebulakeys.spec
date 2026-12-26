Name:           nebulakeys
Version:        0.7.7
Release:        1%{?dist}
Summary:        On-screen keyboard for KDE Plasma on Wayland, for touch and mouse
License:        MIT AND CC-BY-SA-4.0 AND CC-BY-2.0
URL:            https://github.com/GraphicHealer/NebulaKeys
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust >= 1.89
BuildRequires:  libxkbcommon-devel
BuildRequires:  cmake
BuildRequires:  gcc-c++
BuildRequires:  extra-cmake-modules
BuildRequires:  qt6-qtbase-devel
BuildRequires:  qt6-qtdeclarative-devel
BuildRequires:  kf6-kcmutils-devel
BuildRequires:  kf6-kcoreaddons-devel
BuildRequires:  kf6-kconfig-devel
BuildRequires:  kf6-ki18n-devel

# NebulaKeys only runs under KDE: hard-require the desktop itself.
Requires:       plasma-workspace
Requires:       kwin
Requires:       libxkbcommon
Requires:       libwayland-client
Requires:       fontconfig
# The settings page and its helpers live in the same package.
Requires:       qt6-qtbase
Requires:       kf6-kcmutils

%description
A small, fast on-screen keyboard for KDE Plasma on Wayland — built for
touch screens and thumb typing, works with a mouse too. It registers as
KWin's virtual keyboard, opens when a text field is touched, and types
through Wayland's input-method protocol: floating, docked and split
modes, next-word suggestions that learn from what you type, an emoji
picker, clipboard history, and a settings page in System Settings.

%prep
%autosetup -n %{name}-%{version}

%build
export CARGO_TARGET_DIR=target
cargo build --release --locked
pushd kcm
%cmake
%cmake_build
popd

%install
install -Dm0755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
install -Dm0644 data/words.txt %{buildroot}%{_datadir}/%{name}/words.txt
install -Dm0644 data/next.txt %{buildroot}%{_datadir}/%{name}/next.txt
install -Dm0644 assets/emoji/*.svg -t %{buildroot}%{_datadir}/%{name}/emoji/
install -Dm0644 assets/emoji/NOTICE.txt %{buildroot}%{_datadir}/%{name}/emoji/NOTICE.txt
install -Dm0644 /dev/stdin %{buildroot}%{_datadir}/applications/%{name}.desktop <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=NebulaKeys
Comment=On-screen keyboard for mouse and touch
Exec=%{_bindir}/nebulakeys --show
Icon=input-keyboard-virtual
Categories=Utility;Accessibility;
X-KDE-Wayland-VirtualKeyboard=true
X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input
DESKTOP
# The KCM lands via its own install rules.
pushd kcm
DESTDIR=%{buildroot} %cmake_install
popd
# The login-screen helper, its polkit action and the drop-in template.
install -Dm0755 install/nebulakeys-login-screen %{buildroot}%{_libexecdir}/nebulakeys-login-screen
install -Dm0644 install/com.graphichealer.NebulaKeys.policy %{buildroot}%{_datadir}/polkit-1/actions/com.graphichealer.NebulaKeys.policy
install -Dm0644 install/plasma-login-nebulakeys.conf %{buildroot}%{_datadir}/%{name}/plasma-login-nebulakeys.conf
install -Dm0644 install/70-nebulakeys-uinput.rules %{buildroot}%{_udevrulesdir}/70-nebulakeys-uinput.rules
install -Dm0644 packaging/nebulakeys.metainfo.xml %{buildroot}%{_metainfodir}/com.graphichealer.NebulaKeys.metainfo.xml

%check
export CARGO_TARGET_DIR=target
cargo test --release --locked

%post
# First install only (an upgrade must not undo a deliberate disable):
# the greeter gets NebulaKeys out of the box. The helper keeps the old
# --inputmethod so %preun restores the packaged default.
if [ "$1" = "1" ]; then
    %{_libexecdir}/nebulakeys-login-screen on 2>/dev/null || true
fi

%preun
if [ "$1" = "0" ]; then
    # The login-screen drop-in is written at install/runtime — remove
    # it so the greeter never execs a binary that is gone.
    rm -f /etc/systemd/user/plasma-login-kwin_wayland.service.d/nebulakeys.conf /var/lib/nebulakeys/login-screen
    rmdir --ignore-fail-on-non-empty /etc/systemd/user/plasma-login-kwin_wayland.service.d /var/lib/nebulakeys 2>/dev/null || true
    # Hand the virtual-keyboard slot back to the packaged default in
    # any home still pointing at ours — before killing daemons, since
    # KWin respawns the keyboard from a stale slot and would restart
    # the removed binary.
    for file in /home/*/.config/kwinrc; do
        [ -f "$file" ] || continue
        grep -q '^InputMethod.*nebulakeys\.desktop' "$file" || continue
        user="$(stat -c %U "$file")"
        empty="$(runuser -u "$user" -- mktemp -d)"
        im="$(runuser -u "$user" -- env XDG_CONFIG_HOME="$empty" \
            kreadconfig6 --file kwinrc --group Wayland --key InputMethod 2>/dev/null)"
        rm -rf "$empty"
        [ -n "$im" ] || im=/usr/share/applications/org.kde.plasma.keyboard.desktop
        runuser -u "$user" -- \
            kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$im" \
            2>/dev/null || true
        # --notify's apply is asynchronous — a kill inside that window
        # respawns from the stale slot. reconfigure makes KWin re-read
        # kwinrc now, so nothing can respawn the removed binary.
        uid="$(id -u "$user")"
        runuser -u "$user" -- env XDG_RUNTIME_DIR="/run/user/$uid" \
            busctl --user call org.kde.KWin /KWin org.kde.KWin reconfigure \
            2>/dev/null || true
    done
    # Stop daemons still running the removed binary (deleted data
    # files leave a half-working keyboard). KWin respawns the virtual
    # keyboard on death, and only stops once it applies the restored
    # slot — respawns lag a second, so keep killing until a couple of
    # quiet seconds pass with nothing left.
    sleep 1
    quiet=0
    for i in $(seq 1 20); do
        if pgrep -x nebulakeys >/dev/null; then
            pkill -x nebulakeys
            quiet=0
        else
            quiet=$((quiet+1))
            [ "$quiet" -ge 4 ] && break
        fi
        sleep 0.5
    done
fi

%files
%{_bindir}/%{name}
%{_libexecdir}/nebulakeys-login-screen
%{_datadir}/%{name}/
%{_datadir}/applications/%{name}.desktop
%{_datadir}/applications/kcm_nebulakeys.desktop
%{_datadir}/polkit-1/actions/com.graphichealer.NebulaKeys.policy
%{_datadir}/metainfo/com.graphichealer.NebulaKeys.metainfo.xml
%{_udevrulesdir}/70-nebulakeys-uinput.rules
%{_libdir}/qt6/plugins/plasma/kcms/systemsettings/kcm_nebulakeys.so
%license LICENSE
%doc README.md

%changelog
* Wed Dec 24 2025 GraphicHealer
- First packaged release.
