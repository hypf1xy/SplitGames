// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::mem::DropGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

/// A single idempotent cleanup step executed in LIFO order during `TeardownRollback`.
pub type RollbackAction = Box<dyn FnOnce() -> Result<(), String> + Send + 'static>;

struct NamedStep {
    label: String,
    action: RollbackAction,
}

#[derive(Default)]
struct RollbackInner {
    executed: AtomicBool,
    /// Serializes rollback execution and late `register()` immediate runs.
    exec_lock: Mutex<()>,
    steps: Mutex<Vec<NamedStep>>,
    errors: Mutex<Vec<(String, String)>>,
    executed_labels: Mutex<Vec<String>>,
}

/// Thread-safe, idempotent LIFO rollback stack for `TeardownRollback`.
///
/// Calling [`rollback`](Self::rollback) multiple times (manually, on SIGINT, or via
/// [`DropGuard`]) executes each registered cleanup step **at most once**.
///
/// **Re-entrancy is forbidden:** a step closure must not call `register`
/// or `rollback` on the same registry. Both use `exec_lock.try_lock()`,
/// so a re-entrant call returns an explicit error (recorded for
/// `register`, returned for `rollback`) instead of deadlocking. Queue
/// follow-up steps outside the closure instead.
#[derive(Clone, Default)]
pub struct RollbackRegistry {
    inner: Arc<RollbackInner>,
}

impl RollbackRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a cleanup step to run in reverse registration (LIFO) order.
    /// If rollback already ran, the step is run immediately to avoid leaking resources.
    pub fn register<F>(&self, label: impl Into<String>, action: F)
    where
        F: FnOnce() -> Result<(), String> + Send + 'static,
    {
        let label = label.into();
        // Hold exec_lock so a late registration cannot run in parallel with
        // an in-progress rollback (violating LIFO order). try_lock avoids
        // deadlocking on a re-entrant call from a running step: the
        // rejected registration is recorded as an explicit error and the
        // action is dropped (fail closed, never run out of order).
        let _exec = match self.inner.exec_lock.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.inner
                    .errors
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((
                        label,
                        "re-entrant register rejected while rollback is in progress".to_owned(),
                    ));
                return;
            }
        };
        let mut steps = self
            .inner
            .steps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.inner.executed.load(Ordering::Acquire) {
            drop(steps);
            self.run_single(NamedStep {
                label,
                action: Box::new(action),
            });
        } else {
            steps.push(NamedStep {
                label,
                action: Box::new(action),
            });
        }
    }

    /// Executes all registered steps once in reverse (LIFO) order.
    /// Subsequent invocations return immediately with zero duplicate calls.
    pub fn rollback(&self) -> Vec<(String, String)> {
        // Serialize rollbacks with try_lock: a re-entrant call from a
        // running step returns an explicit error instead of deadlocking.
        let _exec = match self.inner.exec_lock.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return vec![(
                    "reentrant-rollback".to_owned(),
                    "rollback already in progress; re-entrant call rejected".to_owned(),
                )];
            }
        };
        if self
            .inner
            .executed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return self.errors();
        }

        let steps = {
            let mut guard = self
                .inner
                .steps
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };

        for step in steps.into_iter().rev() {
            self.run_single(step);
        }

        self.errors()
    }

    fn run_single(&self, step: NamedStep) {
        let label = step.label;
        // catch_unwind on a Result-returning closure yields
        // Result<Result<(), String>, _>: flatten explicitly so normal
        // Err(e) values are recorded, not swallowed.
        let res: Result<(), String> = match std::panic::catch_unwind(
            std::panic::AssertUnwindSafe(|| (step.action)()),
        ) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(err),
            Err(_) => Err("rollback step panicked".to_string()),
        };
        self.inner
            .executed_labels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(label.clone());
        if let Err(err) = res {
            self.inner
                .errors
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((label, err));
        }
    }

    /// Wraps this registry in a `std::mem::DropGuard` that triggers idempotent rollback
    /// if the scope exits without [`DropGuard::dismiss`].
    pub fn into_drop_guard(self) -> DropGuard<Self, impl FnOnce(Self)> {
        DropGuard::new(self, |registry| {
            for (label, err) in registry.rollback() {
                eprintln!("rollback guard error for {label}: {err}");
            }
        })
    }

    pub fn is_rolled_back(&self) -> bool {
        self.inner.executed.load(Ordering::Acquire)
    }

    pub fn executed_labels(&self) -> Vec<String> {
        self.inner
            .executed_labels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn errors(&self) -> Vec<(String, String)> {
        self.inner
            .errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn rollback_is_idempotent_and_lifo() {
        let reg = RollbackRegistry::new();
        let calls = Arc::new(AtomicUsize::new(0));
        for name in ["overlay", "patch", "seat-1"] {
            let c = Arc::clone(&calls);
            reg.register(name, move || {
                c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            });
        }

        let guard = reg.clone().into_drop_guard();
        assert!(reg.rollback().is_empty());
        assert!(reg.rollback().is_empty());
        drop(guard); // must not re-run

        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(reg.executed_labels(), vec!["seat-1", "patch", "overlay"]);
    }

    #[test]
    fn reentrant_register_and_rollback_return_explicit_errors_not_deadlock() {
        let reg = RollbackRegistry::new();
        let inner = reg.clone();
        reg.register("outer", move || {
            // Re-entrant calls from inside a running step must fail
            // explicitly, not deadlock on exec_lock.
            let re_err = inner.rollback();
            assert_eq!(re_err.len(), 1);
            assert_eq!(re_err[0].0, "reentrant-rollback");
            inner.register("inner-rejected", || Ok(()));
            Ok(())
        });
        let errs = reg.rollback();
        assert!(
            errs.iter().any(|(label, msg)| {
                label == "inner-rejected"
                    && msg.contains("re-entrant register rejected")
            }),
            "expected recorded re-entrant register rejection, got: {errs:?}"
        );
        assert!(reg.is_rolled_back());
        assert_eq!(reg.executed_labels(), vec!["outer"]);
    }

    #[test]
    fn panicking_step_does_not_skip_remaining_steps() {
        let reg = RollbackRegistry::new();
        let ran = Arc::new(AtomicBool::new(false));
        let r = Arc::clone(&ran);
        reg.register("first", move || {
            r.store(true, Ordering::SeqCst);
            Ok(())
        });
        reg.register("panics", || -> Result<(), String> { panic!("boom") });
        let errs = reg.rollback();
        assert!(ran.load(Ordering::SeqCst));
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].0, "panics");
    }

    #[test]
    fn error_returning_step_is_recorded_not_swallowed() {
        let reg = RollbackRegistry::new();
        reg.register("boom-step", || -> Result<(), String> { Err("boom".into()) });
        let errs = reg.rollback();
        assert_eq!(errs, vec![("boom-step".to_owned(), "boom".to_owned())]);
    }

    #[test]
    fn drop_guard_triggers_on_scope_exit_unless_dismissed() {
        let reg = RollbackRegistry::new();
        let hit = Arc::new(AtomicBool::new(false));
        let h = Arc::clone(&hit);
        reg.register("cleanup", move || {
            h.store(true, Ordering::SeqCst);
            Ok(())
        });

        let guard = reg.clone().into_drop_guard();
        drop(guard);
        assert!(hit.load(Ordering::SeqCst));
        assert!(reg.is_rolled_back());

        let reg2 = RollbackRegistry::new();
        let hit2 = Arc::new(AtomicBool::new(false));
        let h2 = Arc::clone(&hit2);
        reg2.register("cleanup2", move || {
            h2.store(true, Ordering::SeqCst);
            Ok(())
        });
        let guard2 = reg2.clone().into_drop_guard();
        let _ = DropGuard::dismiss(guard2);
        assert!(!hit2.load(Ordering::SeqCst));
        assert!(!reg2.is_rolled_back());
    }
}
