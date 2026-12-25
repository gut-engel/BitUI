//! Keyboard and pointer.
//!
//! Almost every key goes to the shell: a terminal that keeps keys for
//! itself is a terminal that breaks the program running in it. Only the
//! handful listed here are the terminal's own, and all of them need a
//! modifier a program would not use.

use smithay::utils::Point;
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use wayland_client::protocol::{wl_keyboard, wl_pointer, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::engine::keys::{bytes_for, Mods};
use crate::{tabs, App};

/// Pixels of a touchpad scroll that make one line.
const PIXELS_PER_LINE: f64 = 14.0;

impl App {
    /// A key the terminal keeps for itself. Returns whether it took it.
    ///
    /// Every one of these needs Ctrl+Shift or the logo key, because a
    /// bare Ctrl combination belongs to the program in the terminal.
    fn shortcut(&mut self, keysym: Keysym) -> bool {
        let m = self.modifiers;
        let ours = (m.ctrl && m.shift) || m.logo;
        if !ours {
            // Ctrl-Tab switches tabs without Shift, as it does everywhere
            // else; a shell has no use for it.
            if m.ctrl && keysym == Keysym::Tab {
                self.active = tabs::next(self.active, self.tabs.len(), m.shift);
                self.dirty = true;
                return true;
            }
            return false;
        }
        match keysym {
            Keysym::T | Keysym::t => self.new_tab(),
            Keysym::W | Keysym::w => {
                let active = self.active;
                self.close_tab(active);
            }
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                self.active = tabs::next(self.active, self.tabs.len(), m.shift);
                self.dirty = true;
            }
            // Shift-PageUp and Shift-PageDown are the usual way back
            // through the history, and must never reach the shell.
            _ => return false,
        }
        true
    }

    /// Scroll the active tab's history. Returns whether the view moved.
    fn scroll_history(&mut self, lines: i32) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return false;
        };
        let history = tab.terminal.screen.grid.scrollback_len();
        let was = tab.scroll;
        tab.scroll = (tab.scroll as i64 + lines as i64).clamp(0, history as i64) as usize;
        if tab.scroll != was {
            self.dirty = true;
            return true;
        }
        false
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        // Every modifier is released when focus goes, or a Ctrl held as
        // the window loses focus stays held forever.
        self.modifiers = Mods::default();
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    /// Held keys repeat. Without this, holding Backspace deletes one
    /// character and stops.
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(event);
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = Mods {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            logo: modifiers.logo,
        };
    }
}

impl App {
    fn handle_key(&mut self, event: KeyEvent) {
        let keysym = event.keysym;
        if self.shortcut(keysym) {
            return;
        }
        // Shift-PageUp and Shift-PageDown walk the history.
        if self.modifiers.shift {
            let lines = match keysym {
                Keysym::Page_Up => Some(10),
                Keysym::Page_Down => Some(-10),
                _ => None,
            };
            if let Some(lines) = lines {
                self.scroll_history(lines);
                return;
            }
        }

        let application_cursor = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.screen.application_cursor_keys);
        let bytes = bytes_for(
            keysym.raw(),
            event.utf8.as_deref().and_then(|text| text.chars().next()),
            &self.modifiers,
            application_cursor,
        );
        let Some(bytes) = bytes else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.send(&bytes);
            self.dirty = true;
        }
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let (x, y) = event.position;
            let at = Point::<i32, smithay::utils::Logical>::from((x as i32, y as i32));
            match event.kind {
                PointerEventKind::Press { .. } => {
                    let hit = tabs::hit(self.width, self.tabs.len(), self.active, at);
                    match hit {
                        Some(tabs::Hit::Tab(index)) => {
                            self.active = index;
                            self.dirty = true;
                        }
                        Some(tabs::Hit::Close(index)) => self.close_tab(index),
                        Some(tabs::Hit::New) => self.new_tab(),
                        None => {
                            // Below the strip: the program's, if it asked
                            // for the mouse.
                            self.report_mouse(at);
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    // Scrolling up goes back through the history.
                    let lines = if vertical.discrete != 0 {
                        vertical.discrete * 3
                    } else {
                        (vertical.absolute / PIXELS_PER_LINE).round() as i32
                    };
                    if lines != 0 {
                        self.scroll_history(-lines);
                    }
                }
                _ => {}
            }
        }
    }
}

impl App {
    /// Tell the program where it was clicked, if it asked to be told.
    ///
    /// This is what puts the cursor where you click in an editor, and
    /// what makes a pager's scrollbar work.
    fn report_mouse(&mut self, at: Point<i32, smithay::utils::Logical>) {
        let strip = tabs::strip_height(self.tabs.len());
        let (rows, columns) = self.cells();
        let metrics = self.metrics;
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.terminal.screen.mouse_reporting {
            return;
        }
        let local = Point::<f64, smithay::utils::Logical>::from((
            at.x as f64,
            (at.y - strip) as f64,
        ));
        if let Some((row, column)) = metrics.cell_at(local, rows, columns) {
            // SGR mouse reporting, which every modern program understands
            // and which — unlike the original encoding — does not break
            // past column 223.
            let report = format!("\x1b[<0;{};{}M", column + 1, row + 1);
            tab.send(report.as_bytes());
        }
    }
}
