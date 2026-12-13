//! Bounded undo/redo history stack with drag-coalescing for AuraEQ parameters.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use aura_dsp::EqParameters;

pub const MAX_HISTORY: usize = 64;
pub const COALESCE_WINDOW: Duration = Duration::from_millis(450);

/// Bounded undo/redo history for [`EqParameters`] edits with time-window coalescing
/// so continuous slider/knob drags collapse cleanly into a single undo step.
#[derive(Debug, Clone, Default)]
pub struct EqHistory {
    undo_stack: VecDeque<EqParameters>,
    redo_stack: Vec<EqParameters>,
    last_coalesced_at: Option<Instant>,
}

impl EqHistory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a discrete change (e.g. preset select, band toggle, reset).
    pub fn record_change(&mut self, before: EqParameters, after: &EqParameters) {
        if before == *after {
            return;
        }
        self.push_undo(before);
        self.redo_stack.clear();
        self.last_coalesced_at = None;
    }

    /// Records a continuous interaction edit (e.g. slider/knob/graph drag), coalescing
    /// consecutive edits within [`COALESCE_WINDOW`] into one undo snapshot.
    pub fn record_coalesced(&mut self, before: EqParameters, after: &EqParameters, now: Instant) {
        if before == *after {
            return;
        }
        let within_window = self
            .last_coalesced_at
            .is_some_and(|prev| now.saturating_duration_since(prev) <= COALESCE_WINDOW);
        if !(within_window && !self.undo_stack.is_empty()) {
            self.push_undo(before);
        }
        self.redo_stack.clear();
        self.last_coalesced_at = Some(now);
    }

    /// Pops the previous state from the undo stack and pushes `current` onto the redo stack.
    pub fn undo(&mut self, current: EqParameters) -> Option<EqParameters> {
        let prev = self.undo_stack.pop_back()?;
        self.redo_stack.push(current);
        self.last_coalesced_at = None;
        Some(prev)
    }

    /// Pops the next state from the redo stack and pushes `current` onto the undo stack.
    pub fn redo(&mut self, current: EqParameters) -> Option<EqParameters> {
        let next = self.redo_stack.pop()?;
        self.push_undo(current);
        self.last_coalesced_at = None;
        Some(next)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_coalesced_at = None;
    }

    fn push_undo(&mut self, snapshot: EqParameters) {
        self.undo_stack.push_back(snapshot);
        while self.undo_stack.len() > MAX_HISTORY {
            self.undo_stack.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params_with_gain(gain: f32) -> EqParameters {
        let mut p = EqParameters::flat();
        p.set_band_gain(0, gain);
        p
    }

    #[test]
    fn undo_and_redo_restore_exact_snapshots_and_ignore_noop() {
        let mut history = EqHistory::new();
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        let s0 = params_with_gain(0.0);
        let s1 = params_with_gain(3.0);
        let s2 = params_with_gain(6.0);

        // No-op change is ignored
        history.record_change(s0.clone(), &s0);
        assert!(!history.can_undo());

        history.record_change(s0.clone(), &s1);
        history.record_change(s1.clone(), &s2);
        assert!(history.can_undo());
        assert!(!history.can_redo());

        let u1 = history.undo(s2.clone()).expect("first undo");
        assert_eq!(u1, s1);
        assert!(history.can_redo());

        let u2 = history.undo(u1).expect("second undo");
        assert_eq!(u2, s0);
        assert!(!history.can_undo());
        assert!(history.undo(u2.clone()).is_none());

        let r1 = history.redo(u2).expect("first redo");
        assert_eq!(r1, s1);
        let r2 = history.redo(r1).expect("second redo");
        assert_eq!(r2, s2);
        assert!(!history.can_redo());
    }

    #[test]
    fn recording_new_change_invalidates_redo_stack() {
        let mut history = EqHistory::new();
        let s0 = params_with_gain(0.0);
        let s1 = params_with_gain(4.0);
        let s2 = params_with_gain(-2.0);

        history.record_change(s0.clone(), &s1);
        let restored = history.undo(s1).expect("undo");
        assert_eq!(restored, s0);
        assert!(history.can_redo());

        history.record_change(restored, &s2);
        assert!(!history.can_redo());
    }

    #[test]
    fn enforces_max_history_capacity() {
        let mut history = EqHistory::new();
        let mut current = params_with_gain(0.0);

        for step in 1..=(MAX_HISTORY + 15) {
            let next = params_with_gain((step as f32 * 0.1).min(15.0));
            let mut next_distinct = next;
            next_distinct.preamp_db = ((step as f32) * 0.05) - 5.0;
            history.record_change(current, &next_distinct);
            current = next_distinct;
        }

        let mut undo_count = 0;
        while let Some(prev) = history.undo(current.clone()) {
            current = prev;
            undo_count += 1;
        }
        assert_eq!(undo_count, MAX_HISTORY);
    }

    #[test]
    fn coalesces_rapid_drags_within_window_and_splits_after_window() {
        let mut history = EqHistory::new();
        let t0 = Instant::now();

        let s0 = params_with_gain(0.0);
        let s1 = params_with_gain(1.0);
        let s2 = params_with_gain(2.0);
        let s3 = params_with_gain(3.0);
        let s4 = params_with_gain(4.0);

        // Rapid drag events within COALESCE_WINDOW -> single undo entry (s0)
        history.record_coalesced(s0.clone(), &s1, t0);
        history.record_coalesced(s1, &s2, t0 + Duration::from_millis(100));
        history.record_coalesced(s2, &s3, t0 + Duration::from_millis(250));

        // New drag after COALESCE_WINDOW -> distinct undo entry (s3)
        history.record_coalesced(s3.clone(), &s4, t0 + Duration::from_millis(800));

        let u1 = history.undo(s4).expect("undo second drag");
        assert_eq!(u1, s3);
        let u2 = history.undo(u1).expect("undo first coalesced drag");
        assert_eq!(u2, s0);
        assert!(!history.can_undo());

        history.clear();
        assert!(!history.can_redo());
    }
}
