//! Keybinding parsing and the action vocabulary.
//!
//! Bindings are written as `"Super+Shift+q"`. Parsing is pure logic with no
//! Wayland or GPU dependency, so it is unit-tested directly.

use std::collections::HashMap;

use smithay::input::keyboard::{Keysym, ModifiersState};

/// The modifier set a binding requires. Exact match: `Super+q` does not fire
/// when Shift is also held, so `Super+Shift+q` can mean something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

impl Modifiers {
    /// How many are held, so that the simplest binding for an action is the
    /// one a menu shows.
    pub fn count(&self) -> u8 {
        [self.ctrl, self.alt, self.shift, self.logo]
            .into_iter()
            .map(u8::from)
            .sum()
    }

    pub fn from_state(state: &ModifiersState) -> Self {
        Self {
            ctrl: state.ctrl,
            alt: state.alt,
            shift: state.shift,
            logo: state.logo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Binding {
    pub modifiers: Modifiers,
    pub keysym: Keysym,
}

impl Binding {
    /// Written out the way a person would: `Super+Shift+E`.
    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (held, name) in [
            (self.modifiers.ctrl, "Ctrl"),
            (self.modifiers.alt, "Alt"),
            (self.modifiers.shift, "Shift"),
            (self.modifiers.logo, "Super"),
        ] {
            if held {
                parts.push(name.to_owned());
            }
        }
        let key = xkbcommon::xkb::keysym_get_name(xkbcommon::xkb::Keysym::new(
            self.keysym.raw(),
        ));
        // Single letters read better capitalised, which is also how the
        // keycap is printed.
        let key = if key.chars().count() == 1 {
            key.to_uppercase()
        } else {
            key
        };
        parts.push(key);
        parts.join("+")
    }

    /// Parse `"Super+Shift+q"`. Returns `None` if a part is not recognised.
    pub fn parse(spec: &str) -> Option<Self> {
        let mut modifiers = Modifiers::default();
        let mut key = None;

        for part in spec.split('+') {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "alt" | "mod1" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "super" | "logo" | "meta" | "cmd" => modifiers.logo = true,
                _ => {
                    if key.is_some() {
                        return None; // two non-modifier keys
                    }
                    key = Some(parse_keysym(part)?);
                }
            }
        }

        Some(Self {
            modifiers,
            keysym: key?,
        })
    }
}

/// Resolve a key name to a keysym. Accepts xkb names (`Return`, `Tab`,
/// `XF86AudioRaiseVolume`) and single characters.
fn parse_keysym(name: &str) -> Option<Keysym> {
    use xkbcommon::xkb;

    // XKB_KEY_NoSymbol is 0, so a non-zero raw value means it resolved.
    // Case-sensitive first, so `XF86...` and `Tab` work as written.
    let sym = xkb::keysym_from_name(name, xkb::KEYSYM_NO_FLAGS);
    if sym.raw() != 0 {
        return Some(Keysym::new(sym.raw()));
    }
    // Then case-insensitively, so `super+q` and `Super+Q` agree.
    let sym = xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
    if sym.raw() != 0 {
        return Some(Keysym::new(sym.raw()));
    }
    None
}

/// What a binding does. This is BitUI's action vocabulary; actions whose
/// feature has not been built yet are still parsed, so a config written
/// against a later milestone is not rejected, and log once when triggered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Open global search. Needs the shell (M5).
    Search,
    CycleWindows,
    CycleWindowsBack,
    /// GREY: ordinary close request.
    CloseWindow,
    /// RED: force-kill the process scope. Needs scope tracking (M2).
    ForceKillWindow,
    /// YELLOW: minimize.
    MinimizeWindow,
    /// GREEN: zoom / restore.
    ZoomWindow,
    Spawn(String),
    /// Start an installed application by its desktop entry id, as
    /// `launch:firefox.desktop`.
    ///
    /// Not the same as `Spawn` with the entry's command pasted in: the
    /// entry says how the application wants to be started, including
    /// whether it needs a terminal, and it keeps saying so when the
    /// application is updated and its command line changes.
    Launch(String),
    /// Open BitUI's own terminal.
    Terminal,
    /// Lock the screen.
    Lock,
    Quit,
}

impl Action {
    pub fn parse(spec: &str) -> Option<Self> {
        if let Some(id) = spec.strip_prefix("launch:") {
            let id = id.trim();
            if id.is_empty() {
                return None;
            }
            return Some(Self::Launch(id.to_owned()));
        }
        if let Some(cmd) = spec.strip_prefix("spawn:") {
            let cmd = cmd.trim();
            if cmd.is_empty() {
                return None;
            }
            return Some(Self::Spawn(cmd.to_owned()));
        }
        Some(match spec.trim() {
            "search" | "applications" => Self::Search,
            "cycle-windows" => Self::CycleWindows,
            "cycle-windows-back" => Self::CycleWindowsBack,
            "close-window" => Self::CloseWindow,
            "force-kill-window" => Self::ForceKillWindow,
            "minimize-window" => Self::MinimizeWindow,
            "zoom-window" => Self::ZoomWindow,
            "terminal" => Self::Terminal,
            "lock" => Self::Lock,
            "quit" => Self::Quit,
            _ => return None,
        })
    }
}

/// The compositor's compiled keymap.
#[derive(Debug, Default)]
pub struct Keymap {
    bindings: HashMap<Binding, Action>,
}

impl Keymap {
    /// How this action is bound, written the way the config writes it.
    ///
    /// The menus show real shortcuts or none at all: a menu that prints
    /// ⌘Q beside "Quit" on a desktop where that does nothing has taught the
    /// user something false, and they will believe the menu over the
    /// keyboard.
    pub fn shortcut_for(&self, action: &Action) -> Option<String> {
        let mut found: Vec<&Binding> = self
            .bindings
            .iter()
            .filter(|(_, bound)| *bound == action)
            .map(|(binding, _)| binding)
            .collect();
        // Sorted, so a second binding for the same action does not change
        // which one the menu shows from one run to the next.
        found.sort_by_key(|binding| (binding.modifiers.count(), binding.keysym.raw()));
        found.first().map(|binding| binding.describe())
    }

    /// Compile from config. Unparseable entries are reported and skipped, so
    /// one bad line does not cost the user every other binding.
    pub fn from_config(entries: &std::collections::BTreeMap<String, String>) -> Self {
        let mut bindings = HashMap::new();
        for (combo, action) in entries {
            let Some(binding) = Binding::parse(combo) else {
                tracing::warn!("keybinding {combo:?}: not a valid key combination; ignored");
                continue;
            };
            let Some(action) = Action::parse(action) else {
                tracing::warn!("keybinding {combo:?}: unknown action {action:?}; ignored");
                continue;
            };
            if let Some(previous) = bindings.insert(binding, action.clone()) {
                tracing::warn!("keybinding {combo:?} overrides {previous:?}");
            }
        }
        tracing::info!("{} keybindings active", bindings.len());
        Self { bindings }
    }

    pub fn action_for(&self, modifiers: &ModifiersState, keysym: Keysym) -> Option<&Action> {
        self.bindings.get(&Binding {
            modifiers: Modifiers::from_state(modifiers),
            keysym,
        })
    }

    /// Number of active bindings. Used by tests and by the settings UI (M7).
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(name: &str) -> Keysym {
        parse_keysym(name).unwrap()
    }

    #[test]
    fn parses_modifier_combinations() {
        let b = Binding::parse("Super+Shift+q").unwrap();
        assert!(b.modifiers.logo && b.modifiers.shift);
        assert!(!b.modifiers.ctrl && !b.modifiers.alt);
        assert_eq!(b.keysym, sym("q"));
    }

    #[test]
    fn modifier_names_are_aliased_and_case_insensitive() {
        let a = Binding::parse("Super+Return").unwrap();
        for alias in ["logo+Return", "META+Return", "cmd+return"] {
            assert_eq!(Binding::parse(alias).unwrap(), a, "{alias} should match");
        }
        assert_eq!(
            Binding::parse("ctrl+Tab").unwrap(),
            Binding::parse("Control+Tab").unwrap()
        );
    }

    #[test]
    fn named_keys_resolve() {
        assert!(Binding::parse("Alt+Tab").is_some());
        assert!(Binding::parse("Super+Up").is_some());
        assert!(Binding::parse("XF86AudioRaiseVolume").is_some());
    }

    #[test]
    fn rejects_nonsense() {
        assert!(Binding::parse("").is_none());
        assert!(Binding::parse("Super+").is_none());
        assert!(Binding::parse("Super++q").is_none());
        assert!(Binding::parse("Super+NotAKey").is_none());
        assert!(Binding::parse("q+w").is_none(), "two plain keys");
    }

    #[test]
    fn exact_modifier_match_so_shift_variants_stay_distinct() {
        let keymap = Keymap::from_config(
            &[
                ("Super+q".to_owned(), "close-window".to_owned()),
                ("Super+Shift+q".to_owned(), "force-kill-window".to_owned()),
            ]
            .into_iter()
            .collect(),
        );

        let mut mods = ModifiersState {
            logo: true,
            ..Default::default()
        };
        assert_eq!(keymap.action_for(&mods, sym("q")), Some(&Action::CloseWindow));

        mods.shift = true;
        assert_eq!(
            keymap.action_for(&mods, sym("q")),
            Some(&Action::ForceKillWindow),
            "adding Shift must select the Shift binding, not the plain one"
        );

        mods.ctrl = true;
        assert_eq!(
            keymap.action_for(&mods, sym("q")),
            None,
            "an unbound extra modifier must not fire a binding"
        );
    }

    #[test]
    fn spawn_carries_its_command() {
        assert_eq!(
            Action::parse("spawn:konsole --separate"),
            Some(Action::Spawn("konsole --separate".to_owned()))
        );
        assert_eq!(Action::parse("spawn:"), None);
    }

    #[test]
    fn bad_entries_are_skipped_not_fatal() {
        let keymap = Keymap::from_config(
            &[
                ("Super+q".to_owned(), "close-window".to_owned()),
                ("NotAKey".to_owned(), "close-window".to_owned()),
                ("Super+w".to_owned(), "no-such-action".to_owned()),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(keymap.len(), 1, "only the valid binding survives");
    }
}
