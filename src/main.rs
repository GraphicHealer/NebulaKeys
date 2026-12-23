//! NebulaKeys: a small on-screen keyboard for KDE Plasma (Wayland), for mouse and touch.

mod app;
mod config;
mod feedback;
mod icons;
mod ipc;
mod altcodes;
mod kde;
mod keymap;
mod keys;
mod layout;
mod modifiers;
mod predict;
mod render;
mod sink;
mod theme;
mod tray;
mod typing;
mod uinput;

pub enum Msg {
    Toggle,
    Show,
    Hide,
    Quit,
    Suggestions(bool),
    /// Record typed words and pairs to rank suggestions.
    Learning(bool),
    /// Clear learned words and pairs, in memory and on disk.
    ForgetLearned,
    FunctionRow(bool),
    AutoShow(bool),
    /// With auto-show: only while KDE is in tablet mode.
    AutoShowTabletOnly(bool),
    /// The screen was locked (true) or unlocked (false).
    ScreenLocked(bool),
    Theme(config::ThemeChoice),
    /// The desktop switched between dark (true) and light (false).
    SystemDark(bool),
    /// The desktop's KDE colour scheme changed (None: not available).
    SystemColors(Option<theme::Palette>),
    Group(u32),
    /// The tray menu is opening: drop the keyboard below it.
    TrayMenuOpened,
    /// KDE's tablet mode changed (KWin TabletModeManager).
    TabletMode(bool),
    /// KWin's VirtualKeyboard state: `mode` (0 never, 1 non-mouse input,
    /// 2 any input) and whether KWin asked for the keyboard to show.
    VkbState {
        mode: i32,
        visible: bool,
    },
    /// KWin's answer to willShowOnActive() for one field focus; `serial`
    /// matches the Activate it was asked for. `None`: it couldn't be asked.
    WillShowOnActive {
        serial: u64,
        show: Option<bool>,
    },
    /// Klipper's clipboard contents changed (empty: nothing pasteable).
    Clipboard(String),
    /// The recent clipboard items, for the strip button's picker.
    ClipboardMenu(Vec<String>),
    /// Re-read the config file and apply it (--reload, the settings page).
    Reload,
    /// kglobalacceld's answer for `mask`+each key: the global shortcuts an
    /// armed modifier's corner hints name, as (key code, friendly name).
    Shortcuts {
        mask: i32,
        hints: Vec<(u16, String)>,
    },
}

const USAGE: &str = "Usage: nebulakeys [--toggle | --show | --hide | --reload | --forget | --tutorial | --quit | --version]\n\
With no option, starts the keyboard (or shows it if already running).";

fn main() {
    let arg = std::env::args().nth(1);
    let command = match arg.as_deref() {
        None => None,
        Some("--toggle") => Some("toggle"),
        Some("--show") => Some("show"),
        Some("--hide") => Some("hide"),
        Some("--quit") => Some("quit"),
        Some("--reload") => Some("reload"),
        Some("--forget") => Some("forget"),
        // Step 6's tour: sends the command; the listener ignores it
        // until Msg::Tutorial exists — an inert placeholder for now.
        Some("--tutorial") => Some("tutorial"),
        Some("--render-png") => {
            // Hidden: draw the keyboard (default settings) to a PNG, e.g. for the README.
            let mut args = std::env::args().skip(2);
            let Some(path) = args.next() else {
                eprintln!("usage: nebulakeys --render-png FILE [dark|light|system-colors] [typed-word]");
                std::process::exit(2);
            };
            let theme = args.next().and_then(|t| config::ThemeChoice::parse(&t)).unwrap_or(config::ThemeChoice::Dark);
            let word = args.next().unwrap_or_default();
            std::process::exit(if app::render_png(&path, theme, &word) { 0 } else { 1 });
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        Some("-V" | "--version") => {
            println!("nebulakeys {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(other) => {
            eprintln!("nebulakeys: unknown option {other}\n{USAGE}");
            std::process::exit(2);
        }
    };

    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        // Launched by KWin as the input method: take over from any manual
        // instance, and follow the saved visibility rather than --show.
        ipc::quit_and_wait(std::time::Duration::from_secs(2));
        let ok = app::run(app::Mode::Keyboard { force_visible: false });
        std::process::exit(if ok { 0 } else { 1 });
    }

    if let Some(command) = command {
        match ipc::send(command) {
            Ok(true) => return,
            _ if command == "toggle" || command == "show" => {} // not running: start it
            _ => {
                eprintln!("NebulaKeys is not running");
                std::process::exit(1);
            }
        }
    } else if matches!(ipc::send("show"), Ok(true)) {
        return;
    }

    // Not running yet. --show and --toggle both ask for the keyboard, so both
    // open it; with no option, it starts as it was left.
    let force_visible = matches!(command, Some("show" | "toggle"));
    if !app::run(app::Mode::Keyboard { force_visible }) {
        std::process::exit(1);
    }
}
