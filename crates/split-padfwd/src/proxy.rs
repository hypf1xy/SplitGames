//! Hardware-abstracted virtual Xbox 360 proxy state machine.
//!
//! Includes a `replay.length` / `replay.delay` rumble scheduler to avoid the stuck
//! userspace `uinput` force-feedback bug reported in `ValveSoftware/steam-for-linux#13997`
//! (Dec 2026), where evdev clients expect the device to auto-stop after `replay.length`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadInputEvent {
    Button { code: u16, pressed: bool },
    Axis { code: u16, value: i32 },
    Sync,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RumbleState {
    pub strong: u16,
    pub weak: u16,
}

impl RumbleState {
    pub const ZERO: Self = Self { strong: 0, weak: 0 };
}

#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("Sanal kol yazma hatası: {0}")]
    Sink(String),
}

pub trait PhysicalPadSource {
    fn poll_event(&mut self) -> Option<PadInputEvent>;
    fn set_rumble(&mut self, state: RumbleState);
}

pub trait VirtualPadSink {
    fn emit(&mut self, event: PadInputEvent) -> Result<(), ProxyError>;
    fn reset_neutral(&mut self) -> Result<(), ProxyError>;
}

#[derive(Debug, Clone, Copy)]
struct ScheduledRumble {
    state: RumbleState,
    start_at: Instant,
    stop_at: Option<Instant>,
}

/// Pure timer-driven `FF_RUMBLE` scheduler honoring `replay.delay` and `replay.length`.
#[derive(Debug, Default)]
pub struct RumbleScheduler {
    effects: BTreeMap<i16, ScheduledRumble>,
    last_sent: RumbleState,
}

impl RumbleScheduler {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn play(
        &mut self,
        effect_id: i16,
        strong: u16,
        weak: u16,
        delay_ms: u16,
        length_ms: u16,
        now: Instant,
    ) {
        let start_at = now + Duration::from_millis(u64::from(delay_ms));
        let stop_at =
            (length_ms > 0).then(|| start_at + Duration::from_millis(u64::from(length_ms)));
        self.effects.insert(
            effect_id,
            ScheduledRumble {
                state: RumbleState { strong, weak },
                start_at,
                stop_at,
            },
        );
    }

    pub fn erase(&mut self, effect_id: i16) {
        self.effects.remove(&effect_id);
    }

    pub fn clear(&mut self) {
        self.effects.clear();
        self.last_sent = RumbleState::ZERO;
    }

    /// Computes active rumble level at `now` and returns `Some(new_state)` only on change.
    pub fn tick(&mut self, now: Instant) -> Option<RumbleState> {
        self.effects
            .retain(|_, eff| eff.stop_at.is_none_or(|stop| now < stop));
        let mut strong = 0u16;
        let mut weak = 0u16;
        for eff in self.effects.values() {
            if now >= eff.start_at {
                strong = strong.max(eff.state.strong);
                weak = weak.max(eff.state.weak);
            }
        }
        let next = RumbleState { strong, weak };
        if next != self.last_sent {
            self.last_sent = next;
            Some(next)
        } else {
            None
        }
    }
}

/// Pure timestamped `Start + Select` emergency exit chord detector (default 2 seconds).
#[derive(Debug, Clone)]
pub struct ExitChordDetector {
    hold_duration: Duration,
    held_since: Option<Instant>,
    fired: bool,
}

impl ExitChordDetector {
    #[must_use]
    pub fn new(hold_duration: Duration) -> Self {
        Self {
            hold_duration,
            held_since: None,
            fired: false,
        }
    }

    /// Returns `true` once when both buttons remain pressed for at least `hold_duration`.
    pub fn update(&mut self, start_held: bool, select_held: bool, now: Instant) -> bool {
        if !(start_held && select_held) {
            self.held_since = None;
            self.fired = false;
            return false;
        }
        let since = *self.held_since.get_or_insert(now);
        if !self.fired && now.saturating_duration_since(since) >= self.hold_duration {
            self.fired = true;
            return true;
        }
        false
    }
}

/// Keeps a virtual Xbox 360 sink open across physical controller disconnects/reconnects.
pub struct ProxySlot<S: VirtualPadSink> {
    slot_id: u8,
    sink: S,
    physical_connected: bool,
    rumble: RumbleScheduler,
}

impl<S: VirtualPadSink> ProxySlot<S> {
    #[must_use]
    pub fn new(slot_id: u8, sink: S) -> Self {
        Self {
            slot_id,
            sink,
            physical_connected: false,
            rumble: RumbleScheduler::new(),
        }
    }

    #[must_use]
    pub fn slot_id(&self) -> u8 {
        self.slot_id
    }

    #[must_use]
    pub fn is_physical_connected(&self) -> bool {
        self.physical_connected
    }

    #[must_use]
    pub fn rumble_mut(&mut self) -> &mut RumbleScheduler {
        &mut self.rumble
    }

    pub fn attach_physical(&mut self) {
        self.physical_connected = true;
    }

    /// Resets the virtual pad to neutral and clears rumble while keeping the sink alive.
    pub fn detach_physical(&mut self) -> Result<RumbleState, ProxyError> {
        self.physical_connected = false;
        self.rumble.clear();
        self.sink.reset_neutral()?;
        Ok(RumbleState::ZERO)
    }

    pub fn forward_event(&mut self, event: PadInputEvent) -> Result<(), ProxyError> {
        if self.physical_connected {
            self.sink.emit(event)?;
        }
        Ok(())
    }

    pub fn tick_rumble(&mut self, now: Instant) -> Option<RumbleState> {
        self.rumble.tick(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeSink {
        events: Vec<PadInputEvent>,
        resets: usize,
    }

    impl VirtualPadSink for FakeSink {
        fn emit(&mut self, event: PadInputEvent) -> Result<(), ProxyError> {
            self.events.push(event);
            Ok(())
        }
        fn reset_neutral(&mut self) -> Result<(), ProxyError> {
            self.resets += 1;
            Ok(())
        }
    }

    #[test]
    fn hotplug_disconnect_and_reconnect_keeps_virtual_sink_alive() {
        let mut slot = ProxySlot::new(1, FakeSink::default());
        slot.attach_physical();
        slot.forward_event(PadInputEvent::Button {
            code: 304,
            pressed: true,
        })
        .expect("emit");
        assert_eq!(slot.sink.events.len(), 1);

        let r = slot.detach_physical().expect("detach");
        assert_eq!(r, RumbleState::ZERO);
        assert!(!slot.is_physical_connected());
        assert_eq!(slot.sink.resets, 1);

        // Events while detached are ignored; reattaching resumes forwarding on same sink.
        slot.forward_event(PadInputEvent::Button {
            code: 304,
            pressed: false,
        })
        .expect("ignored");
        assert_eq!(slot.sink.events.len(), 1);

        slot.attach_physical();
        slot.forward_event(PadInputEvent::Button {
            code: 305,
            pressed: true,
        })
        .expect("resumed");
        assert_eq!(slot.sink.events.len(), 2);
    }

    #[test]
    fn exit_chord_detector_enforces_two_second_threshold() {
        let t0 = Instant::now();
        let mut det = ExitChordDetector::new(Duration::from_secs(2));
        assert!(!det.update(true, true, t0));
        assert!(!det.update(true, true, t0 + Duration::from_millis(1900)));
        assert!(det.update(true, true, t0 + Duration::from_millis(2100)));
        // Does not repeat while still held.
        assert!(!det.update(true, true, t0 + Duration::from_millis(2500)));

        // Releasing resets the detector cleanly.
        assert!(!det.update(true, false, t0 + Duration::from_millis(2600)));
        assert!(!det.update(true, true, t0 + Duration::from_millis(3000)));
        assert!(det.update(true, true, t0 + Duration::from_millis(5000)));
    }

    #[test]
    fn rumble_scheduler_stops_after_replay_length_and_supports_erase() {
        let t0 = Instant::now();
        let mut sched = RumbleScheduler::new();
        sched.play(1, 50000, 12000, 100, 400, t0);
        assert_eq!(sched.tick(t0), None);
        assert_eq!(
            sched.tick(t0 + Duration::from_millis(100)),
            Some(RumbleState {
                strong: 50000,
                weak: 12000
            })
        );
        // Auto-stops when replay.delay + replay.length elapses (100 + 400 = 500ms).
        assert_eq!(
            sched.tick(t0 + Duration::from_millis(500)),
            Some(RumbleState::ZERO)
        );

        sched.play(2, 40000, 0, 0, 0, t0 + Duration::from_secs(1));
        assert_eq!(
            sched.tick(t0 + Duration::from_secs(1)),
            Some(RumbleState {
                strong: 40000,
                weak: 0
            })
        );
        sched.erase(2);
        assert_eq!(
            sched.tick(t0 + Duration::from_millis(1100)),
            Some(RumbleState::ZERO)
        );
    }
}
