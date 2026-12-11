//! Fingers and a pencil on the screen: which of them draws, what two fingers do, and the
//! magnifier that comes up under a touch that rests.

use std::collections::HashMap;

use egui::{Pos2, Vec2};

/// How long a touch rests before the magnifier comes up, in seconds.
const LONG_PRESS: f64 = 0.4;
/// How far a touch may wander and still be resting, in screen points.
const REST: f32 = 8.0;

/// Who draws on the sheet.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PencilMode {
    /// Fingers draw until a pencil is used; from then on the pencil draws and fingers move
    /// the sheet.
    #[default]
    Auto,
    /// Only a pencil draws; a finger always moves the sheet.
    PencilOnly,
    /// Fingers draw too, whether or not there is a pencil.
    Fingers,
}

impl PencilMode {
    pub const ALL: [PencilMode; 3] = [
        PencilMode::Auto,
        PencilMode::PencilOnly,
        PencilMode::Fingers,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PencilMode::Auto => "Pencil draws once one is used",
            PencilMode::PencilOnly => "Only the pencil draws",
            PencilMode::Fingers => "Fingers draw too",
        }
    }

    /// As remembered between runs.
    pub fn to_text(self) -> &'static str {
        match self {
            PencilMode::Auto => "auto",
            PencilMode::PencilOnly => "pencil",
            PencilMode::Fingers => "fingers",
        }
    }

    pub fn from_text(text: &str) -> PencilMode {
        PencilMode::ALL
            .into_iter()
            .find(|m| m.to_text() == text)
            .unwrap_or_default()
    }
}

/// What is touching the screen, and what the touch that moves the pointer is up to.
#[derive(Default)]
pub struct Touch {
    pub mode: PencilMode,
    /// A pencil has touched the screen since the app started.
    pub pencil_seen: bool,
    /// The touches on the screen, and whether each is a pencil.
    down: HashMap<u64, bool>,
    /// Whether the touch that moves the pointer is a pencil; `None` for a mouse.
    primary: Option<bool>,
    /// Two fingers have been down since the pointer was pressed: a gesture, not the tool.
    gesture: bool,
    /// Where and when the pointer was pressed on the sheet.
    press: Option<(Pos2, f64)>,
    /// It has moved too far since to be resting.
    wandered: bool,
    /// The magnifier is up under it.
    loupe: bool,
    /// Where it last was.
    last: Option<Pos2>,
}

/// What the touches mean for the sheet, this frame.
#[derive(Default, Clone, Copy)]
pub struct Frame {
    /// The tool is not to be used: the sheet is being moved by fingers.
    pub tools_off: bool,
    /// One finger is moving the sheet (the pencil draws).
    pub finger_pan: bool,
    /// Two fingers: where they are centred, how far they moved, and how much they spread.
    pub two: Option<(Pos2, Vec2, f32)>,
    /// The magnifier is up under a resting touch, here.
    pub loupe: Option<Pos2>,
    /// A touch with the magnifier up was lifted here: the tool's click.
    pub lifted: Option<Pos2>,
}

impl Touch {
    /// Whether fingers move the sheet and only the pencil draws.
    pub fn pencil_draws(&self) -> bool {
        match self.mode {
            PencilMode::Auto => self.pencil_seen,
            PencilMode::PencilOnly => true,
            PencilMode::Fingers => false,
        }
    }

    /// Take in this frame's touches: what is on the screen, and whether a pencil is. Every
    /// frame, whatever is shown, so that a touch lifted over a dialog is not thought still
    /// down.
    pub fn track(&mut self, ui: &egui::Ui) {
        ui.input(|i| {
            for e in &i.events {
                let egui::Event::Touch {
                    id, phase, force, ..
                } = e
                else {
                    continue;
                };
                // On an iPad only a pencil reports how hard it presses.
                let pencil = force.is_some();
                match phase {
                    egui::TouchPhase::Start | egui::TouchPhase::Move => {
                        if self.down.is_empty() {
                            self.primary = Some(pencil);
                            self.gesture = false;
                        }
                        let was = self.down.entry(id.0).or_insert(pencil);
                        *was |= pencil;
                        if pencil && self.down.len() == 1 {
                            self.primary = Some(true);
                        }
                        self.pencil_seen |= pencil;
                    }
                    egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                        self.down.remove(&id.0);
                    }
                }
            }
            // Nothing is touching and no button is down: the next press starts afresh (and
            // a mouse, which makes no touches, draws). A touch lifted this frame is still
            // the one its release belongs to.
            let lifting = i.pointer.any_released();
            if self.down.is_empty() && !i.pointer.any_down() && !lifting && self.press.is_none() {
                self.primary = None;
                self.gesture = false;
            }
        });
        if self.down.len() >= 2 {
            self.gesture = true;
        }
    }

    /// What the touches mean for the sheet this frame. `began` is whether the pointer is
    /// pressed on the sheet as the window sees it, `pointer` where it is, and `rests` whether
    /// a touch that rests brings the magnifier up (not while a box is to be dragged).
    pub fn frame(
        &mut self,
        ui: &egui::Ui,
        began: bool,
        pointer: Option<Pos2>,
        rests: bool,
    ) -> Frame {
        // A touch that rests long enough is taken from the sheet by the window (it is a
        // right-click there), so once it has begun on the sheet it lasts while it is down.
        let pressed = match self.press {
            Some(_) => ui.input(|i| i.pointer.primary_down()),
            None => began,
        };
        let now = ui.input(|i| i.time);
        let fingers = self.down.values().filter(|pencil| !**pencil).count();
        let finger_pan = self.pencil_draws() && self.primary == Some(false);
        let tools_off = self.gesture || finger_pan;
        let two = ui
            .input(|i| i.multi_touch())
            .filter(|_| fingers >= 2 || self.down.len() >= 2)
            .map(|m| (m.center_pos, m.translation_delta, m.zoom_delta));

        // The resting touch.
        let mut lifted = None;
        if pressed && !tools_off {
            match self.press {
                None => {
                    self.press = pointer.map(|p| (p, now));
                    self.wandered = false;
                    self.last = pointer;
                }
                Some((at, since)) => {
                    if let Some(p) = pointer {
                        self.wandered |= !self.loupe && p.distance(at) > REST;
                        self.last = Some(p);
                    }
                    if rests && !self.wandered && !self.loupe {
                        if now - since >= LONG_PRESS {
                            self.loupe = true;
                        } else {
                            ui.ctx()
                                .request_repaint_after_secs((LONG_PRESS - (now - since)) as f32);
                        }
                    }
                }
            }
        } else {
            if self.loupe && !tools_off {
                lifted = self.last;
            }
            self.press = None;
            self.loupe = false;
            self.last = None;
        }
        Frame {
            tools_off,
            finger_pan,
            two,
            loupe: self.loupe.then_some(self.last).flatten(),
            lifted,
        }
    }
}
