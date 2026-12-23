//! Colour palettes: the built-in dark and light themes, and one made from the
//! desktop's KDE colour scheme (the "Match system theme" option).

use std::collections::HashMap;

use crate::render::Rgba;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Rgba,
    pub key: Rgba,
    pub key_special: Rgba,
    pub key_hover: Rgba,
    pub key_pressed: Rgba,
    pub accent: Rgba,
    pub command: Rgba,
    /// Positive (green): the Super shortcut hints.
    pub positive: Rgba,
    /// Neutral (amber): the Alt modifier's colour.
    pub notice: Rgba,
    /// Layer (purple): the Fn modifier's colour.
    pub layer: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
    pub suggestion: Rgba,
    /// Text on accent/command-coloured keys (active modifiers, Caps).
    pub on_accent: Rgba,
}

pub const DARK: Palette = Palette {
    bg: Rgba(18, 22, 29, 255),
    key: Rgba(46, 54, 68, 255),
    key_special: Rgba(36, 43, 55, 255),
    key_hover: Rgba(62, 72, 90, 255),
    key_pressed: Rgba(88, 101, 126, 255),
    accent: Rgba(61, 123, 217, 255),
    command: Rgba(194, 40, 40, 255),
    positive: Rgba(90, 200, 125, 255),
    notice: Rgba(200, 110, 30, 255),
    layer: Rgba(158, 96, 214, 255),
    text: Rgba(236, 240, 246, 255),
    text_dim: Rgba(150, 160, 176, 255),
    suggestion: Rgba(30, 36, 47, 255),
    on_accent: Rgba(255, 255, 255, 255),
};

pub const LIGHT: Palette = Palette {
    bg: Rgba(218, 223, 231, 255),
    key: Rgba(252, 253, 255, 255),
    key_special: Rgba(236, 240, 245, 255),
    key_hover: Rgba(228, 236, 248, 255),
    key_pressed: Rgba(196, 211, 235, 255),
    accent: Rgba(46, 108, 204, 255),
    command: Rgba(194, 40, 40, 255),
    positive: Rgba(25, 145, 75, 255),
    notice: Rgba(185, 95, 15, 255),
    layer: Rgba(130, 80, 190, 255),
    text: Rgba(28, 33, 41, 255),
    text_dim: Rgba(98, 108, 124, 255),
    suggestion: Rgba(232, 236, 242, 255),
    on_accent: Rgba(255, 255, 255, 255),
};

/// KDE colour scheme values as the desktop portal gives them: the key is
/// "Group/Key" (for example "Button/BackgroundNormal"), the value "r,g,b".
pub type Scheme = HashMap<String, String>;

/// Build a palette from a KDE colour scheme. None if the scheme lacks the
/// colours it needs (not KDE, or the portal doesn't expose kdeglobals).
pub fn from_kde(scheme: &Scheme) -> Option<Palette> {
    let get = |name: &str| scheme.get(name).and_then(|value| parse_rgb(value));
    let bg = get("Window/BackgroundNormal")?;
    let key = get("Button/BackgroundNormal")?;
    let text = get("Button/ForegroundNormal")?;
    let text_dim = get("Button/ForegroundInactive").unwrap_or_else(|| mix(text, key, 0.4));
    let hover = get("Button/DecorationHover").unwrap_or(text);
    let accent = get("Selection/BackgroundNormal").unwrap_or(hover);
    let on_accent = get("Selection/ForegroundNormal").unwrap_or_else(|| best_text(accent));
    let negative = get("Button/ForegroundNegative").unwrap_or(DARK.command);

    // Keys must stand out from the panel. If the scheme puts them too close,
    // change the panel, not the keys, so buttons keep the scheme's colour.
    let (bg, key) = separate(bg, key, 1.25);
    let text = readable(text, key);
    let text_dim = readable_at(text_dim, key, 2.5, text);
    let on_accent = readable(on_accent, accent);
    // The armed-Ctrl/Alt/Super colour; keep the built-in red if the scheme's
    // negative colour can't carry the accent text.
    // (The built-in red is at least 3:1 against both black and white.)
    let command = if contrast(on_accent, negative) >= 3.0 { negative } else { DARK.command };
    let positive = readable_at(get("Button/ForegroundPositive").unwrap_or(DARK.positive), key, 2.5, DARK.positive);
    // Alt's colour: the scheme's neutral is a foreground colour — often a
    // bright amber — so darken it until it can carry the accent text.
    let notice = fill_for(on_accent, get("Button/ForegroundNeutral").unwrap_or(DARK.notice), DARK.notice);
    // Fn's colour: no KDE role maps to it — the built-in purple, darkened
    // until it can carry the accent text.
    let layer = fill_for(on_accent, DARK.layer, DARK.layer);

    Some(Palette {
        bg,
        key,
        key_special: mix(key, bg, 0.4),
        key_hover: mix(key, hover, 0.2),
        key_pressed: mix(key, accent, 0.45),
        accent,
        command,
        positive,
        notice,
        layer,
        text,
        text_dim,
        suggestion: mix(bg, key, 0.35),
        on_accent,
    })
}

/// "r,g,b" (KDE's format; a fourth alpha value is ignored).
fn parse_rgb(value: &str) -> Option<Rgba> {
    let mut parts = value.split(',').map(|p| p.trim().parse::<u8>());
    let (r, g, b) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    Some(Rgba(r, g, b, 255))
}

/// `a` moved towards `b` by `t` (0 = a, 1 = b).
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), 255)
}

/// WCAG relative luminance.
fn luminance(c: Rgba) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// WCAG contrast ratio, 1 to 21.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn is_dark(c: Rgba) -> bool {
    luminance(c) < 0.18
}

/// Black or white, whichever reads better on `bg`.
fn best_text(bg: Rgba) -> Rgba {
    if is_dark(bg) { Rgba(255, 255, 255, 255) } else { Rgba(0, 0, 0, 255) }
}

/// Panel and key colours with a contrast of at least `min`: the panel moves
/// away from the key (darker if the key is the lighter one, else lighter);
/// only if the panel runs out of room does the key move too.
fn separate(bg: Rgba, key: Rgba, min: f32) -> (Rgba, Rgba) {
    const BLACK: Rgba = Rgba(0, 0, 0, 255);
    const WHITE: Rgba = Rgba(255, 255, 255, 255);
    let key_lighter = luminance(key) >= luminance(bg);
    let (bg_end, key_end) = if key_lighter { (BLACK, WHITE) } else { (WHITE, BLACK) };
    let push = |c: Rgba, end: Rgba, other: Rgba| {
        let mut t = 0.0;
        let mut out = c;
        while contrast(out, other) < min && t < 1.0 {
            t += 0.05;
            out = mix(c, end, t);
        }
        out
    };
    let bg = push(bg, bg_end, key);
    let key = push(key, key_end, bg);
    (bg, key)
}

/// Text colour `c` on `bg`, or black/white if `c` is hard to read (below 4.5:1).
fn readable(c: Rgba, bg: Rgba) -> Rgba {
    if contrast(c, bg) >= 4.5 { c } else { best_text(bg) }
}

/// Like `readable` with a lower bar, falling back to `fallback`.
fn readable_at(c: Rgba, bg: Rgba, min: f32, fallback: Rgba) -> Rgba {
    if contrast(c, bg) >= min { c } else { fallback }
}

/// `c` as a fill `text` can sit on: darkened in steps until the contrast
/// holds, keeping the scheme's hue; `fallback` if it never gets there.
fn fill_for(text: Rgba, c: Rgba, fallback: Rgba) -> Rgba {
    let mut c = c;
    for _ in 0..20 {
        if contrast(text, c) >= 3.0 {
            return c;
        }
        c = mix(c, Rgba(0, 0, 0, 255), 0.15);
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheme(pairs: &[(&str, &str)]) -> Scheme {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// Breeze Dark, as Plasma 6 writes it to kdeglobals.
    fn breeze_dark() -> Scheme {
        scheme(&[
            ("Window/BackgroundNormal", "32,35,38"),
            ("Button/BackgroundNormal", "41,44,48"),
            ("Button/ForegroundNormal", "252,252,252"),
            ("Button/ForegroundInactive", "161,169,177"),
            ("Button/DecorationHover", "61,174,233"),
            ("Button/ForegroundNegative", "218,68,83"),
            ("Selection/BackgroundNormal", "61,174,233"),
            ("Selection/ForegroundNormal", "252,252,252"),
        ])
    }

    #[test]
    fn needs_kde_colours() {
        assert_eq!(from_kde(&Scheme::new()), None);
        assert_eq!(from_kde(&scheme(&[("Window/BackgroundNormal", "1,2,3")])), None);
    }

    #[test]
    fn parses_kde_values() {
        assert_eq!(parse_rgb("61,174,233"), Some(Rgba(61, 174, 233, 255)));
        assert_eq!(parse_rgb(" 1, 2, 3, 128"), Some(Rgba(1, 2, 3, 255)));
        assert_eq!(parse_rgb("#3daee9"), None);
        assert_eq!(parse_rgb("1,2"), None);
    }

    #[test]
    fn uses_the_scheme_colours() {
        let p = from_kde(&breeze_dark()).unwrap();
        assert_eq!(p.key, Rgba(41, 44, 48, 255));
        assert_eq!(p.accent, Rgba(61, 174, 233, 255));
        assert_eq!(p.text, Rgba(252, 252, 252, 255));
        assert_eq!(p.text_dim, Rgba(161, 169, 177, 255));
    }

    #[test]
    fn keys_stand_out_from_the_panel() {
        // Breeze Dark's buttons are barely lighter than its windows: the panel
        // gets darker and the keys keep the scheme's colour.
        let p = from_kde(&breeze_dark()).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
        assert_eq!(p.key, Rgba(41, 44, 48, 255));
        assert!(luminance(p.bg) < luminance(Rgba(32, 35, 38, 255)));
        // Breeze Light: white buttons on a light gray window.
        let light = scheme(&[
            ("Window/BackgroundNormal", "239,240,241"),
            ("Button/BackgroundNormal", "252,252,252"),
            ("Button/ForegroundNormal", "35,38,41"),
        ]);
        let p = from_kde(&light).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
        assert_eq!(p.key, Rgba(252, 252, 252, 255));
        // A black-on-black scheme has no room to darken the panel: the keys move.
        let black = scheme(&[
            ("Window/BackgroundNormal", "0,0,0"),
            ("Button/BackgroundNormal", "0,0,0"),
            ("Button/ForegroundNormal", "255,255,255"),
        ]);
        let p = from_kde(&black).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
    }

    #[test]
    fn text_stays_readable() {
        // A broken scheme: text the same colour as the keys.
        let bad = scheme(&[
            ("Window/BackgroundNormal", "20,20,20"),
            ("Button/BackgroundNormal", "80,80,80"),
            ("Button/ForegroundNormal", "80,80,80"),
            ("Button/ForegroundInactive", "80,80,80"),
            ("Selection/BackgroundNormal", "200,200,200"),
            ("Selection/ForegroundNormal", "200,200,200"),
            ("Button/ForegroundNegative", "200,200,200"),
        ]);
        let p = from_kde(&bad).unwrap();
        assert!(contrast(p.text, p.key) >= 4.5);
        assert!(contrast(p.text_dim, p.key) >= 2.5);
        assert!(contrast(p.on_accent, p.accent) >= 4.5);
        assert!(contrast(p.on_accent, p.command) >= 3.0);
    }

    #[test]
    fn mix_and_contrast() {
        assert_eq!(mix(Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255), 0.5), Rgba(128, 128, 128, 255));
        assert!((contrast(Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255)) - 21.0).abs() < 0.01);
    }
}
