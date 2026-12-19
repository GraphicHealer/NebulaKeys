//! Where typed output goes: the Wayland input method when a text field is
//! focused, key presses (keys.rs) otherwise. Hides which path is used, and the
//! workaround for clients that drop input-method text without saying so.

use std::collections::VecDeque;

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
    /// The field reported its text, changed only by what we sent if at all.
    Reported,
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

/// Something we sent that the app hasn't reported yet.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Edit {
    /// Text committed at the cursor.
    Insert(String),
    /// `delete`, right before the cursor, replaced with `text`.
    Replace { delete: String, text: String },
    /// A plain Backspace with nothing selected: it deletes the character
    /// before the cursor, as far as we know until it's reported.
    Backspace,
    /// Text typed as keys: what the app makes of it can't be known.
    Keys,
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
    /// Edits we sent that the app hasn't reported yet, oldest first. It
    /// may report several together, or report an edit in steps. Firefox
    /// sometimes reports one only when we send the next.
    unanswered: VecDeque<Edit>,
    /// Keys we sent whose effect can't be known (Enter, an arrow, a
    /// shortcut or a Backspace over a selection), so a change may be the
    /// app reporting one. Some change nothing (Ctrl+C), so none of them
    /// count once the app reports text we sent after them.
    keys: u32,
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

    /// Whether a report says nothing new. Firefox repeats its last report
    /// before it reports what we typed, so a repeat is not that report. And
    /// halfway through a replacement it reports the same text with the
    /// cursor before the part it is about to delete: not a click there,
    /// which would come after the replacement and show it.
    fn repeats(&self, text: &str, cursor: u32, anchor: u32) -> bool {
        let (cursor, anchor) = (cursor as usize, anchor as usize);
        if self.text.as_deref() != Some(text) {
            return false;
        }
        let halfway = match self.unanswered.front() {
            Some(Edit::Replace { delete, .. }) => {
                cursor == anchor
                    && self.cursor == self.anchor
                    && cursor + delete.len() == self.cursor
                    && text.get(cursor..).is_some_and(|rest| rest.starts_with(delete.as_str()))
            }
            _ => false,
        };
        halfway || (self.cursor == cursor && self.anchor == anchor)
    }

    /// Replay our edits, allowing the surrounding-text window to move,
    /// against the previous report. Return (edits answered, expected cursor).
    /// Comparing both sides lets us distinguish a batch of repeated letters
    /// from one letter, and an echo at the wrong cursor from a normal echo.
    fn replay_report(&mut self, text: &str, cursor: usize) -> Option<(usize, usize)> {
        if self.unanswered.is_empty() || self.cursor != self.anchor {
            return None;
        }
        // A shortcut such as Ctrl+C may leave the text unchanged. For
        // insertions, still check whether the full text matches exactly.
        if self.keys != 0 && !self.unanswered.iter().all(|edit| matches!(edit, Edit::Insert(_))) {
            return None;
        }
        let previous = self.text.as_deref()?;
        let mut before = previous.get(..self.cursor)?.to_owned();
        let after = previous.get(self.cursor..)?;
        let reported = text.strip_suffix(after);
        if reported == Some(before.as_str()) && self.keys == 0 && !matches!(self.unanswered.front(), Some(Edit::Keys)) {
            // Same text with a different cursor (repeats were filtered out).
            return Some((0, self.cursor));
        }
        // A client can recenter its window around the new cursor. An
        // insertion leaves the right side unchanged up to the shorter
        // edge. Compare the left side after each possible batch as well.
        let predictable = self.predictable_insert();
        let window = text.split_at_checked(cursor).filter(|(left, right)| {
            predictable
                && !left.is_empty()
                && right.is_empty() == after.is_empty()
                && (after.starts_with(right) || right.starts_with(after))
        });
        // LibreOffice Writer leaves out the spaces at the end of a paragraph:
        // "hello " is reported as "hello", and an "i" after it as "hello i".
        // `typed` is what we added, without the spaces around it. A Backspace
        // with nothing left in it deleted a space we can't see.
        let shown = text
            .strip_prefix(previous)
            .filter(|_| predictable && after.is_empty() && cursor == text.len())
            .map(|shown| shown.trim_matches(' '))
            .filter(|shown| !shown.is_empty());
        let mut typed = String::new();
        let mut shifted = None;
        for (i, edit) in self.unanswered.iter_mut().enumerate() {
            match edit {
                Edit::Keys => return None,
                Edit::Backspace => {
                    // A hypothesis only. If the editor deleted a whole
                    // grapheme or did something else, fall back as before.
                    before.pop()?;
                    typed.pop();
                }
                Edit::Insert(inserted) => {
                    before += inserted;
                    typed += inserted;
                }
                Edit::Replace { delete, text: inserted } => {
                    before.truncate(before.strip_suffix(delete.as_str())?.len());
                    if reported == Some(before.as_str()) {
                        // Only the deletion has landed. Keep the insertion pending.
                        *edit = Edit::Insert(std::mem::take(inserted));
                        return Some((i, before.len()));
                    }
                    before += inserted;
                }
            }
            if reported == Some(before.as_str()) {
                return Some((i + 1, before.len()));
            }
            let recentered = window.is_some_and(|(left, _)| !before.is_empty() && (left.ends_with(&before) || before.ends_with(left)));
            if shifted.is_none() && (recentered || shown == Some(typed.trim_matches(' '))) {
                // Still prefer an exact match if a later edit explains it.
                shifted = Some((i + 1, cursor));
            }
        }
        // A surrounding-text window can shrink or grow at one edge. If
        // the other edge and the entire overlap match, the cursor belongs
        // at the end of the replayed insertion. Looking only at the letter
        // before the reported cursor can match an earlier word instead.
        // Require some context beyond the insertion, and keep the existing
        // fallback for replacements that may still arrive in steps.
        let Edit::Insert(last) = self.unanswered.back()? else { return None };
        if let Some(left) = reported
            && left.len().min(before.len()) > last.len()
            && (before.ends_with(left) || left.ends_with(&before))
        {
            return Some((self.unanswered.len(), left.len()));
        }
        if let Some(right) = text.strip_prefix(&before)
            && before.len() > last.len()
            && (after.starts_with(right) || right.starts_with(after))
        {
            return Some((self.unanswered.len(), before.len()));
        }
        shifted
    }

    /// Simple insertions, possibly after a Backspace. No unknown key
    /// effects, selection changes or replacements reported in stages.
    fn predictable_insert(&self) -> bool {
        self.keys == 0
            && self.cursor == self.anchor
            && matches!(self.unanswered.back(), Some(Edit::Insert(_)))
            && self.unanswered.iter().all(|edit| matches!(edit, Edit::Insert(_) | Edit::Backspace))
            // A Backspace can reach back past the start of the report.
            && self.with_unanswered().is_some()
    }

    /// Returns whether the text or cursor changed without our doing.
    fn surrounding_text(&mut self, text: String, cursor: u32, anchor: u32) -> bool {
        if self.repeats(&text, cursor, anchor) {
            return false;
        }
        if self.text.as_ref().is_some_and(|t| *t != text) {
            // The text changed, so a text field has focus again.
            self.use_keys = false;
        }
        // Not a repeat, so anything reported before changed. The first
        // report is how the field was when it got focus, not an answer.
        let changed = self.text.is_some();
        let ours = if !changed {
            false
        } else if let Some((count, expected_cursor)) = self.replay_report(&text, cursor as usize) {
            self.unanswered.drain(..count);
            self.keys = 0;
            cursor as usize == expected_cursor
        } else if self.predictable_insert() {
            // The last letter alone could belong to an earlier word.
            false
        } else {
            // Firefox can change the surrounding-text window mid-edit.
            // Retain suffix matching when the whole report can't be replayed.
            let shown = text.get(..cursor as usize).and_then(|before| {
                self.unanswered.iter().position(|edit| match edit {
                    Edit::Insert(sent) | Edit::Replace { text: sent, .. } => before.ends_with(sent.as_str()),
                    Edit::Backspace | Edit::Keys => false,
                })
            });
            match (shown, self.unanswered.front()) {
                (Some(i), _) => {
                    self.unanswered.drain(..=i);
                    self.keys = 0;
                    true
                }
                (None, Some(Edit::Replace { .. })) => true,
                (None, Some(Edit::Backspace | Edit::Keys)) => self.unanswered.pop_front().is_some(),
                (None, _) if self.keys > 0 => {
                    self.keys -= 1;
                    true
                }
                (None, _) => {
                    self.unanswered.clear();
                    false
                }
            }
        };
        // A selection may have changed even when its cursor end stayed put.
        let elsewhere = changed && (!ours || cursor != anchor);
        if elsewhere {
            self.unanswered.clear();
            self.keys = 0;
        }
        self.moved |= elsewhere;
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
    /// space): deleting would remove text the user didn't type here. If we
    /// know what is before the cursor (see `expected_before`), delete
    /// through the input method only if it ends with `delete`, with nothing
    /// selected. If we don't (Konsole reports "" once; or a key or a
    /// replacement isn't reported yet), nothing suggests the cursor moved,
    /// so Backspaces it is, except for the space before punctuation in a
    /// field that shows its text: it can stay, and a Backspace there could
    /// land where a click moved the cursor.
    fn replace_plan(&self, delete: &str) -> Replace {
        if !self.moved {
            match self.expected_before() {
                Some(before) if self.anchor == self.cursor && before.ends_with(delete) => return Replace::InputMethod,
                Some(_) => {}
                None if self.shows_text && delete.trim().is_empty() => {}
                None => return Replace::Keys,
            }
        }
        if delete.trim().is_empty() {
            // The space before punctuation: just add the mark.
            Replace::InsertOnly
        } else {
            Replace::Cancel
        }
    }

    /// The text before the cursor: what the field last reported, and what
    /// we committed since. Only for a field that shows its text: one that
    /// keeps it up to date also carries out requests to delete text, and
    /// one that doesn't (Konsole reports "" once) ignores them. Unknown
    /// while a key or a replacement we sent isn't reported yet.
    fn expected_before(&self) -> Option<String> {
        if !self.shows_text || self.keys > 0 {
            return None;
        }
        self.with_unanswered()
    }

    /// The text before the cursor in the field's last report, with the
    /// edits we sent since applied, unless one can't be known.
    fn with_unanswered(&self) -> Option<String> {
        let mut text = self.before_cursor()?.to_string();
        for edit in &self.unanswered {
            match edit {
                Edit::Insert(inserted) => text += inserted,
                Edit::Replace { delete, text: inserted } => {
                    text.truncate(text.strip_suffix(delete.as_str())?.len());
                    text += inserted;
                }
                // The fallback, Backspaces for the whole word, would take
                // this one to have worked too, without checking anything.
                Edit::Backspace => {
                    text.pop()?;
                }
                Edit::Keys => return None,
            }
        }
        Some(text)
    }

    /// Note an edit we sent, which the app will report.
    fn sent(&mut self, edit: Edit) {
        // A field that never answers (Konsole) needs no record.
        if self.unanswered.len() >= 64 {
            self.unanswered.clear();
        }
        self.unanswered.push_back(edit);
    }

    /// Whether the field shows `words` as the last words before the cursor
    /// (see `field_shows`), with the edits we sent since its last report,
    /// unless one can't be known. `reported`: the report just came, after
    /// everything asked about was typed, so it counts on its own too.
    fn shows_words(&self, words: &[&str], reported: bool) -> bool {
        let Some(before) = self.before_cursor() else { return false };
        self.with_unanswered().is_some_and(|expected| field_shows(before, &expected, words))
            || (reported && field_shows(before, before, words))
    }

    fn before_cursor(&self) -> Option<&str> {
        self.text.as_deref().and_then(|t| t.get(..self.cursor))
    }
}

/// Whether a field shows `words` (a word, or the word before it and the
/// word) as its last words: `before` is the text it reported before the
/// cursor, and `expected` that with what we sent since. Wait for the
/// complete word in the report, even if only its last letter is missing.
/// The start must also agree: an earlier copy of the word doesn't count.
pub fn field_shows(before: &str, expected: &str, words: &[&str]) -> bool {
    last_word_start(expected, words).is_some_and(|start| last_word_start(before, words) == Some(start))
}

/// Where the last of `words` starts, if they are the last words of `text`:
/// whole words, separated by whitespace, with nothing after the last one
/// but spaces, punctuation or digits (what ended it).
fn last_word_start(text: &str, words: &[&str]) -> Option<usize> {
    let wordy = |c: char| c.is_alphabetic() || c == '\'';
    let mut rest = text.trim_end_matches(|c: char| !wordy(c));
    let mut start = None;
    for (i, word) in words.iter().rev().enumerate() {
        if i > 0 {
            let spaced = rest.trim_end_matches(char::is_whitespace);
            if spaced.len() == rest.len() {
                return None;
            }
            rest = spaced;
        }
        let head = rest.strip_suffix(word).filter(|head| !word.is_empty() && !head.ends_with(wordy))?;
        start.get_or_insert(head.len());
        rest = head;
    }
    start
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

    /// Whether the focused field shows `words` (a word, or a word and the
    /// one before it) as the last words before the cursor. A word is learned
    /// only once its field shows it, so a field that never does, such as a
    /// terminal behind a field that seemed to have focus, learns nothing.
    ///
    /// `reported`: the field just reported its text (see `Focus::shows_words`).
    pub fn shows_words(&self, words: &[&str], reported: bool) -> bool {
        self.context.is_some() && self.focus.shows_words(words, reported)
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
                if self.focus.repeats(&text, cursor, anchor) {
                    return Notice::Nothing;
                }
                return if self.focus.surrounding_text(text, cursor, anchor) { Notice::MovedElsewhere } else { Notice::Reported };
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
        // Decided before this output is counted as sent.
        let plan = match &output {
            Output::Replace { delete, .. } => Some(self.focus.replace_plan(delete)),
            _ => None,
        };
        self.focus.moved = false;
        match output {
            Output::Text(text) => self.type_text(&text, keymap),
            Output::Key { code, held } => {
                if code == layout::KEY_BACKSPACE && held.is_empty() && self.focus.shows_text && self.focus.cursor == self.focus.anchor {
                    self.focus.sent(Edit::Backspace);
                } else {
                    self.focus.keys += 1;
                }
                self.keys.tap(code, &held);
            }
            Output::Replace { delete, text } => match (self.target(), plan) {
                (Some((context, serial)), Some(Replace::InputMethod)) => {
                    context.delete_surrounding_text(-(delete.len() as i32), delete.len() as u32);
                    context.commit_string(serial, text.clone());
                    self.focus.sent(Edit::Replace { delete, text });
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
            self.focus.sent(Edit::Insert(text.to_string()));
            return;
        }
        self.type_keys(text, keymap);
    }

    /// Type `text` as key presses on the system layout. The app may report
    /// them in one change or several: counted as one, any more look like
    /// changes we didn't make, which only ends the word.
    fn type_keys(&mut self, text: &str, keymap: Option<&mut SystemKeymap>) {
        let Some(km) = keymap else { return };
        self.focus.sent(Edit::Keys);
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
    use super::{Edit, Focus, Replace, field_shows, last_word_start};

    fn insert(text: &str) -> Edit {
        Edit::Insert(text.into())
    }

    fn ends_with_words(text: &str, words: &[&str]) -> bool {
        last_word_start(text, words).is_some()
    }

    #[test]
    fn a_word_shows_when_it_is_the_last_before_the_cursor() {
        // Ended by a space, punctuation, a digit, or not yet ended.
        for before in ["hello", "hi hello", "hello ", "hello, ", "hello-", "hello5", "line\nhello\n"] {
            assert!(ends_with_words(before, &["hello"]), "{before:?}");
        }
        // Not the last word, part of a longer one, or missing.
        for before in ["", " ", "hello world", "shello", "hello's", "hell", "x"] {
            assert!(!ends_with_words(before, &["hello"]), "{before:?}");
        }
        assert!(ends_with_words("I'm don't ", &["don't"]));
        assert!(ends_with_words("café ", &["café"]));
        assert!(!ends_with_words("", &[""]));
    }

    #[test]
    fn a_pair_shows_when_only_a_space_is_between() {
        assert!(ends_with_words("how are", &["how", "are"]));
        assert!(ends_with_words("so how are ", &["how", "are"]));
        assert!(!ends_with_words("how, are", &["how", "are"]));
        assert!(!ends_with_words("howare", &["how", "are"]));
        assert!(!ends_with_words("show are", &["how", "are"]));
        assert!(!ends_with_words("are", &["how", "are"]));
        assert!(!ends_with_words("how are you", &["how", "are"]));
    }

    #[test]
    fn what_shows_is_the_text_before_the_cursor() {
        let mut f = Focus::default();
        assert!(!f.shows_words(&["hello"], false));
        f.surrounding_text("hello world".into(), 5, 5);
        assert!(f.shows_words(&["hello"], false));
        f.surrounding_text("hello world".into(), 11, 11);
        assert!(!f.shows_words(&["hello"], false));
    }

    #[test]
    fn a_prefix_waits_for_the_whole_word() {
        assert!(!field_shows("very muc", "very much", &["much"]));
        assert!(!field_shows("very muc", "very much", &["very", "much"]));
        assert!(!field_shows("ver", "very ", &["very"]));
        assert!(!field_shows("nic", "nice ", &["nice"]));
        assert!(!field_shows("h", "hello ", &["hello"]));
        assert!(!field_shows("hello ", "hello hello ", &["hello"]));
        assert!(field_shows("hello", "hello ", &["hello"]));
        assert!(field_shows("very much", "very much ", &["very", "much"]));
        // Typed entirely since the report: it may have gone elsewhere.
        assert!(!field_shows("so ", "so hello ", &["hello"]));
        assert!(!field_shows("", "hello", &["hello"]));
        assert!(!field_shows("good ", "good night ", &["good", "night"]));
        // Glued to what was there.
        assert!(!field_shows("much", "muchnice ", &["nice"]));
        // A correction must be confirmed in its final spelling.
        assert!(!field_shows("don", "don't ", &["don't"]));
        assert!(!field_shows("dont", "don't ", &["don't"]));
        assert!(field_shows("don't", "don't ", &["don't"]));
    }

    #[test]
    fn a_report_and_what_it_has_yet_to_show() {
        let mut f = Focus::default();
        f.surrounding_text("thank you very much\n".into(), 20, 20); // when it got focus
        for letter in ["v", "e"] {
            f.sent(insert(letter));
        }
        // The report of the "v" comes after the "e" was sent.
        assert!(!f.surrounding_text("v".into(), 1, 1));
        f.sent(insert("r"));
        assert!(!f.surrounding_text("ve".into(), 2, 2));
        assert!(!f.shows_words(&["ver"], false));
        // Something whose result we can't know: wait for the report.
        f.sent(Edit::Keys);
        assert!(!f.shows_words(&["ver"], false));
        assert!(!f.surrounding_text("ver".into(), 3, 3));
        assert!(!f.shows_words(&["ver"], false));
        assert!(!f.surrounding_text("ver ".into(), 4, 4));
        assert!(f.shows_words(&["ver"], false));
        // A report that comes after the word counts on its own.
        f.sent(insert("x"));
        assert!(!f.shows_words(&["ver"], false));
        assert!(f.shows_words(&["ver"], true));
    }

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
        assert_eq!(f.expected_before(), None);
        f.surrounding_text("".into(), 0, 0); // Konsole
        assert_eq!(f.expected_before(), None);
        f.surrounding_text("hello there".into(), 6, 6);
        assert_eq!(f.expected_before().as_deref(), Some("hello "));
        f.surrounding_text("hello there".into(), 5, 5);
        assert_eq!(f.expected_before().as_deref(), Some("hello"));
        // What we committed since, as far as we know it.
        f.sent(insert(" x"));
        assert_eq!(f.expected_before().as_deref(), Some("hello x"));
        f.sent(Edit::Keys);
        assert_eq!(f.expected_before(), None);
        // A cursor past the end, or inside a character, is ignored.
        f.surrounding_text("é".into(), 1, 1);
        assert_eq!(f.expected_before(), None);
    }

    #[test]
    fn only_changes_we_did_not_send_count_as_moved_elsewhere() {
        let mut f = Focus::default();
        assert!(!f.surrounding_text("ab".into(), 2, 2)); // first report
        assert!(!f.surrounding_text("ab".into(), 2, 2)); // unchanged
        f.sent(insert("c"));
        assert!(!f.surrounding_text("abc".into(), 3, 3)); // the app echoing our commit
        assert!(f.surrounding_text("abc".into(), 0, 0)); // a click moved the cursor
        assert!(f.surrounding_text("xabc".into(), 1, 1)); // the app edited the text
    }

    #[test]
    fn coalesced_letters_are_answered_together() {
        let mut f = Focus::default();
        f.surrounding_text("i".into(), 1, 1);
        f.sent(insert("l"));
        f.sent(insert("l"));
        assert!(!f.surrounding_text("ill".into(), 3, 3));
        assert!(f.unanswered.is_empty());
        assert_eq!(f.replace_plan("ill"), Replace::InputMethod);
    }

    #[test]
    fn repeated_letters_can_still_be_answered_one_at_a_time() {
        let mut f = Focus::default();
        f.surrounding_text("i".into(), 1, 1);
        f.sent(insert("l"));
        f.sent(insert("l"));
        assert!(!f.surrounding_text("il".into(), 2, 2));
        assert_eq!(f.unanswered.len(), 1);
        assert!(!f.surrounding_text("ill".into(), 3, 3));
        assert!(f.unanswered.is_empty());
    }

    #[test]
    fn a_matching_letter_at_another_cursor_is_still_a_move() {
        let mut f = Focus::default();
        f.surrounding_text("local he!".into(), 8, 8);
        f.sent(insert("l"));
        assert!(f.surrounding_text("local hel!".into(), 5, 5));
        assert!(f.unanswered.is_empty());
    }

    #[test]
    fn a_combined_backspace_and_letter_cannot_correct_the_previous_word() {
        let mut f = Focus::default();
        f.surrounding_text("still ilx".into(), 9, 9);
        f.sent(Edit::Backspace);
        f.sent(insert("l"));
        // Both positions end in "ill", but the user clicked after "still".
        assert!(f.surrounding_text("still ill".into(), 5, 5));
        assert_eq!(f.replace_plan("ill"), Replace::Cancel);
    }

    #[test]
    fn a_changing_left_edge_does_not_disguise_a_move_to_another_word() {
        for (old, new, earlier, end) in
            [("prefix still il", "still ill", 5, 9), ("still il", "prefix still ill", 12, 16), ("é still il!", "still ill!", 5, 9)]
        {
            for pos in [earlier, end] {
                let mut f = Focus::default();
                let start = old.trim_end_matches('!').len() as u32;
                f.surrounding_text(old.into(), start, start);
                f.sent(insert("l"));
                assert_eq!(f.surrounding_text(new.into(), pos, pos), pos != end);
                assert_eq!(f.replace_plan("ill"), if pos == end { Replace::InputMethod } else { Replace::Cancel });
            }
        }
    }

    #[test]
    fn changing_the_right_edge_still_checks_the_cursor() {
        for new in ["still ill", "still ill later on"] {
            for pos in [5, 9] {
                let mut f = Focus::default();
                f.surrounding_text("still il later".into(), 8, 8);
                f.sent(insert("l"));
                assert_eq!(f.surrounding_text(new.into(), pos, pos), pos != 9);
                assert!(f.unanswered.is_empty());
            }
        }
    }

    #[test]
    fn moving_a_fixed_window_cannot_retarget_a_correction() {
        for backspace in [false, true] {
            let mut f = Focus::default();
            let old = if backspace { "56789 still ilx" } else { "456789 still il" };
            f.surrounding_text(format!("{old} before bedtime"), 15, 15);
            if backspace {
                f.sent(Edit::Backspace);
            }
            f.sent(insert("l"));
            // Same byte position and matching suffix, different word.
            assert!(f.surrounding_text("123456789 still ill before bed".into(), 15, 15));
            assert_eq!(f.replace_plan("ill"), Replace::Cancel);
        }
    }

    #[test]
    fn matching_right_context_alone_is_not_enough() {
        let mut f = Focus::default();
        f.surrounding_text("456789 still il ill ill".into(), 15, 15);
        f.sent(insert("l"));
        // Even the eight bytes after the cursor match exactly.
        assert!(f.surrounding_text("123456789 still ill ill".into(), 15, 15));
        assert_eq!(f.replace_plan("ill"), Replace::Cancel);
    }

    #[test]
    fn a_recentered_report_can_acknowledge_one_or_both_letters() {
        for split in [false, true] {
            let mut f = Focus::default();
            f.surrounding_text("prefix still i later".into(), 14, 14);
            f.sent(insert("l"));
            f.sent(insert("l"));
            if split {
                assert!(!f.surrounding_text("fix still il late".into(), 12, 12));
                assert_eq!(f.unanswered.len(), 1);
            }
            assert!(!f.surrounding_text("still ill later on".into(), 9, 9));
            assert!(f.unanswered.is_empty());
            assert_eq!(f.replace_plan("ill"), Replace::InputMethod);
        }
    }

    #[test]
    fn spaces_left_out_at_the_end_are_not_a_move() {
        // LibreOffice Writer reports "hello " as "hello".
        let bk = || Edit::Backspace;
        for (edits, report) in [
            (vec![insert("k")], "hello k"),
            (vec![insert(" "), insert("k")], "hello  k"),
            (vec![bk(), insert("s")], "hellos"),
            (vec![insert("k"), bk(), insert("n")], "hello n"),
            (vec![insert("there ")], "hello there"),
        ] {
            let mut f = Focus::default();
            f.surrounding_text("hello".into(), 5, 5);
            for edit in edits {
                f.sent(edit);
            }
            let end = report.len() as u32;
            assert!(!f.surrounding_text(report.into(), end, end), "{report}");
            assert!(f.unanswered.is_empty());
        }
        // Not if the cursor isn't behind what we typed, or the text differs.
        for (report, cursor) in [("hello k", 5), ("hello ok", 8), ("hello k", 6), ("help k", 6)] {
            let mut f = Focus::default();
            f.surrounding_text("hello".into(), 5, 5);
            f.sent(insert("k"));
            assert!(f.surrounding_text(report.into(), cursor, cursor), "{report} at {cursor}");
        }
    }

    #[test]
    fn a_backspace_past_the_start_of_the_report_is_not_a_move() {
        let mut f = Focus::default();
        f.surrounding_text("later".into(), 0, 0);
        f.sent(Edit::Backspace);
        f.sent(insert("l"));
        // The line joined the one above.
        assert!(!f.surrounding_text("firstllater".into(), 6, 6));
    }

    #[test]
    fn a_word_at_the_end_of_another_line_is_not_the_one_typed() {
        // Kate reports only the cursor's line.
        for (old, pos, new) in [("a still il", 10, "ill will"), ("a still il later", 10, "ill")] {
            let mut f = Focus::default();
            f.surrounding_text(old.into(), pos, pos);
            f.sent(insert("l"));
            assert!(f.surrounding_text(new.into(), 3, 3), "{new}");
            assert_eq!(f.replace_plan("ill"), Replace::Cancel);
        }
    }

    #[test]
    fn moving_both_edges_can_preserve_the_current_word() {
        let mut f = Focus::default();
        f.surrounding_text("é still il later".into(), 11, 11);
        f.sent(insert("l"));
        assert!(!f.surrounding_text("still ill later today".into(), 9, 9));
        assert_eq!(f.replace_plan("ill"), Replace::InputMethod);
    }

    #[test]
    fn a_clipped_report_can_acknowledge_a_backspace_and_letter_together() {
        for pos in [5, 9] {
            let mut f = Focus::default();
            f.surrounding_text("prefix still ilx".into(), 16, 16);
            f.sent(Edit::Backspace);
            f.sent(insert("l"));
            assert_eq!(f.surrounding_text("still ill".into(), pos, pos), pos != 9);
            assert_eq!(f.replace_plan("ill"), if pos == 9 { Replace::InputMethod } else { Replace::Cancel });
        }
    }

    #[test]
    fn backspace_and_letter_at_the_expected_cursor_still_allow_correction() {
        for split in [false, true] {
            let mut f = Focus::default();
            f.surrounding_text("still ilx".into(), 9, 9);
            f.sent(Edit::Backspace);
            f.sent(insert("l"));
            if split {
                assert!(!f.surrounding_text("still il".into(), 8, 8));
            }
            assert!(!f.surrounding_text("still ill".into(), 9, 9));
            assert_eq!(f.replace_plan("ill"), Replace::InputMethod);
        }
    }

    #[test]
    fn a_correction_after_an_unreported_backspace_uses_the_input_method() {
        let mut f = Focus::default();
        // Firefox on Fedora, one report behind: "x", Backspace, "l", then
        // the correction, whose last state comes after the next key only.
        f.surrounding_text("still ilx".into(), 9, 9);
        f.sent(Edit::Backspace);
        f.sent(insert("l"));
        assert_eq!(f.expected_before().as_deref(), Some("still ill"));
        assert_eq!(f.replace_plan("ill"), Replace::InputMethod);
        f.sent(Edit::Replace { delete: "ill".into(), text: "I'll ".into() });
        assert!(!f.surrounding_text("still ill".into(), 9, 9));
        assert_eq!(f.replace_plan(" "), Replace::InputMethod);
        // Nothing left to delete: no guess.
        let mut f = Focus::default();
        f.surrounding_text("a".into(), 1, 1);
        f.sent(Edit::Backspace);
        f.sent(Edit::Backspace);
        assert_eq!(f.expected_before(), None);
    }

    #[test]
    fn reported_backspace_handles_multibyte_text_and_a_trailing_suffix() {
        let mut f = Focus::default();
        f.surrounding_text("aé!".into(), 3, 3);
        f.sent(Edit::Backspace);
        f.sent(insert("b"));
        assert!(!f.surrounding_text("ab!".into(), 2, 2));
        assert!(f.unanswered.is_empty());
    }

    #[test]
    fn a_no_op_shortcut_does_not_hide_a_move_after_a_letter() {
        for pos in [5, 7] {
            let mut f = Focus::default();
            f.surrounding_text("local ".into(), 6, 6);
            f.keys = 1;
            f.sent(insert("l"));
            assert_eq!(f.surrounding_text("local l".into(), pos, pos), pos != 7);
            assert!(f.unanswered.is_empty() && f.keys == 0);
        }
    }

    #[test]
    fn moving_during_a_replacement_cannot_backspace_elsewhere() {
        for split in [false, true] {
            let mut f = Focus::default();
            f.surrounding_text("keep ill".into(), 8, 8);
            f.sent(Edit::Replace { delete: "ill".into(), text: "I'll ".into() });
            if split {
                assert!(!f.surrounding_text("keep ".into(), 5, 5));
            }
            assert!(f.surrounding_text("keep I'll ".into(), 4, 4));
            assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
            assert!(f.unanswered.is_empty());
        }
    }

    #[test]
    fn a_space_is_never_deleted_blindly() {
        let mut f = Focus::default();
        f.surrounding_text("keep ill".into(), 8, 8);
        f.sent(Edit::Replace { delete: "ill".into(), text: "I'll ".into() });
        // A report in another text window, with the cursor after "keep":
        // it can't be replayed, so it passes for a step of the replacement.
        assert!(!f.surrounding_text("other line\nkeep I'll ".into(), 15, 15));
        // What is before the cursor is unknown, so the period only adds itself.
        assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
    }

    #[test]
    fn split_replacement_with_the_right_cursor_still_takes_the_space() {
        let mut f = Focus::default();
        f.surrounding_text("é ill!".into(), 6, 6);
        f.sent(Edit::Replace { delete: "ill".into(), text: "I'll ".into() });
        assert!(!f.surrounding_text("é !".into(), 3, 3));
        assert!(!f.surrounding_text("é I'll !".into(), 8, 8));
        assert_eq!(f.replace_plan(" "), Replace::InputMethod);
    }

    #[test]
    fn a_repeated_report_is_not_the_report_of_what_we_typed() {
        let mut f = Focus::default();
        f.surrounding_text("thank you ver".into(), 13, 13);
        f.sent(insert("a"));
        // Firefox repeats its last report, then reports the "a".
        assert!(!f.surrounding_text("thank you ver".into(), 13, 13));
        assert_eq!(f.unanswered.len(), 1);
        assert!(!f.surrounding_text("thank you vera".into(), 14, 14));
        assert!(f.unanswered.is_empty() && !f.moved);
        // A click elsewhere after that still counts.
        assert!(f.surrounding_text("thank you vera".into(), 0, 0));
    }

    #[test]
    fn a_report_that_comes_after_the_next_send_is_still_ours() {
        let mut f = Focus::default();
        f.surrounding_text("ver".into(), 3, 3);
        // "y " from a suggestion, then "m", before the app reported the first.
        f.sent(insert("y "));
        f.sent(insert("m"));
        assert!(!f.surrounding_text("very ".into(), 5, 5));
        assert!(!f.surrounding_text("very m".into(), 6, 6));
        assert!(!f.moved);
        // Both answered: a click elsewhere counts again.
        assert!(f.surrounding_text("very m".into(), 2, 2));
    }

    #[test]
    fn a_key_may_change_the_text_once() {
        let mut f = Focus::default();
        f.surrounding_text("hel".into(), 3, 3);
        // Backspace, then "p" before the app reported the Backspace.
        f.keys = 1;
        f.sent(insert("p"));
        assert!(!f.surrounding_text("he".into(), 2, 2));
        assert!(!f.surrounding_text("hep".into(), 3, 3));
        assert!(f.surrounding_text("hep".into(), 0, 0));
    }

    #[test]
    fn a_key_is_answered_before_the_text_after_it() {
        let mut f = Focus::default();
        f.surrounding_text("hi".into(), 2, 2);
        // Enter, then "d", reported late: first the new line, then the "d".
        f.keys = 1;
        f.sent(insert("d"));
        assert!(!f.surrounding_text("".into(), 0, 0));
        assert!(!f.surrounding_text("d".into(), 1, 1));
        assert!(f.unanswered.is_empty() && f.keys == 0);
        // Ctrl+C changes nothing: the report of the "a" after it answers both.
        f.keys = 1;
        f.sent(insert("a"));
        assert!(!f.surrounding_text("da".into(), 2, 2));
        assert!(f.unanswered.is_empty() && f.keys == 0);
        // So a click elsewhere after that still counts.
        assert!(f.surrounding_text("da".into(), 0, 0));
    }

    #[test]
    fn keys_reported_after_the_last_of_them_are_still_ours() {
        let mut f = Focus::default();
        f.surrounding_text("helping".into(), 7, 7);
        // A held Backspace: three repeats before the app reports the first.
        f.keys = 3;
        assert!(!f.surrounding_text("helpin".into(), 6, 6));
        assert!(!f.surrounding_text("helpi".into(), 5, 5));
        assert!(!f.surrounding_text("help".into(), 4, 4));
        assert!(f.surrounding_text("help".into(), 0, 0));
    }

    #[test]
    fn a_click_shows_none_of_what_we_sent() {
        let mut f = Focus::default();
        // Firefox on Fedora: the "l" isn't reported yet when the user clicks.
        f.surrounding_text(" hea he".into(), 7, 7);
        f.sent(insert("l"));
        assert!(f.surrounding_text("thank you".into(), 0, 0));
        assert!(f.unanswered.is_empty());
    }

    #[test]
    fn a_word_after_a_period_after_a_suggestion_is_kept() {
        let mut f = Focus::default();
        f.surrounding_text("still I'll ".into(), 11, 11);
        f.sent(Edit::Replace { delete: " ".into(), text: ".".into() });
        // Firefox on Fedora: the last report again, then the cursor before
        // the space it deletes, and the result only after " " and "k".
        assert!(!f.surrounding_text("still I'll ".into(), 11, 11));
        f.sent(insert(" "));
        assert!(!f.surrounding_text("still I'll ".into(), 10, 10));
        assert_eq!(f.expected_before().as_deref(), Some("still I'll. "));
        f.sent(insert("k"));
        assert!(!f.surrounding_text("still I'll. ".into(), 12, 12));
        assert_eq!(f.unanswered, [insert("k")]);
        assert!(!f.moved);
        // With no replacement pending, the same report is a click.
        let mut f = Focus::default();
        f.surrounding_text("still I'll ".into(), 11, 11);
        assert!(f.surrounding_text("still I'll ".into(), 10, 10));
        // So is one at any other place while one is pending.
        let mut f = Focus::default();
        f.surrounding_text("still I'll ".into(), 11, 11);
        f.sent(Edit::Replace { delete: " ".into(), text: ".".into() });
        assert!(f.surrounding_text("still I'll ".into(), 5, 5));
    }

    #[test]
    fn a_replacement_is_reported_in_steps() {
        let mut f = Focus::default();
        f.surrounding_text("don".into(), 3, 3);
        f.sent(insert("t"));
        f.sent(Edit::Replace { delete: "dont".into(), text: "don't ".into() });
        assert!(!f.surrounding_text("dont".into(), 4, 4));
        f.sent(insert("k"));
        // Firefox, halfway through the replacement.
        assert!(!f.surrounding_text("thank you\ndont".into(), 10, 10));
        assert!(!f.surrounding_text("don't k".into(), 7, 7));
        assert!(f.unanswered.is_empty() && !f.moved);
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
        // Our last edit not reported back yet: it is before the cursor.
        f.sent(insert(" "));
        assert_eq!(f.replace_plan(" "), Replace::InputMethod);
        // After a key that isn't reported yet, we can't know: a word goes
        // with Backspaces, but a space before punctuation is never deleted
        // blindly in a field that shows its text.
        f.keys = 1;
        assert_eq!(f.replace_plan("hello "), Replace::Keys);
        assert_eq!(f.replace_plan(" "), Replace::InsertOnly);
        f.keys = 0;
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
        f.sent(insert("x"));
        f.surrounding_text("keep xthis hello ".into(), 6, 6);
        assert_eq!(f.replace_plan("x"), Replace::InputMethod);
    }

    #[test]
    fn konsole_keeps_the_backspace_fallback() {
        let mut f = Focus::default();
        f.surrounding_text("".into(), 0, 0); // reported once, never again
        // We typed the word and its space.
        f.sent(insert("hello"));
        f.sent(insert(" "));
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
