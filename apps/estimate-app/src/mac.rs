//! The window on a Mac: the takeoff window, and what the system tells it there. Files opened
//! from Finder are taken in, Cmd+Q asks about unsaved work as closing the window does, and a
//! click with Ctrl held is a secondary click.

use std::path::PathBuf;

use egui::{Event, PointerButton, ViewportCommand};

use crate::App;

/// The takeoff window, told what a Mac's system has to say.
pub struct Window {
    app: App,
    ctrl_click: CtrlClick,
}

impl Window {
    /// `app` in a window of the system's. [`stubup_appkit::register`] must have been called
    /// before the window library started.
    pub fn new(app: App, ctx: &egui::Context) -> Window {
        let ctx = ctx.clone();
        stubup_appkit::on_news(move || ctx.request_repaint());
        Window {
            app,
            ctrl_click: CtrlClick::default(),
        }
    }
}

/// Act on what the system has said since the last frame: files it wants opened, and whether
/// it asked the app to quit while there was unsaved work.
pub fn hear(app: &mut App, ctx: &egui::Context, files: Vec<PathBuf>, quit: bool) {
    if files.is_empty() && !quit {
        return;
    }
    // What comes of it is to be seen, so the window is brought back from the Dock.
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    if !files.is_empty() {
        app.take_in(files);
    }
    if quit {
        // As if the window's own button was pressed: it asks before it closes.
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

/// Makes a click with Ctrl held a secondary click, as everywhere on a Mac: the window library
/// tells of it as a primary one.
#[derive(Default)]
pub struct CtrlClick {
    /// The button is down and was pressed with Ctrl. It is let go as it was pressed, whether
    /// Ctrl is still held or not.
    down: bool,
}

impl CtrlClick {
    pub fn change(&mut self, events: &mut [Event]) {
        for event in events {
            if let Event::PointerButton {
                button,
                pressed,
                modifiers,
                ..
            } = event
                && *button == PointerButton::Primary
            {
                if *pressed {
                    self.down = modifiers.ctrl;
                }
                if self.down {
                    *button = PointerButton::Secondary;
                    self.down = *pressed;
                }
            }
        }
    }
}

impl eframe::App for Window {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.ctrl_click.change(&mut input.events);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let files = stubup_appkit::take_files();
        hear(&mut self.app, ctx, files, stubup_appkit::take_quit());
        self.app.logic(ctx, frame);
        stubup_appkit::set_unsaved(self.app.asks_to_close());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        // What was done in this frame may be the first change, or may have saved them all.
        stubup_appkit::set_unsaved(self.app.asks_to_close());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.app.save(storage);
    }
}
