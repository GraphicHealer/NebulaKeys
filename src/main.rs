//! NebulaKeys: a small on-screen keyboard for KDE Plasma (Wayland), for mouse and touch.

mod altcodes;
mod app;
mod config;
mod feedback;
mod icons;
mod ipc;
mod kde;
mod keymap;
mod keys;
mod layout;
mod login;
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
    /// Clear learned words and pairs, in memory and on disk.
    ForgetLearned,
    /// The screen was locked (true) or unlocked (false).
    ScreenLocked(bool),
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
    /// `supports_text` is KWin's activeClientSupportsTextInput: an Activate
    /// arriving while it's false is an explicit request — the tray's Input
    /// Method toggle or forceActivate — not a field focus.
    WillShowOnActive {
        serial: u64,
        show: Option<bool>,
        supports_text: Option<bool>,
    },
    /// Klipper's clipboard contents changed (empty: nothing pasteable).
    Clipboard(String),
    /// The recent clipboard items, for the strip button's picker.
    ClipboardMenu(Vec<String>),
    /// Re-read the config file and apply it (--reload, the settings page).
    Reload,
    /// Run the first-run tour on demand (--tutorial, the settings
    /// page's Replay button).
    Tutorial,
    /// kglobalacceld's answer for `mask`+each key: the global shortcuts an
    /// armed modifier's corner hints name, as (key code, friendly name).
    Shortcuts {
        mask: i32,
        hints: Vec<(u16, String)>,
    },
}

const USAGE: &str = "Usage: nebulakeys [--toggle | --show | --hide | --reload | --forget | --tutorial | --quit | --login-screen-status | --version]\n\
With no option, starts the keyboard (or shows it if already running).";

/// NebulaKeys only runs under KDE: a manual launch anywhere else is a
/// mistake worth stopping. KWin-spawned launches prove themselves
/// (WAYLAND_SOCKET), and NK_IGNORE_DESKTOP=1 is the escape hatch.
fn kde_session() -> bool {
    if std::env::var_os("NK_IGNORE_DESKTOP").is_some() {
        return true;
    }
    let kde = |var: &str| {
        std::env::var_os(var).is_some_and(|v| v.to_string_lossy().to_lowercase().split(':').any(|p| matches!(p.trim(), "kde" | "plasma")))
    };
    kde("XDG_CURRENT_DESKTOP") || std::env::var_os("KDE_FULL_SESSION").is_some() || kde("DESKTOP_SESSION")
}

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
        Some("--tutorial") => Some("tutorial"),
        // Internal: KWin spawns us with this (or NK_GREETER=1) as the
        // login screen's keyboard.
        Some("--greeter") => None,
        Some("--login-screen-status") => {
            let status = login::status();
            println!("{}", status.as_str());
            std::process::exit(if status == login::Status::Enabled { 0 } else { 1 });
        }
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
    if !config::greeter() && !kde_session() {
        eprintln!("nebulakeys: NebulaKeys only runs on KDE Plasma on Wayland.");
        eprintln!("Set NK_IGNORE_DESKTOP=1 to try anyway.");
        std::process::exit(2);
    }
    let force_visible = matches!(command, Some("show" | "toggle"));
    if !app::run(app::Mode::Keyboard { force_visible }) {
        std::process::exit(1);
    }
}

// glibc 2.35 re-versioned the libm `hypot` symbols: a binary built on a newer
// glibc asks for `hypot@GLIBC_2.35`, which glibc 2.34 systems (AlmaLinux 9)
// can't run. Defining them here binds every caller — ours and our crates'
// (kurbo, tiny-skia) — to this copy, so the release tarball keeps working
// on glibc 2.34. install/package.sh checks this.
#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    hypot_impl(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn hypotf(x: f32, y: f32) -> f32 {
    hypot_impl(x as f64, y as f64) as f32
}

/// Overflow-safe euclidean distance: `hi * sqrt(1 + (lo/hi)^2)`.
fn hypot_impl(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
    if hi == 0.0 {
        return 0.0;
    }
    let r = lo / hi;
    hi * (1.0 + r * r).sqrt()
}
