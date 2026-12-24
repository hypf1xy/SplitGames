//! Pure input-device classification helpers for filtering false-positive gamepads.
//!
//! Linux `evdev` exposes sub-interfaces for keyboards (`System Control`, `Consumer Control`),
//! composite analog keyboards, and multi-node controllers such as DualSense over `uhid`
//! (`Motion Sensor`, `Touchpad`). This module stays free of `evdev`/OS dependencies so it
//! can live in `split-core` and be unit-tested in CI without physical hardware.

/// Snapshot of capability bits and device name extracted from an `evdev` node.
///
/// Note on Linux `input-event-codes.h`: `BTN_GAMEPAD` and `BTN_SOUTH` share numeric code
/// `0x130` (`BTN_A`). Both fields are kept explicit for descriptor clarity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceMetadata {
    pub name: String,
    pub has_ev_abs: bool,
    pub has_btn_gamepad: bool,
    pub has_btn_south: bool,
    pub has_btn_joystick: bool,
    pub has_rel_xy: bool,
    pub has_alpha_keys: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    EmptyName,
    KeyboardOrControl,
    SubDeviceInterface,
    Pointer,
    FlightOrLegacyJoystick,
    InsufficientCapabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    Gamepad,
    Rejected(RejectReason),
}

const KEYBOARD_CONTROL_MARKERS: &[&str] = &[
    "system control",
    "consumer control",
    "wireless radio control",
    "power button",
    "sleep button",
    "lid switch",
    "video bus",
    "pc speaker",
    "hotkeys",
    "keyboard",
];

const SUBDEVICE_MARKERS: &[&str] = &[
    "motion sensor",
    "touchpad",
    "trackpad",
    "accelerometer",
    "gyroscope",
];

fn has_word(haystack: &str, word: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == word)
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// Classifies an input device using its name and capability flags.
#[must_use]
pub fn classify_device(meta: &DeviceMetadata) -> DeviceClass {
    let trimmed = meta.name.trim();
    if trimmed.is_empty() {
        return DeviceClass::Rejected(RejectReason::EmptyName);
    }

    let lower = trimmed.to_ascii_lowercase();

    if contains_any(&lower, SUBDEVICE_MARKERS) || has_word(&lower, "imu") {
        return DeviceClass::Rejected(RejectReason::SubDeviceInterface);
    }
    if contains_any(&lower, KEYBOARD_CONTROL_MARKERS) || meta.has_alpha_keys {
        return DeviceClass::Rejected(RejectReason::KeyboardOrControl);
    }

    let has_pad_button = meta.has_btn_gamepad || meta.has_btn_south;

    if meta.has_rel_xy && !has_pad_button {
        return DeviceClass::Rejected(RejectReason::Pointer);
    }

    if !has_pad_button && meta.has_btn_joystick && meta.has_ev_abs {
        return DeviceClass::Rejected(RejectReason::FlightOrLegacyJoystick);
    }

    if meta.has_ev_abs && has_pad_button {
        return DeviceClass::Gamepad;
    }

    DeviceClass::Rejected(RejectReason::InsufficientCapabilities)
}

/// Returns `true` only when the metadata represents a primary game controller.
#[must_use]
pub fn is_real_gamepad(meta: &DeviceMetadata) -> bool {
    classify_device(meta) == DeviceClass::Gamepad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard_pad(name: &str) -> DeviceMetadata {
        DeviceMetadata {
            name: name.to_owned(),
            has_ev_abs: true,
            has_btn_gamepad: true,
            has_btn_south: true,
            ..DeviceMetadata::default()
        }
    }

    #[test]
    fn accepts_xbox_and_dualsense_primary_controllers() {
        assert!(is_real_gamepad(&standard_pad("Microsoft X-Box 360 pad")));
        assert!(is_real_gamepad(&standard_pad("Xbox Wireless Controller")));
        assert!(is_real_gamepad(&standard_pad(
            "Sony Interactive Entertainment DualSense Wireless Controller"
        )));
    }

    #[test]
    fn rejects_keyboard_system_and_consumer_control_endpoints() {
        for name in [
            "Keychron K2 System Control",
            "USB Audio Consumer Control",
            "Wireless Radio Control",
        ] {
            let meta = DeviceMetadata {
                name: name.to_owned(),
                has_ev_abs: true,
                has_btn_gamepad: true,
                ..DeviceMetadata::default()
            };
            assert_eq!(
                classify_device(&meta),
                DeviceClass::Rejected(RejectReason::KeyboardOrControl)
            );
        }
    }

    #[test]
    fn rejects_dualsense_motion_and_touchpad_subdevices() {
        for name in [
            "DualSense Wireless Controller Motion Sensors",
            "DualSense Wireless Controller Motion Sensor",
            "DualSense Wireless Controller Touchpad",
        ] {
            assert_eq!(
                classify_device(&standard_pad(name)),
                DeviceClass::Rejected(RejectReason::SubDeviceInterface)
            );
        }
    }

    #[test]
    fn rejects_composite_analog_keyboard_with_alpha_keys() {
        let composite = DeviceMetadata {
            name: "Analog Hall HID Device".to_owned(),
            has_ev_abs: true,
            has_btn_gamepad: true,
            has_alpha_keys: true,
            ..DeviceMetadata::default()
        };
        assert_eq!(
            classify_device(&composite),
            DeviceClass::Rejected(RejectReason::KeyboardOrControl)
        );
    }

    #[test]
    fn rejects_pointer_without_gamepad_buttons() {
        let mouse = DeviceMetadata {
            name: "Logitech G Pro".to_owned(),
            has_rel_xy: true,
            ..DeviceMetadata::default()
        };
        assert_eq!(
            classify_device(&mouse),
            DeviceClass::Rejected(RejectReason::Pointer)
        );
    }

    #[test]
    fn classifies_flight_stick_separately() {
        let stick = DeviceMetadata {
            name: "Logitech Extreme 3D".to_owned(),
            has_ev_abs: true,
            has_btn_joystick: true,
            ..DeviceMetadata::default()
        };
        assert_eq!(
            classify_device(&stick),
            DeviceClass::Rejected(RejectReason::FlightOrLegacyJoystick)
        );
        assert!(!is_real_gamepad(&stick));
    }

    #[test]
    fn rejects_empty_name_and_missing_axes() {
        assert_eq!(
            classify_device(&standard_pad("   ")),
            DeviceClass::Rejected(RejectReason::EmptyName)
        );
        let no_abs = DeviceMetadata {
            name: "Mystery Button Device".to_owned(),
            has_btn_south: true,
            ..DeviceMetadata::default()
        };
        assert_eq!(
            classify_device(&no_abs),
            DeviceClass::Rejected(RejectReason::InsufficientCapabilities)
        );
    }
}
