//! The keys: what can be done from the keyboard, and which key the user has chosen for each.

use egui::{Key, Modifiers};
use std::collections::BTreeMap;

/// What a key can be set to do.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Action {
    Select,
    PickSymbol,
    Count,
    Line,
    Area,
    Volume,
    Cutout,
    Trace,
    Calibrate,
    Regions,
    Fit,
    ZoomIn,
    ZoomOut,
    NextSheet,
    PrevSheet,
    Dark,
    Hide,
    Save,
    Undo,
    Redo,
    Magnify,
    Pan,
    Square,
    NoSnap,
}

/// The groups the actions are listed under, in order.
pub const GROUPS: [&str; 4] = ["Tools", "View", "File", "While held down"];

impl Action {
    pub const ALL: [Action; 24] = [
        Action::Select,
        Action::PickSymbol,
        Action::Count,
        Action::Line,
        Action::Area,
        Action::Volume,
        Action::Cutout,
        Action::Trace,
        Action::Calibrate,
        Action::Regions,
        Action::Fit,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::NextSheet,
        Action::PrevSheet,
        Action::Dark,
        Action::Hide,
        Action::Save,
        Action::Undo,
        Action::Redo,
        Action::Magnify,
        Action::Pan,
        Action::Square,
        Action::NoSnap,
    ];

    /// The name it is saved under (never changed), what it is called, and its group.
    fn facts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Action::Select => ("select", "Select", GROUPS[0]),
            Action::PickSymbol => ("pick-symbol", "Pick symbol", GROUPS[0]),
            Action::Count => ("count", "Add / remove counted symbols", GROUPS[0]),
            Action::Line => ("line", "Measure a line", GROUPS[0]),
            Action::Area => ("area", "Measure an area", GROUPS[0]),
            Action::Volume => ("volume", "Measure a volume", GROUPS[0]),
            Action::Cutout => ("cutout", "Cut-out", GROUPS[0]),
            Action::Trace => ("trace", "Trace run", GROUPS[0]),
            Action::Calibrate => ("calibrate", "Calibrate the scale", GROUPS[0]),
            Action::Regions => ("regions", "Regions", GROUPS[0]),
            Action::Fit => ("fit", "Fit the sheet", GROUPS[1]),
            Action::ZoomIn => ("zoom-in", "Zoom in", GROUPS[1]),
            Action::ZoomOut => ("zoom-out", "Zoom out", GROUPS[1]),
            Action::NextSheet => ("next-sheet", "Next sheet", GROUPS[1]),
            Action::PrevSheet => ("previous-sheet", "Previous sheet", GROUPS[1]),
            Action::Dark => ("dark", "Dark sheet", GROUPS[1]),
            Action::Hide => ("hide", "Hide or show the selected item", GROUPS[1]),
            Action::Save => ("save", "Save", GROUPS[2]),
            Action::Undo => ("undo", "Undo", GROUPS[2]),
            Action::Redo => ("redo", "Redo", GROUPS[2]),
            Action::Magnify => ("magnify", "Magnify under the pointer", GROUPS[3]),
            Action::Pan => ("pan", "Pan by dragging", GROUPS[3]),
            Action::Square => ("square", "Keep measured lines square", GROUPS[3]),
            Action::NoSnap => ("no-snap", "No snapping", GROUPS[3]),
        }
    }

    pub fn label(self) -> &'static str {
        self.facts().1
    }

    pub fn group(self) -> &'static str {
        self.facts().2
    }

    /// Whether it lasts while its key is held (the others happen when theirs is pressed).
    pub fn held(self) -> bool {
        matches!(
            self,
            Action::Magnify | Action::Pan | Action::Square | Action::NoSnap
        )
    }
}

/// Keys that keep their jobs (finish, undo a point, cancel, remove; moving between fields)
/// and cannot be given another.
pub const FIXED: [Key; 5] = [
    Key::Escape,
    Key::Enter,
    Key::Backspace,
    Key::Delete,
    Key::Tab,
];

/// Whether a key is a modifier key itself (they arrive as key presses too).
pub fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// What the modifier keys are called on this system.
const COMMAND_NAME: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};
const ALT_NAME: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

/// A key with the modifiers held with it. For something that lasts while held, either one
/// modifier with no key, or a key with no modifiers.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Chord {
    /// Ctrl, or Cmd on a Mac.
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Option<Key>,
}

impl Chord {
    pub const fn key(key: Key) -> Chord {
        Chord {
            command: false,
            shift: false,
            alt: false,
            key: Some(key),
        }
    }

    pub const fn command(key: Key) -> Chord {
        Chord {
            command: true,
            ..Chord::key(key)
        }
    }

    const SHIFT: Chord = Chord {
        command: false,
        shift: true,
        alt: false,
        key: None,
    };
    const ALT: Chord = Chord {
        command: false,
        shift: false,
        alt: true,
        key: None,
    };
    const COMMAND: Chord = Chord {
        command: true,
        shift: false,
        alt: false,
        key: None,
    };

    /// As shown: `Ctrl+Shift+Z`, `Shift`, `Space`.
    pub fn text(&self) -> String {
        self.written(COMMAND_NAME, ALT_NAME, |key| match key {
            Key::Plus => "+",
            Key::Equals => "=",
            Key::Minus => "-",
            Key::PageDown => "Page Down",
            Key::PageUp => "Page Up",
            key => key.name(),
        })
    }

    fn written(&self, command: &str, alt: &str, name: impl Fn(Key) -> &'static str) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.command {
            parts.push(command);
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push(alt);
        }
        if let Some(key) = self.key {
            parts.push(name(key));
        }
        parts.join("+")
    }

    fn read(text: &str) -> Option<Chord> {
        let mut chord = Chord::default();
        for part in text.split('+') {
            match part {
                "Ctrl" => chord.command = true,
                "Shift" => chord.shift = true,
                "Alt" => chord.alt = true,
                name => {
                    let key = Key::from_name(name)?;
                    if chord.key.is_some() || is_modifier(key) {
                        return None;
                    }
                    chord.key = Some(key);
                }
            }
        }
        Some(chord)
    }

    /// Whether it can be what `action` is set to.
    fn fits(&self, action: Action) -> bool {
        let modifiers = [self.command, self.shift, self.alt]
            .iter()
            .filter(|m| **m)
            .count();
        match (action.held(), self.key) {
            (_, Some(key)) if FIXED.contains(&key) || is_modifier(key) => false,
            (true, Some(_)) => modifiers == 0,
            (true, None) => modifiers == 1,
            (false, key) => key.is_some(),
        }
    }

    /// Whether the two can't both be had: the same key press, or the same held key. Two
    /// things may last while the same modifier is held.
    fn clashes(&self, other: &Chord) -> bool {
        self.key.is_some() && self == other
    }

    fn modifiers_down(&self, m: Modifiers) -> bool {
        (!self.shift || m.shift) && (!self.alt || m.alt) && (!self.command || m.command || m.ctrl)
    }
}

/// The keys chosen: up to two for each action.
#[derive(Clone, PartialEq, Debug)]
pub struct Keys {
    map: BTreeMap<Action, [Option<Chord>; 2]>,
}

impl Default for Keys {
    fn default() -> Self {
        let one = |c: Chord| [Some(c), None];
        let key = |k: Key| one(Chord::key(k));
        let map = Action::ALL
            .into_iter()
            .map(|action| {
                let chords = match action {
                    Action::Select => key(Key::V),
                    Action::PickSymbol => key(Key::P),
                    Action::Count => key(Key::C),
                    Action::Line => key(Key::L),
                    Action::Area => key(Key::A),
                    Action::Volume => key(Key::O),
                    Action::Cutout => key(Key::X),
                    Action::Trace => key(Key::T),
                    Action::Calibrate => key(Key::K),
                    Action::Regions => key(Key::R),
                    Action::Fit => [Some(Chord::key(Key::F)), Some(Chord::key(Key::Num0))],
                    Action::ZoomIn => [Some(Chord::key(Key::Plus)), Some(Chord::key(Key::Equals))],
                    Action::ZoomOut => key(Key::Minus),
                    Action::NextSheet => key(Key::PageDown),
                    Action::PrevSheet => key(Key::PageUp),
                    Action::Dark => key(Key::D),
                    Action::Hide => key(Key::H),
                    Action::Save => one(Chord::command(Key::S)),
                    Action::Undo => one(Chord::command(Key::Z)),
                    Action::Redo => [
                        Some(Chord {
                            shift: true,
                            ..Chord::command(Key::Z)
                        }),
                        Some(Chord::command(Key::Y)),
                    ],
                    Action::Magnify => one(Chord::SHIFT),
                    Action::Pan => key(Key::Space),
                    Action::Square => one(Chord::SHIFT),
                    Action::NoSnap => one(Chord::ALT),
                };
                (action, chords)
            })
            .collect();
        Keys { map }
    }
}

impl Keys {
    pub fn get(&self, action: Action) -> [Option<Chord>; 2] {
        self.map.get(&action).copied().unwrap_or([None, None])
    }

    /// Set one of an action's two keys, or clear it. A key press can do one thing only, so
    /// whatever had it loses it: those actions are returned. Nothing is changed (and `Err`
    /// says why) when the key can't be used for this.
    pub fn set(
        &mut self,
        action: Action,
        slot: usize,
        chord: Option<Chord>,
    ) -> Result<Vec<Action>, String> {
        let mut lost = Vec::new();
        if let Some(chord) = chord {
            if !chord.fits(action) {
                return Err(if action.held() {
                    format!(
                        "Hold Shift, {COMMAND_NAME} or {ALT_NAME} for this, or a key on its own."
                    )
                } else {
                    "Esc, Enter, Backspace, Delete and Tab keep their own jobs.".into()
                });
            }
            for (other, chords) in &mut self.map {
                for (i, held) in chords.iter_mut().enumerate() {
                    let same_slot = *other == action && i == slot;
                    if !same_slot && held.is_some_and(|c| c.clashes(&chord)) {
                        *held = None;
                        if *other != action {
                            lost.push(*other);
                        }
                    }
                }
            }
        }
        if let Some(slot) = self.map.entry(action).or_default().get_mut(slot) {
            *slot = chord;
        }
        Ok(lost)
    }

    /// The keys of an action as shown: `F or 0`; empty when it has none.
    pub fn label(&self, action: Action) -> String {
        let texts: Vec<String> = self.get(action).iter().flatten().map(Chord::text).collect();
        texts.join(" or ")
    }

    /// The keys in brackets, to follow a sentence: ` (F or 0)`; empty when it has none.
    pub fn hint(&self, action: Action) -> String {
        match self.label(action) {
            label if label.is_empty() => String::new(),
            label => format!(" ({label})"),
        }
    }

    /// How something just removed is brought back.
    pub fn undo_hint(&self) -> String {
        match self.get(Action::Undo).iter().flatten().next() {
            Some(chord) => format!("{} brings it back.", chord.text()),
            None => "Undo brings it back.".into(),
        }
    }

    /// What the held keys do while a line is measured, to end its hint.
    pub fn measuring_hint(&self) -> String {
        let mut text = String::new();
        if let Some(chord) = self.get(Action::Square).iter().flatten().next() {
            text += &format!(" {} keeps lines square.", chord.text());
        }
        if let Some(chord) = self.get(Action::NoSnap).iter().flatten().next() {
            text += &format!(" {} turns snapping off.", chord.text());
        }
        text
    }

    /// The action a key press is for. Shift may be held with a key set without it (a `+` is
    /// typed with Shift on many keyboards), but a key set with Shift comes first.
    pub fn action_for(&self, key: Key, modifiers: Modifiers) -> Option<Action> {
        let command = modifiers.command || modifiers.ctrl;
        let mut found: Option<(bool, Action)> = None;
        for (action, chords) in &self.map {
            if action.held() {
                continue;
            }
            for chord in chords.iter().flatten() {
                let fits = chord.key == Some(key)
                    && chord.command == command
                    && chord.alt == modifiers.alt
                    && (!chord.shift || modifiers.shift);
                let exact = chord.shift == modifiers.shift;
                if fits && found.is_none_or(|(was_exact, _)| exact && !was_exact) {
                    found = Some((exact, *action));
                }
            }
        }
        found.map(|(_, action)| action)
    }

    /// The actions whose keys were pressed since the last frame; the presses are taken, so
    /// nothing else acts on them.
    pub fn pressed(&self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                match self.action_for(*key, *modifiers) {
                    Some(action) => {
                        actions.push(action);
                        false
                    }
                    None => true,
                }
            });
        });
        actions
    }

    /// Whether the key of something that lasts while held is down. A key on its own (not a
    /// modifier) doesn't count while text is being typed.
    pub fn held(&self, action: Action, ui: &egui::Ui) -> bool {
        let typing = ui.ctx().egui_wants_keyboard_input();
        ui.input(|i| {
            self.get(action).iter().flatten().any(|c| match c.key {
                Some(key) => !typing && i.key_down(key),
                None => c.modifiers_down(i.modifiers),
            })
        })
    }

    /// Whether a key is one that `action` is held with (so it is not a shortcut pressed
    /// meanwhile).
    pub fn holds(&self, action: Action, key: Key) -> bool {
        self.get(action)
            .iter()
            .flatten()
            .any(|c| c.key == Some(key))
    }

    /// As remembered between runs: a line for each action, `fit=F,0`, a `-` where a key
    /// is not set.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for action in Action::ALL {
            let chords: Vec<String> = self
                .get(action)
                .iter()
                .map(|c| {
                    c.map_or("-".into(), |c| {
                        // The names of the keys, not their symbols: a symbol can be a `+` or a `,`.
                        c.written("Ctrl", "Alt", |key| key.name())
                    })
                })
                .collect();
            text += &format!("{}={}\n", action.facts().0, chords.join(","));
        }
        text
    }

    /// The keys as remembered. What can't be read, and actions not mentioned (new since it
    /// was written), keep the usual keys.
    pub fn from_text(text: &str) -> Keys {
        let mut keys = Keys::default();
        for line in text.lines() {
            let Some((name, chords)) = line.split_once('=') else {
                continue;
            };
            let Some(action) = Action::ALL.into_iter().find(|a| a.facts().0 == name) else {
                continue;
            };
            let read: Vec<Option<Option<Chord>>> = chords
                .split(',')
                .map(|c| match c {
                    "-" => Some(None),
                    c => Chord::read(c).filter(|c| c.fits(action)).map(Some),
                })
                .collect();
            if let [Some(a), Some(b)] = read[..] {
                keys.map.insert(action, [a, b]);
            }
        }
        keys
    }
}

/// What a key event means while a key is being chosen for `action`.
pub enum Chosen {
    /// Leave it as it was.
    Cancel,
    /// Take the key away.
    Clear,
    Chord(Chord),
}

/// Read the key being chosen from this frame's key presses, which are all taken.
pub fn choose(ui: &mut egui::Ui, action: Action) -> Option<Chosen> {
    let mut chosen = None;
    ui.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } = e
            else {
                return !matches!(e, egui::Event::Text(_));
            };
            if !*pressed || chosen.is_some() {
                return false;
            }
            chosen = match *key {
                Key::Escape => Some(Chosen::Cancel),
                Key::Backspace | Key::Delete => Some(Chosen::Clear),
                Key::ShiftLeft | Key::ShiftRight if action.held() => {
                    Some(Chosen::Chord(Chord::SHIFT))
                }
                Key::ControlLeft | Key::ControlRight if action.held() => {
                    Some(Chosen::Chord(Chord::COMMAND))
                }
                // Cmd is the key it is written as on a Mac.
                Key::SuperLeft | Key::SuperRight if cfg!(target_os = "macos") && action.held() => {
                    Some(Chosen::Chord(Chord::COMMAND))
                }
                Key::AltLeft | Key::AltRight if action.held() => Some(Chosen::Chord(Chord::ALT)),
                key if is_modifier(key) => None,
                key if action.held() => Some(Chosen::Chord(Chord::key(key))),
                key => Some(Chosen::Chord(Chord {
                    command: modifiers.command || modifiers.ctrl,
                    shift: modifiers.shift,
                    alt: modifiers.alt,
                    key: Some(key),
                })),
            };
            false
        });
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_remembered_as_text() {
        let mut keys = Keys::default();
        keys.set(Action::Magnify, 0, Some(Chord::key(Key::M)))
            .unwrap();
        keys.set(Action::Fit, 1, None).unwrap();
        let text = keys.to_text();
        assert!(text.contains("redo=Ctrl+Shift+Z,Ctrl+Y\n"), "{text}");
        assert!(text.contains("zoom-in=Plus,Equals\n"), "{text}");
        assert!(text.contains("magnify=M,-\n"), "{text}");
        assert_eq!(Keys::from_text(&text), keys);
        // What can't be read keeps the usual keys, and so does what isn't mentioned.
        let odd = Keys::from_text("fit=Nonsense,-\nselect=Escape,-\nmagnify=Ctrl+M,-\nnoise\n");
        assert_eq!(odd, Keys::default());
    }

    #[test]
    fn a_key_press_does_one_thing() {
        let mut keys = Keys::default();
        // F is Fit's: giving it to Select takes it from Fit, which keeps its other key.
        let lost = keys
            .set(Action::Select, 0, Some(Chord::key(Key::F)))
            .unwrap();
        assert_eq!(lost, vec![Action::Fit]);
        assert_eq!(keys.label(Action::Fit), "0");
        assert_eq!(keys.label(Action::Select), "F");
        assert_eq!(
            keys.action_for(Key::F, Modifiers::NONE),
            Some(Action::Select)
        );
        assert_eq!(keys.action_for(Key::V, Modifiers::NONE), None);
        // Two things may last while Shift is held; the fixed keys can't be taken.
        assert_eq!(keys.label(Action::Magnify), "Shift");
        assert_eq!(keys.label(Action::Square), "Shift");
        assert!(
            keys.set(Action::Select, 0, Some(Chord::key(Key::Escape)))
                .is_err()
        );
        assert!(
            keys.set(Action::Pan, 0, Some(Chord::command(Key::P)))
                .is_err()
        );
        assert!(keys.set(Action::Select, 0, Some(Chord::SHIFT)).is_err());
        // A held key is a key press too: Space for Select takes it from Pan.
        let lost = keys
            .set(Action::Select, 1, Some(Chord::key(Key::Space)))
            .unwrap();
        assert_eq!(lost, vec![Action::Pan]);
    }

    #[test]
    fn the_press_with_the_most_modifiers_wins() {
        let keys = Keys::default();
        let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
        assert_eq!(keys.action_for(Key::Z, ctrl), Some(Action::Undo));
        assert_eq!(
            keys.action_for(Key::Z, ctrl | Modifiers::SHIFT),
            Some(Action::Redo)
        );
        // Shift may come with a key set without it; Ctrl and Alt may not.
        assert_eq!(
            keys.action_for(Key::Plus, Modifiers::SHIFT),
            Some(Action::ZoomIn)
        );
        assert_eq!(keys.action_for(Key::S, Modifiers::NONE), None);
        assert_eq!(keys.action_for(Key::V, ctrl), None);
        assert_eq!(keys.action_for(Key::V, Modifiers::ALT), None);
    }
}
