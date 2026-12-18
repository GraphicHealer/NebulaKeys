//! Where typed output goes: the Wayland input method when a text field is
//! focused, key presses (keys.rs) otherwise. Hides which path is used, and the
//! workaround for clients that drop input-method text without saying so.

use wayland_protocols::wp::input_method::zv1::client::zwp_input_method_context_v1::{self, ZwpInputMethodContextV1};

use crate::keymap::{self, SystemKeymap};
use crate::keys::Keys;
use crate::layout;
use crate::typing::Output;

// zwp_text_input_v1 content purpose / hints
const PURPOSE_PASSWORD: u32 = 8;
const HINT_SENSITIVE: u32 = 0x40 | 0x80;

/// What the app needs to know after an input-method context event.
#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    Nothing,
    /// The field changed: forget the word being typed.
    WordReset,
    /// The field is (or isn't) a password or other sensitive field.
    Sensitive(bool),
    /// The text or cursor changed, and not because of what we sent: the user
    /// clicked elsewhere in the field, or the app changed it.
    MovedElsewhere,
}

/// Whether a focused client still accepts input-method text.
///
/// Focus can leave a client's text field while its input-method context stays
/// active: a reset, then a new content type (Kickoff after Tab, or a hover
/// over its categories). Such a client drops commits without a word, so keys,
/// which follow focus like a real keyboard, are typed until its text changes.
/// See `Focus::replace_plan`.
#[derive(Debug, PartialEq, Eq)]
enum Replace {
    InputMethod,
    Keys,
    InsertOnly,
    Cancel,
}

/// What became of an output.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    Done,
    /// A replacement was dropped because the cursor had moved: the word it
    /// belonged to is gone from under the cursor.
    Cancelled,
}

#[derive(Default)]
struct Focus {
    seen_reset: bool,
    content: Option<(u32, u32)>,
    text: Option<String>,
    /// Byte offsets of the cursor and the selection's other end in `text`
    /// (equal when nothing is selected).
    cursor: usize,
    anchor: usize,
    use_keys: bool,
    /// We sent something since the last surrounding text, so the next one
    /// may be the app reporting it.
    sent: bool,
    /// The text or cursor changed without our doing since we last typed.
    moved: bool,
    /// The field has reported text, so what is typed in it shows. A
    /// terminal never reports any (Konsole sends "" once), and a password at
    /// its sudo or ssh prompt looks like any other text, so nothing typed
    /// there is learned.
    shows_text: bool,
}

impl Focus {
    fn reset(&mut self) {
        self.seen_reset = true;
        // Another field can report the same content type. Require fresh
        // evidence that it reports text before allowing learning there.
        self.shows_text = false;
    }

    fn content_type(&mut self, hint: u32, purpose: u32) {
        if self.seen_reset && self.content.is_some_and(|c| c != (hint, purpose)) {
            // Another field: it has to show its own text.
            self.use_keys = true;
            self.shows_text = false;
        }
        self.content = Some((hint, purpose));
    }

    /// Returns whether the text or cursor changed without our doing.
    fn surrounding_text(&mut self, text: String, cursor: u32, anchor: u32) -> bool {
        if self.text.as_ref().is_some_and(|t| *t != text) {
            // The text changed, so a text field has focus again.
            self.use_keys = false;
        }
        let changed = self.text.as_ref().is_some_and(|t| *t != text || self.cursor != cursor as usize || self.anchor != anchor as usize);
        // A selection may have changed even when its cursor end stayed put.
        let elsewhere = changed && (!self.sent || cursor != anchor);
        self.moved |= elsewhere;
        self.sent = false;
        self.shows_text |= !text.is_empty();
        self.cursor = cursor as usize;
        self.anchor = anchor as usize;
        self.text = Some(text);
        elsewhere
    }

    /// How to replace `delete`, which we just typed, with new text.
    ///
    /// If the cursor moved without our doing since we last typed, `delete`
    /// isn't before it any more, even if the text there happens to match (a
    /// space): deleting would remove text the user didn't type here. If the
    /// app has reported its text since our last edit, that report is
    /// current: delete through the input method only if `delete` is right
    /// before the cursor with nothing selected. Without a current report
    /// (Konsole reports "" once; or the report of our last edit hasn't
    /// arrived) nothing suggests the cursor moved, so Backspaces it is.
    fn replace_plan(&self, delete: &str) -> Replace {
        if !self.moved && (self.text.is_none() || self.sent) {
            return Replace::Keys;
        }
        if !self.moved && self.anchor == self.cursor && self.before_cursor_ends_with(delete) {
            Replace::InputMethod
        } else if delete.trim().is_empty() {
            // The space before punctuation: just add the mark.
            Replace::InsertOnly
        } else {
            Replace::Cancel
        }
    }

    /// Whether the client reported `s` right before the cursor. A client that
    /// keeps this up to date also carries out requests to delete text; one
    /// that doesn't (Konsole reports "" once) ignores them.
    fn before_cursor_ends_with(&self, s: &str) -> bool {
        self.text.as_deref().and_then(|t| t.get(..self.cursor)).is_some_and(|before| before.ends_with(s))
    }
}

pub struct Sink {
    keys: Keys,
    context: Option<ZwpInputMethodContextV1>,
    /// Commits before KWin's first commit_state serial are dropped.
    serial: Option<u32>,
    focus: Focus,
}

impl Sink {
    pub fn new(keys: Keys) -> Self {
        Sink { keys, context: None, serial: None, focus: Focus::default() }
    }

    pub fn keys_available(&self) -> bool {
        self.keys.available()
    }

    /// Whether a text field has focus (as far as the input method knows).
    pub fn in_field(&self) -> bool {
        self.context.is_some()
    }

    /// Whether what is typed in the focused field may be learned: the field
    /// said what kind it is, so a password field would have said so, and it
    /// reports its text, which a terminal never does. Without KWin's virtual
    /// keyboard slot no field does either.
    pub fn field_learnable(&self) -> bool {
        self.context.is_some() && self.focus.content.is_some() && self.focus.shows_text
    }

    /// A text field got focus.
    pub fn activate(&mut self, context: ZwpInputMethodContextV1) {
        self.context = Some(context);
        self.serial = None;
        self.focus = Focus::default();
    }

    /// A text field lost focus. Returns whether it was the active one.
    pub fn deactivate(&mut self, context: &ZwpInputMethodContextV1) -> bool {
        let active = self.context.as_ref() == Some(context);
        if active {
            self.context = None;
            self.serial = None;
            self.focus = Focus::default();
        }
        context.destroy();
        active
    }

    /// An event on an input-method context.
    pub fn context_event(&mut self, context: &ZwpInputMethodContextV1, event: zwp_input_method_context_v1::Event) -> Notice {
        if self.context.as_ref() != Some(context) {
            return Notice::Nothing;
        }
        match event {
            zwp_input_method_context_v1::Event::CommitState { serial } => self.serial = Some(serial),
            zwp_input_method_context_v1::Event::ContentType { hint, purpose } => {
                self.focus.content_type(hint, purpose);
                return Notice::Sensitive(purpose == PURPOSE_PASSWORD || hint & HINT_SENSITIVE != 0);
            }
            zwp_input_method_context_v1::Event::Reset => {
                self.focus.reset();
                return Notice::WordReset;
            }
            zwp_input_method_context_v1::Event::SurroundingText { text, cursor, anchor } => {
                if self.focus.surrounding_text(text, cursor, anchor) {
                    return Notice::MovedElsewhere;
                }
            }
            _ => {}
        }
        Notice::Nothing
    }

    /// Send `output`. `Output::Learn` and `Output::LearnPair` are not for the sink and are ignored.
    pub fn send(&mut self, output: Output, keymap: Option<&mut SystemKeymap>) -> Sent {
        if matches!(output, Output::Learn(_) | Output::LearnPair(..)) {
            return Sent::Done;
        }
        // Decided before `sent` is set for this output.
        let plan = match &output {
            Output::Replace { delete, .. } => Some(self.focus.replace_plan(delete)),
            _ => None,
        };
        self.focus.sent = true;
        self.focus.moved = false;
        match output {
            Output::Text(text) => self.type_text(&text, keymap),
            Output::Key { code, held } => self.keys.tap(code, &held),
            Output::Replace { delete, text } => match (self.target(), plan) {
                (Some((context, serial)), Some(Replace::InputMethod)) => {
                    context.delete_surrounding_text(-(delete.len() as i32), delete.len() as u32);
                    context.commit_string(serial, text);
                }
                (Some(_), Some(Replace::InsertOnly)) => self.type_text(&text, keymap),
                (Some(_), Some(Replace::Cancel)) => return Sent::Cancelled,
                // All as keys, so the Backspaces can't arrive after the text.
                _ => {
                    for _ in delete.chars() {
                        self.keys.tap(layout::KEY_BACKSPACE, &[]);
                    }
                    self.type_keys(&text, keymap);
                }
            },
            Output::Learn(_) | Output::LearnPair(..) => {}
        }
        Sent::Done
    }

    /// The context to commit to, unless typing keys is safer.
    fn target(&self) -> Option<(ZwpInputMethodContextV1, u32)> {
        match (&self.context, self.serial) {
            (Some(context), Some(serial)) if !self.focus.use_keys => Some((context.clone(), serial)),
            _ => None,
        }
    }

    fn type_text(&mut self, text: &str, keymap: Option<&mut SystemKeymap>) {
        if let Some((context, serial)) = self.target() {
            context.commit_string(serial, text.to_string());
            return;
        }
        self.type_keys(text, keymap);
    }

    /// Type `text` as key presses on the system layout.
    fn type_keys(&mut self, text: &str, keymap: Option<&mut SystemKeymap>) {
        let Some(km) = keymap else { return };
        let level3 = km.level3_code();
        for ch in text.chars() {
            let Some((strokes, _)) = km.plan_char(ch, false) else { continue };
            for stroke in strokes {
                let mut held = Vec::new();
                if stroke.shift {
                    held.push(keymap::shift_code());
                }
                if stroke.level3 {
                    held.extend(level3);
                }
                self.keys.tap(stroke.code, &held);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Focus, Replace};

    const TEXT: (u32, u32) = (0, 0);
    const OTHER: (u32, u32) = (0, 3);

    #[test]
    fn a_new_field_uses_the_input_method() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.surrounding_text("".into(), 0, 0);
        assert!(!f.use_keys);
    }

    #[test]
    fn reset_then_new_content_type_switches_to_keys() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.reset();
        f.content_type(OTHER.0, OTHER.1);
        assert!(f.use_keys);
    }

    #[test]
    fn same_content_type_after_reset_keeps_the_input_method() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.reset();
        f.content_type(TEXT.0, TEXT.1);
        assert!(!f.use_keys);
    }

    #[test]
    fn deleting_needs_the_text_before_the_cursor() {
        let mut f = Focus::default();
        assert!(!f.before_cursor_ends_with(" "));
        f.surrounding_text("".into(), 0, 0); // Konsole
        assert!(!f.before_cursor_ends_with(" "));
        f.surrounding_text("hello there".into(), 6, 6);
        assert!(f.before_cursor_ends_with(" "));
        f.surrounding_text("hello there".into(), 5, 5);
        assert!(!f.before_cursor_ends_with(" "));
        // A cursor past the end, or inside a character, is ignored.
        f.surrounding_text("é".into(), 1, 1);
        assert!(!f.before_cursor_ends_with(" "));
    }

    #[test]
    fn only_changes_we_did_not_send_count_as_moved_elsewhere() {
        let mut f = Focus::default();
        assert!(!f.surrounding_text("ab".into(), 2, 2)); // first report
        assert!(!f.surrounding_text("ab".into(), 2, 2)); // unchanged
        f.sent = true;
        assert!(!f.surrounding_text("abc".into(), 3, 3)); // the app echoing our commit
        assert!(f.surrounding_text("abc".into(), 0, 0)); // a click moved the cursor
        assert!(f.surrounding_text("xabc".into(), 1, 1)); // the app edited the text
    }

    #[test]
    fn selecting_a_prefix_ends_the_current_completion() {
        let mut f = Focus::default();
        f.surrounding_text("hel".into(), 3, 3);
        assert!(f.surrounding_text("hel".into(), 3, 0));
        assert!(!f.surrounding_text("hel".into(), 3, 0));
        assert!(f.surrounding_text("hel".into(), 3, 3));
    }

    #[test]
    fn a_reset_needs_new_text_even_if_the_field_type_did_not_change() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.surrounding_text("old".into(), 3, 3);
        f.reset();
        f.content_type(TEXT.0, TEXT.1);
        f.surrounding_text("".into(), 0, 0);
        assert!(!f.shows_text);
        f.surrounding_text("a".into(), 1, 1);
        assert!(f.shows_text);
    }

    #[test]
    fn replacing_deletes_only_what_is_still_before_the_cursor() {
        let mut f = Focus::default();
        // No report from the app yet: Backspaces.
        assert_eq!(f.replace_plan(" "), Replace::Keys);
        f.surrounding_text("hello ".into(), 6, 6);
        assert_eq!(f.replace_plan(" "), Replace::InputMethod);
        // Our last edit not reported back yet: nothing says the cursor moved.
        f.sent = true;
        assert_eq!(f.replace_plan(" "), Replace::Keys);
        // The cursor moved to the start: add the mark, delete nothing.
        f.surrounding_text("hello ".into(), 0, 0);
        assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
        // A word replacement there is dropped.
        f.surrounding_text("dont ".into(), 0, 0);
        assert_eq!(f.replace_plan("dont"), Replace::Cancel);
        // Text selected: deleting before the cursor isn't what was typed.
        f.surrounding_text("hello ".into(), 6, 0);
        assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
    }

    #[test]
    fn a_moved_cursor_never_deletes_even_after_a_matching_space() {
        let mut f = Focus::default();
        f.surrounding_text("keep this hello ".into(), 16, 16);
        // A click right after "keep ": a space before the cursor again.
        assert!(f.surrounding_text("keep this hello ".into(), 5, 5));
        assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
        // Typing there makes it ours again.
        f.moved = false;
        f.sent = true;
        f.surrounding_text("keep xthis hello ".into(), 6, 6);
        assert_eq!(f.replace_plan("x"), Replace::InputMethod);
    }

    #[test]
    fn konsole_keeps_the_backspace_fallback() {
        let mut f = Focus::default();
        f.surrounding_text("".into(), 0, 0); // reported once, never again
        f.sent = true; // we typed the word and its space
        assert_eq!(f.replace_plan(" "), Replace::Keys);
    }

    #[test]
    fn only_a_field_that_reports_its_text_shows_it() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.surrounding_text("".into(), 0, 0); // Konsole, and any empty field
        assert!(!f.shows_text);
        f.surrounding_text("h".into(), 1, 1);
        assert!(f.shows_text);
        f.surrounding_text("".into(), 0, 0); // emptied: still the same field
        assert!(f.shows_text);
        // Another field in the same context, such as a terminal panel.
        f.reset();
        f.content_type(OTHER.0, OTHER.1);
        assert!(!f.shows_text);
    }

    #[test]
    fn changed_text_returns_to_the_input_method() {
        let mut f = Focus::default();
        f.content_type(TEXT.0, TEXT.1);
        f.surrounding_text("ab".into(), 2, 2);
        f.reset();
        f.content_type(OTHER.0, OTHER.1);
        f.surrounding_text("ab".into(), 2, 2); // unchanged: still keys
        assert!(f.use_keys);
        f.surrounding_text("abc".into(), 3, 3);
        assert!(!f.use_keys);
    }
}
