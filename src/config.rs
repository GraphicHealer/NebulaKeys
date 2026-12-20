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

#[derive(Clone, Debug)]
pub struct Config {
    pub x: i32,
    pub y: i32,
    pub width: u32,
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
}

impl Default for Config {
    fn default() -> Self {
        Config {
            x: 45,
            y: 45,
            width: 936,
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

/// Write via a temporary file and rename, so a crash or kill mid-write never
/// leaves a truncated file behind.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

impl Config {
    fn path() -> PathBuf {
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
                "height" => config.height = value.parse().unwrap_or(config.height),
                "opacity" => config.opacity = value.parse::<f32>().unwrap_or(config.opacity).clamp(0.3, 1.0),
                "suggestions" => config.suggestions = value == "true",
                "learning" => config.learning = value == "true",
                "function_row" => config.function_row = value == "true",
                "auto_show" => config.auto_show = value == "true",
                "auto_show_tablet_only" => config.auto_show_tablet_only = value == "true",
                "theme" => config.theme = ThemeChoice::parse(value).unwrap_or(config.theme),
                "start_visible" => config.start_visible = value == "true",
                _ => {}
            }
        }
        config
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(config_dir());
        let text = format!(
            "x = {}\ny = {}\nwidth = {}\nheight = {}\nopacity = {}\nsuggestions = {}\nlearning = {}\nfunction_row = {}\nauto_show = {}\nauto_show_tablet_only = {}\ntheme = {}\nstart_visible = {}\n",
            self.x,
            self.y,
            self.width,
            self.height,
            self.opacity,
            self.suggestions,
            self.learning,
            self.function_row,
            self.auto_show,
            self.auto_show_tablet_only,
            self.theme.name(),
            self.start_visible
        );
        if let Err(err) = write_atomic(&Self::path(), &text) {
            eprintln!("nebulakeys: could not save config: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nebulakeys-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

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
