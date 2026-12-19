//! On-screen modifier state: long-press once for one-shot, again to lock.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latch {
    Off,
    OneShot,
    Locked,
}

#[derive(Default)]
pub struct Modifiers {
    /// Apply to the next key, then clear.
    one_shot: Vec<u16>,
    /// Stay on until turned off.
    locked: Vec<u16>,
}

impl Modifiers {
    pub fn latch(&self, code: u16) -> Latch {
        if self.is_locked(code) {
            Latch::Locked
        } else if self.one_shot.contains(&code) {
            Latch::OneShot
        } else {
            Latch::Off
        }
    }

    /// Undo just the canceled touch. Other modifiers may have changed since.
    pub fn restore(&mut self, code: u16, previous: Latch) {
        self.release(code);
        match previous {
            Latch::Off => {}
            Latch::OneShot => self.one_shot.push(code),
            Latch::Locked => self.locked.push(code),
        }
    }

    /// Handle a long press on modifier `code`: off -> one-shot -> locked -> off.
    pub fn cycle(&mut self, code: u16) {
        if let Some(pos) = self.locked.iter().position(|&m| m == code) {
            self.locked.remove(pos);
        } else if let Some(pos) = self.one_shot.iter().position(|&m| m == code) {
            self.one_shot.remove(pos);
            self.locked.push(code);
        } else {
            self.one_shot.push(code);
        }
    }

    /// Turn `code` on until it's released.
    pub fn lock(&mut self, code: u16) {
        self.release(code);
        self.locked.push(code);
    }

    /// Turn `code` off, whether one-shot or locked.
    pub fn release(&mut self, code: u16) {
        self.one_shot.retain(|&m| m != code);
        self.locked.retain(|&m| m != code);
    }

    /// One-shot and locked modifiers together.
    pub fn active(&self) -> Vec<u16> {
        let mut active = self.locked.clone();
        active.extend(self.one_shot.iter().filter(|m| !self.locked.contains(m)));
        active
    }

    pub fn is_active(&self, code: u16) -> bool {
        self.one_shot.contains(&code) || self.locked.contains(&code)
    }

    pub fn is_locked(&self, code: u16) -> bool {
        self.locked.contains(&code)
    }

    /// Turn off every modifier that `keep` rejects, e.g. one whose key is gone.
    pub fn retain(&mut self, keep: impl Fn(u16) -> bool) {
        self.one_shot.retain(|&m| keep(m));
        self.locked.retain(|&m| keep(m));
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

    #[test]
    fn only_a_pending_one_shot_blocks_repeat() {
        let mut m = Modifiers::default();
        assert!(!m.has_one_shot());
        m.cycle(CTRL);
        assert!(m.has_one_shot());
        m.cycle(CTRL);
        assert!(!m.has_one_shot());
        m.cycle(SHIFT);
        assert!(m.has_one_shot());
        m.clear_one_shot();
        assert!(!m.has_one_shot());
        assert!(m.is_locked(CTRL));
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
        m.cycle(CTRL);
        m.cycle(CTRL);
        assert!(m.is_locked(CTRL));
        for _ in 0..3 {
            m.clear_one_shot(); // several keys pressed
            assert_eq!(m.active(), vec![CTRL]);
        }
        m.cycle(CTRL);
        assert!(m.active().is_empty());
    }

    #[test]
    fn release_turns_off_one_shot_and_locked() {
        let mut m = Modifiers::default();
        m.cycle(SHIFT);
        m.cycle(CTRL);
        m.cycle(CTRL);
        m.release(SHIFT);
        m.release(CTRL);
        assert!(m.active().is_empty());
    }

    #[test]
    fn retain_drops_rejected_modifiers() {
        let mut m = Modifiers::default();
        m.cycle(SHIFT);
        m.cycle(CTRL);
        m.cycle(CTRL);
        m.retain(|code| code != CTRL);
        assert_eq!(m.active(), vec![SHIFT]);
    }

    #[test]
    fn locked_and_one_shot_combine() {
        let mut m = Modifiers::default();
        m.cycle(CTRL);
        m.cycle(CTRL); // Ctrl locked
        m.cycle(SHIFT); // Shift one-shot
        assert_eq!(m.active(), vec![CTRL, SHIFT]);
        m.clear_one_shot();
        assert_eq!(m.active(), vec![CTRL]);
    }
}
