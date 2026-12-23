//! On-screen modifier state: a tap arms one-shot, a second locks — except
//! Ctrl and Alt, which never lock on their own cycle. Tapping a modifier
//! while others are armed just arms it too — the whole group stays lit
//! and the next key releases them together.

/// Ctrl and Alt are two-state toggles under `cycle` (evdev codes: left
/// Ctrl, left Alt, right Alt/AltGr). Their lock comes from a deliberate
/// double tap — typing's tap-window check — never from `cycle` itself.
const SINGLE_TOGGLE: [u16; 3] = [29, 56, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latch {
    Off,
    OneShot,
    Locked,
    /// A finger rests on it (chording): not sticky, off when it lifts.
    Held,
}

#[derive(Default)]
pub struct Modifiers {
    /// Apply to the next key, then clear.
    one_shot: Vec<u16>,
    /// Stay on until turned off.
    locked: Vec<u16>,
    /// A finger rests on the key: applies until it lifts, like Locked but
    /// never sticky — a held Shift is not caps.
    held: Vec<u16>,
}

impl Modifiers {
    pub fn latch(&self, code: u16) -> Latch {
        if self.held.contains(&code) {
            Latch::Held
        } else if self.is_locked(code) {
            Latch::Locked
        } else if self.one_shot.contains(&code) {
            Latch::OneShot
        } else {
            Latch::Off
        }
    }

    /// Undo just the canceled touch. Other modifiers may have changed since.
    pub fn restore(&mut self, code: u16, previous: Latch) {
        let code = crate::layout::canonical_modifier(code);
        self.release(code);
        match previous {
            Latch::Off => {}
            Latch::OneShot => self.one_shot.push(code),
            Latch::Locked => self.locked.push(code),
            Latch::Held => self.held.push(code),
        }
    }

    /// Handle a tap (or long press, on non-cycling keys): off → one-shot →
    /// locked → off. A tap while other modifiers are one-shot arms this
    /// one alongside them — nothing locks; the next key releases the
    /// group. Ctrl and Alt skip Locked on their own cycles.
    pub fn cycle(&mut self, code: u16) {
        let code = crate::layout::canonical_modifier(code);
        if let Some(pos) = self.locked.iter().position(|&m| m == code) {
            self.locked.remove(pos);
        } else if let Some(pos) = self.one_shot.iter().position(|&m| m == code) {
            self.one_shot.remove(pos);
            if !SINGLE_TOGGLE.contains(&code) {
                self.locked.push(code);
            }
        } else {
            self.one_shot.push(code);
        }
    }

    /// Arm `code` one-shot without touching its toggle state — auto-caps
    /// arming Shift must not disturb a Ctrl the user left one-shot.
    pub fn arm(&mut self, code: u16) {
        let code = crate::layout::canonical_modifier(code);
        if !self.is_active(code) {
            self.one_shot.push(code);
        }
    }

    /// Drop `code`'s one-shot only — a gesture (Fn+arrow → nav) consumed
    /// the arm; a held or locked copy stays.
    pub fn consume(&mut self, code: u16) {
        let code = crate::layout::canonical_modifier(code);
        self.one_shot.retain(|&m| m != code);
    }

    /// Turn `code` on until it's released.
    pub fn lock(&mut self, code: u16) {
        self.release(code);
        self.locked.push(crate::layout::canonical_modifier(code));
    }

    /// A finger rests on `code`: on until `release`, not sticky.
    pub fn hold(&mut self, code: u16) {
        self.release(code);
        self.held.push(crate::layout::canonical_modifier(code));
    }

    /// Turn `code` off, whether one-shot, locked, or held.
    pub fn release(&mut self, code: u16) {
        let code = crate::layout::canonical_modifier(code);
        self.one_shot.retain(|&m| m != code);
        self.locked.retain(|&m| m != code);
        self.held.retain(|&m| m != code);
    }

    /// One-shot, locked, and held modifiers together.
    pub fn active(&self) -> Vec<u16> {
        let mut active = self.locked.clone();
        for m in self.one_shot.iter().chain(&self.held) {
            if !active.contains(m) {
                active.push(*m);
            }
        }
        active
    }

    /// `active()` minus Fn: it's our layer modifier, not a real key —
    /// a `held` list with KEY_FN would chord a keycode apps don't have.
    pub fn emit_active(&self) -> Vec<u16> {
        let mut active = self.active();
        active.retain(|&m| m != crate::layout::KEY_FN);
        active
    }

    pub fn is_active(&self, code: u16) -> bool {
        let code = crate::layout::canonical_modifier(code);
        self.one_shot.contains(&code) || self.locked.contains(&code) || self.held.contains(&code)
    }

    pub fn is_locked(&self, code: u16) -> bool {
        self.locked.contains(&crate::layout::canonical_modifier(code))
    }

    pub fn is_one_shot(&self, code: u16) -> bool {
        self.one_shot.contains(&crate::layout::canonical_modifier(code))
    }

    /// Turn off every modifier that `keep` rejects, e.g. one whose key is gone.
    pub fn retain(&mut self, keep: impl Fn(u16) -> bool) {
        self.one_shot.retain(|&m| keep(m));
        self.locked.retain(|&m| keep(m));
        self.held.retain(|&m| keep(m));
    }

    /// Repeating a press after consuming a one-shot would type a different key.
    pub fn has_one_shot(&self) -> bool {
        !self.one_shot.is_empty()
    }

    /// After a key press: one-shot modifiers end, locked ones stay.
    pub fn clear_one_shot(&mut self) {
        self.one_shot.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: u16 = 42;
    const CTRL: u16 = 29;
    const ALT: u16 = 56;

    #[test]
    fn only_a_pending_one_shot_blocks_repeat() {
        let mut m = Modifiers::default();
        assert!(!m.has_one_shot());
        m.cycle(CTRL);
        assert!(m.has_one_shot());
        m.cycle(CTRL); // Ctrl toggles back off — a lock only comes from pairing
        assert!(!m.has_one_shot());
        m.cycle(SHIFT);
        assert!(m.has_one_shot());
        m.clear_one_shot();
        assert!(!m.has_one_shot());
        m.cycle(CTRL);
        m.cycle(ALT); // joins the armed group — nothing locks
        assert!(m.is_one_shot(ALT));
        assert!(m.has_one_shot());
    }

    #[test]
    fn canceled_cycle_restores_only_the_touched_modifier() {
        let mut m = Modifiers::default();
        for prior in [Latch::Off, Latch::OneShot, Latch::Locked] {
            m.restore(CTRL, prior);
            let saved = m.latch(CTRL);
            m.cycle(CTRL);
            m.lock(SHIFT);
            m.restore(CTRL, saved);
            assert_eq!(m.latch(CTRL), prior);
            assert!(m.is_locked(SHIFT));
            m.release(SHIFT);
        }
    }

    #[test]
    fn first_cycle_is_one_shot() {
        let mut m = Modifiers::default();
        m.cycle(SHIFT);
        assert_eq!(m.active(), vec![SHIFT]);
        assert!(!m.is_locked(SHIFT));
        m.clear_one_shot(); // a key was pressed
        assert!(m.active().is_empty());
    }

    #[test]
    fn second_cycle_locks_and_third_turns_it_off() {
        let mut m = Modifiers::default();
        m.cycle(SHIFT);
        m.cycle(SHIFT);
        assert!(m.is_locked(SHIFT));
        for _ in 0..3 {
            m.clear_one_shot(); // several keys pressed
            assert_eq!(m.active(), vec![SHIFT]);
        }
        m.cycle(SHIFT);
        assert!(m.active().is_empty());
    }

    #[test]
    fn release_turns_off_one_shot_and_locked() {
        let mut m = Modifiers::default();
        m.lock(CTRL);
        m.cycle(SHIFT);
        m.release(SHIFT);
        m.release(CTRL);
        assert!(m.active().is_empty());
    }

    #[test]
    fn retain_drops_rejected_modifiers() {
        let mut m = Modifiers::default();
        m.lock(CTRL);
        m.cycle(SHIFT);
        m.retain(|code| code != CTRL);
        assert_eq!(m.active(), vec![SHIFT]);
    }

    #[test]
    fn a_held_modifier_outlives_keypresses_but_not_release() {
        let mut m = Modifiers::default();
        m.hold(SHIFT);
        assert!(m.is_active(SHIFT));
        assert!(!m.is_locked(SHIFT));
        m.clear_one_shot(); // a key was pressed
        assert!(m.is_active(SHIFT));
        m.release(SHIFT);
        assert!(!m.is_active(SHIFT));
    }

    #[test]
    fn a_canceled_hold_comes_back_as_held() {
        let mut m = Modifiers::default();
        m.hold(CTRL);
        let saved = m.latch(CTRL);
        assert_eq!(saved, Latch::Held);
        m.release(CTRL);
        m.restore(CTRL, saved);
        assert!(m.is_active(CTRL));
        assert!(!m.is_locked(CTRL));
    }

    #[test]
    fn locked_and_one_shot_combine() {
        let mut m = Modifiers::default();
        m.lock(CTRL); // Ctrl locked (its own taps can't — it pairs)
        m.cycle(SHIFT); // Shift one-shot
        assert_eq!(m.active(), vec![CTRL, SHIFT]);
        m.clear_one_shot();
        assert_eq!(m.active(), vec![CTRL]);
    }
    #[test]
    fn ctrl_and_alt_only_toggle() {
        let mut m = Modifiers::default();
        m.cycle(CTRL);
        assert!(m.is_one_shot(CTRL));
        m.cycle(CTRL);
        assert!(!m.is_active(CTRL)); // off, never locked by itself
        m.cycle(CTRL);
        assert!(m.is_one_shot(CTRL));
    }

    #[test]
    fn a_second_modifier_joins_the_armed_group() {
        let mut m = Modifiers::default();
        m.cycle(CTRL); // armed
        m.cycle(ALT); // armed alongside — both lit, nothing locked
        assert!(m.is_one_shot(CTRL));
        assert!(m.is_one_shot(ALT));
        assert!(!m.is_locked(CTRL));
        m.clear_one_shot(); // the next key releases the whole group
        assert!(m.active().is_empty());
    }

    #[test]
    fn the_grouping_runs_either_way() {
        let mut m = Modifiers::default();
        m.cycle(SHIFT); // armed
        m.cycle(CTRL); // Shift + Ctrl armed — not caps, not locked
        assert!(m.is_one_shot(SHIFT));
        assert!(m.is_one_shot(CTRL));
        assert!(!m.is_locked(SHIFT));
    }
}
