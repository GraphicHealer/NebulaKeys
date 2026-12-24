//! ~/.config/nebulakeys/config: simple `key = value` lines.

use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Dark,
    Light,
    /// Use the desktop's KDE colour scheme (dark/light by preference without one).
    SystemColors,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::SystemColors];

    pub fn name(self) -> &'static str {
        match self {
            ThemeChoice::Dark => "dark",
            ThemeChoice::Light => "light",
            ThemeChoice::SystemColors => "system-colors",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        // "system" was the light/dark-following theme, removed in 0.2.7. The
        // colour scheme theme also follows the desktop, so it takes its place.
        if value == "system" {
            return Some(ThemeChoice::SystemColors);
        }
        Self::ALL.into_iter().find(|t| t.name() == value)
    }
}

/// What a tap on a modifier does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModifierTap {
    /// Samsung-style: tap cycles off → one-shot → locked (Shift: caps) → off;
    /// long-press/right-click sends the modifier alone.
    #[default]
    Toggle,
    /// A tap sends the modifier alone (or turns a live one off);
    /// long-press/right-click cycles one-shot → locked → off.
    Classic,
}

impl ModifierTap {
    pub fn name(self) -> &'static str {
        match self {
            ModifierTap::Toggle => "toggle",
            ModifierTap::Classic => "classic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [ModifierTap::Toggle, ModifierTap::Classic].into_iter().find(|t| t.name() == value)
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    /// The key area's width on an unsplit docked panel — `full` ignores it.
    pub dock_width: u32,
    /// The centred key area's horizontal nudge on the dock (from the move
    /// grip's sideways drag), remembered.
    pub dock_x: i32,
    /// `centered` keeps the key area `dock_width` wide inside the dock;
    /// `full` stretches it across the whole output.
    pub dock_layout: String,
    pub height: u32,
    pub opacity: f32,
    pub suggestions: bool,
    /// Learn from typing to rank suggestions (only while suggestions are on).
    pub learning: bool,
    pub function_row: bool,
    /// Show when a text field gets focus, and hide again when it loses it.
    pub auto_show: bool,
    /// With auto_show: only while KDE is in tablet mode.
    pub auto_show_tablet_only: bool,
    pub theme: ThemeChoice,
    pub start_visible: bool,
    /// What a tap on a modifier does (see `ModifierTap`).
    pub modifier_tap: ModifierTap,
    /// Touch & hold alternates: keys get a corner hint naming the first
    /// long-press alternate not already on the board.
    pub hold_alternates: bool,
    /// `hold_alternates` also hints at glyphs the board already shows
    /// (the number row's digits and symbols), leading the popup with
    /// them. Off, hints only point at what a tap can't reach.
    pub symbol_hints: bool,
    /// The ?123 key and its symbols pane.
    pub symbols_enabled: bool,
    /// A bubble that shows the pressed key's glyph floating above it.
    pub key_preview: bool,
    /// An arrow's hold opens its nav-key popup (Home/End/PgUp/PgDn).
    /// Off: arrows repeat instead — Alt+arrow reaches nav either way.
    pub arrow_nav: bool,
    /// Which symbols preset the ?123 pane shows (default/programming/cmd),
    /// or a `layouts/<name>.txt` of the user's own.
    pub symbols_preset: String,
    /// `fn` shows F1–F12; `media` shows the `function_row_keys` list.
    pub function_row_mode: String,
    /// Evdev key names (comma or space separated, `KEY_` prefix optional)
    /// that fill the `media` function row.
    pub function_row_keys: String,
    /// Numpad/email/URL panes come up on matching input fields.
    pub adaptive_layouts: bool,
    /// Rows split into left and right thumb clusters (a docked layout).
    pub split: bool,
    /// The thumb clusters' gap in split mode, in key units.
    pub split_gap: f32,
    /// `floating` is a movable overlay; `docked` is a bottom panel KWin
    /// manages, like the lock-screen keyboard.
    pub mode: String,
    /// Shift one-shots at a field's start and after a sentence's ". ".
    pub auto_caps: bool,
    /// A second space right after a word types ". " instead.
    pub double_space_period: bool,
    /// Alt + digits stacks a Windows-style altcode (ANSI page with a
    /// leading zero, OEM page without, the Unicode point past 255).
    pub altcodes: bool,
    /// A long press on "." opens a punctuation cluster.
    pub punct_hold: bool,
    /// Holding the spacebar and sliding moves the text cursor.
    pub spacebar_cursor: bool,
    /// Milliseconds a key is held before it repeats.
    pub key_repeat_delay: u64,
    /// Milliseconds between repeats of a held key.
    pub key_repeat_interval: u64,
    /// Sliding left on Backspace deletes a word (Ctrl+Backspace).
    pub backspace_swipe: bool,
    /// A click plays on each key press.
    pub key_sound: bool,
    /// The click's volume, 0-100.
    pub key_sound_volume: u32,
    /// A rumble plays on each key press.
    pub key_vibrate: bool,
    /// The rumble's length in milliseconds.
    pub key_vibrate_ms: u32,
    /// The modifiers a tap cycles (names, space or comma separated); a tap
    /// on the rest sends the modifier alone.
    pub tap_modifiers: String,
    /// Milliseconds Shift's second tap has to engage caps, before it turns off.
    pub caps_double_tap_ms: u64,
    /// Pixels a finger must slide before a swipe gesture registers.
    pub swipe_deadzone: u32,
    /// Pixels of left-slide on Backspace per deleted word.
    pub backspace_swipe_distance: u32,
    /// Sliding on the spacebar moves the cursor faster the farther it goes.
    pub spacebar_accel: bool,
    /// How much the spacebar slide accelerates, 0-10.
    pub spacebar_accel_level: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            x: 45,
            y: 45,
            width: 936,
            dock_width: 936,
            dock_x: 0,
            dock_layout: "centered".to_string(),
            height: 343,
            opacity: 0.88,
            suggestions: true,
            learning: true,
            function_row: false,
            auto_show: false,
            auto_show_tablet_only: true,
            theme: ThemeChoice::Dark,
            // Shown on first run; after that, it starts as it was left.
            start_visible: true,
            modifier_tap: ModifierTap::Toggle,
            hold_alternates: false,
            symbol_hints: false,
            symbols_enabled: true,
            key_preview: true,
            arrow_nav: true,
            symbols_preset: "default".to_string(),
            function_row_mode: "media".to_string(),
            function_row_keys: crate::layout::MEDIA_ROW_DEFAULT.to_string(),
            adaptive_layouts: true,
            split: false,
            split_gap: crate::layout::SPLIT_GAP,
            mode: "floating".to_string(),
            auto_caps: true,
            double_space_period: true,
            altcodes: true,
            punct_hold: true,
            spacebar_cursor: true,
            key_repeat_delay: 400,
            key_repeat_interval: 100,
            backspace_swipe: true,
            key_sound: false,
            key_sound_volume: 50,
            key_vibrate: false,
            key_vibrate_ms: 20,
            tap_modifiers: "shift ctrl alt".to_string(),
            caps_double_tap_ms: 300,
            swipe_deadzone: 12,
            backspace_swipe_distance: 48,
            spacebar_accel: true,
            spacebar_accel_level: 3,
        }
    }
}

/// An XDG base directory: `value` if it is an absolute path, else
/// `default` under `home`. The spec says to ignore an empty or relative
/// value, as the installer does; an empty one used to mean the working
/// directory, where there is no word list.
fn xdg_dir(value: Option<std::ffi::OsString>, home: Option<std::ffi::OsString>, default: &str) -> PathBuf {
    value.map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(default))
}

fn xdg_config_home() -> PathBuf {
    xdg_dir(std::env::var_os("XDG_CONFIG_HOME"), std::env::var_os("HOME"), ".config")
}

fn xdg_data_home() -> PathBuf {
    xdg_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"), ".local/share")
}

pub fn config_dir() -> PathBuf {
    xdg_config_home().join("nebulakeys")
}

pub fn data_dir() -> PathBuf {
    xdg_data_home().join("nebulakeys")
}

/// True when running as the login screen's keyboard: `--greeter` or
/// `NK_GREETER=1` (the systemd drop-in sets it). Greeter mode reads
/// `/etc/nebulakeys/config`, ignores the user config, and writes
/// nothing — typing on a login screen is never recorded.
pub fn greeter() -> bool {
    static GREETER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *GREETER.get_or_init(|| {
        std::env::var_os("NK_GREETER").is_some() || std::env::args().any(|arg| arg == "--greeter")
    })
}

/// Where system installs put shared files (words, layouts): install.sh
/// uses the /usr/local prefix, distribution packages /usr.
pub fn system_data_dirs() -> [PathBuf; 2] {
    [PathBuf::from("/usr/local/share/nebulakeys"), PathBuf::from("/usr/share/nebulakeys")]
}

/// Write via a temporary file and rename, so a crash or kill mid-write never
/// leaves a truncated file behind.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

impl Config {
    fn path() -> PathBuf {
        // The greeter has no per-user config: it reads admin defaults.
        if greeter() {
            return PathBuf::from("/etc/nebulakeys/config");
        }
        config_dir().join("config")
    }

    pub fn load() -> Self {
        let mut config = Config::default();
        let Ok(text) = fs::read_to_string(Self::path()) else {
            return config;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "x" => config.x = value.parse().unwrap_or(config.x),
                "y" => config.y = value.parse().unwrap_or(config.y),
                "width" => config.width = value.parse().unwrap_or(config.width),
                "dock_width" => config.dock_width = value.parse().unwrap_or(config.dock_width),
                "dock_x" => config.dock_x = value.parse().unwrap_or(config.dock_x),
                "dock_layout" => config.dock_layout = value.to_string(),
                "height" => config.height = value.parse().unwrap_or(config.height),
                "opacity" => config.opacity = value.parse::<f32>().unwrap_or(config.opacity).clamp(0.3, 1.0),
                "suggestions" => config.suggestions = value == "true",
                "learning" => config.learning = value == "true",
                "function_row" => config.function_row = value == "true",
                "auto_show" => config.auto_show = value == "true",
                "auto_show_tablet_only" => config.auto_show_tablet_only = value == "true",
                "theme" => config.theme = ThemeChoice::parse(value).unwrap_or(config.theme),
                "start_visible" => config.start_visible = value == "true",
                "modifier_tap" => config.modifier_tap = ModifierTap::parse(value).unwrap_or(config.modifier_tap),
                "hold_alternates" | "hold_for_symbols" => config.hold_alternates = value == "true",
                "symbol_hints" => config.symbol_hints = value == "true",
                "symbols_enabled" => config.symbols_enabled = value == "true",
                "key_preview" => config.key_preview = value == "true",
                "arrow_nav" => config.arrow_nav = value == "true",
                "symbols_preset" => config.symbols_preset = value.to_string(),
                "function_row_mode" => config.function_row_mode = value.to_string(),
                "function_row_keys" => config.function_row_keys = value.to_string(),
                "adaptive_layouts" => config.adaptive_layouts = value == "true",
                "split" => config.split = value == "true",
                "split_gap" => config.split_gap = value.parse::<f32>().unwrap_or(config.split_gap).clamp(0.0, 8.0),
                "mode" => config.mode = value.to_string(),
                "auto_caps" => config.auto_caps = value == "true",
                "double_space_period" => config.double_space_period = value == "true",
                "altcodes" => config.altcodes = value == "true",
                "punct_hold" => config.punct_hold = value == "true",
                "spacebar_cursor" => config.spacebar_cursor = value == "true",
                "key_repeat_delay" => config.key_repeat_delay = value.parse().unwrap_or(config.key_repeat_delay),
                "key_repeat_interval" => config.key_repeat_interval = value.parse().unwrap_or(config.key_repeat_interval),
                "backspace_swipe" => config.backspace_swipe = value == "true",
                "key_sound" => config.key_sound = value == "true",
                "key_sound_volume" => config.key_sound_volume = value.parse().unwrap_or(config.key_sound_volume),
                "key_vibrate" => config.key_vibrate = value == "true",
                "key_vibrate_ms" => config.key_vibrate_ms = value.parse().unwrap_or(config.key_vibrate_ms),
                "tap_modifiers" => config.tap_modifiers = value.to_string(),
                "caps_double_tap_ms" => config.caps_double_tap_ms = value.parse().unwrap_or(config.caps_double_tap_ms),
                "swipe_deadzone" => config.swipe_deadzone = value.parse().unwrap_or(config.swipe_deadzone),
                "backspace_swipe_distance" => config.backspace_swipe_distance = value.parse().unwrap_or(config.backspace_swipe_distance),
                "spacebar_accel" => config.spacebar_accel = value == "true",
                "spacebar_accel_level" => config.spacebar_accel_level = value.parse::<u32>().unwrap_or(config.spacebar_accel_level).min(10),
                _ => {}
            }
        }
        // A login screen never learns from what gets typed on it.
        if greeter() {
            config.learning = false;
        }
        config
    }

    pub fn save(&self) {
        if greeter() {
            return;
        }
        let _ = fs::create_dir_all(config_dir());
        let text = format!(
            "x = {}\ny = {}\nwidth = {}\ndock_width = {}\ndock_x = {}\nheight = {}\nopacity = {}\nsuggestions = {}\nlearning = {}\nfunction_row = {}\nauto_show = {}\nauto_show_tablet_only = {}\ntheme = {}\nstart_visible = {}\nmodifier_tap = {}\nhold_alternates = {}\nsymbol_hints = {}\nsymbols_enabled = {}\nkey_preview = {}\narrow_nav = {}\nsymbols_preset = {}\nauto_caps = {}\ndouble_space_period = {}\npunct_hold = {}
altcodes = {}\nspacebar_cursor = {}\nkey_repeat_delay = {}\nkey_repeat_interval = {}\nbackspace_swipe = {}\nkey_sound = {}\nkey_sound_volume = {}\nkey_vibrate = {}\nkey_vibrate_ms = {}\ntap_modifiers = {}\ncaps_double_tap_ms = {}\nswipe_deadzone = {}\nbackspace_swipe_distance = {}\nspacebar_accel = {}\nspacebar_accel_level = {}\nfunction_row_mode = {}\nfunction_row_keys = {}\nadaptive_layouts = {}\nsplit = {}\nsplit_gap = {}\nmode = {}\ndock_layout = {}\n",
            self.x,
            self.y,
            self.width,
            self.dock_width,
            self.dock_x,
            self.height,
            self.opacity,
            self.suggestions,
            self.learning,
            self.function_row,
            self.auto_show,
            self.auto_show_tablet_only,
            self.theme.name(),
            self.start_visible,
            self.modifier_tap.name(),
            self.hold_alternates,
            self.symbol_hints,
            self.symbols_enabled,
            self.key_preview,
            self.arrow_nav,
            self.symbols_preset,
            self.auto_caps,
            self.double_space_period,
            self.punct_hold,
            self.altcodes,
            self.spacebar_cursor,
            self.key_repeat_delay,
            self.key_repeat_interval,
            self.backspace_swipe,
            self.key_sound,
            self.key_sound_volume,
            self.key_vibrate,
            self.key_vibrate_ms,
            self.tap_modifiers,
            self.caps_double_tap_ms,
            self.swipe_deadzone,
            self.backspace_swipe_distance,
            self.spacebar_accel,
            self.spacebar_accel_level,
            self.function_row_mode,
            self.function_row_keys,
            self.adaptive_layouts,
            self.split,
            self.split_gap,
            self.mode,
            self.dock_layout,
        );
        if let Err(err) = write_atomic(&Self::path(), &text) {
            eprintln!("nebulakeys: could not save config: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_or_relative_xdg_dir_is_ignored() {
        let home = Some("/home/me".into());
        let dir = |value: Option<&str>| xdg_dir(value.map(Into::into), home.clone(), ".local/share");
        assert_eq!(dir(Some("/data")), PathBuf::from("/data"));
        for value in [None, Some(""), Some("data"), Some("./data")] {
            assert_eq!(dir(value), PathBuf::from("/home/me/.local/share"), "{value:?}");
        }
    }
}
