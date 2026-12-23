//! What is different on a Mac: files the system asks the app to open, being asked to quit, a
//! click with Ctrl held, and what the keys are called.

#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers, PointerButton, ViewportCommand, pos2};
use egui_kittest::Harness;
use estimate_app::keys::{Action, Keys};
use estimate_app::mac::{CtrlClick, hear};
use estimate_app::{App, Dialog};

/// A PDF of one empty page.
fn pdf(path: &Path) {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] >>",
    ];
    let mut out = "%PDF-1.7\n".to_string();
    let mut table = String::new();
    for (i, o) in objs.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let xref = out.len();
    out += &format!(
        "xref\n0 4\n0000000000 65535 f \n{table}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    );
    std::fs::write(path, out).unwrap();
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("stubup-mac-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn window() -> Harness<'static, App> {
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .build_eframe(|_| App::new())
}

fn told(h: &mut Harness<'static, App>, files: &[PathBuf], quit: bool) {
    let ctx = h.ctx.clone();
    hear(h.state_mut(), &ctx, files.to_vec(), quit);
}

#[test]
fn files_from_finder_are_opened() {
    let dir = folder("files");
    let (first, second) = (dir.join("E-101.pdf"), dir.join("E-102.PDF"));
    pdf(&first);
    pdf(&second);
    let mut h = window();
    told(&mut h, &[], false);
    assert!(h.state().job.sheets.is_empty());
    // Drawings are added to the takeoff that is open.
    told(&mut h, std::slice::from_ref(&first), false);
    told(&mut h, std::slice::from_ref(&second), false);
    assert_eq!(h.state().job.sheets.len(), 2);

    // A takeoff is opened, of either kind.
    let job = dir.join("Job.stubup");
    assert!(h.state_mut().save_job(&job));
    let mut h = window();
    told(&mut h, std::slice::from_ref(&job), false);
    assert_eq!(h.state().job_path.as_deref(), Some(job.as_path()));
    assert_eq!(h.state().job.sheets.len(), 2);

    // Over unsaved work it asks first.
    let third = dir.join("E-103.pdf");
    pdf(&third);
    told(&mut h, &[third], false);
    assert!(h.state().dirty);
    let other = dir.join("Other.json");
    std::fs::copy(&job, &other).unwrap();
    told(&mut h, std::slice::from_ref(&other), false);
    assert_eq!(h.state().job_path.as_deref(), Some(job.as_path()));
    assert!(matches!(&h.state().dialog, Some(Dialog::ConfirmOpen { path }) if *path == other));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn quitting_closes_the_window_which_asks() {
    let dir = folder("quit");
    let sheet = dir.join("E-101.pdf");
    pdf(&sheet);
    let mut h = window();
    assert!(!h.state().asks_to_close());
    told(&mut h, &[sheet], false);
    assert!(h.state().asks_to_close());

    // The system asked to quit: the window is told to close.
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    let out = ctx.run_ui(egui::RawInput::default(), |ui| {
        hear(app, ui.ctx(), Vec::new(), true);
    });
    let commands = &out.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");

    // And closing asks.
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    h.step();
    assert!(matches!(h.state().dialog, Some(Dialog::ConfirmClose)));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_click_with_ctrl_is_a_secondary_click() {
    let click = |button, pressed, modifiers| Event::PointerButton {
        pos: pos2(5.0, 5.0),
        button,
        pressed,
        modifiers,
    };
    let (one, two) = (PointerButton::Primary, PointerButton::Secondary);
    let mut events = [
        click(one, true, Modifiers::CTRL),
        // Ctrl let go before the button.
        click(one, false, Modifiers::NONE),
        click(one, true, Modifiers::NONE),
        // Ctrl pressed while the button is down.
        click(one, false, Modifiers::CTRL),
        click(one, true, Modifiers::MAC_CMD | Modifiers::COMMAND),
    ];
    let mut change = CtrlClick::default();
    // The press and the release can come in different frames.
    let (a, b) = events.split_at_mut(1);
    change.change(a);
    change.change(b);
    let buttons = events.map(|e| match e {
        Event::PointerButton { button, .. } => button,
        _ => unreachable!(),
    });
    assert_eq!(buttons, [two, two, one, one, one]);
}

#[test]
fn keys_are_called_what_a_mac_calls_them() {
    let keys = Keys::default();
    assert_eq!(keys.label(Action::Save), "Cmd+S");
    assert_eq!(keys.label(Action::Redo), "Cmd+Shift+Z or Cmd+Y");
    assert_eq!(keys.label(Action::NoSnap), "Option");
    // Remembered as on any other system.
    assert!(keys.to_text().contains("no-snap=Alt,-\n"));
    assert_eq!(Keys::from_text(&keys.to_text()), keys);
    // Nothing that lasts while a key is held is on Ctrl, which makes a click a secondary one.
    for action in [Action::Magnify, Action::Pan, Action::Square, Action::NoSnap] {
        assert!(keys.get(action).iter().flatten().all(|c| !c.command));
    }
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    assert_eq!(keys.action_for(Key::S, cmd), Some(Action::Save));
}

/// Cmd is chosen by pressing it.
#[test]
fn cmd_can_be_held_for_something() {
    let mut h = window();
    h.state_mut().settings_open = true;
    h.state_mut().choosing = Some((Action::Magnify, 0));
    h.event(Event::Key {
        key: Key::SuperLeft,
        pressed: true,
        modifiers: Modifiers::MAC_CMD | Modifiers::COMMAND,
        repeat: false,
        physical_key: Some(Key::SuperLeft),
    });
    h.run_steps(2);
    assert_eq!(h.state().keys.label(Action::Magnify), "Cmd");
}
