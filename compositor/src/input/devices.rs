//! How a pointing device is set up when it is plugged in.
//!
//! Until now BitUI configured nothing at all: libinput's defaults applied to
//! every device, there was no way to change the pointer speed, and
//! `input.tap_to_click` was a setting in the config file that was read,
//! parsed, and then never used by anything. A desktop you cannot slow the
//! mouse down on is not a desktop anyone will keep using.
//!
//! # Why a mouse and a touchpad cannot share one set of answers
//!
//! They want opposite things, and a single "pointer" section in a config
//! file would be wrong for one of them whatever it said:
//!
//! * **Scrolling.** A touchpad scrolls by dragging two fingers, and the
//!   content follows the fingers — so "natural" is right, and it is what a
//!   touchpad user already expects from every other system. A mouse wheel
//!   has no content under it to follow; turning the wheel away from you has
//!   meant "go up" since the wheel was invented, and inverting it is a
//!   surprise. So the same `natural_scroll = true` has to mean natural on
//!   the touchpad and conventional on the wheel, unless the user says
//!   otherwise for that device class.
//! * **Acceleration.** A touchpad has a hard limit on how far a finger can
//!   travel, so it needs an adaptive profile to cross a large screen. A
//!   mouse can be moved as far as the desk allows, and many people want a
//!   flat profile so the same hand movement always gives the same pointer
//!   movement.
//! * **Tapping.** Only a touchpad has it.
//!
//! So the configuration is per device class, and this module is the part
//! that decides what a given device gets. It holds no libinput: it maps a
//! [`Class`] and the config to a [`Wanted`], which `apply` then asks
//! libinput for. That keeps the decisions testable, which matters because
//! getting them wrong is invisible until someone's mouse feels bad.

use crate::config::{AccelProfile, InputConfig, ScrollMethod};

/// What kind of thing is sending pointer events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// A mouse, a trackball, anything with a wheel and no finger on it.
    Mouse,
    /// A touchpad: it taps, it has two-finger scrolling, and it is small.
    Touchpad,
    /// A pointing stick, as in the middle of a ThinkPad keyboard.
    Trackpoint,
    /// A keyboard, a touchscreen, a tablet: nothing here applies.
    Other,
}

impl Class {
    /// Work out what a device is from what libinput says it can do.
    ///
    /// Order matters. A touchpad also reports pointer capability, so asking
    /// "is it a pointer?" first would call every touchpad a mouse and give
    /// it a mouse's settings.
    pub fn of(tap: bool, gestures: bool, pointer: bool, keyboard: bool, accel: bool) -> Class {
        if tap || gestures {
            Class::Touchpad
        } else if pointer && accel {
            // A pointing stick is the only pointer that reports an
            // acceleration profile but neither tapping nor gestures.
            Class::Trackpoint
        } else if pointer {
            Class::Mouse
        } else {
            // A keyboard, a touchscreen, a tablet: nothing here applies to
            // any of them, and they are all the same answer.
            let _ = keyboard;
            Class::Other
        }
    }
}

/// Everything BitUI asks libinput to set on a device.
///
/// `None` means "leave libinput's own default alone", which is not the same
/// as `Some(false)`: a device that cannot do a thing must not be asked to
/// turn it off, and a setting the user has not expressed an opinion about
/// should not be overridden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    /// -1.0 (slowest) to 1.0 (fastest); 0.0 is libinput's default.
    pub speed: Option<f64>,
    pub accel: Option<AccelProfile>,
    pub natural_scroll: Option<bool>,
    pub left_handed: Option<bool>,
    pub middle_emulation: Option<bool>,
    pub scroll_method: Option<ScrollMethod>,
    pub tap_to_click: Option<bool>,
    pub tap_and_drag: Option<bool>,
    pub disable_while_typing: Option<bool>,
}

impl Wanted {
    /// Nothing at all, for a device none of this applies to.
    pub fn nothing() -> Wanted {
        Wanted {
            speed: None,
            accel: None,
            natural_scroll: None,
            left_handed: None,
            middle_emulation: None,
            scroll_method: None,
            tap_to_click: None,
            tap_and_drag: None,
            disable_while_typing: None,
        }
    }
}

/// What this class of device should be set to.
pub fn wanted(class: Class, config: &InputConfig) -> Wanted {
    let common = |speed: f64, accel: AccelProfile, natural: bool| Wanted {
        speed: Some(speed.clamp(-1.0, 1.0)),
        accel: Some(accel),
        natural_scroll: Some(natural),
        left_handed: Some(config.left_handed),
        ..Wanted::nothing()
    };

    match class {
        Class::Mouse => Wanted {
            middle_emulation: Some(config.middle_emulation),
            // A wheel has no scroll method to choose: it is a wheel.
            ..common(
                config.mouse_speed,
                config.mouse_accel,
                // The wheel keeps the conventional direction unless the
                // user has asked for the other one specifically. See the
                // module docs: this is the one place a single "natural
                // scroll" switch would get a mouse wrong.
                config.mouse_natural_scroll,
            )
        },
        Class::Touchpad => Wanted {
            tap_to_click: Some(config.tap_to_click),
            tap_and_drag: Some(config.tap_to_click),
            disable_while_typing: Some(config.disable_while_typing),
            scroll_method: Some(config.scroll_method),
            middle_emulation: Some(config.middle_emulation),
            ..common(
                config.touchpad_speed,
                config.touchpad_accel,
                config.natural_scroll,
            )
        },
        Class::Trackpoint => Wanted {
            middle_emulation: Some(config.middle_emulation),
            ..common(config.mouse_speed, config.mouse_accel, false)
        },
        Class::Other => Wanted::nothing(),
    }
}

/// Ask libinput to set a device up the way [`wanted`] says.
///
/// Every call is checked: libinput refuses anything a device cannot do, and
/// a refusal is normal rather than an error — a mouse has no tapping to
/// turn off. Only a genuine failure on something the device claimed to
/// support is worth a line in the log.
pub fn apply(device: &mut smithay::reexports::input::Device, config: &InputConfig) -> Class {
    use smithay::reexports::input::{
        AccelProfile as LibAccel, ClickMethod, ScrollMethod as LibScroll,
    };

    let class = Class::of(
        device.config_tap_finger_count() > 0,
        device.config_scroll_methods().contains(&LibScroll::TwoFinger),
        device.has_capability(smithay::reexports::input::DeviceCapability::Pointer),
        device.has_capability(smithay::reexports::input::DeviceCapability::Keyboard),
        device.config_accel_is_available(),
    );
    let wanted = wanted(class, config);

    // Each of these is "ask, and do not mind being told no".
    let note = |what: &str, result: Result<(), smithay::reexports::input::DeviceConfigError>| {
        if let Err(error) = result {
            tracing::debug!(what, ?error, "the device would not take this setting");
        }
    };

    if let Some(speed) = wanted.speed {
        if device.config_accel_is_available() {
            note("speed", device.config_accel_set_speed(speed));
        }
    }
    if let Some(profile) = wanted.accel {
        let profile = match profile {
            AccelProfile::Adaptive => LibAccel::Adaptive,
            AccelProfile::Flat => LibAccel::Flat,
        };
        if device.config_accel_profiles().contains(&profile) {
            note("accel profile", device.config_accel_set_profile(profile));
        }
    }
    if let Some(on) = wanted.natural_scroll {
        if device.config_scroll_has_natural_scroll() {
            note("natural scroll", device.config_scroll_set_natural_scroll_enabled(on));
        }
    }
    if let Some(on) = wanted.left_handed {
        if device.config_left_handed_is_available() {
            note("left handed", device.config_left_handed_set(on));
        }
    }
    if let Some(on) = wanted.middle_emulation {
        if device.config_middle_emulation_is_available() {
            note("middle emulation", device.config_middle_emulation_set_enabled(on));
        }
    }
    if let Some(method) = wanted.scroll_method {
        let method = match method {
            ScrollMethod::TwoFinger => LibScroll::TwoFinger,
            ScrollMethod::Edge => LibScroll::Edge,
            ScrollMethod::OnButtonDown => LibScroll::OnButtonDown,
            ScrollMethod::None => LibScroll::NoScroll,
        };
        if device.config_scroll_methods().contains(&method) {
            note("scroll method", device.config_scroll_set_method(method));
        }
    }
    if let Some(on) = wanted.tap_to_click {
        if device.config_tap_finger_count() > 0 {
            note("tap to click", device.config_tap_set_enabled(on));
        }
    }
    if let Some(on) = wanted.tap_and_drag {
        if device.config_tap_finger_count() > 0 {
            note("tap and drag", device.config_tap_set_drag_enabled(on));
        }
    }
    if let Some(on) = wanted.disable_while_typing {
        if device.config_dwt_is_available() {
            note("disable while typing", device.config_dwt_set_enabled(on));
        }
    }
    // Clicking anywhere on a touchpad is a click: a touchpad divided into
    // left and right halves is a hardware idea, not a desktop one.
    if device.config_click_methods().contains(&ClickMethod::Clickfinger) {
        note(
            "click method",
            device.config_click_set_method(ClickMethod::Clickfinger),
        );
    }

    tracing::info!(
        device = device.name(),
        ?class,
        speed = ?wanted.speed,
        "configured an input device"
    );
    class
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> InputConfig {
        InputConfig::default()
    }

    /// A touchpad reports pointer capability too, so asking about the
    /// pointer first would make every touchpad a mouse — and silently give
    /// it mouse scrolling and no tapping.
    #[test]
    fn a_touchpad_is_not_mistaken_for_a_mouse() {
        assert_eq!(
            Class::of(true, true, true, false, true),
            Class::Touchpad,
            "taps and gestures and pointer: still a touchpad"
        );
        assert_eq!(Class::of(false, false, true, false, false), Class::Mouse);
    }

    #[test]
    fn a_keyboard_is_configured_with_none_of_this() {
        let class = Class::of(false, false, false, true, false);
        assert_eq!(class, Class::Other);
        assert_eq!(wanted(class, &config()), Wanted::nothing());
    }

    /// The reason the two are separate settings at all.
    #[test]
    fn the_wheel_and_the_touchpad_scroll_in_their_own_directions() {
        let config = config();
        assert_eq!(
            wanted(Class::Touchpad, &config).natural_scroll,
            Some(true),
            "a touchpad should follow the fingers by default"
        );
        assert_eq!(
            wanted(Class::Mouse, &config).natural_scroll,
            Some(false),
            "a wheel should not be inverted by default"
        );
    }

    #[test]
    fn only_a_touchpad_is_told_anything_about_tapping() {
        let config = config();
        assert!(wanted(Class::Touchpad, &config).tap_to_click.is_some());
        assert!(wanted(Class::Mouse, &config).tap_to_click.is_none());
        assert!(wanted(Class::Trackpoint, &config).tap_to_click.is_none());
    }

    /// `tap_to_click` used to be read from the file and then dropped on the
    /// floor. Whatever else changes, it has to reach the touchpad.
    #[test]
    fn turning_tap_to_click_off_actually_reaches_the_touchpad() {
        let mut config = config();
        config.tap_to_click = false;
        let wanted = wanted(Class::Touchpad, &config);
        assert_eq!(wanted.tap_to_click, Some(false));
        assert_eq!(wanted.tap_and_drag, Some(false), "drag goes with tap");
    }

    #[test]
    fn the_speed_is_whatever_was_asked_for_within_what_libinput_takes() {
        for (asked, expected) in [(0.0, 0.0), (1.0, 1.0), (-1.0, -1.0), (9.0, 1.0), (-9.0, -1.0)] {
            let mut config = config();
            config.mouse_speed = asked;
            assert_eq!(wanted(Class::Mouse, &config).speed, Some(expected));
        }
    }

    /// A mouse and a touchpad have their own speeds, and setting one must
    /// not move the other.
    #[test]
    fn the_mouse_and_the_touchpad_keep_their_own_speeds() {
        let mut config = config();
        config.mouse_speed = 0.6;
        config.touchpad_speed = -0.3;
        assert_eq!(wanted(Class::Mouse, &config).speed, Some(0.6));
        assert_eq!(wanted(Class::Touchpad, &config).speed, Some(-0.3));
    }

    #[test]
    fn left_handed_swaps_every_pointing_device_and_nothing_else() {
        let mut config = config();
        config.left_handed = true;
        for class in [Class::Mouse, Class::Touchpad, Class::Trackpoint] {
            assert_eq!(wanted(class, &config).left_handed, Some(true), "{class:?}");
        }
        assert_eq!(wanted(Class::Other, &config).left_handed, None);
    }

    /// Only a touchpad has a scroll method worth choosing; a wheel is a
    /// wheel.
    #[test]
    fn a_scroll_method_is_only_chosen_where_there_is_a_choice() {
        let config = config();
        assert!(wanted(Class::Touchpad, &config).scroll_method.is_some());
        assert!(wanted(Class::Mouse, &config).scroll_method.is_none());
    }
}
