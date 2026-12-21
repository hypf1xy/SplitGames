//! Selective per-player `HOME + L3` pause overlay state machine.
//!
//! Only the triggering player slot has its input routed to the pause menu; other slots
//! continue forwarding straight to their games. Closing the overlay flags a stuck-key reset.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotGateState {
    Playing,
    OverlayPaused { owner_slot_id: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteTarget {
    Game,
    OverlayMenu,
    Dropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseResult {
    pub slot_id: u8,
    pub reset_stuck_keys: bool,
}

/// Edge-triggered `HOME + L3` detector firing once per simultaneous press.
#[derive(Debug, Default, Clone)]
pub struct PauseChordDetector {
    latched: bool,
}

impl PauseChordDetector {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, home_held: bool, l3_held: bool) -> bool {
        if home_held && l3_held {
            if !self.latched {
                self.latched = true;
                return true;
            }
            return false;
        }
        self.latched = false;
        false
    }
}

#[derive(Debug, Clone)]
pub struct OverlayGate {
    slots: BTreeMap<u8, SlotGateState>,
}

impl OverlayGate {
    #[must_use]
    pub fn new(slot_ids: &[u8]) -> Self {
        let mut slots = BTreeMap::new();
        for &id in slot_ids {
            slots.insert(id, SlotGateState::Playing);
        }
        Self { slots }
    }

    #[must_use]
    pub fn state(&self, slot_id: u8) -> Option<SlotGateState> {
        self.slots.get(&slot_id).copied()
    }

    /// Pauses only `owner_slot_id` without interrupting any other active player.
    pub fn open_for_slot(&mut self, owner_slot_id: u8) -> bool {
        let Some(state) = self.slots.get_mut(&owner_slot_id) else {
            return false;
        };
        if *state == SlotGateState::Playing {
            *state = SlotGateState::OverlayPaused { owner_slot_id };
            return true;
        }
        false
    }

    /// Closes `owner_slot_id` overlay and instructs caller to emit neutral/reset events.
    pub fn close_for_slot(&mut self, owner_slot_id: u8) -> Option<CloseResult> {
        let state = self.slots.get_mut(&owner_slot_id)?;
        match *state {
            SlotGateState::OverlayPaused { owner_slot_id: o } if o == owner_slot_id => {
                *state = SlotGateState::Playing;
                Some(CloseResult {
                    slot_id: owner_slot_id,
                    reset_stuck_keys: true,
                })
            }
            _ => None,
        }
    }

    /// Determines where an event coming from `source_slot_id` should be routed for `target_slot_id`.
    #[must_use]
    pub fn route(&self, source_slot_id: u8, target_slot_id: u8) -> RouteTarget {
        match self.slots.get(&target_slot_id).copied() {
            Some(SlotGateState::Playing) => {
                if source_slot_id == target_slot_id {
                    RouteTarget::Game
                } else {
                    RouteTarget::Dropped
                }
            }
            Some(SlotGateState::OverlayPaused { owner_slot_id }) => {
                if source_slot_id == owner_slot_id {
                    RouteTarget::OverlayMenu
                } else {
                    RouteTarget::Dropped
                }
            }
            None => RouteTarget::Dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selective_pause_leaves_other_players_uninterrupted() {
        let mut gate = OverlayGate::new(&[1, 2]);
        assert!(gate.open_for_slot(1));
        assert_eq!(
            gate.state(1),
            Some(SlotGateState::OverlayPaused { owner_slot_id: 1 })
        );
        assert_eq!(gate.state(2), Some(SlotGateState::Playing));

        assert_eq!(gate.route(1, 1), RouteTarget::OverlayMenu);
        assert_eq!(gate.route(2, 1), RouteTarget::Dropped);
        assert_eq!(gate.route(2, 2), RouteTarget::Game);
        assert_eq!(gate.route(1, 2), RouteTarget::Dropped);
    }

    #[test]
    fn closing_overlay_restores_playing_and_requests_stuck_key_reset() {
        let mut gate = OverlayGate::new(&[1, 2]);
        assert!(gate.open_for_slot(2));
        assert_eq!(gate.close_for_slot(1), None);
        assert_eq!(
            gate.close_for_slot(2),
            Some(CloseResult {
                slot_id: 2,
                reset_stuck_keys: true
            })
        );
        assert_eq!(gate.state(2), Some(SlotGateState::Playing));
        assert_eq!(gate.route(2, 2), RouteTarget::Game);
    }

    #[test]
    fn pause_chord_is_edge_triggered() {
        let mut chord = PauseChordDetector::new();
        assert!(!chord.update(true, false));
        assert!(chord.update(true, true));
        assert!(!chord.update(true, true));
        assert!(!chord.update(false, true));
        assert!(chord.update(true, true));
    }
}
