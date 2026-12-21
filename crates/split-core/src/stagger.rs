//! Pure staggered-launch state machine for starting 1–4+ player slots sequentially.
//!
//! Time is injected via `Instant` so readiness sequencing, timeouts, and failure
//! policies are deterministic and unit-testable without sleeping.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub type SlotId = u8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotState {
    Pending,
    Launching { started_at: Instant },
    Ready,
    TimedOut,
    Failed(String),
    Cancelled,
}

impl SlotState {
    #[must_use]
    pub fn is_settled(&self) -> bool {
        matches!(
            self,
            Self::Ready | Self::TimedOut | Self::Failed(_) | Self::Cancelled
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailurePolicy {
    AbortOnFailure,
    ContinueOnFailure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchAction {
    Start(SlotId),
    Wait,
    TimedOutAndStart { timed_out: SlotId, next: SlotId },
    TimedOutDone(SlotId),
    Aborted { failed_slot: SlotId, reason: String },
    AllSettled,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StaggerError {
    #[error("En az bir slot gerekli")]
    EmptyQueue,
    #[error("Tekrarlanan slot_id: {0}")]
    DuplicateSlot(SlotId),
    #[error("Bilinmeyen slot_id: {0}")]
    UnknownSlot(SlotId),
    #[error("Slot {slot_id} için geçersiz durum geçişi ({state})")]
    InvalidTransition {
        slot_id: SlotId,
        state: &'static str,
    },
}

fn state_label(state: &SlotState) -> &'static str {
    match state {
        SlotState::Pending => "pending",
        SlotState::Launching { .. } => "launching",
        SlotState::Ready => "ready",
        SlotState::TimedOut => "timed_out",
        SlotState::Failed(_) => "failed",
        SlotState::Cancelled => "cancelled",
    }
}

#[derive(Debug, Clone)]
pub struct LaunchQueue {
    slots: Vec<(SlotId, SlotState)>,
    ready_timeout: Duration,
    failure_policy: FailurePolicy,
    abort_info: Option<(SlotId, String)>,
}

impl LaunchQueue {
    pub fn new(
        slot_ids: &[SlotId],
        ready_timeout: Duration,
        failure_policy: FailurePolicy,
    ) -> Result<Self, StaggerError> {
        if slot_ids.is_empty() {
            return Err(StaggerError::EmptyQueue);
        }
        let mut seen = BTreeSet::new();
        let mut slots = Vec::with_capacity(slot_ids.len());
        for &id in slot_ids {
            if !seen.insert(id) {
                return Err(StaggerError::DuplicateSlot(id));
            }
            slots.push((id, SlotState::Pending));
        }
        Ok(Self {
            slots,
            ready_timeout,
            failure_policy,
            abort_info: None,
        })
    }

    #[must_use]
    pub fn state(&self, slot_id: SlotId) -> Option<&SlotState> {
        self.slots
            .iter()
            .find(|(id, _)| *id == slot_id)
            .map(|(_, s)| s)
    }

    #[must_use]
    pub fn states(&self) -> &[(SlotId, SlotState)] {
        &self.slots
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.slots.iter().all(|(_, s)| s.is_settled())
    }

    /// Advances the launch queue using the caller-provided timestamp.
    pub fn poll(&mut self, now: Instant) -> LaunchAction {
        if let Some((failed_slot, ref reason)) = self.abort_info {
            return LaunchAction::Aborted {
                failed_slot,
                reason: reason.clone(),
            };
        }

        if let Some(active_idx) = self
            .slots
            .iter()
            .position(|(_, s)| matches!(s, SlotState::Launching { .. }))
        {
            let started_at = match self.slots[active_idx].1 {
                SlotState::Launching { started_at } => started_at,
                _ => now,
            };
            if now.saturating_duration_since(started_at) < self.ready_timeout {
                return LaunchAction::Wait;
            }
            let timed_out = self.slots[active_idx].0;
            self.slots[active_idx].1 = SlotState::TimedOut;
            if let Some(next_idx) = self
                .slots
                .iter()
                .position(|(_, s)| matches!(s, SlotState::Pending))
            {
                let next = self.slots[next_idx].0;
                self.slots[next_idx].1 = SlotState::Launching { started_at: now };
                return LaunchAction::TimedOutAndStart { timed_out, next };
            }
            return LaunchAction::TimedOutDone(timed_out);
        }

        if let Some(next_idx) = self
            .slots
            .iter()
            .position(|(_, s)| matches!(s, SlotState::Pending))
        {
            let next = self.slots[next_idx].0;
            self.slots[next_idx].1 = SlotState::Launching { started_at: now };
            return LaunchAction::Start(next);
        }

        LaunchAction::AllSettled
    }

    pub fn mark_ready(&mut self, slot_id: SlotId) -> Result<(), StaggerError> {
        let Some((_, state)) = self.slots.iter_mut().find(|(id, _)| *id == slot_id) else {
            return Err(StaggerError::UnknownSlot(slot_id));
        };
        if !matches!(state, SlotState::Launching { .. }) {
            return Err(StaggerError::InvalidTransition {
                slot_id,
                state: state_label(state),
            });
        }
        *state = SlotState::Ready;
        Ok(())
    }

    pub fn mark_failed(
        &mut self,
        slot_id: SlotId,
        reason: impl Into<String>,
    ) -> Result<LaunchAction, StaggerError> {
        let Some(idx) = self.slots.iter().position(|(id, _)| *id == slot_id) else {
            return Err(StaggerError::UnknownSlot(slot_id));
        };
        if !matches!(
            self.slots[idx].1,
            SlotState::Pending | SlotState::Launching { .. }
        ) {
            return Err(StaggerError::InvalidTransition {
                slot_id,
                state: state_label(&self.slots[idx].1),
            });
        }
        let reason_s = reason.into();
        self.slots[idx].1 = SlotState::Failed(reason_s.clone());

        if self.failure_policy == FailurePolicy::AbortOnFailure {
            self.abort_info = Some((slot_id, reason_s.clone()));
            for (_, st) in &mut self.slots {
                if matches!(st, SlotState::Pending) {
                    *st = SlotState::Cancelled;
                }
            }
            return Ok(LaunchAction::Aborted {
                failed_slot: slot_id,
                reason: reason_s,
            });
        }

        Ok(LaunchAction::Wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequential_launch_waits_for_ready_before_starting_next_slot() {
        let t0 = Instant::now();
        let mut q = LaunchQueue::new(
            &[1, 2, 3],
            Duration::from_secs(10),
            FailurePolicy::ContinueOnFailure,
        )
        .expect("queue");

        assert_eq!(q.poll(t0), LaunchAction::Start(1));
        assert_eq!(q.poll(t0 + Duration::from_secs(5)), LaunchAction::Wait);

        q.mark_ready(1).expect("ready 1");
        assert_eq!(q.poll(t0 + Duration::from_secs(6)), LaunchAction::Start(2));

        q.mark_ready(2).expect("ready 2");
        assert_eq!(q.poll(t0 + Duration::from_secs(7)), LaunchAction::Start(3));

        q.mark_ready(3).expect("ready 3");
        assert_eq!(
            q.poll(t0 + Duration::from_secs(8)),
            LaunchAction::AllSettled
        );
        assert!(q.is_settled());
    }

    #[test]
    fn timeout_marks_slot_and_advances_to_next() {
        let t0 = Instant::now();
        let mut q = LaunchQueue::new(
            &[1, 2],
            Duration::from_secs(10),
            FailurePolicy::ContinueOnFailure,
        )
        .expect("queue");

        assert_eq!(q.poll(t0), LaunchAction::Start(1));
        assert_eq!(q.poll(t0 + Duration::from_secs(9)), LaunchAction::Wait);
        assert_eq!(
            q.poll(t0 + Duration::from_secs(10)),
            LaunchAction::TimedOutAndStart {
                timed_out: 1,
                next: 2
            }
        );
        assert_eq!(q.state(1), Some(&SlotState::TimedOut));
        assert_eq!(
            q.poll(t0 + Duration::from_secs(20)),
            LaunchAction::TimedOutDone(2)
        );
        assert!(q.is_settled());
    }

    #[test]
    fn failure_policy_abort_vs_continue() {
        let t0 = Instant::now();

        let mut abort_q = LaunchQueue::new(
            &[1, 2, 3],
            Duration::from_secs(10),
            FailurePolicy::AbortOnFailure,
        )
        .expect("abort queue");
        assert_eq!(abort_q.poll(t0), LaunchAction::Start(1));
        assert_eq!(
            abort_q.mark_failed(1, "gpu crash"),
            Ok(LaunchAction::Aborted {
                failed_slot: 1,
                reason: "gpu crash".to_owned(),
            })
        );
        assert_eq!(abort_q.state(2), Some(&SlotState::Cancelled));
        assert_eq!(abort_q.state(3), Some(&SlotState::Cancelled));
        assert!(abort_q.is_settled());
        assert_eq!(
            abort_q.poll(t0 + Duration::from_secs(1)),
            LaunchAction::Aborted {
                failed_slot: 1,
                reason: "gpu crash".to_owned(),
            }
        );

        let mut cont_q = LaunchQueue::new(
            &[1, 2],
            Duration::from_secs(10),
            FailurePolicy::ContinueOnFailure,
        )
        .expect("continue queue");
        assert_eq!(cont_q.poll(t0), LaunchAction::Start(1));
        assert_eq!(cont_q.mark_failed(1, "slot1 fail"), Ok(LaunchAction::Wait));
        assert_eq!(
            cont_q.poll(t0 + Duration::from_secs(1)),
            LaunchAction::Start(2)
        );
        cont_q.mark_ready(2).expect("ready 2");
        assert_eq!(
            cont_q.poll(t0 + Duration::from_secs(2)),
            LaunchAction::AllSettled
        );
    }

    #[test]
    fn validates_empty_duplicate_unknown_and_invalid_transitions() {
        assert_eq!(
            LaunchQueue::new(&[], Duration::from_secs(5), FailurePolicy::AbortOnFailure)
                .unwrap_err(),
            StaggerError::EmptyQueue
        );
        assert_eq!(
            LaunchQueue::new(
                &[1, 1],
                Duration::from_secs(5),
                FailurePolicy::AbortOnFailure
            )
            .unwrap_err(),
            StaggerError::DuplicateSlot(1)
        );

        let mut q = LaunchQueue::new(&[1], Duration::from_secs(5), FailurePolicy::AbortOnFailure)
            .expect("queue");
        assert_eq!(q.mark_ready(99), Err(StaggerError::UnknownSlot(99)));
        assert!(matches!(
            q.mark_ready(1),
            Err(StaggerError::InvalidTransition {
                slot_id: 1,
                state: "pending"
            })
        ));
    }
}
