//! What a click types. Takes a key or suggestion click and returns what to
//! send; knows nothing about Wayland, uinput or the screen, so it can be tested
//! against real XKB layouts.

use std::time::{Duration, Instant};

use crate::keymap::{self, SystemKeymap, Typed};
use crate::layout::{self, Action, Key, Kind};
use crate::modifiers::Modifiers;

/// How quickly the second space of `double_space_period` must follow. Two
/// deliberate taps on a touch keyboard are slower than on a real one.
const DOUBLE_SPACE: Duration = Duration::from_millis(700);

/// Something for the app to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Type text: through the input method when a text field is focused,
    /// otherwise as key presses on the system layout.
    Text(String),
    /// Tap a key through uinput with these keys held.
    Key { code: u16, held: Vec<u16> },
    /// Replace `delete`, just typed, with `text`.
    Replace { delete: String, text: String },
    /// Remember a finished word for suggestions.
    Learn(String),
    /// Remember that the second word was typed right after the first.
    LearnPair(String, String),
    /// A media row entry that isn't a key: run a command, open a URL,
    /// launch an app. The app runs it; the field sees nothing.
    Action(Action),
}

#[derive(Default)]
pub struct Typing {
    mods: Modifiers,
    /// Samsung-style modifier taps (`modifier_tap`): a tap cycles
    /// off → one-shot → locked → off and a locked Shift is caps.
    /// Off: a tap sends the modifier alone; a long press cycles.
    tap_mode: bool,
    /// The modifiers `tap_mode` applies to (`tap_modifiers`): a tap on the
    /// rest sends the modifier alone — the usual fire-once keys like Super.
    tap_mods: Vec<u16>,
    /// When a modifier's one-shot was tapped on, for the double-tap-to-lock
    /// window: a quick second tap locks (Shift's caps rule, now general).
    mod_tap_at: Option<(u16, Instant)>,
    /// `caps_double_tap_ms`: Shift's one-shot + a tap inside it is caps;
    /// outside it, off.
    caps_window: Duration,
    /// The word being typed, for suggestions.
    word: String,
    /// The last finished word, while only a space has come after it: next
    /// words are suggested for it, and the next word is learned as its pair.
    previous: Option<String>,
    /// A password or other sensitive field: learn nothing.
    pub sensitive: bool,
    /// The last thing typed was an accepted suggestion and the space after
    /// it, so punctuation typed next replaces that space ("hello ." -> "hello.").
    auto_space: bool,
    /// What a digit or symbol ended (see `Undo`), until the next key.
    restorable: Option<Undo>,
    /// The last key undid a digit or symbol (see `Undo`).
    undid: bool,
    /// `auto_caps`: a sentence start arms a one-shot Shift.
    auto_caps: bool,
    /// `double_space_period`: a second space right after a word types ". ".
    double_space: bool,
    /// The "?123" symbols layer is up: Char keys type `symbol_label`.
    symbols: bool,
    /// The last character a key sent, for sentence boundaries.
    last_char: Option<char>,
    /// What preceded the last space emitted, and when.
    last_space: Option<(char, Instant)>,
    /// The sink's view of the text before the cursor, refreshed at each
    /// press: a key can check the real field where our own bookkeeping
    /// was cleared (a backspace, a field reset). `last_char` fills in
    /// where the field can't be read.
    field_before: Option<String>,
    /// The ". " a double space just made: the very next Backspace undoes
    /// it into "  ".
    period_undo: bool,
    /// A sentence boundary was just typed: arm Shift after the key's
    /// modifiers clear (see `sentence_start`).
    cap_next: bool,
    /// Digits typed while Alt is armed stack into an altcode — the OEM
    /// page by default, the ANSI page with a leading zero, or raw hex
    /// once `+` opens that run. A non-digit key — or Alt again — commits
    /// the mapped char.
    /// A pending altcode: the accumulated value, its page, digits typed.
    alt_code: Option<(u32, AltKind, u8)>,
    /// `altcodes`: whether Alt + digits stacks a code at all.
    altcodes: bool,
}

/// The state before a digit or symbol ended a word (or the chain after a
/// word's space). If the very next key is Backspace, it deletes that one
/// character and this comes back, undoing a misclick on the number row just
/// below the suggestion strip. Learning the ended word waits for that key.
struct Undo {
    word: String,
    previous: Option<String>,
    /// Learn/LearnPair outputs held back; sent on any key but Backspace.
    learn: Vec<Output>,
}

/// What an Alt + digits run builds: the OEM page (CP437) by default,
/// the ANSI page (CP1252) after a leading zero, or a raw Unicode code
/// point once `+` opens a hex run — EnableHexNumpad's convention.
#[derive(Clone, Copy, PartialEq)]
pub enum AltKind {
    Oem,
    Ansi,
    Hex,
}

/// Punctuation that goes right after a word, without a space before it.
fn attaches_to_word(text: &str) -> bool {
    matches!(text, "." | "," | "!" | "?" | ";" | ":")
}

impl Typing {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the word being typed, for previews (`--render-png`).
    pub fn set_word(&mut self, word: &str) {
        self.word = word.to_string();
    }

    pub fn word(&self) -> &str {
        &self.word
    }

    /// The finished word to suggest next words for, if any.
    pub fn previous(&self) -> Option<&str> {
        self.previous.as_deref()
    }

    /// Whether the "?123" symbols layer is up.
    pub fn symbols(&self) -> bool {
        self.symbols
    }

    /// Force the layer — a settings change can turn it off under the pane.
    pub fn set_symbols(&mut self, on: bool) {
        self.symbols = on;
    }

    /// `altcodes`: whether Alt + digits stacks a code point at all.
    pub fn set_altcodes(&mut self, on: bool) {
        self.altcodes = on;
        if !on {
            self.alt_code = None;
        }
    }

    /// The altcode run's value, kind, and the char it would type.
    pub fn alt_code(&self) -> Option<(u32, AltKind, char)> {
        let (code, kind, _) = self.alt_code?;
        let c = match kind {
            AltKind::Ansi => crate::altcodes::char_for(code, true),
            AltKind::Oem => crate::altcodes::char_for(code, false),
            AltKind::Hex => char::from_u32(code).filter(|c| !c.is_control()),
        }?;
        Some((code, kind, c))
    }

    /// Drop a pending altcode — a hidden or refocused board starts clean.
    pub fn alt_reset(&mut self) {
        self.alt_code = None;
    }

    /// Caps lock: under `tap_mode` a locked Shift is caps (letters only,
    /// not shifted digits).
    pub fn caps(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m) && self.tap_cycles(m) && self.mods.is_locked(m))
    }

    pub fn mods_mut(&mut self) -> &mut Modifiers {
        &mut self.mods
    }

    pub fn mods(&self) -> &Modifiers {
        &self.mods
    }

    /// A modifier other than Shift is on, so keys go out as shortcuts.
    pub fn command_active(&self) -> bool {
        self.command_modifier().is_some()
    }

    /// The command modifier that is on, so its shortcut hints can show.
    pub fn command_modifier(&self) -> Option<u16> {
        self.mods.emit_active().into_iter().find(|&m| !layout::is_shift(m))
    }

    /// Shift counts as held for what a key types: a one-shot always does;
    /// under `tap_mode` a locked Shift is caps instead of a held Shift.
    pub fn shift_held(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m) && (!self.tap_cycles(m) || !self.mods.is_locked(m)))
    }

    /// A Shift modifier is on at all (one-shot or locked).
    pub fn shift_active(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m))
    }

    /// Clear one-shot modifiers; locked ones stay.
    pub fn clear_mods(&mut self) {
        self.mods.clear_one_shot();
    }

    /// Set the `modifier_tap` mode.
    pub fn set_tap_mode(&mut self, tap_mode: bool) {
        self.tap_mode = tap_mode;
    }

    /// Set the `tap_modifiers` list (`tap_mode` must also be on).
    pub fn set_tap_modifiers(&mut self, mods: Vec<u16>) {
        self.tap_mods = mods;
    }

    /// Whether a tap on `code` cycles one-shot → locked → off (vs. sending
    /// the modifier alone). Fn always does — a lone KEY_FN press types
    /// nothing, so arming is the only useful tap — and the linked Shift
    /// reads as its `shift` name.
    pub fn tap_cycles(&self, code: u16) -> bool {
        code == layout::KEY_FN || (self.tap_mode && self.tap_mods.contains(&layout::canonical_modifier(code)))
    }

    /// `caps_double_tap_ms`.
    pub fn set_caps_window(&mut self, ms: u64) {
        self.caps_window = Duration::from_millis(ms);
    }

    /// Set `auto_caps`.
    pub fn set_auto_caps(&mut self, on: bool) {
        self.auto_caps = on;
    }

    /// Set `double_space_period`.
    pub fn set_double_space(&mut self, on: bool) {
        self.double_space = on;
    }

    /// The sink's view of the text before the cursor (see `field_before`).
    pub fn set_field_before(&mut self, text: Option<String>) {
        self.field_before = text;
    }

    /// A sentence start (an empty field, after ". "/"! "/"? ", or a
    /// newline): `auto_caps` one-shots Shift for the next letter. Never disarms.
    pub fn sentence_start(&mut self) {
        if self.auto_caps && !self.shift_active() && !self.caps() {
            self.mods.arm(layout::MOD_SHIFT_L);
        }
    }

    /// A click on a modifier. One that's on (one-shot or locked) turns off;
    /// otherwise the key is sent on its own, like tapping the physical key
    /// (Super opens the launcher). Other modifiers are neither added nor used up.
    fn modifier_click(&mut self, code: u16) -> Vec<Output> {
        if self.mods.is_active(code) {
            self.mods.release(code);
            return Vec::new();
        }
        let mut out = vec![Output::Key { code, held: Vec::new() }];
        out.extend(self.end_word(false));
        out
    }

    /// Turn off modifiers whose key is no longer on the keyboard (AltGr after
    /// a switch to a layout without it): nothing could turn them off again.
    pub fn drop_mods(&mut self, present: impl Fn(u16) -> bool) {
        self.mods.retain(present);
    }

    /// The text field changed under us (focus moved, the app reset its
    /// content): forget the word, and a dead key waiting for its letter,
    /// which the app never saw. Learns nothing.
    pub fn field_reset(&mut self, keymap: Option<&mut SystemKeymap>) -> Vec<Output> {
        if let Some(km) = keymap {
            km.reset_compose();
        }
        // A reset can also mean that learning has just been enabled.
        // Do not flush undo's previous word into the new state.
        self.restorable = None;
        self.last_char = None;
        self.last_space = None;
        self.period_undo = false;
        self.cap_next = false;
        self.end_word(false)
    }

    /// A long press (or right click) on a modifier. On a tap-cycling
    /// modifier the cycle is the tap; its long press instead sends the
    /// modifier alone — except Shift, where it engages caps (locked
    /// Shift). On the rest a long press cycles off → one-shot → locked →
    /// off: the "hold to arm" gesture for fire-once keys like Super.
    pub fn long_press(&mut self, code: u16) -> Vec<Output> {
        // Fn never emits — a long press cycles arm → lock → off like a
        // fire-once key's.
        if !self.tap_cycles(code) || code == layout::KEY_FN {
            self.mods.cycle(code);
            return Vec::new();
        }
        if layout::is_shift(code) {
            self.mods.lock(code);
            Vec::new()
        } else if self.mods.is_active(code) {
            self.mods.release(code);
            Vec::new()
        } else {
            vec![Output::Key { code, held: Vec::new() }]
        }
    }

    pub fn cancel_long_press(&mut self, code: u16, previous: crate::modifiers::Latch) {
        self.mods.restore(code, previous);
    }

    /// A finger rests on a modifier while others type: on until it lifts.
    /// Not a lock, so a held Shift is not caps under tap mode.
    pub fn hold_modifier(&mut self, code: u16) {
        self.mods.hold(code);
    }

    /// The finger lifted.
    pub fn release_modifier(&mut self, code: u16) {
        self.mods.release(code);
    }

    /// End the current word, learning it if `learn` and it's worth learning.
    /// Anything but a space after it (see `finish_word`) means no next words.
    pub fn end_word(&mut self, learn: bool) -> Vec<Output> {
        self.finish_word(learn, false)
    }

    /// End the current word. `then_space`: a space followed it, so it stays
    /// as the previous word for next-word suggestions.
    fn finish_word(&mut self, learn: bool, then_space: bool) -> Vec<Output> {
        self.auto_space = false;
        let mut out = self.flush_undo();
        let word = std::mem::take(&mut self.word);
        let previous = self.previous.take();
        if !learn || self.sensitive || word.is_empty() {
            return out;
        }
        if let Some(previous) = previous {
            out.push(Output::LearnPair(previous, word.clone()));
        }
        // One-letter words are too short to suggest, but "I" and "a" still pair.
        if word.chars().count() > 1 {
            out.push(Output::Learn(word.clone()));
        }
        if then_space {
            self.previous = Some(word);
        }
        out
    }

    /// A Backspace as the next key would undo the last key (see `Undo`).
    pub fn can_undo(&self) -> bool {
        self.restorable.is_some()
    }

    /// The last key was a Backspace that undid a digit or symbol.
    pub fn undid(&self) -> bool {
        self.undid
    }

    /// Give up the chance to undo: the held-back learning goes out.
    fn flush_undo(&mut self) -> Vec<Output> {
        self.restorable.take().map(|undo| undo.learn).unwrap_or_default()
    }

    /// A decided piece of text commits: a double space becomes ". ", a
    /// suggestion's space is taken back, and word tracking follows what
    /// went out. The Char arm and `Text` keys share it.
    fn emit_text(&mut self, text: String, auto_space: bool, out: &mut Vec<Output>) {
        let wordy = text.chars().all(|c| c.is_alphabetic() || c == '\'');
        let replaced = auto_space && attaches_to_word(&text);
        // A second space right after a word: ". " instead.
        let double_space = text == " "
            && self.double_space
            && self.last_space.is_some_and(|(before, at)| at.elapsed() < DOUBLE_SPACE && (before.is_alphanumeric() || before == '\''));
        if double_space {
            self.last_space = None;
            self.last_char = Some(' ');
            self.cap_next = true;
            self.period_undo = true;
            out.push(Output::Replace { delete: " ".into(), text: ". ".into() });
        } else {
            if text == " " {
                // The char before this space: the field's own text where
                // it can be read — it survives the backspaces and resets
                // that clear `last_char` — which is the fallback.
                let before = self.field_before.as_deref().and_then(|t| t.chars().last()).or(self.last_char);
                self.cap_next |= matches!(before, Some('.' | '!' | '?'));
                self.last_space = before.map(|c| (c, Instant::now()));
            } else {
                // The window is for a second space right after the first —
                // a key between ends it.
                self.last_space = None;
            }
            if replaced {
                out.push(Output::Replace { delete: " ".into(), text: text.clone() });
            } else {
                out.push(Output::Text(text.clone()));
            }
            if wordy {
                self.word.push_str(&text);
            } else if text != " " && !replaced && text.chars().count() == 1 {
                // One Backspace deletes exactly this character, so
                // keep what it ended in case that comes next.
                let (word, previous) = (self.word.clone(), self.previous.clone());
                let learn = self.finish_word(true, false);
                self.restorable = Some(Undo { word, previous, learn });
            } else {
                out.extend(self.finish_word(true, text == " "));
            }
            self.last_char = text.chars().last();
        }
    }

    /// A pending altcode commits its char. Hex runs reach every point —
    /// control chars can't ride the wire (a NUL outright breaks
    /// commit_string), and pages' empty slots type nothing.
    fn alt_commit(&mut self, auto_space: bool, out: &mut Vec<Output>) {
        let Some((code, kind, _)) = self.alt_code.take() else { return };
        let c = match kind {
            AltKind::Ansi => crate::altcodes::char_for(code, true),
            AltKind::Oem => crate::altcodes::char_for(code, false),
            AltKind::Hex => char::from_u32(code),
        };
        if let Some(c) = c.filter(|c| !c.is_control()) {
            self.emit_text(c.to_string(), auto_space, out);
        }
    }

    /// A click on `key`; `right_click` shifts a character key. A modifier
    /// gets the same click either way (see `modifier_click`).
    pub fn key(&mut self, key: &Key, right_click: bool, keymap: Option<&mut SystemKeymap>) -> Vec<Output> {
        // Only the very next key can take back the space after a suggestion.
        let auto_space = std::mem::take(&mut self.auto_space);
        // And only the very next Backspace undoes a double space's ". ".
        let period_undo = std::mem::take(&mut self.period_undo);
        // Likewise, only the very next key can undo a digit or symbol.
        self.undid = false;
        let undo = self.restorable.take();
        let undoing = undo.is_some()
            && key.code == layout::KEY_BACKSPACE
            && !self.command_active()
            && !keymap.as_ref().is_some_and(|km| km.compose_pending());
        let mut out = Vec::new();
        if let Some(undo) = undo {
            if undoing {
                // The misclicked character is about to be deleted.
                self.word = undo.word;
                self.previous = undo.previous;
                self.undid = true;
                self.last_char = None;
                self.last_space = None;
                out.push(Output::Key { code: key.code, held: self.mods.emit_active() });
                self.clear_mods();
                return out;
            }
            out.extend(undo.learn);
        }
        // Alt + digits stacks an altcode instead of a shortcut: the
        // run's digits build the value while Alt stays armed (the early
        // return keeps a one-shot from releasing on the first digit),
        // and a non-digit key — or Alt again — commits the mapped char.
        // `+` opens a hex run (EnableHexNumpad's convention): letters
        // a–f count as digits, and the committed char is the raw code
        // point — Linux's native Unicode input, no toolkit needed.
        let alt_on = self.altcodes && self.mods.active().contains(&layout::MOD_ALT_L);
        let hex_on = matches!(self.alt_code, Some((_, AltKind::Hex, _)));
        let mut keymap = keymap;
        let mut label = |code: u16| keymap.as_mut().and_then(|km| km.label(code, self.shift_held(), self.caps()));
        let digit = match &key.kind {
            Kind::Char | Kind::Space => match key.code {
                // The number row, evdev order KEY_1..KEY_0.
                c @ 2..=11 => Some((if c == 11 { 0 } else { c - 1 }) as u32),
                _ if hex_on => label(key.code).and_then(|l| u32::from_str_radix(&l, 16).ok()).filter(|&n| n >= 10),
                _ => None,
            },
            Kind::Text(t) if hex_on => u32::from_str_radix(t, 16).ok(),
            Kind::Text(t) => t.parse::<u32>().ok().filter(|&n| n < 10),
            _ => None,
        };
        let plus = match &key.kind {
            Kind::Text(t) => t == "+",
            Kind::Char | Kind::Space => label(key.code).as_deref() == Some("+"),
            _ => false,
        };
        let alt_key = matches!(key.kind, Kind::Modifier(_)) && key.code == layout::MOD_ALT_L;
        // An open run ends on a non-digit (not a modifier — those just
        // cycle themselves), an Alt tap, or max length — never on Alt
        // spending, which a one-shot does after any cleared key.
        if self.alt_code.is_some() {
            if let Some(d) = digit {
                let (acc, kind, count) = self.alt_code.as_mut().unwrap();
                *acc = match kind {
                    AltKind::Hex => (*acc * 16 + d).min(0x10FFFF),
                    _ => (*acc * 10 + d).min(0x10FFFF),
                };
                *count += 1;
                // 0x10FFFF needs at most six hex or seven decimal digits.
                let max = if matches!(kind, AltKind::Hex) { 6 } else { 7 };
                if *count >= max {
                    self.alt_commit(auto_space, &mut out);
                }
                return out;
            }
            if alt_key || !matches!(key.kind, Kind::Modifier(_)) {
                self.alt_commit(auto_space, &mut out);
                // A modifier key's own arm settles its state — an Alt
                // tap committing must not be re-armed by a clear.
                if !matches!(key.kind, Kind::Modifier(_)) {
                    self.clear_mods();
                }
            }
        }
        if alt_on && plus && self.alt_code.is_none() {
            self.alt_code = Some((0, AltKind::Hex, 0));
            return out;
        }
        if alt_on && let Some(d) = digit {
            self.alt_code = Some((d, if d == 0 { AltKind::Ansi } else { AltKind::Oem }, 1));
            return out;
        }
        match &key.kind {
            // Spacer cells pad a grid; they type nothing.
            Kind::Resize | Kind::Blank | Kind::Header(_) => return out,
            // A media row action: the app runs it, the field sees nothing.
            Kind::Action(action) => {
                out.push(Output::Action(action.clone()));
            }
            Kind::Modifier(_) => {
                // Tap-cycling modifiers arm one-shot on a tap; a second
                // tap inside the window locks (a locked Shift is caps),
                // a slow one toggles off. A tap on a different modifier
                // arms it alongside — the armed group releases together
                // on the next key. The rest send the modifier alone, as
                // a click always has. The two Shift keys are one button.
                let code = layout::canonical_modifier(key.code);
                if self.tap_cycles(code) {
                    if self.mods.is_one_shot(code) {
                        // A tap on an armed modifier: inside the window a
                        // deliberate double tap locks it; a slow second
                        // tap just toggles it off — Shift's caps rule.
                        let double = self.mod_tap_at.is_some_and(|(c, at)| c == code && at.elapsed() < self.caps_window);
                        if double {
                            self.mods.lock(code);
                        } else {
                            self.mods.release(code);
                        }
                    } else {
                        self.mods.cycle(code);
                        if self.mods.is_one_shot(code) {
                            self.mod_tap_at = Some((code, Instant::now()));
                        }
                    }
                } else {
                    out.extend(self.modifier_click(code));
                }
                return out;
            }
            Kind::Symbols => {
                self.symbols = !self.symbols;
                self.clear_mods();
                return out;
            }
            // A pane key jumps to another pane — it stays on the layer.
            Kind::Pane(_) => {
                self.symbols = true;
                self.clear_mods();
                return out;
            }
            Kind::Special(_) => {
                // Enter is the way off the symbols layer, like on GBoard;
                // Backspace keeps it — it deletes the symbol just typed.
                if key.code == layout::KEY_ENTER {
                    self.symbols = false;
                }
                let backspace = key.code == layout::KEY_BACKSPACE && !self.command_active();
                if backspace && period_undo {
                    // Undo the ". " a double space just made — the quick
                    // way to type real double spaces, e.g. in code.
                    out.push(Output::Replace { delete: ". ".into(), text: "  ".into() });
                    self.last_char = Some(' ');
                    self.last_space = None;
                } else if backspace
                    && let Some(km) = keymap
                    && km.compose_pending()
                {
                    // The accent is pending locally. The app has nothing to delete.
                    km.reset_compose();
                } else {
                    out.push(Output::Key { code: key.code, held: self.mods.emit_active() });
                    // A newline also starts a sentence.
                    self.cap_next |= key.code == layout::KEY_ENTER;
                    self.last_char = None;
                    self.last_space = None;
                    if !backspace {
                        let learn = matches!(key.code, layout::KEY_ENTER | layout::KEY_TAB);
                        out.extend(self.end_word(learn));
                    } else if self.word.pop().is_none() {
                        // The space after the previous word is gone.
                        self.previous = None;
                    }
                }
            }
            // A Text key types its label — no keymap, no shifting. It's the
            // whole point of the symbols pane, so the layer stays up.
            Kind::Text(text) => self.emit_text(text.clone(), auto_space, &mut out),
            Kind::Space | Kind::Char => match keymap {
                Some(km) if !self.command_active() || self.symbols => {
                    let shift = right_click || self.shift_held();
                    let typed = km.press(key.code, shift, self.caps());
                    // Space is a way off the symbols layer, like Enter —
                    // GBoard's ?123 convention. Char keys on the pane are
                    // the digits row and keep it up.
                    if self.symbols && key.kind == Kind::Space {
                        self.symbols = false;
                    }
                    if let Typed::Text(text) = typed {
                        self.emit_text(text, auto_space, &mut out);
                    }
                }
                _ => {
                    let mut held = self.mods.emit_active();
                    if right_click && !self.shift_active() {
                        held.push(keymap::shift_code());
                    }
                    out.push(Output::Key { code: key.code, held });
                    out.extend(self.end_word(false));
                    self.last_char = None;
                    self.last_space = None;
                }
            },
        }
        self.clear_mods();
        if std::mem::take(&mut self.cap_next) {
            self.sentence_start();
        }
        out
    }

    /// A word delete from a backspace swipe (Ctrl+Backspace): the word in
    /// the field is gone, so the word and the space before it are forgotten.
    pub fn word_delete(&mut self) -> Vec<Output> {
        self.restorable = None;
        self.word.clear();
        self.previous = None;
        self.last_char = None;
        self.last_space = None;
        vec![Output::Key { code: layout::KEY_BACKSPACE, held: vec![layout::MOD_CTRL_L] }]
    }

    /// A pick from the alternates popup: the press's `typed` was held back
    /// and never sent, so `pick` simply goes out. `word` already recorded
    /// `typed`, so its end swaps to the pick.
    pub fn pick_alternate(&mut self, typed: &str, pick: &str) -> Vec<Output> {
        self.undid = false;
        self.auto_space = false;
        self.last_char = pick.chars().last();
        self.last_space = None;
        if self.word.ends_with(typed) {
            self.word.truncate(self.word.len() - typed.len());
            if pick.chars().all(|c| c.is_alphabetic() || c == '\'') {
                self.word.push_str(pick);
            }
        }
        self.clear_mods();
        vec![Output::Text(pick.into())]
    }

    /// A click on a suggestion: complete the word and add a space.
    pub fn accept(&mut self, suggestion: &str) -> Vec<Output> {
        let mut out = self.flush_undo();
        let typed = std::mem::take(&mut self.word);
        out.push(match suggestion.strip_prefix(typed.as_str()) {
            Some(rest) => Output::Text(format!("{rest} ")),
            // e.g. "dont" -> "don't": replace the typed word.
            None => Output::Replace { delete: typed, text: format!("{suggestion} ") },
        });
        self.word = suggestion.to_string();
        out.extend(self.finish_word(true, true));
        self.auto_space = true;
        // The suggestion went out with a space after it, for double-space.
        self.last_char = Some(' ');
        self.last_space = suggestion.chars().last().map(|c| (c, Instant::now()));
        self.clear_mods();
        out
    }
}

/// Finished words (`Output::Learn`, `Output::LearnPair`) waiting for their
/// field to show them. A word is learned only once the field shows it right
/// before the cursor, so a field that never does, such as a terminal behind
/// a field that seemed to have focus, learns nothing.
#[derive(Default)]
pub struct Unconfirmed(Vec<Output>);

impl Unconfirmed {
    /// Hold `learning` until its field shows it. Learning held for an
    /// earlier word is dropped: that word never showed.
    pub fn hold(&mut self, learning: Output) {
        let word = learned_word(&learning).to_string();
        self.0.retain(|held| learned_word(held) == word);
        self.0.push(learning);
    }

    /// Take the learning the field now shows. `shows` gets a word, or the
    /// word before it and the word, and says whether they are the last words
    /// before the cursor in the field's report of its text.
    pub fn confirmed(&mut self, shows: impl Fn(&[&str]) -> bool) -> Vec<Output> {
        let (shown, waiting) = std::mem::take(&mut self.0).into_iter().partition(|learning| match learning {
            Output::Learn(word) => shows(&[word]),
            Output::LearnPair(previous, word) => shows(&[previous, word]),
            _ => false,
        });
        self.0 = waiting;
        shown
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The word an `Output::Learn` or `Output::LearnPair` is for.
fn learned_word(output: &Output) -> &str {
    match output {
        Output::Learn(word) | Output::LearnPair(_, word) => word,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{KEY_BACKSPACE, KEY_ENTER, KEY_SPACE, MOD_ALT_R, MOD_CTRL_L, MOD_SHIFT_L, MOD_SHIFT_R, MOD_SUPER_L};

    const KEY_A: u16 = 30;
    const KEY_C: u16 = 46;
    const KEY_E: u16 = 18;
    const KEY_H: u16 = 35;
    const KEY_I: u16 = 23;
    const KEY_M: u16 = 50;
    const KEY_Q: u16 = 16;
    const KEY_1: u16 = 2;
    const KEY_4: u16 = 5;
    const KEY_5: u16 = 6;
    const KEY_9: u16 = 10;
    const KEY_O: u16 = 24;
    const KEY_R: u16 = 19;
    const KEY_W: u16 = 17;
    const KEY_L: u16 = 38;
    const KEY_MINUS: u16 = 12;
    const KEY_SEMICOLON: u16 = 39;
    const KEY_COMMA: u16 = 51;
    const KEY_DOT: u16 = 52;
    const KEY_SLASH: u16 = 53;
    /// Left of 1: `^` (dead) on German.
    const KEY_GRAVE: u16 = 41;

    fn find(code: u16) -> Key {
        [false, true]
            .iter()
            .flat_map(|&iso| layout::rows(iso, true, true).rows)
            .flatten()
            .find(|k| k.code == code)
            .unwrap_or_else(|| panic!("no key {code}"))
    }

    struct Test {
        typing: Typing,
        km: SystemKeymap,
    }

    impl Test {
        fn new(layout: &str) -> Self {
            Test { typing: Typing::new(), km: keymap::for_layout(layout, "") }
        }

        fn click(&mut self, code: u16) -> Vec<Output> {
            self.typing.key(&find(code), false, Some(&mut self.km))
        }

        fn right_click(&mut self, code: u16) -> Vec<Output> {
            self.typing.key(&find(code), true, Some(&mut self.km))
        }

        /// Long-press a modifier once: armed for one key.
        fn arm(&mut self, code: u16) {
            self.typing.long_press(code);
        }

        /// Lock a modifier directly — the tap paths are covered in the
        /// click tests; this skips the double-tap dance.
        fn lock(&mut self, code: u16) {
            self.typing.mods_mut().lock(code);
        }

        /// Click keys and collect the text they type.
        fn type_keys(&mut self, codes: &[u16]) -> String {
            let mut text = String::new();
            for &code in codes {
                for o in self.click(code) {
                    if let Output::Text(t) = o {
                        text += &t;
                    }
                }
            }
            text
        }

        /// `modifier_tap = toggle`, with every named modifier tap-cycling.
        fn tap_mode(&mut self) {
            self.typing.set_tap_mode(true);
            self.typing.set_tap_modifiers(layout::tap_modifiers("shift ctrl alt altgr super"));
            self.typing.set_caps_window(300);
        }
    }

    fn text(s: &str) -> Output {
        Output::Text(s.into())
    }

    #[test]
    fn letters_type_and_build_the_word() {
        let mut t = Test::new("us");
        assert_eq!(t.click(KEY_H), [text("h")]);
        assert_eq!(t.click(KEY_I), [text("i")]);
        assert_eq!(t.typing.word(), "hi");
    }

    #[test]
    fn space_ends_the_word_and_learns_it() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hi".into())]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn one_letter_words_and_password_fields_learn_nothing() {
        let mut t = Test::new("us");
        t.click(KEY_A);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        t.typing.sensitive = true;
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_ENTER), [Output::Key { code: KEY_ENTER, held: vec![] }]);
    }

    #[test]
    fn shift_long_press_arms_it_and_a_second_locks_it() {
        let mut t = Test::new("us");
        t.arm(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        t.lock(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I, KEY_1]), "HI!");
        // A third long press turns it off.
        t.typing.long_press(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn clicking_an_active_modifier_turns_it_off() {
        let mut t = Test::new("us");
        for code in [MOD_SHIFT_L, MOD_CTRL_L, MOD_SUPER_L] {
            t.arm(code);
            assert!(t.click(code).is_empty());
            assert!(!t.typing.mods().is_active(code));
            t.lock(code);
            assert!(t.click(code).is_empty());
            assert!(!t.typing.mods().is_active(code));
        }
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn fn_arms_without_emitting_and_never_reaches_the_field() {
        let mut t = Test::new("us");
        // A tap arms one-shot even without `modifier_tap`; nothing emits —
        // apps have no Fn keycode to see.
        assert!(t.click(layout::KEY_FN).is_empty());
        assert!(t.typing.mods().is_active(layout::KEY_FN));
        // A key under armed Fn goes out bare — Fn is not in `held`.
        assert_eq!(t.click(63), [Output::Key { code: 63, held: vec![] }]);
        assert!(!t.typing.mods().is_active(layout::KEY_FN));
    }

    #[test]
    fn fn_long_press_cycles_instead_of_emitting() {
        let mut t = Test::new("us");
        assert!(t.typing.long_press(layout::KEY_FN).is_empty());
        assert!(t.typing.mods().is_active(layout::KEY_FN));
    }

    const SUPER_ALONE: [Output; 1] = [Output::Key { code: MOD_SUPER_L, held: vec![] }];

    #[test]
    fn super_click_sends_super_alone() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.typing.word(), "");
        // Nothing stays armed: the next key types normally, and every click
        // opens the launcher.
        assert_eq!(t.click(KEY_E), [text("e")]);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn super_click_leaves_other_modifiers_out_and_untouched() {
        let mut t = Test::new("us");
        t.lock(MOD_CTRL_L);
        t.arm(MOD_SHIFT_L);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.typing.mods().active(), vec![MOD_CTRL_L, MOD_SHIFT_L]);
    }

    #[test]
    fn super_long_press_arms_it_for_a_shortcut() {
        let mut t = Test::new("us");
        t.arm(MOD_SUPER_L);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn super_second_long_press_locks_it() {
        let mut t = Test::new("us");
        t.lock(MOD_SUPER_L);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert!(t.click(MOD_SUPER_L).is_empty()); // unlock, no launcher
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn right_shift_works_like_left() {
        let mut t = Test::new("us");
        t.arm(MOD_SHIFT_R);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        t.lock(MOD_SHIFT_R);
        assert_eq!(t.type_keys(&[KEY_H, KEY_1]), "H!");
    }

    #[test]
    fn caps_shifts_letters_but_not_digits() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_I, KEY_1]), "HI1");
        t.click(MOD_SHIFT_L);
        assert!(!t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn right_click_shifts_one_key_without_touching_modifiers() {
        let mut t = Test::new("us");
        assert_eq!(t.right_click(KEY_1), [text("!")]);
        assert!(!t.typing.shift_active());
        assert_eq!(t.type_keys(&[KEY_1]), "1");
    }

    #[test]
    fn ctrl_makes_a_shortcut_and_ends_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.arm(MOD_CTRL_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_CTRL_L] }]);
        assert_eq!(t.typing.word(), "");
        // One-shot: the next key types normally.
        assert_eq!(t.click(KEY_C), [text("c")]);
    }

    #[test]
    fn esc_takes_modifiers_like_any_key() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.arm(MOD_CTRL_L);
        let out = t.typing.key(&layout::ESC, false, Some(&mut t.km));
        assert_eq!(out, [Output::Key { code: layout::KEY_ESC, held: vec![MOD_CTRL_L] }]);
        assert_eq!(t.typing.word(), "");
        // One-shot Ctrl was used up by Esc.
        assert_eq!(t.click(KEY_C), [text("c")]);
    }

    #[test]
    fn right_click_with_ctrl_adds_shift() {
        let mut t = Test::new("us");
        t.arm(MOD_CTRL_L);
        let held = vec![MOD_CTRL_L, keymap::shift_code()];
        assert_eq!(t.right_click(KEY_C), [Output::Key { code: KEY_C, held }]);
    }

    #[test]
    fn altgr_goes_to_the_system_as_a_held_key() {
        // German AltGr+Q is @: sent as keys so the system layout makes it.
        let mut t = Test::new("de");
        t.arm(MOD_ALT_R);
        assert_eq!(t.click(KEY_Q), [Output::Key { code: KEY_Q, held: vec![MOD_ALT_R] }]);
    }

    #[test]
    fn backspace_edits_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "h");
        // Ctrl+Backspace deletes a whole word in most apps: drop ours.
        t.arm(MOD_CTRL_L);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn dead_keys_compose_and_backspace_cancels_them() {
        let mut t = Test::new("de");
        assert_eq!(t.type_keys(&[KEY_GRAVE, KEY_E]), "ê");
        assert_eq!(t.typing.word(), "ê");
        t.click(KEY_GRAVE);
        t.click(KEY_BACKSPACE);
        // The pending accent is dropped, not a letter of the word.
        assert_eq!(t.typing.word(), "ê");
        assert_eq!(t.type_keys(&[KEY_E]), "e");
    }

    #[test]
    fn backspace_cancelling_a_dead_key_sends_nothing_to_the_app() {
        let mut t = Test::new("de");
        assert_eq!(t.click(KEY_E), [text("e")]);
        assert!(t.click(KEY_GRAVE).is_empty());
        assert!(t.km.compose_pending());
        assert!(t.click(KEY_BACKSPACE).is_empty());
        assert!(!t.km.compose_pending());
        assert_eq!(t.typing.word(), "e");
        // The next Backspace really does delete the letter.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn a_reset_discards_learning_held_by_undo() {
        for last in [KEY_DOT, KEY_5] {
            let mut t = Test::new("us");
            t.type_keys(&[KEY_H, KEY_I, last]);
            assert!(t.typing.can_undo());
            assert!(t.typing.field_reset(Some(&mut t.km)).is_empty());
            assert!(!t.typing.can_undo());
            assert_eq!(t.typing.previous(), None);
        }
    }

    #[test]
    fn a_field_reset_cancels_a_pending_dead_key() {
        let mut t = Test::new("de");
        assert!(t.click(KEY_GRAVE).is_empty());
        assert!(t.km.compose_pending());
        t.typing.field_reset(Some(&mut t.km));
        assert!(!t.km.compose_pending());
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn drop_mods_turns_off_a_vanished_modifier() {
        let mut t = Test::new("de");
        t.typing.long_press(MOD_ALT_R);
        t.typing.long_press(MOD_ALT_R); // AltGr locked
        t.typing.drop_mods(|code| code != MOD_ALT_R);
        assert!(!t.typing.mods().is_active(MOD_ALT_R));
    }

    #[test]
    fn a_dead_key_composes_under_caps() {
        let mut t = Test::new("de");
        t.tap_mode();
        t.click(KEY_GRAVE);
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_E]), "Ê");
    }

    #[test]
    fn suggestion_completes_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_E]);
        assert_eq!(t.typing.accept("hello"), [text("llo "), Output::Learn("hello".into())]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn suggestion_that_changes_the_word_replaces_it() {
        let mut t = Test::new("us");
        t.typing.word = "dont".into();
        let out = t.typing.accept("don't");
        assert_eq!(out[0], Output::Replace { delete: "dont".into(), text: "don't ".into() });
    }

    #[test]
    fn punctuation_after_a_suggestion_takes_the_space() {
        for (code, shift, mark) in [
            (KEY_DOT, false, "."),
            (KEY_COMMA, false, ","),
            (KEY_1, true, "!"),
            (KEY_SLASH, true, "?"),
            (KEY_SEMICOLON, false, ";"),
            (KEY_SEMICOLON, true, ":"),
        ] {
            let mut t = Test::new("us");
            t.type_keys(&[KEY_H, KEY_E]);
            t.typing.accept("hello");
            let out = if shift { t.right_click(code) } else { t.click(code) };
            assert_eq!(out, [Output::Replace { delete: " ".into(), text: mark.into() }], "{mark}");
        }
    }

    #[test]
    fn only_the_next_key_takes_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        t.click(KEY_A);
        assert_eq!(t.click(KEY_DOT)[0], text("."));
        // A second mark after the first one stays as typed: "hello.."
        t.typing.accept("hello");
        t.click(KEY_DOT);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
    }

    #[test]
    fn other_characters_keep_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        assert_eq!(t.right_click(KEY_9), [text("(")]);
        t.typing.accept("hello");
        assert_eq!(t.click(KEY_MINUS), [text("-")]);
    }

    #[test]
    fn a_reset_or_backspace_cancels_taking_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        t.typing.end_word(false);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
        t.typing.accept("hello");
        t.click(KEY_BACKSPACE);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
    }

    #[test]
    fn a_space_keeps_the_word_for_next_words() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.typing.previous(), None);
        t.click(KEY_SPACE);
        assert_eq!(t.typing.previous(), Some("hi"));
        // Typing the next word keeps it until that word is finished.
        t.type_keys(&[KEY_A]);
        assert_eq!(t.typing.previous(), Some("hi"));
    }

    #[test]
    fn finishing_the_next_word_learns_the_pair() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_I, KEY_SPACE, KEY_A, KEY_M]);
        let out = t.click(KEY_SPACE);
        assert!(out.contains(&Output::LearnPair("i".into(), "am".into())), "{out:?}");
        assert!(out.contains(&Output::Learn("am".into())));
        assert_eq!(t.typing.previous(), Some("am"));
    }

    #[test]
    fn an_accepted_suggestion_pairs_and_chains() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        let out = t.typing.accept("there");
        assert!(out.contains(&Output::LearnPair("hi".into(), "there".into())), "{out:?}");
        assert_eq!(t.typing.previous(), Some("there"));
    }

    #[test]
    fn punctuation_enter_and_resets_end_the_chain() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        assert_eq!(t.typing.previous(), None);
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.click(KEY_ENTER);
        assert_eq!(t.typing.previous(), None);
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.typing.end_word(false);
        assert_eq!(t.typing.previous(), None);
        // After punctuation, the next word doesn't pair with the one before it.
        t.type_keys(&[KEY_H, KEY_I, KEY_DOT, KEY_SPACE, KEY_A, KEY_M]);
        assert!(!t.click(KEY_SPACE).iter().any(|o| matches!(o, Output::LearnPair(..))));
    }

    #[test]
    fn backspace_after_a_misclicked_digit_or_symbol_brings_next_words_back() {
        let mut t = Test::new("us");
        // "how " then a misclick on the number row, then Backspace.
        t.type_keys(&[KEY_H, KEY_O, KEY_W, KEY_SPACE, KEY_4]);
        assert_eq!(t.typing.previous(), None);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), Some("how"));
        // The pair is still learned.
        t.type_keys(&[KEY_A, KEY_R, KEY_E]);
        assert!(t.click(KEY_SPACE).contains(&Output::LearnPair("how".into(), "are".into())));
        // Same for a symbol.
        t.type_keys(&[KEY_MINUS]);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), Some("are"));
    }

    #[test]
    fn only_the_very_next_backspace_brings_the_word_back() {
        let mut t = Test::new("us");
        // Two misclicks: the first Backspace deletes only the second one.
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE, KEY_4, KEY_5]);
        t.click(KEY_BACKSPACE);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
        // Punctuation that replaced a suggestion's space: the space is gone.
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.typing.accept("there");
        t.click(KEY_DOT);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
    }

    #[test]
    fn backspace_after_a_misclick_mid_word_brings_the_word_back() {
        let mut t = Test::new("us");
        // "how hel", then "5" instead of a suggestion, then Backspace.
        t.type_keys(&[KEY_H, KEY_O, KEY_W, KEY_SPACE, KEY_H, KEY_E, KEY_L]);
        let out = t.click(KEY_5);
        assert_eq!(t.typing.word(), "");
        // Nothing is learned yet: "hel" + "5" may be a misclick.
        assert!(!out.iter().any(|o| matches!(o, Output::Learn(_) | Output::LearnPair(..))), "{out:?}");
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "hel");
        assert_eq!(t.typing.previous(), Some("how"));
        // Finishing the word learns it, and the pair, as if nothing happened.
        t.type_keys(&[KEY_L, KEY_O]);
        let out = t.click(KEY_SPACE);
        assert!(out.contains(&Output::LearnPair("how".into(), "hello".into())), "{out:?}");
        assert!(out.contains(&Output::Learn("hello".into())));
    }

    #[test]
    fn a_word_ended_by_a_digit_or_symbol_is_learned_on_the_next_key() {
        let mut t = Test::new("us");
        // "well-known": the hyphen is meant, so the next key sends the learning.
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L]);
        assert!(!t.click(KEY_MINUS).contains(&Output::Learn("well".into())));
        let out = t.click(KEY_A);
        assert!(out.contains(&Output::Learn("well".into())), "{out:?}");
        assert_eq!(t.typing.word(), "a");
        // Accepting a suggestion, or the word ending some other way, sends it too.
        t.typing.end_word(false);
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.typing.accept("are").contains(&Output::Learn("well".into())));
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.typing.end_word(false).contains(&Output::Learn("well".into())));
        // So does arming a modifier.
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.click(MOD_CTRL_L).contains(&Output::Learn("well".into())));
    }

    #[test]
    fn backspacing_the_space_ends_the_chain() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
    }

    #[test]
    fn password_fields_keep_no_previous_word_and_learn_no_pairs() {
        let mut t = Test::new("us");
        t.typing.sensitive = true;
        t.type_keys(&[KEY_I, KEY_SPACE, KEY_A, KEY_M]);
        assert_eq!(t.typing.previous(), None);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
    }

    #[test]
    fn suggestion_clears_one_shot_shift() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H]);
        t.arm(MOD_SHIFT_L);
        t.typing.accept("hello");
        assert!(!t.typing.shift_active());
    }

    #[test]
    fn without_a_keymap_keys_go_out_as_keys() {
        let mut typing = Typing::new();
        let out = typing.key(&find(KEY_A), false, None);
        assert_eq!(out, [Output::Key { code: KEY_A, held: vec![] }]);
    }

    /// A text field that shows what is typed in it, and the learning its
    /// reports confirm. Learning is checked when it is held, against the
    /// field's last report and what was committed since, then against the
    /// reports of what the click typed.
    struct Field {
        text: String,
        /// Whether the field reports its text: a terminal behind a field
        /// that seemed to have focus never does.
        reports: bool,
        /// Enter starts a new paragraph, which Qt fields report on its own.
        paragraphs: bool,
        /// Reports a change only when the next one comes, as Firefox on
        /// Fedora does.
        lags: bool,
        report: String,
        /// Edits sent since the report, as (deleted, inserted). Keys are
        /// left out, as `Sink` leaves them out.
        pending: Vec<(String, String)>,
        held: Unconfirmed,
        learned: Vec<Output>,
    }

    impl Field {
        fn new(reports: bool) -> Self {
            Field {
                text: String::new(),
                reports,
                paragraphs: true,
                lags: false,
                report: String::new(),
                pending: vec![],
                held: Unconfirmed::default(),
                learned: vec![],
            }
        }

        fn send(&mut self, outputs: Vec<Output>) {
            // The text before each change this click makes, and its edit.
            let mut changes = vec![];
            for output in outputs {
                let before = self.text.clone();
                let edit = match output {
                    Output::Text(t) => (String::new(), t),
                    Output::Replace { delete, text } => (delete, text),
                    Output::Key { code, .. } => {
                        match code {
                            KEY_BACKSPACE => drop(self.text.pop()),
                            KEY_ENTER if self.paragraphs => self.text.clear(),
                            KEY_ENTER => self.text += "\n",
                            _ => {}
                        }
                        changes.push((before, None));
                        continue;
                    }
                    learning => {
                        self.held.hold(learning);
                        self.confirm(false);
                        continue;
                    }
                };
                self.text.truncate(self.text.len() - edit.0.len());
                self.text += &edit.1;
                self.pending.push(edit.clone());
                changes.push((before, Some(edit)));
            }
            if self.reports && !changes.is_empty() {
                if self.lags {
                    // Everything but the last change is reported.
                    let (before, edit) = changes.pop().unwrap();
                    self.report = before;
                    self.pending = edit.into_iter().collect();
                } else {
                    self.report = self.text.clone();
                    self.pending.clear();
                }
                self.confirm(true);
            }
        }

        /// As `Sink::shows_words` does.
        fn confirm(&mut self, reported: bool) {
            let report = &self.report;
            let mut expected = report.clone();
            for (delete, insert) in &self.pending {
                expected.truncate(expected.len() - delete.len());
                expected += insert;
            }
            self.learned.extend(self.held.confirmed(|words| {
                crate::sink::field_shows(report, &expected, words) || (reported && crate::sink::field_shows(report, report, words))
            }));
        }
    }

    fn learn(word: &str) -> Output {
        Output::Learn(word.into())
    }

    fn pair(previous: &str, word: &str) -> Output {
        Output::LearnPair(previous.into(), word.into())
    }

    #[test]
    fn a_word_is_learned_once_its_field_shows_it() {
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_H, KEY_E, KEY_L] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned, [learn("hi")]);
        // A suggestion shows in the report after it.
        f.send(t.typing.accept("hello"));
        assert_eq!(f.report, "hi hello ");
        assert_eq!(f.learned, [learn("hi"), pair("hi", "hello"), learn("hello")]);
        // Ended by Enter, which Qt reports as a new, empty paragraph.
        for code in [KEY_W, KEY_E, KEY_ENTER] {
            f.send(t.click(code));
        }
        assert_eq!(f.report, "");
        assert_eq!(f.learned[3..], [pair("hello", "we"), learn("we")]);
        // Ended by a digit: learned on the next key.
        for code in [KEY_W, KEY_E, KEY_5, KEY_A] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned[5..], [learn("we")]);
        // A field that reports the whole text, with the newline.
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        f.paragraphs = false;
        for code in [KEY_H, KEY_I, KEY_ENTER] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("hello"));
        assert_eq!(f.report, "hi\nhello ");
        assert_eq!(f.learned, [learn("hi"), learn("hello")]);
    }

    #[test]
    fn a_field_that_reports_late_still_shows_the_words() {
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        f.lags = true;
        f.paragraphs = false;
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_W, KEY_E, KEY_ENTER] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned, [learn("hi"), pair("hi", "we"), learn("we")]);
        f.send(t.click(KEY_H));
        f.send(t.typing.accept("hello"));
        // Only "h" has been reported. The next commit confirms the suggestion.
        assert_eq!(f.learned.len(), 3);
        // The replacement needs its own report too.
        for code in [KEY_I, KEY_M] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("I'm"));
        assert_eq!(f.report, "hi we\nhello im");
        assert_eq!(f.learned[3..], [learn("hello")]);
        f.send(t.click(KEY_A));
        assert_eq!(f.report, "hi we\nhello I'm ");
        assert_eq!(f.learned[4..], [pair("hello", "I'm"), learn("I'm")]);
    }

    #[test]
    fn a_field_that_never_shows_the_words_learns_nothing() {
        let mut t = Test::new("us");
        let mut f = Field::new(false);
        // Its last report, from before it lost focus.
        f.report = "so hello ".into();
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_W, KEY_E, KEY_SPACE] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("hello"));
        assert_eq!(f.text, "hi we hello ");
        assert!(f.learned.is_empty());
        // Only the last word's learning is still held, and the field changing drops it.
        assert_eq!(f.held.confirmed(|_| true), [pair("we", "hello"), learn("hello")]);
        f.held.hold(learn("we"));
        f.held.clear();
        assert!(f.held.confirmed(|_| true).is_empty());
    }

    #[test]
    fn a_tap_cycles_shift_oneshot_caps_off() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(t.typing.shift_held());
        assert!(!t.typing.caps());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        // A locked Shift is caps: it doesn't count as a held Shift.
        assert!(!t.typing.shift_held());
        assert!(t.typing.caps());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(!t.typing.shift_active());
        assert!(!t.typing.caps());
    }

    #[test]
    fn caps_capitalizes_letters_but_not_digits() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "HI");
        assert_eq!(t.type_keys(&[KEY_4, KEY_5]), "45");
    }

    /// The `?123` key — found by kind since it shares code 0 with the grip.
    fn symbols_key() -> Key {
        [false, true]
            .iter()
            .flat_map(|&iso| layout::rows(iso, true, true).rows)
            .flatten()
            .find(|k| matches!(k.kind, Kind::Symbols))
            .expect("a ?123 key")
    }

    /// A pane key — the ?123 page's keys are `Text`, typing their label.
    fn text_key(text: &str) -> Key {
        Key { code: 0, width: 1.0, kind: Kind::Text(text.to_string()) }
    }

    /// Click `Text` keys and collect what they type.
    fn type_texts(t: &mut Test, texts: &[&str]) -> String {
        let mut out = String::new();
        for text in texts {
            for o in t.typing.key(&text_key(text), false, Some(&mut t.km)) {
                if let Output::Text(t) = o {
                    out += &t;
                }
            }
        }
        out
    }

    #[test]
    fn the_symbols_layer_types_symbols_until_toggled_back() {
        let mut t = Test::new("us");
        let symbols = symbols_key();
        t.typing.key(&symbols, false, Some(&mut t.km));
        assert!(t.typing.symbols());
        assert_eq!(type_texts(&mut t, &["@", "~", "…"]), "@~…");
        // The layer is sticky — a second tap returns to letters.
        t.typing.key(&symbols, false, Some(&mut t.km));
        assert!(!t.typing.symbols());
        assert_eq!(t.type_keys(&[KEY_A]), "a");
    }

    #[test]
    fn char_keys_on_the_symbols_layer_type_normally() {
        // The pane's digits are Char keys — they keep the keymap's labels.
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        assert_eq!(t.type_keys(&[KEY_1, KEY_4]), "14");
    }

    #[test]
    fn space_and_enter_leave_the_symbols_layer() {
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        type_texts(&mut t, &["@"]);
        t.click(KEY_SPACE);
        assert!(!t.typing.symbols());
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        t.click(KEY_ENTER);
        assert!(!t.typing.symbols());
    }

    #[test]
    fn digits_and_backspace_keep_the_symbols_layer() {
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        t.type_keys(&[KEY_1]);
        assert!(t.typing.symbols());
        t.click(KEY_BACKSPACE);
        assert!(t.typing.symbols());
    }

    #[test]
    fn a_one_shot_shift_shifts_once() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        assert!(!t.typing.shift_active());
    }

    #[test]
    fn a_shift_hold_engages_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.typing.long_press(MOD_SHIFT_L), []);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "HI");
    }

    #[test]
    fn a_modifier_tap_sends_no_key() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.click(MOD_SUPER_L), []);
        assert!(t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn a_modifier_off_the_tap_list_fires_once_and_holds_to_arm() {
        let mut t = Test::new("us");
        t.typing.set_tap_mode(true);
        t.typing.set_tap_modifiers(layout::tap_modifiers("shift ctrl alt"));
        // Super fires once on tap, like the key.
        assert_eq!(t.click(MOD_SUPER_L), [Output::Key { code: MOD_SUPER_L, held: vec![] }]);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
        // Holding it arms it for a chord instead; the chord spends it.
        assert_eq!(t.typing.long_press(MOD_SUPER_L), []);
        assert!(t.typing.mods().is_active(MOD_SUPER_L));
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
        // Two holds lock it on for repeated chords; a tap takes it off.
        t.typing.long_press(MOD_SUPER_L);
        t.typing.long_press(MOD_SUPER_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        t.click(MOD_SUPER_L);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn a_slow_second_shift_tap_turns_off_not_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        // The caps window is measured from the tap that armed Shift; an
        // expired window (0ms here) makes the second tap just turn it off.
        t.typing.set_caps_window(0);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(t.typing.shift_held());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(!t.typing.shift_active());
        assert!(!t.typing.caps());
    }

    #[test]
    fn a_ctrl_double_tap_locks_and_a_slow_tap_only_toggles() {
        let mut t = Test::new("us");
        t.tap_mode();
        // A deliberate double tap locks Ctrl, like Shift's caps.
        t.click(MOD_CTRL_L);
        t.click(MOD_CTRL_L);
        assert!(t.typing.mods().is_locked(MOD_CTRL_L));
        t.click(MOD_CTRL_L); // a tap frees a locked modifier
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
        // A slow second tap is just the toggle: off, never locked.
        t.typing.set_caps_window(0);
        t.click(MOD_CTRL_L);
        t.click(MOD_CTRL_L);
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
        assert!(!t.typing.mods().is_locked(MOD_CTRL_L));
    }

    #[test]
    fn a_modifier_hold_sends_it_alone() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.typing.long_press(MOD_SUPER_L), [Output::Key { code: MOD_SUPER_L, held: vec![] }]);
        // And it turns a live one off, like the click did.
        t.click(MOD_CTRL_L); // one-shot
        assert_eq!(t.typing.long_press(MOD_CTRL_L), []);
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
    }

    #[test]
    fn a_ctrl_tap_arms_a_shortcut() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_CTRL_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_CTRL_L] }]);
        assert!(!t.typing.command_active());
    }

    #[test]
    fn a_popup_pick_types_instead_of_the_held_back_press() {
        let mut t = Test::new("us");
        t.click(KEY_H);
        t.click(KEY_E);
        assert_eq!(t.typing.word(), "he");
        assert_eq!(t.typing.pick_alternate("e", "é"), [text("é")]);
        assert_eq!(t.typing.word(), "hé");
        // The word the pick finished is what gets learned.
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hé".into())]);
    }

    #[test]
    fn a_popup_pick_after_a_one_shot_shift_types_instead() {
        let mut t = Test::new("us");
        t.tap_mode();
        // Shift armed then a key: the pick replaces the shifted glyph.
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(KEY_SEMICOLON), [text(":")]);
        assert_eq!(t.typing.pick_alternate(":", ";"), [text(";")]);
        // Shift armed and tapped back off, then a key: same pick works.
        t.typing.set_caps_window(0);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(KEY_SEMICOLON), [text(";")]);
        assert_eq!(t.typing.pick_alternate(";", ":"), [text(":")]);
    }

    #[test]
    fn a_popup_pick_after_a_symbol_keeps_the_word_gone() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_4);
        assert_eq!(t.typing.pick_alternate("4", "⁴"), [text("⁴")]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn a_sentence_start_arms_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.sentence_start();
        assert!(t.typing.shift_held());
        // Again doesn't cycle to caps: it only arms.
        t.typing.sentence_start();
        assert!(t.typing.shift_held());
        // And it spends on the next letter.
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        assert!(!t.typing.shift_active());
    }

    #[test]
    fn a_period_space_arms_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        assert!(!t.typing.shift_active());
        t.click(KEY_SPACE);
        assert!(t.typing.shift_held());
    }

    #[test]
    fn sentence_marks_arm_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        // "!" and "?" count too; other marks (",") do not.
        for mark in [KEY_1, KEY_SLASH] {
            t.type_keys(&[KEY_H, KEY_I]);
            t.arm(MOD_SHIFT_L);
            t.click(mark);
            assert!(!t.typing.shift_active());
            t.click(KEY_SPACE);
            assert!(t.typing.shift_held(), "mark {mark} should arm");
            t.typing.clear_mods();
        }
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_COMMA);
        t.click(KEY_SPACE);
        assert!(!t.typing.shift_held());
    }

    #[test]
    fn enter_arms_shift_for_the_new_line() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.click(KEY_ENTER);
        assert!(t.typing.shift_held());
    }

    #[test]
    fn a_second_space_after_a_word_types_a_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.typing.set_auto_caps(true);
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hi".into())]);
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
        // The ". " is a sentence start: Shift one-shots for the next word.
        assert!(t.typing.shift_held());
        assert_eq!(t.type_keys(&[KEY_W]), "W");
    }

    #[test]
    fn a_second_space_without_a_word_just_spaces() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        // And after punctuation the space after it isn't a word's.
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        t.click(KEY_SPACE);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
    }

    #[test]
    fn a_backspace_then_double_space_still_types_a_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_BACKSPACE);
        // The Backspace cleared `last_char`, but the field still ends in
        // "h" — the space's check reads the field where it can.
        t.typing.set_field_before(Some("h".into()));
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        t.typing.set_field_before(Some("h ".into()));
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
    }

    #[test]
    fn a_backspace_undoes_a_double_spaces_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_SPACE);
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
        // The very next Backspace turns it back into two spaces —
        // the escape for typing code.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Replace { delete: ". ".into(), text: "  ".into() }]);
        // Only that one: the next Backspace is ordinary.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: Vec::new() }]);
    }

    #[test]
    fn a_key_between_ends_the_period_undo() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_SPACE);
        t.click(KEY_SPACE);
        t.type_keys(&[KEY_1]);
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: Vec::new() }]);
    }

    #[test]
    fn a_held_shift_chords_without_being_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.typing.hold_modifier(MOD_SHIFT_L);
        assert!(t.typing.shift_held());
        assert!(!t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_4]), "H$");
        t.typing.release_modifier(MOD_SHIFT_L);
        assert!(!t.typing.shift_active());
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn alt_digits_stack_an_altcode() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        // The digits go nowhere — they build the run (Alt+169 → ⌐).
        for code in [KEY_1, 7, KEY_9] {
            assert!(t.click(code).is_empty());
        }
        // A non-digit commits the char, then types as usual.
        assert_eq!(t.click(KEY_H), [text("⌐"), text("h")]);
    }

    #[test]
    fn a_leading_zero_reads_the_ansi_page() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        for code in [11, KEY_1, 7, KEY_9] {
            assert!(t.click(code).is_empty());
        }
        assert_eq!(t.click(KEY_H), [text("©"), text("h")]);
    }

    #[test]
    fn alt_plus_opens_a_hex_run() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        // `+` (a Text key on the pad) switches the run to hex — the
        // committed char is the code point itself (a1 → ¡).
        assert!(t.typing.key(&Key { code: 0, width: 1.0, kind: Kind::Text("+".into()) }, false, Some(&mut t.km)).is_empty());
        assert!(t.click(KEY_A).is_empty());
        assert!(t.click(KEY_1).is_empty());
        assert_eq!(t.click(KEY_H), [text("¡"), text("h")]);
    }

    #[test]
    fn altcodes_off_sends_the_chord() {
        let mut t = Test::new("us");
        t.lock(layout::MOD_ALT_L);
        // Off: Alt + 1 is a plain chord, nothing stacks.
        assert_eq!(t.click(KEY_1), [Output::Key { code: KEY_1, held: vec![layout::MOD_ALT_L] }]);
    }

    #[test]
    fn a_modifier_release_does_not_end_a_run() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        t.arm(MOD_SHIFT_L);
        // Shift+= is `+`: a hex run opens at code 0.
        assert!(t.click(13).is_empty());
        // Releasing Shift cycles itself — the run stays open.
        assert!(t.click(MOD_SHIFT_L).is_empty());
        assert!(!t.typing.shift_active());
        // Hex digits keep stacking without Alt held: f f → 0xFF = ÿ.
        assert!(t.click(33).is_empty());
        assert!(t.click(33).is_empty());
        assert_eq!(t.click(KEY_H), [text("ÿ"), text("h")]);
    }

    #[test]
    fn a_hex_run_commits_at_max_length() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        assert!(t.typing.key(&Key { code: 0, width: 1.0, kind: Kind::Text("+".into()) }, false, Some(&mut t.km)).is_empty());
        // 1 0 0 0 0 — five of six hex digits, still open.
        for code in [KEY_1, 11, 11, 11, 11] {
            assert!(t.click(code).is_empty());
        }
        // The sixth commits on its own: U+100000.
        assert_eq!(t.click(11), [text("\u{100000}")]);
    }
}
