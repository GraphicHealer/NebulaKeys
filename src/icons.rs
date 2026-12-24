//! Session icon-theme lookups for key labels (the Super key's launcher
//! logo, media-row glyphs). Freedesktop search via `freedesktop-icons`,
//! SVG raster via `resvg` onto the same tiny-skia version we draw with.

use resvg::usvg;
use std::collections::HashMap;
use tiny_skia::Pixmap;

/// A name→rendered-pixmap cache. Lookups miss once and stay missed — a
/// theme without an icon doesn't get re-searched every frame.
pub struct Icons {
    theme: Option<String>,
    cache: HashMap<(String, u32), Option<Pixmap>>,
    /// Color-emoji SVGs by their twemoji-style codepoint name.
    emoji: HashMap<(String, u32), Option<Pixmap>>,
    /// The panel's configured launcher icons, read once.
    launcher: Option<Vec<String>>,
}

impl Icons {
    pub fn new() -> Self {
        // kdeglobals names the Plasma icon theme; GTK's setting is a fair
        // second guess (it tracks the session theme). Both can give a
        // display name ("Breeze Dark") but the lookup keys themes by
        // directory — resolve to a real theme dir, breeze as the default.
        let theme = kde_icon_theme().or_else(freedesktop_icons::default_theme_gtk).and_then(|n| theme_dir(&n)).or(Some("breeze".to_string()));
        Self { theme, cache: HashMap::new(), emoji: HashMap::new(), launcher: None }
    }

    /// The named icon rastered at `px` square — the session's icon theme,
    /// falling back through the spec's hierarchy to hicolor.
    pub fn pixmap(&mut self, name: &str, px: u32) -> Option<&Pixmap> {
        if px == 0 {
            return None;
        }
        self.cache
            .entry((name.to_string(), px))
            .or_insert_with(|| render(name, px, self.theme.as_deref()))
            .as_ref()
    }

    /// The session's launcher logo for the Super key — what Kickoff's
    /// button shows, so the key reads as "the start-menu key".
    pub fn super_logo(&mut self, px: u32) -> Option<Pixmap> {
        // The launcher applets' configured `icon=` first — a distro's or
        // user's pick — then the theme's start-here names.
        let configured = self.launcher.get_or_insert_with(launcher_icons).clone();
        for name in configured.iter().map(String::as_str).chain(["start-here-kde", "start-here", "distributor-logo", "kde", "plasma"]) {
            if let Some(icon) = self.pixmap(name, px) {
                return Some(icon.clone());
            }
        }
        None
    }

    /// The first of `names` the theme carries, rastered at `px` — a media
    /// key's icon candidates tried in order.
    pub fn any(&mut self, names: &[&str], px: u32) -> Option<&Pixmap> {
        for name in names {
            if self.pixmap(name, px).is_some() {
                return self.pixmap(name, px);
            }
        }
        None
    }

    /// `label` as a color emoji, rastered at `px` square, from an SVG in
    /// `emoji/` under the data dir — the fonts only draw it monochrome.
    /// A label with no shipped asset misses once and stays missed.
    pub fn emoji(&mut self, label: &str, px: u32) -> Option<&Pixmap> {
        if px == 0 {
            return None;
        }
        self.emoji.entry((label.to_string(), px)).or_insert_with(|| render_emoji(label, px)).as_ref()
    }
}

/// `label`'s emoji asset name: every codepoint verbatim, lowercase hex
/// joined by `-` (❤️ → `2764-fe0f`). Twemoji's own convention strips
/// variation selectors inconsistently, so the assets are renamed to this
/// at ship time and the lookup never guesses.
pub fn emoji_name(label: &str) -> String {
    label.chars().map(|ch| format!("{:x}", ch as u32)).collect::<Vec<_>>().join("-")
}

/// `emoji/<name>.svg` under the data dir (user copy wins), rastered at
/// `px`. The emoji pane ships these; other labels just miss.
fn render_emoji(label: &str, px: u32) -> Option<Pixmap> {
    let name = emoji_name(label);
    if name.is_empty() {
        return None;
    }
    let file = format!("emoji/{name}.svg");
    for dir in [crate::config::data_dir(), crate::config::system_data_dir()] {
        let data = std::fs::read(dir.join(&file));
        let Ok(data) = data else { continue };
        let tree = usvg::Tree::from_data(&data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
        let size = tree.size().to_int_size();
        let scale = px as f32 / size.width().max(size.height()) as f32;
        let mut pixmap = Pixmap::new(px, px)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        return Some(pixmap);
    }
    None
}

/// A theme's directory name for a possibly-display name: try the name
/// verbatim and its dashed/lowercased spellings against the icon dirs.
fn theme_dir(name: &str) -> Option<String> {
    let variants = [name.to_string(), name.to_lowercase(), name.to_lowercase().replace(' ', "-"), name.to_lowercase().replace(' ', "_")];
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/icons"),
        std::path::PathBuf::from("/usr/local/share/icons"),
        std::path::PathBuf::from("/usr/share/pixmaps"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        dirs.push(home.join(".local/share/icons"));
        dirs.push(home.join(".icons"));
    }
    for dir in &dirs {
        for variant in &variants {
            if dir.join(variant).join("index.theme").exists() {
                return Some(variant.clone());
            }
        }
    }
    None
}

/// The [Icons] Theme= line from kdeglobals, if the user picked one;
/// otherwise the spec search still finds hicolor/breeze by inheritance.
fn kde_icon_theme() -> Option<String> {
    let path = std::env::var("HOME").ok().map(|home| format!("{home}/.config/kdeglobals"))?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_icons = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_icons = line == "[Icons]";
        } else if in_icons && let Some(theme) = line.strip_prefix("Theme=") {
            return Some(theme.trim().to_string());
        }
    }
    None
}

/// The launcher applets' configured icons: `icon=` under each
/// `[Containments][…][Applets][…][Configuration][General]` whose applet
/// plugin is a launcher. Kickoff accepts a theme name or an image path.
fn launcher_icons() -> Vec<String> {
    const PLUGINS: [&str; 4] = [
        "org.kde.plasma.kickoff",
        "org.kde.plasma.kickerdash",
        "org.kde.plasma.kicker",
        "org.kde.plasma.kickofflegacy",
    ];
    let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(std::path::PathBuf::from(home).join(".config/plasma-org.kde.plasma.desktop-appletsrc")) else {
        return Vec::new();
    };
    let mut section = "";
    let mut launchers = Vec::new();
    let mut icons = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some(plugin) = line.strip_prefix("plugin=") {
            if PLUGINS.contains(&plugin.trim()) {
                launchers.push(section.to_string());
            }
        } else if let Some(icon) = line.strip_prefix("icon=")
            && launchers.iter().any(|g| section == format!("{g}[Configuration][General]"))
        {
            icons.push(icon.trim().to_string());
        }
    }
    icons
}

fn render(name: &str, px: u32, theme: Option<&str>) -> Option<Pixmap> {
    // A launcher icon can be a custom image path, not a theme name.
    let path = if name.contains('/') {
        std::path::PathBuf::from(name)
    } else {
        let mut lookup = freedesktop_icons::lookup(name).with_size(px as u16).with_cache().force_svg();
        if let Some(theme) = theme {
            lookup = lookup.with_theme(theme);
        }
        lookup.find()?
    };
    let data = std::fs::read(&path).ok()?;
    // The lookup prefers SVG but may land on a PNG — usvg can't read
    // those, so decode and scale the raster instead.
    if path.extension() == Some("svg".as_ref()) {
        let tree = usvg::Tree::from_data(&data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
        let size = tree.size().to_int_size();
        let scale = px as f32 / size.width().max(size.height()) as f32;
        let mut pixmap = Pixmap::new(px, px)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        Some(pixmap)
    } else {
        let src = Pixmap::decode_png(&data).ok()?;
        let scale = px as f32 / src.width().max(src.height()) as f32;
        let mut pixmap = Pixmap::new(px, px)?;
        pixmap.as_mut().draw_pixmap(
            0,
            0,
            src.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::from_scale(scale, scale),
            None,
        );
        Some(pixmap)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_clipboard_icon_resolves() {
        // The strip's clipboard key needs at least one of its theme
        // names to render, else it falls back to the drawn icon.
        let mut icons = super::Icons::new();
        assert!(icons.any(&["klipper-symbolic", "edit-paste-symbolic", "klipper", "edit-paste"], 24).is_some());
    }
}
