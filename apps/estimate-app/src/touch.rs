//! Fingers and a pencil on the screen: which of them draws, what two fingers do, the
//! magnifier that comes up under a touch that rests, and the gestures the system has taught
//! (three fingers swept left to undo and right to redo, two taps to see the whole sheet).

use std::collections::HashMap;

use egui::{Pos2, Vec2};

/// How long a touch rests before the magnifier comes up, in seconds.
const LONG_PRESS: f64 = 0.4;
/// How far a touch may wander and still be a tap or a rest, in screen points; further is a
/// drag.
const REST: f32 = 6.0;
/// Two taps are a double tap when this close together, in seconds and in screen points.
const DOUBLE_TAP: (f64, f32) = (0.35, 36.0);
/// How far three fingers go sideways, on average, to be a swipe, in screen points.
const SWIPE: f32 = 50.0;

/// Three fingers swept across the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Swipe {
    /// To the left: undo, as the system has it.
    Left,
    /// To the right: redo.
    Right,
}

/// A touch on the screen.
#[derive(Clone, Copy)]
struct Down {
    pencil: bool,
    /// Where it came down, and where it is.
    from: Pos2,
    at: Pos2,
}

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

/// The pointer held down on the sheet: a finger, a pencil or a mouse button.
struct Press {
    /// Where and when it came down.
    at: Pos2,
    since: f64,
    /// Where it last was.
    last: Pos2,
    /// It has gone too far to be a tap or a rest.
    wandered: bool,
    /// It is dragging the tool (a box, a mark, a shape).
    dragging: bool,
}

/// What is touching the screen, and what the touch that moves the pointer is up to.
#[derive(Default)]
pub struct Touch {
    pub mode: PencilMode,
    /// A pencil has touched the screen since the app started.
    pub pencil_seen: bool,
    /// The touches on the screen.
    down: HashMap<u64, Down>,
    /// Three fingers have been down together since the screen was last clear, and how far
    /// each of the fingers lifted since had gone.
    three: bool,
    went: Vec<Vec2>,
    /// A swipe of three fingers that nothing has acted on yet.
    swipe: Option<Swipe>,
    /// The last quick tap: where and when.
    tapped: Option<(Pos2, f64)>,
    /// Whether the touch that moves the pointer is a pencil; `None` for a mouse.
    primary: Option<bool>,
    /// Two fingers have been down since the pointer was pressed: a gesture, not the tool.
    gesture: bool,
    /// The press on the sheet, while it lasts.
    press: Option<Press>,
    /// The magnifier is up under it.
    loupe: bool,
    /// Last frame no touch was left on the screen though the button was still down.
    lifting: bool,
    /// Frames since the sheet last looked at the touches: more than one, and it was not
    /// shown (a question was open, a sheet was being read), so a press is not carried over.
    unseen: u32,
}

/// What the touches mean for the sheet, this frame. The sheet takes its taps and drags from
/// here, not from the window: the window gives up on a touch that rests (it is a right-click
/// there) and forgets where a finger was the moment it lifts.
#[derive(Default, Clone, Copy)]
pub struct Frame {
    /// The tool is not to be used: the sheet is being moved by fingers.
    pub tools_off: bool,
    /// One finger is moving the sheet (the pencil draws).
    pub finger_pan: bool,
    /// Fingers are down together: two moving the sheet, or three in a swipe.
    pub gesture: bool,
    /// Two fingers: where they are centred, how far they moved, and how much they spread.
    pub two: Option<(Pos2, Vec2, f32)>,
    /// The pointer is held down on the sheet, and how far it went this frame.
    pub held: bool,
    pub moved: Vec2,
    /// It was let go where it came down: the tool's click.
    pub tap: Option<Pos2>,
    /// It has gone far enough to be dragging the tool: where it came down.
    pub drag_started: Option<Pos2>,
    /// It was let go after dragging: where.
    pub drag_stopped: Option<Pos2>,
    /// The magnifier is up under a resting touch, here.
    pub loupe: Option<Pos2>,
    /// A touch with the magnifier up was lifted here: the tool's click.
    pub lifted: Option<Pos2>,
    /// A finger tapped twice in one place: here. Told whoever draws; the sheet takes it
    /// when the finger is not the tool.
    pub double_tap: Option<Pos2>,
}

impl Frame {
    /// Where the pointer was let go, if it was this frame.
    pub fn released(&self) -> Option<Pos2> {
        self.tap.or(self.drag_stopped).or(self.lifted)
    }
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
        self.unseen += 1;
        ui.input(|i| {
            for e in &i.events {
                let egui::Event::Touch {
                    id,
                    phase,
                    force,
                    pos,
                    ..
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
                            self.three = false;
                            self.went.clear();
                        }
                        let was = self.down.entry(id.0).or_insert(Down {
                            pencil,
                            from: *pos,
                            at: *pos,
                        });
                        was.pencil |= pencil;
                        was.at = *pos;
                        if pencil && self.down.len() == 1 {
                            self.primary = Some(true);
                        }
                        self.pencil_seen |= pencil;
                        if self.down.values().filter(|d| !d.pencil).count() >= 3 {
                            self.three = true;
                        }
                    }
                    egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                        if let Some(was) = self.down.remove(&id.0)
                            && self.three
                            && !was.pencil
                            && *phase == egui::TouchPhase::End
                        {
                            self.went.push(*pos - was.from);
                        }
                        // The last of three fingers is up: a swipe, if they went sideways
                        // together.
                        if self.down.is_empty() && self.three {
                            self.three = false;
                            if self.went.len() >= 3 {
                                let n = self.went.len() as f32;
                                let mean = self.went.iter().fold(Vec2::ZERO, |a, b| a + *b) / n;
                                let together = self.went.iter().all(|v| v.x * mean.x > 0.0);
                                if together
                                    && mean.x.abs() >= SWIPE
                                    && mean.x.abs() > 2.0 * mean.y.abs()
                                {
                                    self.swipe = Some(if mean.x < 0.0 {
                                        Swipe::Left
                                    } else {
                                        Swipe::Right
                                    });
                                }
                            }
                            self.went.clear();
                        }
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
        // Two touches are a gesture. While the pencil draws, a palm resting beside it is not
        // one: it takes two fingers.
        let fingers = self.down.values().filter(|d| !d.pencil).count();
        let together = if self.pencil_draws() {
            fingers
        } else {
            self.down.len()
        };
        if together >= 2 {
            self.gesture = true;
        }
    }

    /// Three fingers were swept across the screen since this was last asked.
    pub fn take_swipe(&mut self) -> Option<Swipe> {
        self.swipe.take()
    }

    /// What the touches mean for the sheet this frame. `began` is whether the pointer is
    /// pressed on the sheet as the window sees it, `pointer` where it is, `rests` whether a
    /// touch that rests brings the magnifier up (not while a box is to be dragged), and
    /// `sheet` the sheet's part of the window.
    pub fn frame(
        &mut self,
        ui: &egui::Ui,
        began: bool,
        pointer: Option<Pos2>,
        rests: bool,
        sheet: egui::Rect,
    ) -> Frame {
        // The sheet was not shown for a while: whatever was pressed then is over.
        if self.unseen > 1 {
            self.press = None;
            self.loupe = false;
        }
        self.unseen = 0;
        let (now, down, released, moved) = ui.input(|i| {
            (
                i.time,
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.delta(),
            )
        });
        // A touch taken away by the system (a swipe home, a notification) is gone without
        // the button being let go.
        // The touch's end can arrive a frame before the button's release, so it is gone
        // only when the button is still down the frame after.
        let lifting = self.primary.is_some() && self.down.is_empty() && down && !released;
        let gone = lifting && self.lifting;
        self.lifting = lifting;
        // A touch that rests is taken from the sheet by the window, so once it has begun on
        // the sheet it lasts while it is down.
        let pressed = match self.press {
            Some(_) => down && !gone,
            None => began,
        };
        let finger_pan = self.pencil_draws() && self.primary == Some(false);
        let tools_off = self.gesture || finger_pan;
        let mut frame = Frame {
            tools_off,
            finger_pan,
            gesture: self.gesture,
            ..Frame::default()
        };
        // Two fingers move the sheet when the first of them came down on it. Three are a
        // swipe, and move nothing.
        let fingers = self.down.values().filter(|d| !d.pencil).count();
        let together = if self.pencil_draws() {
            fingers
        } else {
            self.down.len()
        };
        if self.press.is_some() && together >= 2 && !self.three {
            frame.two = ui
                .input(|i| i.multi_touch())
                .map(|m| (m.center_pos, m.translation_delta, m.zoom_delta));
        }

        if pressed {
            match (&mut self.press, pointer) {
                (None, Some(at)) => {
                    self.press = Some(Press {
                        at,
                        since: now,
                        last: at,
                        wandered: false,
                        dragging: false,
                    });
                    self.loupe = false;
                }
                (None, None) => {}
                (Some(press), pointer) => {
                    frame.moved = moved;
                    if let Some(p) = pointer {
                        press.last = p;
                        // With the magnifier up it is aiming, however far it goes.
                        if !self.loupe && p.distance(press.at) > REST {
                            press.wandered = true;
                            if !tools_off && !press.dragging {
                                press.dragging = true;
                                frame.drag_started = Some(press.at);
                            }
                        }
                    }
                    if tools_off {
                        press.dragging = false;
                        self.loupe = false;
                    } else if rests && !press.wandered && !self.loupe {
                        if now - press.since >= LONG_PRESS {
                            self.loupe = true;
                        } else {
                            let left = LONG_PRESS - (now - press.since);
                            ui.ctx().request_repaint_after_secs(left as f32);
                        }
                    }
                }
            }
            if let Some(press) = &self.press {
                frame.held = true;
                frame.loupe = self.loupe.then_some(press.last);
            }
        } else if let Some(press) = self.press.take() {
            // Let go (or taken away, which does nothing). Off the sheet is a way to call it
            // off: nothing is placed there.
            let at = sheet.contains(press.last).then_some(press.last);
            // A finger's quick tap, twice in one place.
            let quick = released
                && !self.gesture
                && !self.loupe
                && !press.wandered
                && self.primary == Some(false)
                && now - press.since < LONG_PRESS;
            if quick {
                match self.tapped.take() {
                    Some((was, when))
                        if now - when <= DOUBLE_TAP.0
                            && was.distance(press.last) <= DOUBLE_TAP.1 =>
                    {
                        frame.double_tap = at;
                    }
                    _ => self.tapped = Some((press.last, now)),
                }
            } else {
                self.tapped = None;
            }
            if released && !tools_off {
                if self.loupe {
                    frame.lifted = at;
                } else if press.dragging {
                    frame.drag_stopped = Some(press.last);
                } else if !press.wandered {
                    frame.tap = at;
                }
            }
            self.loupe = false;
        }
        frame
    }
}
