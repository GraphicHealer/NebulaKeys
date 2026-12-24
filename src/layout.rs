//! Key grid, 15 units wide: an optional function row, then ANSI-based rows
//! laid out for one pointer (no right Ctrl or Super; Up above Down, right Shift beside Up).
//! The ISO key left of Z appears when the layout needs it (`< > |` on German,
//! French), and right Alt when the layout uses it as AltGr.

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Types a character (label comes from the system keymap).
    Char,
    /// Space bar.
    Space,
    /// Non-character key always sent through uinput (Esc, Enter, arrows, ...).
    Special(&'static str),
    /// One-shot modifier.
    Modifier(&'static str),
    /// The "?123"/"ABC" symbols-page toggle (where Caps Lock used to sit).
    Symbols,
    /// Switches to another pane by name (`?123` back to symbols, `emoji`…).
    Pane(String),
    /// The resize grip, in the bottom-right corner.
    Resize,
    /// Types a fixed string: symbol panes, emoji — no evdev code.
    Text(String),
    /// An empty cell padding a grid — paints and does nothing (`blank`
    /// in layout files; the recents page pads with it).
    Blank,
    /// A section-divider label row — the emoji grid's category headers.
    /// Paints dim text only and does nothing.
    Header(String),
    /// Does something other than type: a media-row entry that's a
    /// command, a URL, an app — or a key wearing a custom icon.
    Action(Action),
}

/// A media row entry's action — `cmd:`, `url:` and `app:` entries in
/// `function_row_keys`, and `key:name|icon` when it overrides the icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `key:name|icon` — an evdev key wearing a custom icon.
    Key { code: u16, icon: Option<String> },
    /// `cmd:command|icon` — run through `sh -c`.
    Shell { cmd: String, icon: Option<String> },
    /// `url:address|icon` — opened with xdg-open.
    Open { url: String, icon: Option<String> },
    /// `app:desktop-id|icon` — launched via gio/gtk-launch; the icon
    /// comes from the app's .desktop entry when none is given.
    Launch { id: String, icon: Option<String> },
}

impl Action {
    /// Theme icon names to try, most specific first.
    pub fn icon_names(&self) -> Vec<&str> {
        let (icon, defaults): (&Option<String>, &[&str]) = match self {
            Action::Key { code, icon } => (icon, media_icon(*code).unwrap_or(&[])),
            Action::Shell { icon, .. } => (icon, &["utilities-terminal", "terminal", "system-run"]),
            Action::Open { icon, .. } => (icon, &["applications-internet", "internet-web-browser", "web-browser"]),
            Action::Launch { icon, .. } => (icon, &["application-x-executable", "applications-other"]),
        };
        icon.as_deref().into_iter().chain(defaults.iter().copied()).collect()
    }

    /// The label drawn when no icon resolves.
    pub fn label(&self) -> &str {
        match self {
            Action::Key { code, .. } => media_label(*code),
            Action::Shell { .. } => "$_",
            Action::Open { .. } => "↗",
            Action::Launch { .. } => "▸",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// Linux evdev key code (0 on keys that type text or do layout jobs).
    pub code: u16,
    /// Width in key units.
    pub width: f32,
    pub kind: Kind,
}

/// A key grid and its row heights — the alpha layout from `rows()` or a
/// pane loaded from a layout file. Derefs to the row list, so `layout[2][5]`
/// and `layout.iter()` work like the old fixed array.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Rows top to bottom; index 0 is the function row.
    pub rows: Vec<Vec<Key>>,
    /// Each row's height relative to a main row (1.0).
    pub weights: Vec<f32>,
}

impl std::ops::Deref for Layout {
    type Target = [Vec<Key>];
    fn deref(&self) -> &[Vec<Key>] {
        &self.rows
    }
}

pub const ROWS: usize = 6;
/// Relative row heights: the function row is shorter than the main rows.
pub const ROW_WEIGHTS: [f32; ROWS] = [0.7, 1.0, 1.0, 1.0, 1.0, 1.0];
pub const UNITS: f32 = 15.0;
/// Padding around the panel, in logical pixels.
pub const PAD: f32 = 6.0;
/// Height of the top strip (Esc, suggestions, grips) relative to a main row.
pub const STRIP_WEIGHT: f32 = 0.8;
/// Main-row height divided by key-unit width: 1.0 = square keys, like keycaps.
pub const KEY_ASPECT: f32 = 1.0;

fn rows_weight(function_row: bool) -> f32 {
    let first = if function_row { 0 } else { 1 };
    ROW_WEIGHTS[first..].iter().sum::<f32>() + STRIP_WEIGHT
}

/// Window height giving square keys at this width.
pub fn proportional_height(width: f32, function_row: bool, split: bool) -> f32 {
    let gap = if split { SPLIT_GAP } else { 0.0 };
    let unit = (width - 2.0 * PAD) / (UNITS + gap);
    2.0 * PAD + rows_weight(function_row) * unit * KEY_ASPECT
}

/// How far a resize may squash or stretch keys from square.
pub const KEY_ASPECT_MIN: f32 = 0.5;
pub const KEY_ASPECT_MAX: f32 = 1.5;

/// Something on the panel the pointer can hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Row and index into `rows()`.
    Key(usize, usize),
    Suggestion(usize),
    Esc,
    Move,
    Resize,
    /// The gear: opens System Settings on our page.
    Settings,
    /// The smiley: jumps to the emoji pane.
    Emoji,
    /// The `123` strip key: pins the numpad on until tapped off — a
    /// manual override for fields that don't report a number kind.
    Numpad,
    /// The clipboard icon: opens Klipper's history popup — the KDE
    /// clipboard's own edit/paste UI.
    Clipboard,
    /// An emoji category icon: scrolls the grid to its section.
    EmojiCat(&'static str),
    /// The category rail's hit area — `hit` maps positions in it to
    /// `EmojiCat` through the rail's own scroll offset.
    EmojiRail,
    /// A cell in the scrolling emoji grid (grid row, cell index).
    EmojiCell(usize, usize),
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    /// The rect grown by `amount` on every side.
    pub fn grown(&self, amount: f32) -> Rect {
        Rect { x: self.x - amount, y: self.y - amount, w: self.w + 2.0 * amount, h: self.h + 2.0 * amount }
    }
}

pub const SUGGESTION_SLOTS: usize = 5;

/// Which suggestion a physical strip `slot` shows, out of `slots`
/// slots. The strip fills from the middle out — the first suggestion
/// sits in the centre slot and the rest alternate to its sides — so the
/// answer is the suggestion's index, not its position left to right.
/// `centre_taken` (the paste chip or the altcode preview) takes the
/// centre slot itself: nothing maps there, and the words slide past it.
pub fn suggestion_index(slot: usize, slots: usize, centre_taken: bool) -> Option<usize> {
    let mid = slots / 2;
    if slot >= slots || (centre_taken && slot == mid) {
        return None;
    }
    let taken = usize::from(centre_taken);
    Some(if slot < mid { 2 * (mid - slot) - 1 - taken } else { 2 * (slot - mid) - taken })
}
/// Space between neighbouring keys, in logical pixels. Visual only —
/// `hit` claims the middle of the gap for each side.
pub const KEY_GAP: f32 = 4.0;

/// An empty suggestion slot squashes to this much — a control button's
/// width — so the ones with text get the room.
const EMPTY_SLOT_W: f32 = 0.75;

/// Suggestion slot widths for a `span` of key units, from each slot's
/// wanted `width` (0 for empty): the empties hold `EMPTY_SLOT_W` and
/// the rest split what's left proportionally to their content.
fn slot_widths(span: f32, width: &[f32]) -> Vec<f32> {
    let (filled, empty): (f32, usize) = width.iter().fold((0.0, 0), |(f, e), &w| if w > 0.0 { (f + w, e) } else { (f, e + 1) });
    if filled <= 0.0 {
        return vec![span / width.len().max(1) as f32; width.len()];
    }
    let free = (span - empty as f32 * EMPTY_SLOT_W).max(0.0);
    width.iter().map(|&w| if w > 0.0 { free * w / filled } else { EMPTY_SLOT_W }).collect()
}

/// The top strip, left to right, in key units — the buttons keep their
/// widths and the `slots` suggestion slots take what `units` leaves.
/// Hide is in the top-right corner; docked moves the resize grip there.
/// The strip's items as `(left, right)`: Esc and the suggestion slots on
/// the left, the controls on the right. Split packs the suggestions into
/// the strip's left half so the gap runs through the middle like the key
/// rows; unsplit the right side is empty and the suggestions take the
/// whole span the controls don't.
type StripItems = (Vec<(Target, f32)>, Vec<(Target, f32)>);
fn strip_items(docked: bool, units: f32, sugg: &[f32], split: bool) -> StripItems {
    let tail: &[(Target, f32)] = if docked {
        &[
            (Target::Move, 1.0),
            (Target::Emoji, 0.75),
            (Target::Numpad, 0.75),
            (Target::Clipboard, 0.75),
            (Target::Settings, 0.75),
            (Target::Resize, 0.75),
            (Target::Hide, 0.75),
        ]
    } else {
        &[
            (Target::Move, 1.0),
            (Target::Emoji, 0.75),
            (Target::Numpad, 0.75),
            (Target::Clipboard, 0.75),
            (Target::Settings, 0.75),
            (Target::Hide, 0.75),
        ]
    };
    let tail_w: f32 = tail.iter().map(|(_, w)| w).sum();
    let mut left = vec![(Target::Esc, 1.25)];
    if split {
        // The strip splits like the rows: Esc and a share of the slots
        // on the left, the rest of the slots and the controls on the
        // right — each side's slots share the space its fixed items
        // leave. The resize grip leads the right strip: it's the
        // cluster's inner edge, the corner that faces the middle gap.
        let right_tail: &[(Target, f32)] = &[
            (Target::Resize, 0.75),
            (Target::Move, 1.0),
            (Target::Emoji, 0.75),
            (Target::Numpad, 0.75),
            (Target::Clipboard, 0.75),
            (Target::Settings, 0.75),
            (Target::Hide, 0.75),
        ];
        let left_sugg = (units / 2.0 - 1.25).max(0.0);
        let right_sugg = (units / 2.0 - right_tail.iter().map(|(_, w)| w).sum::<f32>()).max(0.0);
        let slots = sugg.len();
        let n_left = ((slots as f32 * left_sugg / (left_sugg + right_sugg).max(1.0)).round() as usize).min(slots);
        for (i, w) in slot_widths(left_sugg, &sugg[..n_left]).into_iter().enumerate() {
            left.push((Target::Suggestion(i), w));
        }
        let mut right = vec![right_tail[0]];
        for (i, w) in slot_widths(right_sugg, &sugg[n_left..]).into_iter().enumerate() {
            right.push((Target::Suggestion(n_left + i), w));
        }
        right.extend_from_slice(&right_tail[1..]);
        (left, right)
    } else {
        let span = (units - 1.25 - tail_w).max(0.0);
        for (i, w) in slot_widths(span, sugg).into_iter().enumerate() {
            left.push((Target::Suggestion(i), w));
        }
        left.extend_from_slice(tail);
        (left, Vec::new())
    }
}

/// Where everything is on a `width` x `height` panel, in logical pixels.
/// The gap between thumb clusters in split mode, in key units — the row's
/// keys keep their relative widths, divided over `UNITS + gap`.
pub const SPLIT_GAP: f32 = 2.0;

/// The split's tail row: Space becomes one bar per thumb cluster —
/// both thumbs reach it, and the row keeps its width.
pub fn split_tail(row: Vec<Key>) -> Vec<Key> {
    let mut out = Vec::with_capacity(row.len() + 1);
    let mut halved = false;
    for key in row {
        if !halved && key.code == KEY_SPACE {
            halved = true;
            let half = key.width / 2.0;
            out.push(Key { width: half, ..key.clone() });
            out.push(Key { width: key.width - half, ..key });
        } else {
            out.push(key);
        }
    }
    out
}

/// `split_gap` > 0 gives the thumb clusters a gap that many key units
/// wide. `docked` moves the resize grip into the strip's top corner.
/// `sugg_px` is each suggestion slot's wanted width in logical pixels
/// (0 for empty — a collapsed slot); SUGGESTION_SLOTS of them, one on
/// the number pad.
/// `pinned` is the floating split: clusters sit at the surface's edges
/// sized for `pinned` (the unsplit width — the shared key scale), and
/// the middle gap is whatever width is left.
#[allow(clippy::too_many_arguments)]
pub fn targets(
    width: f32,
    height: f32,
    function_row: bool,
    emoji_pane: bool,
    split_gap: f32,
    docked: bool,
    sugg_px: &[f32],
    layout: &Layout,
    pinned: Option<f32>,
) -> Vec<(Rect, Target)> {
    let gap = if split_gap > 0.0 && !emoji_pane { split_gap } else { 0.0 };
    // A pane's own span drives the unit — a ten-unit pad at its surface
    // width gives letter-size keys instead of squished ones.
    let units: f32 = layout.iter().map(|row| row.iter().map(|k| k.width).sum::<f32>()).fold(0.0f32, f32::max).max(1.0);
    let (unit, gap_px) = if let Some(basis) = pinned {
        let unit = ((basis - 2.0 * PAD) / units).clamp(1.0, ((width - 2.0 * PAD) / units).max(1.0));
        (unit, (width - 2.0 * PAD - units * unit).max(0.0))
    } else {
        let unit = (width - 2.0 * PAD) / (units + gap);
        (unit, gap * unit)
    };
    // The emoji pane's first row is its window pad, not the function
    // row — nothing is skipped there.
    let first_row = if function_row || emoji_pane { 0 } else { 1 };
    let weights: f32 = layout.weights.iter().skip(first_row).sum::<f32>() + STRIP_WEIGHT;
    let row_unit = (height - 2.0 * PAD) / weights;
    let inset = |x: f32, y: f32, w: f32, h: f32| Rect { x: x + KEY_GAP / 2.0, y: y + KEY_GAP / 2.0, w: w - KEY_GAP, h: h - KEY_GAP };
    let mut out = Vec::new();

    let (mut x, strip_h) = (PAD, row_unit * STRIP_WEIGHT);
    // Split takes the docked strip: the resize grip belongs in the
    // strip's right corner there, not inside a thumb cluster.
    let sugg: Vec<f32> = sugg_px.iter().map(|w| w / unit).collect();
    let (left, right) = strip_items(docked || gap_px > 0.0, units, &sugg, gap_px > 0.0);
    for (target, width) in left {
        out.push((inset(x, PAD, unit * width, strip_h), target));
        x += unit * width;
    }
    // Split: the controls hang off the surface's right edge, the same gap
    // the key rows leave between the thumb clusters.
    let mut x = PAD + units * unit + gap_px;
    for (target, width) in right.into_iter().rev() {
        x -= unit * width;
        out.push((inset(x, PAD, unit * width, strip_h), target));
    }

    // The emoji category rail: one hit area at the panel's left edge,
    // level with the pad row (a function row sits above it). `hit` maps
    // points inside to the scrolled-to category icon.
    if emoji_pane {
        let pad_idx = usize::from(function_row);
        let rail_y = PAD + strip_h + row_unit * layout.weights.iter().take(pad_idx).sum::<f32>();
        let rail_h = row_unit * layout.weights.get(pad_idx).copied().unwrap_or(1.0);
        out.push((inset(PAD, rail_y, unit * EMOJI_RAIL_W, rail_h), Target::EmojiRail));
    }

    let mut y = PAD + strip_h;
    for (r, row) in layout.iter().enumerate().skip(first_row) {
        let h = row_unit * layout.weights.get(r).copied().unwrap_or(1.0);
        // The row's middle, snapped to a key edge: keys past it shift
        // right by the cluster gap. A boundary exactly at the middle
        // goes left — the fifteen-key function row splits 7/8 there,
        // keeping volumedown/volumeup together on the right.
        let half: f32 = row.iter().map(|k| k.width).sum::<f32>() / 2.0;
        let mut acc = 0.0;
        let mut split_at = f32::MAX;
        for key in row {
            if acc + key.width / 2.0 >= half {
                split_at = acc;
                break;
            }
            acc += key.width;
        }
        let mut xu = 0.0;
        for (i, key) in row.iter().enumerate() {
            let x = PAD + xu * unit + if xu >= split_at { gap_px } else { 0.0 };
            match key.kind {
                // Docked and split: the tail's grip cell is dead — the
                // grip is in the strip's top corner there.
                Kind::Resize if !docked && gap_px == 0.0 => out.push((inset(x, y, unit * key.width, h), Target::Resize)),
                _ => out.push((inset(x, y, unit * key.width, h), Target::Key(r, i))),
            }
            xu += key.width;
        }
        y += h;
    }
    out
}

/// Panel size for a resize drag that puts the bottom-right corner at `target`
/// (width, height), clamped to `min` and `max`. Unless `free`, height is
/// further kept within `KEY_ASPECT_MIN..KEY_ASPECT_MAX` of square keys for
/// that width — independent, but never a degenerate shape.
pub fn resize(target: (f32, f32), free: bool, function_row: bool, split: bool, min: (f32, f32), max: (f32, f32)) -> (u32, u32) {
    let max = (max.0.max(min.0), max.1.max(min.1));
    let (w, h) = if free {
        (target.0.clamp(min.0, max.0), target.1.clamp(min.1, max.1))
    } else {
        let w = target.0.clamp(min.0, max.0);
        let rows_h = proportional_height(w, function_row, split) - 2.0 * PAD;
        let band = (2.0 * PAD + KEY_ASPECT_MIN * rows_h, 2.0 * PAD + KEY_ASPECT_MAX * rows_h);
        let h_lo = band.0.clamp(min.1, max.1);
        let h_hi = band.1.clamp(min.1, max.1).max(h_lo);
        (w, target.1.clamp(h_lo, h_hi))
    };
    (w.round() as u32, h.round() as u32)
}

pub const KEY_ESC: u16 = 1;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_TAB: u16 = 15;
pub const KEY_ENTER: u16 = 28;
pub const KEY_SPACE: u16 = 57;
pub const KEY_SYSRQ: u16 = 99;
pub const KEY_HOME: u16 = 102;
pub const KEY_UP: u16 = 103;
pub const KEY_PAGEUP: u16 = 104;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_END: u16 = 107;
pub const KEY_DOWN: u16 = 108;
pub const KEY_PAGEDOWN: u16 = 109;
pub const KEY_INSERT: u16 = 110;
pub const KEY_DELETE: u16 = 111;
/// KEY_FN (evdev 0x1d0): the in-keyboard layer modifier — armed it shows
/// F1–F12 over the top row and turns arrows into nav keys. Never emitted
/// to the field; apps have no Fn keycode to chord.
pub const KEY_FN: u16 = 464;
/// Hold-to-repeat makes sense for destructive and cursor keys only —
/// a letter held by accident typing `kkkk` is just noise.
pub const REPEAT_KEYS: [u16; 6] = [KEY_BACKSPACE, KEY_UP, KEY_LEFT, KEY_RIGHT, KEY_DOWN, KEY_DELETE];

/// The navigation key an Fn-held arrow fires instead — left = Home,
/// right = End, up = PgUp, down = PgDn, the laptop convention.
pub fn nav_key(code: u16) -> Option<u16> {
    Some(match code {
        KEY_LEFT => KEY_HOME,
        KEY_RIGHT => KEY_END,
        KEY_UP => KEY_PAGEUP,
        KEY_DOWN => KEY_PAGEDOWN,
        _ => return None,
    })
}

/// What the arrow's nav key is called — its corner hint and the label
/// the key shows while Fn is armed.
pub fn nav_label(code: u16) -> &'static str {
    match code {
        KEY_LEFT => "Home",
        KEY_RIGHT => "End",
        KEY_UP => "PgUp",
        KEY_DOWN => "PgDn",
        _ => "",
    }
}
/// The ISO key between left Shift and Z.
pub const KEY_102ND: u16 = 86;

pub const MOD_SHIFT_L: u16 = 42;
pub const MOD_SHIFT_R: u16 = 54;
pub const MOD_CTRL_L: u16 = 29;
pub const MOD_ALT_L: u16 = 56;
pub const MOD_ALT_R: u16 = 100;
pub const MOD_SUPER_L: u16 = 125;

pub fn is_shift(code: u16) -> bool {
    code == MOD_SHIFT_L || code == MOD_SHIFT_R
}

/// The on-screen Shift keys are one button: right Shift reads as left
/// Shift, so tapping either cycles the same modifier — armed, locked
/// and painted together.
pub fn canonical_modifier(code: u16) -> u16 {
    if code == MOD_SHIFT_R { MOD_SHIFT_L } else { code }
}

pub fn is_super(code: u16) -> bool {
    code == MOD_SUPER_L
}

pub fn is_ctrl(code: u16) -> bool {
    code == MOD_CTRL_L
}

/// Qt's modifier bit for a modifier code, for a kglobalaccel key sequence.
pub fn qt_modifier(code: u16) -> i32 {
    match code {
        MOD_SHIFT_L | MOD_SHIFT_R => 0x0200_0000,
        MOD_CTRL_L => 0x0400_0000,
        MOD_ALT_L | MOD_ALT_R => 0x0800_0000,
        MOD_SUPER_L => 0x1000_0000,
        _ => 0,
    }
}

/// Qt's key code for a non-character key, for a kglobalaccel key sequence
/// (Alt+F4 and Meta+Up are bindings too, not just letters).
pub fn qt_key(code: u16) -> Option<i32> {
    Some(match code {
        KEY_ESC => 0x0100_0000,
        KEY_TAB => 0x0100_0001,
        KEY_BACKSPACE => 0x0100_0003,
        KEY_ENTER => 0x0100_0005,
        KEY_SPACE => 0x20,
        59..=68 => 0x0100_0030 + (code - 59) as i32, // F1-F10
        87 => 0x0100_003a,                           // F11
        88 => 0x0100_003b,                           // F12
        102 => 0x0100_0010,                          // Home
        103 => 0x0100_0013,                          // Up
        105 => 0x0100_0012,                          // Left
        106 => 0x0100_0014,                          // Right
        107 => 0x0100_0011,                          // End
        108 => 0x0100_0015,                          // Down
        110 => 0x0100_0006,                          // Insert
        111 => 0x0100_0007,                          // Delete
        _ => return None,
    })
}

/// The named modifiers `tap_modifiers` can list, in KCM order.
pub const TAP_MODIFIERS: &[(&str, u16)] =
    &[("shift", MOD_SHIFT_L), ("ctrl", MOD_CTRL_L), ("alt", MOD_ALT_L), ("altgr", MOD_ALT_R), ("super", MOD_SUPER_L)];

/// Parse a `tap_modifiers` list (space or comma separated names) to codes.
pub fn tap_modifiers(list: &str) -> Vec<u16> {
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|name| !name.is_empty())
        .filter_map(|name| TAP_MODIFIERS.iter().find(|(n, _)| *n == name).map(|(_, code)| *code))
        .collect()
}

/// The symbol a long press types on this key (GBoard's "touch & hold for
/// symbols" map), keyed by the key's unshifted glyph. Letter keys only,
/// and every one of them is already on the board somewhere — used only
/// when `symbol_hints` opts back into showing it.
pub fn symbol_hint(base: &str) -> Option<char> {
    let hint = match base {
        "q" => '1',
        "w" => '2',
        "e" => '3',
        "r" => '4',
        "t" => '5',
        "y" => '6',
        "u" => '7',
        "i" => '8',
        "o" => '9',
        "p" => '0',
        "a" => '@',
        "s" => '#',
        "d" => '$',
        "f" => '_',
        "g" => '&',
        "h" => '-',
        "j" => '+',
        "k" => '(',
        "l" => ')',
        "z" => '*',
        "x" => '"',
        "c" => '\'',
        "v" => ':',
        "b" => ';',
        "n" => '!',
        "m" => '?',
        _ => return None,
    };
    Some(hint)
}

/// Long-press alternates for a glyph: accents, variants, related symbols.
/// The popup lists them in order after the hinted symbol.
pub fn alternates(glyph: &str) -> &'static str {
    match glyph {
        "a" => "àáâäæãåā",
        "c" => "çćč",
        "d" => "ðđ",
        "e" => "èéêëē",
        "g" => "ĝğ",
        "h" => "ĥ",
        "i" => "ìíîïī",
        "j" => "ĵ",
        "l" => "ł",
        "n" => "ñń",
        "o" => "òóôöõøōœ",
        "r" => "ŕř",
        "s" => "ßśšş",
        "t" => "ŧþ",
        "u" => "ùúûüū",
        "w" => "ŵ",
        "y" => "ýÿ",
        "z" => "žźż",
        "0" => "⁰₀",
        "1" => "¹₁",
        "2" => "²₂",
        "3" => "³₃",
        "4" => "⁴₄",
        "5" => "⁵₅",
        "6" => "⁶₆",
        "7" => "⁷₇",
        "8" => "⁸₈",
        "9" => "⁹₉",
        "$" => "€£¥₹¢",
        "%" => "‰",
        "+" => "±",
        "=" => "≠≈",
        "*" => "※",
        "&" => "§",
        "-" => "–—",
        "_" => "–—",
        "'" => "`´",
        "\"" => "«»",
        "(" => "[{<",
        ")" => "]}>",
        "/" => "\\",
        "\\" => "|",
        "?" => "¿‽",
        "!" => "¡",
        "," => ";",
        ";" => ":",
        "." => "…",
        _ => "",
    }
}

/// The corner hint on a letter key while Ctrl is armed, keyed by the key's
/// unshifted glyph so it follows the letter across layouts.
pub fn ctrl_hint(base: &str) -> Option<&'static str> {
    let hint = match base {
        "a" => "all",
        "c" => "copy",
        "f" => "find",
        "n" => "new",
        "o" => "open",
        "p" => "print",
        "s" => "save",
        "t" => "tab",
        "v" => "paste",
        "w" => "close",
        "x" => "cut",
        "y" => "redo",
        "z" => "undo",
        _ => return None,
    };
    Some(hint)
}

/// The corner hint on a key while Super is armed: Plasma's Meta+key
/// bindings, keyed by the key's unshifted glyph.
pub fn super_hint(base: &str) -> Option<&'static str> {
    let hint = match base {
        "a" | "q" => "activ",
        "b" => "power",
        "d" => "desk",
        "g" => "grid",
        "l" => "lock",
        "t" => "tiles",
        "v" => "clip",
        "w" => "view",
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => "app",
        "0" => "zoom",
        "-" => "out",
        "=" => "in",
        _ => return None,
    };
    Some(hint)
}

/// Esc, which sits in the top strip rather than a key row. It is an ordinary
/// special key, so held modifiers apply to it like any other.
pub const ESC: Key = Key { code: KEY_ESC, width: 1.25, kind: Kind::Special("Esc") };

const fn ch(code: u16) -> Key {
    Key { code, width: 1.0, kind: Kind::Char }
}
const fn sp(code: u16, width: f32, label: &'static str) -> Key {
    Key { code, width, kind: Kind::Special(label) }
}
const fn md(code: u16, width: f32, label: &'static str) -> Key {
    Key { code, width, kind: Kind::Modifier(label) }
}

/// The key rows; `iso` adds the key left of Z, taking width from left Shift,
/// and `altgr` adds right Alt, taking width from Space. One pointer types
/// everything, so there is no right Ctrl or Super; their width goes to Space.
/// Right Shift fills the space right of ↑.
/// The resize grip takes the bottom-right corner, so the arrows sit one grip
/// width further left.
pub fn rows(iso: bool, altgr: bool, symbols: bool) -> Layout {
    let shift_l: &[Key] = if iso { &[md(MOD_SHIFT_L, 1.25, "Shift"), ch(KEY_102ND)] } else { &[md(MOD_SHIFT_L, 2.25, "Shift")] };
    let rows = vec![
        // F1-F12 PrtSc Ins Del — Home/End/PgUp/PgDn live on Fn-held arrows.
        vec![
            sp(59, 1.0, "F1"),
            sp(60, 1.0, "F2"),
            sp(61, 1.0, "F3"),
            sp(62, 1.0, "F4"),
            sp(63, 1.0, "F5"),
            sp(64, 1.0, "F6"),
            sp(65, 1.0, "F7"),
            sp(66, 1.0, "F8"),
            sp(67, 1.0, "F9"),
            sp(68, 1.0, "F10"),
            sp(87, 1.0, "F11"),
            sp(88, 1.0, "F12"),
            sp(KEY_SYSRQ, 1.0, "PrtScn"),
            sp(KEY_INSERT, 1.0, "Ins"),
            sp(KEY_DELETE, 1.0, "del"),
        ],
        // ` 1 2 3 4 5 6 7 8 9 0 - =  Backspace
        [41, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13].into_iter().map(ch).chain([sp(KEY_BACKSPACE, 2.0, "⌫")]).collect(),
        // Tab Q W E R T Y U I O P [ ] \
        std::iter::once(sp(KEY_TAB, 1.5, "⇥"))
            .chain([16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27].into_iter().map(ch))
            .chain([Key { code: 43, width: 1.5, kind: Kind::Char }])
            .collect(),
        // ?123 A S D F G H J K L ; ' Enter — no ?123 when the pane is off,
        // and Enter takes its width.
        symbols
            .then_some(Key { code: 0, width: 1.75, kind: Kind::Symbols })
            .into_iter()
            .chain([30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40].into_iter().map(ch))
            .chain([sp(KEY_ENTER, if symbols { 2.25 } else { 4.0 }, "⏎")])
            .collect(),
        // Shift (ISO key) Z X C V B N M , . /  ↑ (above ↓)  Shift
        shift_l
            .iter()
            .cloned()
            .chain([44, 45, 46, 47, 48, 49, 50, 51, 52, 53].into_iter().map(ch))
            .chain([sp(KEY_UP, 1.0, "↑"), md(MOD_SHIFT_R, 1.75, "Shift")])
            .collect(),
        [
            md(MOD_CTRL_L, 1.25, "Ctrl"),
            md(KEY_FN, 1.0, "fn"),
            md(MOD_SUPER_L, 1.25, "Super"),
            md(MOD_ALT_L, 1.25, "Alt"),
            Key { code: KEY_SPACE, width: if altgr { 5.5 } else { 6.5 }, kind: Kind::Space },
        ]
        .into_iter()
        .chain(altgr.then(|| md(MOD_ALT_R, 1.0, "AltGr")))
        .chain([sp(KEY_LEFT, 1.0, "←"), sp(KEY_DOWN, 1.0, "↓"), sp(KEY_RIGHT, 1.0, "→"), Key { code: 0, width: 0.75, kind: Kind::Resize }])
        .collect(),
    ];
    Layout { rows, weights: ROW_WEIGHTS.to_vec() }
}

/// Codes of the main-block keys every keyboard has (used to prefer them when
/// several keys could type a character).
pub fn common_codes() -> Vec<u16> {
    rows(false, false, true).iter().skip(1).flatten().filter(|k| k.code != 0 && k.kind != Kind::Resize).map(|k| k.code).collect()
}

// ------------------------------------------------------------ media row

/// The `media` function row's default list, in laptop order — screen and
/// keyboard brightness, playback, volume — keeping PrtSc/Ins/Del from the
/// `fn` row. Evdev names, comma or space separated, `KEY_` optional.
pub const MEDIA_ROW_DEFAULT: &str = "brightnessdown brightnessup kbdillumtoggle previoussong playpause nextsong mute volumedown volumeup sysrq insert delete rfkill sleep search";

/// The function row for `media` mode: `list` names what each key does,
/// which spread to fill the row. A bare name is an evdev key; typed
/// entries are `key:name`, `cmd:shell`, `url:address` and `app:desktop-id`,
/// each optionally followed by `|icon-name` for the drawn icon (a URL's
/// `|` or `||` inside is kept — only a trailing `|name` splits off).
/// Comma or space separated; a typed entry's value can hold spaces, so
/// after `kind:` the whole rest of the comma-part is the value. An
/// unparseable or empty list gets the default; past UNITS keys drop off.
pub fn media_row(list: &str) -> Vec<Key> {
    let mut entries: Vec<(u16, Kind)> = list
        .split(',')
        .flat_map(|part| {
            let part = part.trim();
            let typed = part.split_whitespace().next().and_then(|t| t.split_once(':')).is_some_and(|(kind, _)| {
                matches!(
                    kind.to_ascii_lowercase().as_str(),
                    "key" | "k" | "cmd" | "command" | "sh" | "shell" | "url" | "open" | "link" | "app" | "launch"
                )
            });
            if typed { vec![part.to_string()] } else { part.split_whitespace().map(String::from).collect() }
        })
        .filter_map(|entry| media_entry(&entry))
        .collect();
    if entries.is_empty() {
        return media_row(MEDIA_ROW_DEFAULT);
    }
    entries.truncate(UNITS as usize);
    let width = UNITS / entries.len() as f32;
    entries.into_iter().map(|(code, kind)| Key { code, width, kind }).collect()
}

/// One `function_row_keys` entry — a key name (`key:` or bare) or a typed
/// `cmd:`/`url:`/`app:` action, with a trailing `|icon` picked off first.
fn media_entry(entry: &str) -> Option<(u16, Kind)> {
    let (body, icon) = match entry.rsplit_once('|') {
        // Two pipes inside a value (a shell `||`) aren't an icon: only a
        // single trailing `|word` splits. `cmd:` values can carry either.
        Some((value, icon)) if !icon.trim().is_empty() && !icon.contains(' ') => (value.trim(), Some(icon.trim().to_string())),
        _ => (entry, None),
    };
    let (kind, value) = body
        .split_once(':')
        .map(|(kind, value)| (kind.trim().to_ascii_lowercase(), value.trim()))
        .unwrap_or_else(|| ("key".to_string(), body.trim()));
    if value.is_empty() {
        return None;
    }
    let evdev = |name: &str| {
        let name = name.to_ascii_uppercase();
        let name = if name.starts_with("KEY_") { name } else { format!("KEY_{name}") };
        evdev_code(&name)
    };
    match kind.as_str() {
        "key" | "k" => evdev(value).map(|code| {
            let kind = match icon {
                Some(icon) => Kind::Action(Action::Key { code, icon: Some(icon) }),
                None => Kind::Special(media_label(code)),
            };
            (code, kind)
        }),
        "cmd" | "command" | "sh" | "shell" => Some((0, Kind::Action(Action::Shell { cmd: value.to_string(), icon }))),
        "url" | "open" | "link" => Some((0, Kind::Action(Action::Open { url: value.to_string(), icon }))),
        "app" | "launch" => Some((0, Kind::Action(Action::Launch { id: value.to_string(), icon }))),
        _ => evdev(body).map(|code| (code, Kind::Special(media_label(code)))),
    }
}

/// A media row key's label — the text drawn when no theme icon resolves.
fn media_label(code: u16) -> &'static str {
    match code {
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        87 => "F11",
        88 => "F12",
        KEY_SYSRQ => "PrtScn",
        KEY_INSERT => "Ins",
        KEY_DELETE => "del",
        113 => "Mute",
        114 => "Vol−",
        115 => "Vol+",
        140 => "Calc",
        142 | 205 => "Sleep",
        144 | 235 => "Files",
        150 => "WWW",
        152 => "Lock",
        155 | 215 => "Mail",
        163 => "⏭",
        164 => "⏯",
        165 => "⏮",
        166 => "⏹",
        171 => "Prefs",
        172 => "Home",
        210 => "Print",
        212 => "Cam",
        217 => "Search",
        224 => "Bri−",
        225 => "Bri+",
        226 => "Media",
        228..=230 => "Kbd",
        245 => "Disp",
        247 => "RF",
        158 => "Back",
        159 => "Fwd",
        116 => "Power",
        _ => "Key",
    }
}

/// Theme icon names for media row keys, tried in order — the row falls
/// back to the key's label when none resolve.
pub fn media_icon(code: u16) -> Option<&'static [&'static str]> {
    Some(match code {
        113 => &["audio-volume-muted-symbolic", "audio-volume-muted"],
        114 => &["audio-volume-low-symbolic", "audio-volume-low"],
        115 => &["audio-volume-high-symbolic", "audio-volume-high"],
        163 => &["media-skip-forward-symbolic", "media-skip-forward"],
        164 => &["media-playback-start-symbolic", "media-playback-start"],
        165 => &["media-skip-backward-symbolic", "media-skip-backward"],
        166 => &["media-playback-stop-symbolic", "media-playback-stop"],
        172 => &["go-home-symbolic", "go-home"],
        150 => &["internet-web-browser", "applications-internet"],
        155 | 215 => &["internet-mail-symbolic", "internet-mail"],
        140 => &["accessories-calculator-symbolic", "accessories-calculator"],
        144 | 235 => &["system-file-manager-symbolic", "system-file-manager"],
        217 => &["system-search-symbolic", "system-search", "edit-find"],
        224 => {
            &["brightness-low-symbolic", "brightness-low", "low-brightness-symbolic", "low-brightness", "display-brightness-low-symbolic"]
        }
        225 => &[
            "brightness-high-symbolic",
            "brightness-high",
            "high-brightness-symbolic",
            "high-brightness",
            "display-brightness-high-symbolic",
        ],
        243 | 244 => &["display-brightness-symbolic", "video-display-brightness", "brightness-high"],
        228..=230 => &["input-keyboard-brightness", "input-keyboard-symbolic", "input-keyboard"],
        142 | 205 => &["system-suspend-symbolic", "system-suspend"],
        152 => &["system-lock-screen-symbolic", "system-lock-screen"],
        245 => &["video-display-symbolic", "video-display"],
        247 | 238 | 246 => &[
            "network-flightmode-on-symbolic",
            "transport-mode-flight",
            "airplane-mode-symbolic",
            "airplane-mode",
            "network-wireless-disconnected",
        ],
        237 => &["network-bluetooth", "bluetooth-symbolic", "bluetooth-active", "bluetooth"],
        158 => &["go-previous-symbolic", "go-previous"],
        159 => &["go-next-symbolic", "go-next"],
        116 => &["system-shutdown-symbolic", "system-shutdown", "system-reboot"],
        171 => &["configure-symbolic", "configure", "preferences-system"],
        248 => &["microphone-sensitivity-muted-symbolic", "microphone-sensitivity-muted"],
        210 => &["printer-symbolic", "printer"],
        212 => &["camera-photo-symbolic", "camera-photo"],
        226 => &["applications-multimedia-symbolic", "applications-multimedia"],
        // The screenshot convention is corner brackets / a dashed square,
        // then a camera — app logos (Spectacle) only as a last resort.
        KEY_SYSRQ => &[
            "transform-crop-symbolic",
            "transform-crop",
            "select-rectangular-symbolic",
            "select-rectangular",
            "camera-photo-symbolic",
            "camera-photo",
            "applets-screenshooter",
            "spectacle",
        ],
        _ => return None,
    })
}

// ------------------------------------------------------------ layout files

/// Named keys in a layout file: `bksp`, `shift_r`, `abc`, `resize`, …
/// Anything else that's a single word is literal text (`@`, `€`, `☺`);
/// `KEY_*` names take their real evdev code.
fn named_key(name: &str, width: f32) -> Option<Key> {
    let (code, kind) = match name {
        "bksp" => (KEY_BACKSPACE, Kind::Special("⌫")),
        "enter" => (KEY_ENTER, Kind::Special("⏎")),
        "tab" => (KEY_TAB, Kind::Special("⇥")),
        "esc" => (KEY_ESC, Kind::Special("Esc")),
        "del" => (KEY_DELETE, Kind::Special("del")),
        "ins" => (KEY_INSERT, Kind::Special("Ins")),
        "prtsc" | "print" => (KEY_SYSRQ, Kind::Special("PrtScn")),
        "home" => (KEY_HOME, Kind::Special("Home")),
        "end" => (KEY_END, Kind::Special("End")),
        "pgup" => (KEY_PAGEUP, Kind::Special("PgUp")),
        "pgdn" => (KEY_PAGEDOWN, Kind::Special("PgDn")),
        "up" => (KEY_UP, Kind::Special("↑")),
        "down" => (KEY_DOWN, Kind::Special("↓")),
        "left" => (KEY_LEFT, Kind::Special("←")),
        "right" => (KEY_RIGHT, Kind::Special("→")),
        "space" => (KEY_SPACE, Kind::Space),
        "shift" => (MOD_SHIFT_L, Kind::Modifier("Shift")),
        "shift_r" => (MOD_SHIFT_R, Kind::Modifier("Shift")),
        "ctrl" => (MOD_CTRL_L, Kind::Modifier("Ctrl")),
        "alt" => (MOD_ALT_L, Kind::Modifier("Alt")),
        "altgr" => (MOD_ALT_R, Kind::Modifier("AltGr")),
        "super" => (MOD_SUPER_L, Kind::Modifier("Super")),
        "abc" => (0, Kind::Symbols),
        "symbols" | "?123" => (0, Kind::Pane("symbols".to_string())),
        // The numpad family's own pages — `sym` on the pad, `pad` back.
        "sym" | "numpad-symbols" => (0, Kind::Pane("numpad-symbols".to_string())),
        "pad" | "numpad" => (0, Kind::Pane("numpad".to_string())),
        "emoji" => (0, Kind::Pane("emoji".to_string())),
        // The emoji pages' category strip: each jumps to its category
        // (the base name — tapping it on that category turns the page).
        "e-recent" => (0, Kind::Pane("emoji-recent".to_string())),
        "e-smileys" => (0, Kind::Pane("emoji-smileys".to_string())),
        "e-people" => (0, Kind::Pane("emoji-people".to_string())),
        "e-animals" => (0, Kind::Pane("emoji-animals".to_string())),
        "e-food" => (0, Kind::Pane("emoji-food".to_string())),
        "e-activities" => (0, Kind::Pane("emoji-activities".to_string())),
        "e-travel" => (0, Kind::Pane("emoji-travel".to_string())),
        "e-objects" => (0, Kind::Pane("emoji-objects".to_string())),
        "e-symbols" => (0, Kind::Pane("emoji-symbols".to_string())),
        "e-flags" => (0, Kind::Pane("emoji-flags".to_string())),
        "resize" => (0, Kind::Resize),
        "blank" => (0, Kind::Blank),
        _ => return None,
    };
    Some(Key { code, width, kind })
}

/// The emoji categories in strip order (`emoji-<cat>.txt`), each a
/// section of the one scrolling grid.
pub const EMOJI_CATS: &[&str] = &["smileys", "people", "animals", "food", "activities", "travel", "objects", "symbols", "flags"];

/// Cells per emoji grid row — denser than the 15-unit key grid since
/// the emoji pane is a flat sheet, not keycaps.
pub const EMOJI_COLS: usize = 18;
/// The category rail's width in key units, at the window's right edge.
pub const EMOJI_RAIL_W: f32 = 1.0;
/// A rail icon's height in row units — squarer cells than a fill, so the
/// ten of them scroll instead of squeezing.
pub const EMOJI_RAIL_CELL: f32 = 0.9;

/// The emoji strip's category icons: (section name, glyph, header title)
/// — recents first, then the categories in `EMOJI_CATS` order.
pub const EMOJI_NAV: &[(&str, &str, &str)] = &[
    ("emoji-recent", "🕘", "Recently used"),
    ("emoji-smileys", "😀", "Smileys & Emotion"),
    ("emoji-people", "👋", "People & Body"),
    ("emoji-animals", "🐻", "Animals & Nature"),
    ("emoji-food", "🍔", "Food & Drink"),
    ("emoji-activities", "⚽", "Activities"),
    ("emoji-travel", "🚗", "Travel & Places"),
    ("emoji-objects", "💡", "Objects"),
    ("emoji-symbols", "🔣", "Symbols"),
    ("emoji-flags", "🏁", "Flags"),
];

/// The category strip and nav row every emoji page ends with; the recent
/// page builds its rows around the same tail.
/// The emoji pane's pinned bottom row — the categories live in the top
/// strip, which scrolls the window instead of swapping pages.
pub const EMOJI_TAIL: &str = "abc:1.25 ?123:1.25 space:6.75 bksp:2 left down right resize:0.75\n";

/// A pane key's label: the emoji category icons the nav strip shows.
/// A page suffix (`emoji-smileys-2`) labels as its category.
pub fn pane_label(name: &str) -> &str {
    let name = name.rsplit_once('-').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())).map_or(name, |(base, _)| base);
    match name {
        "emoji" => "☺",
        "symbols" => "?123",
        "emoji-recent" => "🕘",
        "emoji-smileys" => "😀",
        "emoji-people" => "👋",
        "emoji-animals" => "🐻",
        "emoji-food" => "🍔",
        "emoji-activities" => "⚽",
        "emoji-travel" => "🚗",
        "emoji-objects" => "💡",
        "emoji-symbols" => "🔣",
        "emoji-flags" => "🏁",
        "numpad" => "123",
        "numpad-symbols" => "#+=",
        other => other,
    }
}

/// An evdev code for a `KEY_*` name (`KEY_PLAYPAUSE`, `KEY_102ND`, …).
fn evdev_code(name: &str) -> Option<u16> {
    (0..=767).map(evdev::KeyCode).find(|code| format!("{code:?}") == name).map(|code| code.0)
}

/// One key from a layout-file token: `name[:width]`.
fn parse_key(token: &str) -> Option<Key> {
    let (name, width) = match token.rsplit_once(':') {
        Some((name, w)) if !name.is_empty() && w.parse::<f32>().is_ok() => (name, w.parse().ok()?),
        _ => (token, 1.0),
    };
    if let Some(key) = named_key(name, width) {
        return Some(key);
    }
    if let Some(code) = name.strip_prefix("KEY_").and_then(|_| evdev_code(name)) {
        return Some(Key { code, width, kind: Kind::Char });
    }
    // Anything else types what it says: symbols, emoji, ".com".
    Some(Key { code: 0, width, kind: Kind::Text(name.to_string()) })
}

/// A layout file: `#` comments, one row per line of `name[:width]`
/// entries, an optional leading `weight <f>` scaling the row's height.
/// Panes describe the main block only — the function row is prepended
/// when it's on.
pub fn parse(text: &str) -> Option<Layout> {
    let mut layout = Layout { rows: Vec::new(), weights: Vec::new() };
    for line in text.lines() {
        // `#` only comments at a line's start — it's a symbol on panes.
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut tokens = line.split_whitespace().peekable();
        let mut weight = 1.0;
        if tokens.next_if_eq(&"weight").is_some() {
            weight = tokens.next().and_then(|w| w.parse().ok())?;
        }
        let row: Vec<Key> = tokens.map_while(parse_key).collect();
        if row.is_empty() {
            return None;
        }
        layout.weights.push(weight);
        layout.rows.push(row);
    }
    (!layout.rows.is_empty()).then_some(layout)
}

/// A layout by name: the user's `layouts/<name>.txt` wins, then the
/// copy the installer left, then the one built into the binary.
pub fn load(name: &str) -> Option<Layout> {
    for dir in std::iter::once(crate::config::data_dir()).chain(crate::config::system_data_dirs()).map(|d| d.join("layouts")) {
        if let Ok(text) = std::fs::read_to_string(dir.join(format!("{name}.txt")))
            && let Some(layout) = parse(&text)
        {
            return Some(layout);
        }
    }
    let text = match name {
        "symbols" => include_str!("../layouts/symbols.txt"),
        "symbols-programming" => include_str!("../layouts/symbols-programming.txt"),
        "symbols-cmd" => include_str!("../layouts/symbols-cmd.txt"),
        "numpad" => include_str!("../layouts/numpad.txt"),
        "numpad-symbols" => include_str!("../layouts/numpad-symbols.txt"),
        "email" => include_str!("../layouts/email.txt"),
        "url" => include_str!("../layouts/url.txt"),
        "emoji-smileys" => include_str!("../layouts/emoji-smileys.txt"),
        "emoji-people" => include_str!("../layouts/emoji-people.txt"),
        "emoji-animals" => include_str!("../layouts/emoji-animals.txt"),
        "emoji-food" => include_str!("../layouts/emoji-food.txt"),
        "emoji-activities" => include_str!("../layouts/emoji-activities.txt"),
        "emoji-travel" => include_str!("../layouts/emoji-travel.txt"),
        "emoji-objects" => include_str!("../layouts/emoji-objects.txt"),
        "emoji-symbols" => include_str!("../layouts/emoji-symbols.txt"),
        "emoji-flags" => include_str!("../layouts/emoji-flags.txt"),
        _ => return None,
    };
    parse(text)
}

#[cfg(test)]
mod tests {
    use evdev::KeyCode;

    #[test]
    fn function_row_codes_match_evdev() {
        let expected = [
            KeyCode::KEY_F1,
            KeyCode::KEY_F2,
            KeyCode::KEY_F3,
            KeyCode::KEY_F4,
            KeyCode::KEY_F5,
            KeyCode::KEY_F6,
            KeyCode::KEY_F7,
            KeyCode::KEY_F8,
            KeyCode::KEY_F9,
            KeyCode::KEY_F10,
            KeyCode::KEY_F11,
            KeyCode::KEY_F12,
            KeyCode::KEY_SYSRQ,
            KeyCode::KEY_INSERT,
            KeyCode::KEY_DELETE,
        ];
        let codes: Vec<u16> = super::rows(false, false, true)[0].iter().map(|k| k.code).collect();
        assert_eq!(codes, expected.iter().map(|k| k.0).collect::<Vec<_>>());
    }

    #[test]
    fn proportional_size_gives_square_keys() {
        for function_row in [true, false] {
            let h = super::proportional_height(1200.0, function_row, false);
            // A main row is exactly one key unit tall.
            let unit = (1200.0 - 2.0 * super::PAD) / super::UNITS;
            let row_h = (h - 2.0 * super::PAD) / (super::rows_weight(function_row));
            assert!((row_h - unit).abs() < 1e-3);
        }
    }

    #[test]
    fn up_arrow_sits_above_down_arrow() {
        let left_edge = |row: &[super::Key], code: u16| -> f32 { row.iter().take_while(|k| k.code != code).map(|k| k.width).sum() };
        let all = [(false, false), (false, true), (true, false), (true, true)];
        for (iso, altgr) in all {
            let rows = super::rows(iso, altgr, true);
            assert!((left_edge(&rows[4], 103) - left_edge(&rows[5], 108)).abs() < 1e-4);
        }
    }

    #[test]
    fn rows_are_fifteen_units() {
        let all = [(false, false), (false, true), (true, false), (true, true)];
        for row in all.into_iter().flat_map(|(iso, altgr)| super::rows(iso, altgr, true).rows) {
            let total: f32 = row.iter().map(|k| k.width).sum();
            assert!((total - super::UNITS).abs() < 1e-4, "row width {total}");
        }
    }

    #[test]
    fn strip_is_fifteen_units() {
        for docked in [false, true] {
            let empty = [0.0; super::SUGGESTION_SLOTS];
            let (left, right) = super::strip_items(docked, super::UNITS, &empty, false);
            let total: f32 = left.iter().chain(&right).map(|(_, w)| w).sum();
            assert!(right.is_empty() && (total - super::UNITS).abs() < 1e-4, "strip width {total}");
            // The pad's strip: the buttons keep their size, one slot takes
            // the rest of its ten units.
            let (left, right) = super::strip_items(docked, 10.0, &[0.0], false);
            let pad: f32 = left.iter().chain(&right).map(|(_, w)| w).sum();
            assert!((pad - 10.0).abs() < 1e-4, "pad strip width {pad}");
            // Split: Esc and the suggestions fill the left half's strip,
            // the controls go to the right cluster.
            let (left, right) = super::strip_items(docked, super::UNITS, &empty, true);
            assert!(!right.is_empty() && (left.iter().map(|(_, w)| w).sum::<f32>() - super::UNITS / 2.0).abs() < 1e-4);
        }
    }

    #[test]
    fn suggestion_slots_size_to_content() {
        // Empty slots hold a control's width; the ones with text split
        // the rest of the span proportionally to it.
        let sugg = [0.0, 2.0, 5.0, 0.0, 1.0];
        let span = 10.0;
        let ws = super::slot_widths(span, &sugg);
        assert_eq!(ws[0], super::EMPTY_SLOT_W);
        assert_eq!(ws[3], super::EMPTY_SLOT_W);
        let filled: f32 = [ws[1], ws[2], ws[4]].iter().sum();
        assert!((filled - (span - 2.0 * super::EMPTY_SLOT_W)).abs() < 1e-4);
        assert!((ws[1] * 2.5 - ws[2]).abs() < 1e-4, "proportional: {ws:?}");
        // Nothing with text: equal shares, as before.
        let ws = super::slot_widths(span, &[0.0; 5]);
        assert!(ws.iter().all(|&w| (w - 2.0).abs() < 1e-4));
    }

    #[test]
    fn targets_dont_overlap_and_grips_are_in_corners() {
        use super::Target;
        for function_row in [false, true] {
            let (w, h) = (1000.0, super::proportional_height(1000.0, function_row, false));
            let t = super::targets(
                w,
                h,
                function_row,
                false,
                0.0,
                false,
                &[0.0; super::SUGGESTION_SLOTS],
                &super::rows(true, true, true),
                None,
            );
            for (i, (a, _)) in t.iter().enumerate() {
                for (b, _) in &t[i + 1..] {
                    let overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                    assert!(!overlap, "{a:?} overlaps {b:?}");
                }
            }
            let find = |target| t.iter().find(|(_, x)| *x == target).unwrap().0;
            let rightmost = t.iter().map(|(r, _)| r.x + r.w).fold(0.0, f32::max);
            let bottom = t.iter().map(|(r, _)| r.y + r.h).fold(0.0, f32::max);
            // Resize in the bottom-right corner, Hide in the top-right.
            let (resize, hide) = (find(Target::Resize), find(Target::Hide));
            assert!((resize.x + resize.w - rightmost).abs() < 1e-2 && (resize.y + resize.h - bottom).abs() < 1e-2);
            assert!((hide.x + hide.w - rightmost).abs() < 1e-2 && t.iter().all(|(r, _)| r.y >= hide.y));
        }
    }

    #[test]
    fn layout_files_parse() {
        // The shipped symbols pane: five rows, literals and named keys.
        let pane = super::parse(include_str!("../layouts/symbols.txt")).expect("symbols.txt parses");
        assert_eq!(pane.rows.len(), 5);
        // The other shipped panes parse and tile the grid too.
        for (name, text) in [
            ("symbols-programming", include_str!("../layouts/symbols-programming.txt")),
            ("symbols-cmd", include_str!("../layouts/symbols-cmd.txt")),
            ("numpad", include_str!("../layouts/numpad.txt")),
            ("numpad-symbols", include_str!("../layouts/numpad-symbols.txt")),
            ("email", include_str!("../layouts/email.txt")),
            ("url", include_str!("../layouts/url.txt")),
        ] {
            let pane = super::parse(text).unwrap_or_else(|| panic!("{name} parses"));
            // The numpad family is narrow on purpose — the floating
            // keyboard shrinks to fit it.
            if name.starts_with("numpad") {
                continue;
            }
            for row in &pane.rows {
                let total: f32 = row.iter().map(|k| k.width).sum();
                assert!((total - super::UNITS).abs() < 1e-4, "{name} row width {total}");
            }
        }
        // Every emoji section parses; cells sit on the scroll grid's own
        // denser column count — the last row may be short (blank-padded
        // at merge).
        for cat in super::EMOJI_CATS {
            let name = format!("emoji-{cat}");
            let pane = super::load(&name).unwrap_or_else(|| panic!("{name} parses"));
            assert!(pane.rows.len() > 3, "{name} has rows");
            // Rows hold at most a screen's worth — the merge blank-pads
            // short rows, and a user's older copy may be less dense.
            for row in &pane.rows {
                assert!(row.len() <= super::EMOJI_COLS, "{name} row has {} cells", row.len());
            }
        }
        let tail = super::parse(super::EMOJI_TAIL).expect("the emoji tail parses");
        for row in &tail.rows {
            let total: f32 = row.iter().map(|k| k.width).sum();
            assert!((total - super::UNITS).abs() < 1e-4, "emoji tail row width {total}");
        }
        assert!(pane.weights.iter().all(|&w| w == 1.0));
        let at = pane.rows.iter().flatten().find(|k| matches!(&k.kind, super::Kind::Text(t) if t == "@")).expect("an @ key");
        assert_eq!(at.code, 0);
        assert!(pane.rows.iter().flatten().any(|k| k.kind == super::Kind::Symbols));
        assert!(pane.rows.iter().flatten().any(|k| k.code == super::KEY_BACKSPACE));
        // Every row is exactly 15 units wide.
        for row in &pane.rows {
            let total: f32 = row.iter().map(|k| k.width).sum();
            assert!((total - super::UNITS).abs() < 1e-4, "row width {total}");
        }
        // A bad row fails the whole file; comments and blanks are skipped.
        assert!(super::parse("# just a comment\n\n   ").is_none());
        let weighted = super::parse("weight 0.7 a b").unwrap();
        assert_eq!(weighted.weights, vec![0.7]);
    }

    #[test]
    fn resize_keeps_reasonable_key_shapes_and_limits() {
        let fr = false;
        let (min, max) = ((420.0, 170.0), (3000.0, 600.0));
        // Inside the aspect band the corner follows the pointer freely.
        assert_eq!(super::resize((1200.0, 600.0), false, fr, false, min, max), (1200, 600));
        // Past the band, height clamps to its edge, not the pointer.
        let rows_h = super::proportional_height(1200.0, fr, false) - 2.0 * super::PAD;
        let (_, h) = super::resize((1200.0, 10.0), false, fr, false, min, max);
        assert!((h as f32 - (2.0 * super::PAD + super::KEY_ASPECT_MIN * rows_h)).abs() <= 1.0);
        let rows_h = super::proportional_height(800.0, fr, false) - 2.0 * super::PAD;
        let (_, h) = super::resize((800.0, 5000.0), false, fr, false, min, max);
        assert!((h as f32 - (2.0 * super::PAD + super::KEY_ASPECT_MAX * rows_h)).abs() <= 1.0);
        // Taller than there is room above the bottom edge: capped.
        let (_, h) = super::resize((3000.0, 2000.0), false, fr, false, min, max);
        assert!(h as f32 <= 600.5);
        // Free: each side on its own, within limits.
        assert_eq!(super::resize((100.0, 5000.0), true, fr, false, min, max), (420, 600));
    }

    #[test]
    fn media_row_parses_names_and_fills() {
        let row = super::media_row("mute volumedown, KEY_PLAYPAUSE not_a_key");
        assert_eq!(row.len(), 3);
        assert_eq!(row.iter().map(|k| k.code).collect::<Vec<_>>(), vec![113, 114, 164]);
        // The keys spread to fill the row's fifteen units.
        let total: f32 = row.iter().map(|k| k.width).sum();
        assert!((total - super::UNITS).abs() < 1e-4);
        // Labels carry real text; volume keys have theme icon candidates.
        assert!(row.iter().all(|k| matches!(&k.kind, super::Kind::Special(l) if !l.is_empty())));
        assert_eq!(super::media_icon(113).unwrap().len(), 2);
        assert!(super::media_icon(59).is_none());
        // An empty or all-bad list gets the default set.
        assert_eq!(super::media_row(""), super::media_row(super::MEDIA_ROW_DEFAULT));
        assert_eq!(super::media_row("bogus"), super::media_row(super::MEDIA_ROW_DEFAULT));
        assert!(!super::media_row(super::MEDIA_ROW_DEFAULT).is_empty());
        // Over-long lists trim to the row.
        assert_eq!(super::media_row("f1 ".repeat(20).as_str()).len(), super::UNITS as usize);
    }

    #[test]
    fn media_row_parses_typed_entries() {
        use super::{Action, Kind};
        let row = super::media_row("mute, cmd:notify-send 'hi there', url:https://kde.org, app:org.kde.dolphin, key:playpause|media-play");
        assert_eq!(row.len(), 5);
        // A command keeps its spaces, a custom icon splits off the end.
        match &row[1].kind {
            Kind::Action(Action::Shell { cmd, icon }) => {
                assert_eq!(cmd, "notify-send 'hi there'");
                assert_eq!(icon.as_deref(), None);
            }
            _ => panic!("cmd entry parsed as {:?}", row[1].kind),
        }
        match &row[2].kind {
            Kind::Action(Action::Open { url, .. }) => assert_eq!(url, "https://kde.org"),
            _ => panic!("url entry parsed as {:?}", row[2].kind),
        }
        match &row[3].kind {
            Kind::Action(Action::Launch { id, .. }) => assert_eq!(id, "org.kde.dolphin"),
            _ => panic!("app entry parsed as {:?}", row[3].kind),
        }
        match &row[4].kind {
            Kind::Action(Action::Key { code, icon }) => {
                assert_eq!(*code, 164);
                assert_eq!(icon.as_deref(), Some("media-play"));
            }
            _ => panic!("key: entry parsed as {:?}", row[4].kind),
        }
        assert_eq!(row[4].code, 164);
        // A typed entry's fallback label exists; the icon list has a name.
        let action = match &row[1].kind {
            Kind::Action(a) => a,
            _ => panic!(),
        };
        assert!(!action.label().is_empty() && !action.icon_names().is_empty());
    }

    #[test]
    fn suggestions_fill_from_the_middle_out() {
        // Free strip: best guess centre, the rest alternating out.
        let order: Vec<usize> = (0..5).map(|s| super::suggestion_index(s, 5, false).unwrap()).collect();
        assert_eq!(order, [3, 1, 0, 2, 4]);
        // The chip takes the centre: the words slide past it.
        let order: Vec<usize> = (0..5).filter_map(|s| super::suggestion_index(s, 5, true)).collect();
        assert_eq!(order, [2, 0, 1, 3]);
        assert_eq!(super::suggestion_index(2, 5, true), None);
        // One slot is just slot 0 either way.
        assert_eq!(super::suggestion_index(0, 1, false), Some(0));
        assert_eq!(super::suggestion_index(0, 1, true), None);
        assert_eq!(super::suggestion_index(1, 1, false), None);
    }
}
