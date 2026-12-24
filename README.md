# NebulaKeys

A small, fast on-screen keyboard for **KDE Plasma on Wayland**, written in Rust.

**Website:** [github.com/GraphicHealer/NebulaKeys](https://github.com/GraphicHealer/NebulaKeys/), with a short guide for new users: what it needs, how to install it, and how to use it.

It is built for **touch screens** — split the board and type with two thumbs — and works just as well with a **mouse**. Touch support is the newer of the two, so feedback from touch screen users is welcome: please [open an issue](../../issues).

It is a fork of [PointKeys](https://github.com/dlnkd/pointkeys) by dlnkd, with deeper Plasma integration and a Samsung-style touch layout. PointKeys was inspired by [vboard](https://github.com/archisman-panigrahi/vboard), but is a separate program.

> **AI disclosure:** most of the code was written by AI coding assistants. Designed and tested by humans.

![NebulaKeys typing "Can you play some music?" with a mouse: words are clicked from the suggestion strip when offered, and typed for a letter or two when not](docs/demo.gif)

## Features

- **Light on resources:** about 50 MB of memory, a 5 MB binary, and no CPU use when idle. It uses no GUI toolkit: it talks to Wayland directly and draws with tiny-skia and fontdue.
- **A floating panel** you can place anywhere — or a **docked panel** along the bottom, and either one **split** in two for thumb typing. Hold the move grip to switch modes with a slide. A floating panel stays on top, never takes focus from your app, and needs no window rules.
- **Two ways to send keys:**
  - When a text field has focus, text goes through KWin's **input method** (`zwp_input_method_v1`), if NebulaKeys is KWin's virtual keyboard (see [What the install does](#what-the-install-does)). This way it can type any character, whatever your layout.
  - Shortcuts (Ctrl, Alt or Super + a key), Enter, Backspace, Tab, Esc and the arrow keys are sent as **key presses**, like a real keyboard's. So is all typing in apps that don't support text input, such as games and XWayland apps. Key presses go through KWin's fake-input protocol, so no special permissions are needed. On other compositors they go through `/dev/uinput` instead.
- **Follows your system layout.** Key labels come from your current XKB keymap, and they change when you switch layouts in KDE. Dead keys and AltGr work. Layouts that need the extra key left of Z (`< >` on German and French keyboards) get it. Layouts that use right Alt as AltGr get an AltGr key.
- **Adapts to the field.** A number field gets a phone-style number pad, an email field `@` and `.` keys beside Space, a URL field `/` and `.com` (needs NebulaKeys in KWin's virtual keyboard slot).
- **Wide space bar.** Leaving out the right Ctrl and right Super keys makes more room for Space. ↑ is directly above ↓, with right Shift next to it. The resize grip is in the bottom-right corner and × is in the top-right corner.
- **Word suggestions,** ranked by how common the word is and by what you type. They fill the strip from the middle out, and a suggestion keeps its place while you keep typing, so it doesn't move away from the pointer.
- **Next-word suggestions.** After a word and a space, it shows words that often come next, such as "to", "many" and "much" after "how". It also learns which words you type after which. If none of them is the word you want, start typing it: completions that often follow the previous word come first.
- Only dictionary words are learned, and only in text fields that tell NebulaKeys what kind of field they are and what text is in them, once that text shows the word. So nothing is learned in a password field, or in a terminal, where a password at a `sudo` or `ssh` prompt looks like any other text. That needs NebulaKeys to be KWin's virtual keyboard: without it, nothing is learned. Nothing is learned on the lock screen either, or with **Suggest words as I type** off. Turn off **Learn from my typing** in the settings (Typing tab) for suggestions from the built-in dictionary only: nothing new is learned, and what was learned is kept but not used. **Forget learned words** clears it.
- **Smart typing:** the first letter of a sentence is capitalized for you, and a double space types `.` and starts the next word with a capital.
- **Emoji picker** — tap ☺ in the strip. The categories are on the left, and your recently used come first.
- **Clipboard:** tap 📋 in the strip for a picker of your recent copies — tap one to paste it. Hold 📋 to open the System Clipboard. After you copy, the strip also shows a chip with the text for a minute; tap it to paste.
- **More panes:** `123` latches a number pad for any field, `?123` opens a symbols pane (default, programming and shell-command presets), and the top row can be F1–F12 or a media-keys row you edit yourself.
- **Gestures:** slide on Space to move the text cursor, swipe left on ⌫ to delete a word, and hold an arrow for Home, End, PgUp or PgDn. Hold a letter for its alternates — accents, or a symbol — with a corner hint at the one you get when you just let go.
- **Alt codes,** the Windows way: with Alt armed, tap digits — a leading `0` reads the ANSI page, a bare code the OEM page, and `+` starts a Unicode hex code. The character appears in the strip as you type the digits.
- **Click and vibration feedback** for key presses (off by default).
- **Themes:** dark, light, and **Match system theme**, which uses your KDE color scheme and changes with it.
- **A settings page** in System Settings → Keyboard → NebulaKeys, with everything above — and a **Replay tutorial** button for the first-run tour.
- **A tray icon** (show or hide, Settings…, About, Quit). You can also bind `--toggle`, `--show`, `--hide` and `--quit` to keyboard shortcuts.

## Themes

The default is dark:

![NebulaKeys, default dark theme](docs/screenshot.png)

Choose another under **Theme** in the settings (General tab). **Match system theme** uses your KDE color scheme and changes when you switch schemes.

<table>
<tr>
<td><img src="docs/theme-light.png" alt="Light theme"><br>Light</td>
<td><img src="docs/theme-breeze-dark.png" alt="Match system theme with the Breeze Dark color scheme"><br>Match system theme: Breeze Dark</td>
</tr>
</table>

## How to use it

The first time NebulaKeys runs it opens with a short tour of the unusual bits. You can replay it any time with **Replay tutorial** in the settings (General tab) or `nebulakeys --tutorial`.

**On a touch screen,** tap to click and slide a finger to drag. There is no right-click: to type a capital with one finger, tap Shift to arm it, then tap the letter — or hold Shift with one thumb and type the letters with the other. Two thumbs can overlap: start the next tap before lifting the other thumb. While a finger rests on a key, another one can't hide, move or resize the keyboard by accident. For thumb typing, hold the ✛ grip and slide to **split** — the two halves sit under your thumbs.

### Typing

| To do this | Do this |
|---|---|
| Type a key | Tap it or left-click it. |
| Type a shifted character | Arm Shift first (tap it), hold it with another finger, or right-click the key. Or long-press the key and slide up to its cell. |
| Use two fingers on a touch screen | Hold Ctrl with one finger. Tap A and then C with the other to select all and copy. Lift the finger on Ctrl to stop using it. |
| Use a modifier (Shift, Ctrl, Alt) | **Tap** it to arm it for the next key: tap Shift, then click A, to get a capital A. Tap it **again quickly** to lock it (it shows a bright ring), or slowly to turn it off. Tap while locked to turn it off. For a held chord — like Shift with a thumb — just hold it; **right-click** fires it on its own (on Shift, right-click locks caps). |
| Use a modifier that fires (Super, AltGr) | **Tap** it to send it alone, as you would press the real key: tapping Super opens the launcher. **Hold** it to arm it for the next key instead, hold again to lock it, tap to turn it off. (`fn` has no key of its own — a tap always arms it.) This split — taps cycle Shift, Ctrl and Alt; the rest fire — is the **Tap to switch** list in the settings (Typing tab); **Hold to switch (classic)** makes every modifier arm on hold and fire on tap. |
| Accept a suggestion | Click it. It types the rest of the word and a space. If you then type `.` `,` `!` `?` `;` or `:`, the space is removed: you get "hello." and not "hello .". |
| Undo a misclick on the number row | The number row is right below the suggestions. If you hit a number or symbol key instead of a suggestion, press Backspace right after it: the suggestions come back, for the word you were typing or for the next word. |
| Accept a next word | After a word and a space, click one of the words in the strip. It types the word and a space, like a suggestion. Punctuation, Enter or Backspace clears the strip. |
| Type an alt code | Arm or lock Alt, then tap digits: `Alt`+`1` types ☺ (the OEM page), `Alt`+`0`+`1`+`7`+`6` types ° (the ANSI page). `Alt`+`+` opens a hex run for any Unicode point — the strip shows the character as you type. Any non-digit key commits it. |
| Type a letter's accents | Long-press the letter and slide up to the one you want — letting go on the key types the letter itself. The corner hint names the suggested pick when **Hint at touch & hold alternates** is on (Typing tab); symbols already on the board aren't in the popup unless **Hint at symbols already on the board** is too. |

### Panes and the clipboard

| To do this | Do this |
|---|---|
| Type emoji | Tap ☺ in the strip. The categories are on the left, 🕘 holds your recently used, and the grid scrolls. Tap ☺ or `ABC` to return. |
| Paste something you copied | Tap 📋 in the strip for a picker of recent copies, and tap one to paste it. **Hold** 📋 to open the System Clipboard instead. Right after you copy, the strip's centre slot shows the text for a minute — tap it to paste it right away. |
| Type numbers | Tap `123` in the strip to pin the number pad; tap `123` or `abc` again to let go. Number fields get the pad automatically. |
| Type symbols | Tap `?123` (left of A). Which pane it opens — default, programming or shell commands — is a setting (Keys tab). |
| Use the top row | It's a media-keys row by default — edit the keys in the settings (Keys tab) or switch it to F1–F12 there. Turn the row off to give the letters the room back. |

### Gestures

| To do this | Do this |
|---|---|
| Move the text cursor | Hold Space and slide left or right. The slide speeds up as it gets longer. |
| Delete a word | Hold ⌫ and slide left — each full slide deletes a word. |
| Send Home, End, PgUp or PgDn | Hold an arrow key. The corner label on the arrows names them. |
| Type punctuation fast | Hold `.` and slide to `,` `;` `:` `!` `?` `'` `…`; letting go on the key types the period. |

### The board

| To do this | Do this |
|---|---|
| Move the keyboard | Drag the ✛ grip in the strip. **Hold** it for the mode menu: slide to floating, floating split, docked or docked split, and let go. |
| Resize the keyboard | Drag the arrow grip in the bottom-right corner. The top-left corner stays in place, and keys may stretch from half to one-and-a-half times square. To resize freely, drag the grip with the right mouse button. |
| Hide the keyboard | Click `×` (top-right corner), use the tray icon, or run `nebulakeys --toggle`. |
| Use another monitor | The keyboard opens on the monitor with the pointer, and can't be dragged to another one. Hide it, move the pointer to the other monitor, and show it again. |
| Open it when a text field is touched | Turn on **Show the keyboard when a text field is touched** in the settings (General tab, off by default). The keyboard opens when a text field gets focus and closes when you leave it — unless you opened it yourself, in which case it stays open. This needs NebulaKeys to be KWin's virtual keyboard, and works in apps that support Wayland text input (most KDE, Qt and GTK apps, and Firefox), not in X11 apps. |
| Unlock the screen | Click **Virtual Keyboard** at the bottom left of the lock screen, or touch the password field: NebulaKeys opens below it. This needs NebulaKeys to be KWin's virtual keyboard. On Plasma 6.6 the button opens no on-screen keyboard at all (Plasma's own neither), so touch the password field there; the button works on Plasma 6.8. It doesn't appear on the login screen, which runs as a different user. |

### Settings

Everything else — theme, opacity, docked layout, adaptive panes, the top row, symbols presets, key previews, smart typing, modifier taps, hold-alternates, gesture toggles, click sound and vibration, and the timing knobs — is in **System Settings → Keyboard → NebulaKeys**, also reachable from the tray's **Settings…**. The five tabs are General (layout and behavior), Keys, Typing, Gestures & Feedback, and Advanced.

Settings are saved in `~/.config/nebulakeys/config`: position, size, mode, opacity, suggestions, learning, the top row, adaptive panes, smart typing, gesture toggles, theme, and whether the keyboard was showing. If it was showing when you logged out, it shows again at login. It always shows the first time it runs.

What it learns is saved in `~/.local/share/nebulakeys` (or `$XDG_DATA_HOME/nebulakeys`): words you type in `learned.txt`, and pairs of words in `learned_next.txt`.

If a monitor change leaves the keyboard off the screen, it moves back onto the screen, and gets smaller if needed.

## Installing

You need **KDE Plasma 6 in a Wayland session** (the default since Plasma 6.0). To check, open System Settings → About this System, or run `kinfo` in a terminal: **KDE Plasma Version** should start with 6, and **Graphics Platform** should say Wayland.

Tested on Fedora 45 (KDE Plasma Desktop), openSUSE Tumbleweed, Arch Linux, Kubuntu 26.04 and Bazzite (KDE, in Desktop Mode), and on the Steam Deck in desktop mode (SteamOS 3.9, with the touch screen), with Plasma 6.6 to 6.8. Other distributions with Plasma 6 on Wayland should work too. Plasma 5 (for example Kubuntu 24.04) is not supported.

### From a release (recommended)

This works on any x86_64 distribution with Plasma 6 on Wayland, including Arch, Bazzite and SteamOS, apart from musl-based ones such as Alpine. It needs no Rust and no root: everything goes in your home folder.

1. Download `nebulakeys-0.6.0-x86_64-linux.tar.gz` from the [latest release](../../releases/latest). If there's a newer version, use its name in the commands below.
2. Unpack it, and run the installer in the unpacked folder:

```sh
cd ~/Downloads
tar xzf nebulakeys-0.6.0-x86_64-linux.tar.gz
cd nebulakeys-0.6.0-x86_64-linux
./install/install.sh   # asks: this user (~/.local) or system-wide (/usr/local)
                       # --user or --system skips the question
```

The binary needs glibc 2.34 or newer, which every distribution with Plasma 6 has, except musl-based ones such as Alpine: [build from source](#from-source) there.

### Updating a per-user install

Download and unpack the new release (or update your checkout), then run its `install.sh`. Your settings and learned words stay. **About** in the tray menu shows the version that is running, and `~/.local/bin/nebulakeys --version` the one that is installed. If the installer couldn't confirm that the new version is running, log out and back in. If it couldn't set NebulaKeys as KWin's virtual keyboard, check **System Settings → Keyboard → Virtual Keyboard**, then run it again.

### From source

Building needs Rust 1.89 or newer, a C compiler (Rust uses it to link the program), `pkg-config` and the xkbcommon development package:

```sh
sudo dnf install git cargo pkgconf-pkg-config libxkbcommon-devel     # Fedora
sudo apt install git cargo pkg-config libxkbcommon-dev               # Ubuntu / Debian
sudo zypper install git cargo gcc pkgconf-pkg-config libxkbcommon-devel   # openSUSE
sudo pacman -S --needed git rust base-devel libxkbcommon            # Arch
```

Debian 13's packaged Rust (1.85) is too old. A newer one is in `trixie-backports`, or you can install Rust with [rustup](https://rustup.rs).

Then run `./install/install.sh` in the source folder. It builds the program first.

### What the install does

`install.sh` copies the program and its word lists to `~/.local` (or, with `--system`, to `/usr/local`), and installs `nebulakeys.desktop`, which asks KWin for its fake-input protocol. It doesn't change your keyboard layout or how your real keyboard types.

When cmake and the KDE development packages are there, it also builds the **NebulaKeys** page for System Settings → Keyboard (skip it with `--no-kcm`). For a per-user install that needs cmake, a C++ compiler, `extra-cmake-modules` and the KF6/Qt6 development packages, then a log out and back in before the page appears. The page uses the `kirigami-addons` QML module, which comes with Plasma 6; if the page shows up blank, install your distribution's `kirigami-addons` package. A `--system` install also adds the udev rule below.

KWin has one **virtual keyboard** slot (System Settings → Keyboard → Virtual Keyboard). On-screen keyboards use it, and so do input methods such as Fcitx5 and IBus. NebulaKeys works best in that slot, but it doesn't need it:

- **If the slot is empty** (None), still has your distribution's default, or already has NebulaKeys, `install.sh` puts NebulaKeys there. KWin then starts NebulaKeys when you log in and restarts it if it crashes. After `nebulakeys --quit`, it stays closed until you log out and back in.
- **If you chose something else for the slot**, such as Fcitx5 or Maliit, `install.sh` leaves it alone. NebulaKeys then starts at login from `~/.config/autostart` and types everything as key presses.
- To keep the slot free even when it's empty, run `./install/install.sh --no-input-method`.

What you lose without the slot: NebulaKeys can't tell a password field from any other, so it doesn't learn from your typing at all. It also can't tell when you move to another text field, so a suggestion can carry over from the last one, it can't open by itself when you select a text field, and it can't appear on the lock screen (your distribution's own on-screen keyboard can, if it's in the slot). Everything else works the same.

You can change this later in System Settings → Keyboard → Virtual Keyboard: choose NebulaKeys to put it in the slot, or choose something else to give the slot back. If you give it back, run `install.sh` again so that NebulaKeys still starts at login.

#### Only if key presses don't work

If KWin doesn't give NebulaKeys its fake-input protocol (on another compositor, for example), NebulaKeys uses `/dev/uinput`, which needs a udev rule. NebulaKeys shows a notification when this is the case: letters still type, but Enter, Backspace, Tab, Esc, the arrow keys and shortcuts don't. A `--system` install adds the rule already; to add just the rule:

```sh
./install/install.sh --udev   # lets your user use /dev/uinput; asks sudo where needed
```

The keys work right away, without logging out.

### Arch Linux package (optional)

The release works on Arch too. If you'd rather have pacman track the files, `packaging/arch/` has a PKGBUILD that builds the latest release and installs it system-wide:

```sh
sudo pacman -S --needed git base-devel
git clone https://github.com/GraphicHealer/NebulaKeys
cd nebulakeys/packaging/arch
makepkg -si
```

Then choose NebulaKeys in System Settings → Keyboard → Virtual Keyboard. To remove it, run `sudo pacman -R nebulakeys`.

### Uninstalling

```sh
./install/install.sh --uninstall          # stops and removes NebulaKeys; empties the virtual keyboard slot if NebulaKeys was in it
./install/install.sh --system --uninstall # removes a system-wide install, including the udev rule
./install/install.sh --udev --uninstall   # removes just the udev rule
```

Your settings and learned words are kept. To remove them too, delete `~/.config/nebulakeys` and `~/.local/share/nebulakeys`.

## Layout of the code

| File | What it does |
|---|---|
| `src/main.rs` | Command-line options; passes commands to a running instance; starts the app |
| `src/app.rs` | Wayland setup, pointer input, moving and resizing, key repeat, drawing — including the panes, the clipboard picker, the mode switcher and the first-run tour. Passes the output of `typing.rs` to `sink.rs` |
| `src/sink.rs` | Decides where output goes: the input method when a text field has focus, key presses otherwise. Includes the fallbacks for apps that silently drop or ignore input-method requests |
| `src/typing.rs` | Decides what a click types: modifiers, Caps Lock, the current and previous word, accepted suggestions, alt codes, and what gets learned. It has no Wayland code, so it can be tested directly |
| `src/altcodes.rs` | The Alt + digits character tables: the ANSI page (Windows-1252), the OEM page (CP437), and Unicode past 255 |
| `src/keymap.rs` | The current XKB keymap: key labels, which keystrokes type a character, dead keys, and whether the layout needs the extra key left of Z |
| `src/layout.rs` | The key grid: the top row and the other rows, with the extra key and AltGr when needed; 15 units wide. Also where each key, suggestion and grip is on the panel, the suggestion strip's centre-out sizing, and the sizes for resizing |
| `src/modifiers.rs` | Armed and locked modifiers (changed by long-press or right-click) |
| `src/predict.rs` | Word suggestions ranked by frequency, next-word suggestions, and learning |
| `src/render.rs` | Rounded rectangles, icons, glyph cache |
| `src/icons.rs` | Icon-theme lookups for key labels (the Super key's launcher logo, media-row glyphs) via `freedesktop-icons` and `resvg` |
| `src/theme.rs` | The dark and light colors, and the Match system theme option, made from the KDE color scheme. If a scheme puts keys too close to the panel color or makes text hard to read, it adjusts them |
| `src/feedback.rs` | Click sound and vibration on key press |
| `src/keys.rs` | Sends key presses through KWin's fake-input protocol, or through `uinput.rs` if KWin doesn't offer it |
| `src/uinput.rs` | Virtual keyboard device through `/dev/uinput`. If it can't be opened, it tries again when a key needs it |
| `src/tray.rs` | Tray icon and menu; About dialog (with kdialog) |
| `src/kde.rs` | Follows KDE's keyboard layout, light or dark setting, and color scheme; watches the clipboard; asks KWin to relaunch it as the input method when started without the protocol; sends notifications |
| `src/ipc.rs` | Socket that makes sure only one copy runs, and handles `--toggle`, `--show`, `--hide`, `--reload`, `--forget`, `--tutorial`, `--quit` |
| `src/config.rs` | Settings file |
| `layouts/` | The extra panes as key lists: numpad, symbols presets, email, URL, emoji categories |
| `assets/emoji/` | Twemoji SVG artwork for the emoji picker |
| `data/words.txt` | Word list with frequencies, for suggestions |
| `data/next.txt` | Up to five common next words for each word |
| `tools/build_next.py` | Builds `data/next.txt` from Tatoeba's English sentences |
| `packaging/arch/` | PKGBUILD for Arch Linux (system-wide install with pacman) |
| `install/` | `install.sh` (installs and registers with KWin), the optional uinput udev rule, and `package.sh` (builds the release tarball) |
| `kcm/` | The System Settings page (C++/QML, built by `install.sh` when the KDE development packages are there) |

`nebulakeys --render-png FILE [dark|light|system-colors] [typed-word]` draws the keyboard with default settings to a PNG file. `docs/screenshot.png` was made with `--render-png docs/screenshot.png dark hel`, and the `docs/theme-*.png` images the same way with `light` or `system-colors` (with that color scheme active). `NK_TOUR_STEP=N` renders the tour's card N instead. The other `docs/*.png` images are screenshots of the running keyboard.

`cargo test` types every character through real XKB layouts and checks the result: US, US-International, German (with and without dead keys), French, Swedish, Russian, and setups with more than one layout, each with Caps Lock on and off. It also checks which layouts get the extra key left of Z. Finally, it simulates clicks through `src/typing.rs` on real layouts: Shift and Shift lock, Caps Lock, Ctrl shortcuts, AltGr, Backspace, dead keys, suggestions, next words, and what gets learned.

The tests need the XKB layout data and libX11's compose tables, which a desktop with Plasma already has (on Debian and Ubuntu: `xkb-data` and `libx11-data`).

`python3 tests/smoke.py` clicks and touches the built program (`cargo build --release` first) on a small simulated Wayland display, and checks the text, key presses and learned words that come out. The simulated text fields can report late or in steps, as Firefox does. It needs no desktop and uses a temporary home folder.

`bash tests/installer.sh` tests `install/install.sh` in a temporary home folder, with stand-ins for KDE's config tools, so it doesn't change your desktop. It covers a first install, an upgrade, uninstalling, a slot that holds the distribution's default or another input method, `--no-input-method`, `--system` and `--udev` installs into a staging root, a custom `XDG_DATA_HOME`, and a binary that doesn't run or doesn't build.

GitHub Actions runs the tests on Rust 1.89 (the minimum) and on stable, with Clippy, `cargo fmt --check` and the installer tests (`.github/workflows/ci.yml`).

## Credits

- `data/words.txt` comes from [FrequencyWords](https://github.com/hermitdave/FrequencyWords) by Hermit Dave (the English 50k list, made from OpenSubtitles). It is licensed **[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)**. It was filtered against the Hunspell en_US dictionary, and common contractions were added. Slurs were taken out, so they're never suggested or learned. You can still type them.
- `data/next.txt` was made from the English sentences of [Tatoeba](https://tatoeba.org), licensed **[CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/deed.en)**. It lists the words that most often come after each word. Proper nouns were left out (Tatoeba uses "Tom" and "Mary" in many sentences), except days, months and languages. `tools/build_next.py` rebuilds it from the [download](https://tatoeba.org/en/downloads).
- `assets/emoji/` is [Twemoji](https://github.com/jdecked/twemoji), licensed **[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)**. Copyright Twitter, Inc. and other contributors.
- Inspired by [vboard](https://github.com/archisman-panigrahi/vboard) by mdev588 and Archisman Panigrahi. No code from it is used.

## License

The code is © 2026 GraphicHealer and dlnkd, licensed under the [MIT License](LICENSE). The data files keep their own licenses: `data/words.txt` is [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), `data/next.txt` is [CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/deed.en), and `assets/emoji/` is [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (see Credits).
