//! Input handling: keyboard and pointer routing.
//!
//! M0 scope: route real keyboard and pointer events to the focused client,
//! with click-to-focus. Configurable keybindings, gestures, touch and tablet
//! land in M1 (ROADMAP.md).

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::input::keyboard::FilterResult;
use smithay::utils::SERIAL_COUNTER;

use crate::state::BitUiState;

impl BitUiState {
    pub fn process_input_event<B: InputBackend>(&mut self, event: InputEvent<B>) {
        match event {
            InputEvent::Keyboard { event } => self.on_keyboard_key::<B>(event),
            InputEvent::PointerMotionAbsolute { event } => self.on_pointer_motion_absolute::<B>(event),
            InputEvent::PointerButton { event } => self.on_pointer_button::<B>(event),
            InputEvent::PointerAxis { event } => self.on_pointer_axis::<B>(event),
            _ => {}
        }
    }

    fn on_keyboard_key<B: InputBackend>(&mut self, event: B::KeyboardKeyEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = Event::time_msec(&event);
        let keycode = event.key_code();
        let key_state = event.state();

        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };

        // The filter is where BitUI's own keybindings will be intercepted
        // before they reach the client (Super+Space for search, M5).
        keyboard.input::<(), _>(
            self,
            keycode,
            key_state,
            serial,
            time,
            |_state, _modifiers, _handle| FilterResult::Forward,
        );
    }

    fn on_pointer_motion_absolute<B: InputBackend>(&mut self, event: B::PointerMotionAbsoluteEvent) {
        let serial = SERIAL_COUNTER.next_serial();

        // Map the event into the first output's logical space. Multi-output
        // pointer handling lands in M1.
        let Some(output) = self.space.outputs().next().cloned() else {
            return;
        };
        let output_geo = match self.space.output_geometry(&output) {
            Some(geo) => geo,
            None => return,
        };
        let position = event.position_transformed(output_geo.size) + output_geo.loc.to_f64();
        self.pointer_location = position;

        let under = self.surface_under(position);
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: position,
                serial,
                time: event.time_msec(),
            },
        );
        pointer.frame(self);
    }

    fn on_pointer_button<B: InputBackend>(&mut self, event: B::PointerButtonEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let button = event.button_code();
        let state = event.state();

        // Click-to-focus.
        if state == ButtonState::Pressed {
            if let Some((window, _)) = self.window_under(self.pointer_location) {
                self.focus_window(&window, serial);
            } else if let Some(keyboard) = self.seat.get_keyboard() {
                keyboard.set_focus(self, None, serial);
            }
        }

        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time: event.time_msec(),
            },
        );
        pointer.frame(self);
    }

    fn on_pointer_axis<B: InputBackend>(&mut self, event: B::PointerAxisEvent) {
        let horizontal = event.amount(Axis::Horizontal);
        let vertical = event.amount(Axis::Vertical);

        let mut frame = AxisFrame::new(event.time_msec()).source(event.source());

        if let Some(h) = horizontal {
            frame = frame.value(Axis::Horizontal, h);
            if let Some(discrete) = event.amount_v120(Axis::Horizontal) {
                frame = frame.v120(Axis::Horizontal, discrete as i32);
            }
        }
        if let Some(v) = vertical {
            frame = frame.value(Axis::Vertical, v);
            if let Some(discrete) = event.amount_v120(Axis::Vertical) {
                frame = frame.v120(Axis::Vertical, discrete as i32);
            }
        }
        if event.source() == AxisSource::Finger {
            if horizontal == Some(0.0) {
                frame = frame.stop(Axis::Horizontal);
            }
            if vertical == Some(0.0) {
                frame = frame.stop(Axis::Vertical);
            }
        }

        if let Some(pointer) = self.seat.get_pointer() {
            pointer.axis(self, frame);
            pointer.frame(self);
        }
    }
}
