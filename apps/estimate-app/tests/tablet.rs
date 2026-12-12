//! The window set up as a tablet (headless): its files in its own folder and its own file
//! browser, touch and pencil. Set `TAKEOFF_SHOTS=<dir>` to save screenshots along the way.

use std::path::PathBuf;

use egui_kittest::{Harness, kittest::Queryable};
use estimate_app::{App, Platform, Tool};

/// A one-page 400×300 PDF with the given resources and content.
fn pdf_bytes(resources: &str, content: &str) -> Vec<u8> {
    pdf_bytes_sized(400.0, 300.0, resources, content)
}

/// A one-page PDF of the given size.
fn pdf_bytes_sized(w: f64, h: f64, resources: &str, content: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << {resources} >> /Contents 4 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

const SYMBOL: &str = "0 0 10 10 re S 0 0 m 10 10 l S 5 0 m 5 -8 l S";

fn symbol_at(x: f64, y: f64) -> String {
    format!("q 1 0 0 1 {x} {y} cm {SYMBOL} Q\n")
}

/// One 400×300 page: three copies of a symbol (a box with a diagonal and a tail), an L-shaped
/// run, and a 72-point dimension line.
fn drawing() -> Vec<u8> {
    let content = format!(
        "{}{}{}0.5 w 40 60 m 240 60 l 240 150 l S 300 40 m 372 40 l S",
        symbol_at(50.0, 200.0),
        symbol_at(150.0, 200.0),
        symbol_at(250.0, 220.0)
    );
    pdf_bytes("", &content)
}

fn settle(h: &mut Harness<'static, App>, what: &str, done: impl Fn(&App) -> bool) {
    for _ in 0..400 {
        h.run_steps(2);
        if done(h.state()) {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    panic!("timed out waiting for {what}");
}

fn shot(h: &mut Harness<'static, App>, name: &str) {
    if let Some(dir) = std::env::var_os("TAKEOFF_SHOTS") {
        h.run_steps(2);
        let image = h.render().expect("renders");
        image
            .save(PathBuf::from(dir).join(format!("{name}.png")))
            .expect("saves");
    }
}

/// A tablet with one drawing in its folder, 11 inches on its side.
fn tablet(name: &str) -> (Harness<'static, App>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("stubup-tablet-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("Job 12")).unwrap();
    std::fs::write(dir.join("Job 12").join("E-101.pdf"), drawing()).unwrap();
    let folder = dir.clone();
    let h = Harness::builder()
        .with_size(egui::vec2(1194.0, 834.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.platform = Platform::tablet(folder);
            app.set_context(&cc.egui_ctx);
            app
        });
    (h, dir)
}

/// Choose something from the File menu.
fn file(h: &mut Harness<'static, App>, what: &str) {
    h.get_by_label("File").click();
    h.run_steps(3);
    h.get_by_label(what).click();
    h.run_steps(3);
}

/// Drawings are added, and the takeoff saved and exported, in the app's own folder.
#[test]
fn files_are_chosen_in_the_apps_own_folder() {
    let (mut h, dir) = tablet("files");
    h.run_steps(2);
    // What a tablet can't do is not offered.
    assert!(h.query_by_label("Claude").is_none());
    assert!(h.query_by_label("Pop out").is_none());

    file(&mut h, "Add drawings…");
    shot(&mut h, "tablet-browse");
    h.get_by_label_contains("Job 12").click();
    h.run_steps(3);
    h.get_by_label("E-101.pdf").click();
    h.run_steps(3);
    shot(&mut h, "tablet-browse-ticked");
    h.get_by_label("Add 1").click();
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    assert_eq!(h.state().job.sheets.len(), 1);
    assert!(h.state().browser.is_none());

    // Saving asks for a name there, beside the drawing.
    h.state_mut().set_tool(Tool::Select);
    file(&mut h, "Save");
    shot(&mut h, "tablet-save");
    h.get_by_label("Save here").click();
    h.run_steps(3);
    assert!(h.state().browser.is_none());
    let saved = h.state().job_path.clone().expect("saved");
    assert_eq!(saved, dir.join("Job 12").join("takeoff.json"));
    assert!(saved.is_file());

    // The quantities go beside it, named after it; a name that leaves the folder is refused.
    file(&mut h, "Export CSV ⏵");
    h.get_by_label("Quantities…").click();
    h.run_steps(3);
    h.get_by_label("Save here").click();
    h.run_steps(3);
    let csv = saved.with_extension("csv");
    assert!(csv.is_file(), "{}", csv.display());

    // What is there already is written over only on the second asking.
    std::fs::write(&csv, "old").unwrap();
    file(&mut h, "Export CSV ⏵");
    h.get_by_label("Quantities…").click();
    h.run_steps(3);
    h.get_by_label("Replace").click();
    h.run_steps(3);
    assert!(h.state().browser.is_some(), "asked first");
    assert_eq!(std::fs::read_to_string(&csv).unwrap(), "old");
    h.get_by_label("Replace").click();
    h.run_steps(3);
    assert!(h.state().browser.is_none());
    assert_ne!(std::fs::read_to_string(&csv).unwrap(), "old");
    // Saving the takeoff again under its own name is not asked about.
    file(&mut h, "Save as…");
    h.get_by_label("Replace").click();
    h.run_steps(3);
    assert!(h.state().browser.is_none());
    std::fs::remove_dir_all(&dir).ok();
}

/// What the system sends for a touch: the touch itself, and for the first one down the
/// pointer it stands in for.
fn touch(
    h: &mut Harness<'static, App>,
    id: u64,
    phase: egui::TouchPhase,
    pos: egui::Pos2,
    pencil: bool,
    first: bool,
) {
    h.event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force: pencil.then_some(0.4),
    });
    if !first {
        return;
    }
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    match phase {
        egui::TouchPhase::Start => {
            h.event(egui::Event::PointerMoved(pos));
            h.event(button(true));
        }
        egui::TouchPhase::Move => h.event(egui::Event::PointerMoved(pos)),
        egui::TouchPhase::End | egui::TouchPhase::Cancel => {
            h.event(button(false));
            h.event(egui::Event::PointerGone);
        }
    }
}

/// A tap: down and up in the same place.
fn tap(h: &mut Harness<'static, App>, pos: egui::Pos2, pencil: bool) {
    touch(h, 1, egui::TouchPhase::Start, pos, pencil, true);
    h.run_steps(2);
    touch(h, 1, egui::TouchPhase::End, pos, pencil, true);
    h.run_steps(2);
}

/// A tablet with the drawing on screen and a line being measured.
fn measuring(name: &str) -> (Harness<'static, App>, PathBuf) {
    let (mut h, dir) = tablet(name);
    let pdf = dir.join("Job 12").join("E-101.pdf");
    h.state_mut().add_files(&[pdf]);
    settle(&mut h, "the sheet", |a| {
        a.page().is_some() && a.view.rendered()
    });
    h.state_mut().set_tool(Tool::Measure);
    h.state_mut().sticky_no_snap = true;
    h.run_steps(2);
    (h, dir)
}

/// Fingers draw until a pencil is used; then the pencil draws and a finger moves the sheet.
#[test]
fn the_pencil_draws_and_fingers_move_the_sheet() {
    let (mut h, dir) = measuring("pencil");
    let centre = h.state().view.rect.center();
    let at = |dx: f32, dy: f32| centre + egui::vec2(dx, dy);

    // No pencil yet: a finger's taps are points.
    tap(&mut h, at(-100.0, 0.0), false);
    tap(&mut h, at(0.0, 0.0), false);
    assert_eq!(h.state().measure.len(), 2);
    assert!(!h.state().touch.pencil_draws());

    // The pencil's tap is a point, and from now on only the pencil's is.
    tap(&mut h, at(100.0, 0.0), true);
    assert_eq!(h.state().measure.len(), 3);
    assert!(h.state().touch.pencil_draws());
    tap(&mut h, at(100.0, 80.0), false);
    assert_eq!(h.state().measure.len(), 3, "a finger no longer draws");

    // A finger dragged moves the sheet.
    let offset = h.state().view.offset;
    touch(
        &mut h,
        1,
        egui::TouchPhase::Start,
        at(0.0, 100.0),
        false,
        true,
    );
    h.run_steps(2);
    for step in 1..=5 {
        let pos = at(12.0 * step as f32, 100.0);
        touch(&mut h, 1, egui::TouchPhase::Move, pos, false, true);
        h.run_steps(1);
    }
    touch(
        &mut h,
        1,
        egui::TouchPhase::End,
        at(60.0, 100.0),
        false,
        true,
    );
    h.run_steps(2);
    let moved = h.state().view.offset - offset;
    assert!(moved.x > 40.0 && moved.y.abs() < 1.0, "{moved:?}");
    assert_eq!(h.state().measure.len(), 3);

    // Fingers can be let draw again in Settings.
    h.state_mut().touch.mode = estimate_app::touch::PencilMode::Fingers;
    tap(&mut h, at(100.0, 80.0), false);
    assert_eq!(h.state().measure.len(), 4);
    std::fs::remove_dir_all(&dir).ok();
}

/// Two fingers move and zoom the sheet, and are never the tool.
#[test]
fn two_fingers_move_and_zoom() {
    let (mut h, dir) = measuring("pinch");
    let centre = h.state().view.rect.center();
    let (zoom, offset) = (h.state().view.zoom, h.state().view.offset);
    let a = |d: f32| centre + egui::vec2(-40.0 - d, 0.0);
    let b = |d: f32| centre + egui::vec2(40.0 + d, 0.0);
    touch(&mut h, 1, egui::TouchPhase::Start, a(0.0), false, true);
    h.run_steps(1);
    touch(&mut h, 2, egui::TouchPhase::Start, b(0.0), false, false);
    h.run_steps(1);
    for step in 1..=8 {
        let d = 10.0 * step as f32;
        touch(&mut h, 1, egui::TouchPhase::Move, a(d), false, true);
        touch(&mut h, 2, egui::TouchPhase::Move, b(d), false, false);
        h.run_steps(1);
    }
    // Spread from 80 to 240 points apart about the centre: three times as large, in place.
    let grew = h.state().view.zoom / zoom;
    assert!((2.6..3.4).contains(&grew), "{grew}");
    let page_centre = h.state().view.to_screen(
        // The page point that was at the centre of the fingers is still there.
        [
            f64::from((centre.x - h.state().view.rect.min.x - offset.x) / zoom),
            f64::from((centre.y - h.state().view.rect.min.y - offset.y) / zoom),
        ],
    );
    assert!(page_centre.distance(centre) < 3.0, "{page_centre:?}");
    // Both move together: the sheet goes with them.
    let before = h.state().view.offset;
    for step in 1..=5 {
        let shift = egui::vec2(0.0, 10.0 * step as f32);
        touch(
            &mut h,
            1,
            egui::TouchPhase::Move,
            a(80.0) + shift,
            false,
            true,
        );
        touch(
            &mut h,
            2,
            egui::TouchPhase::Move,
            b(80.0) + shift,
            false,
            false,
        );
        h.run_steps(1);
    }
    let moved = h.state().view.offset - before;
    assert!(
        (moved.y - 50.0).abs() < 4.0 && moved.x.abs() < 4.0,
        "{moved:?}"
    );
    touch(&mut h, 2, egui::TouchPhase::End, b(80.0), false, false);
    touch(&mut h, 1, egui::TouchPhase::End, a(80.0), false, true);
    h.run_steps(3);
    assert!(h.state().measure.is_empty(), "two fingers place no point");
    // The next single touch is the tool's again.
    tap(&mut h, centre, false);
    assert_eq!(h.state().measure.len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// A touch that rests brings the magnifier up clear of it; slid to aim and lifted, it places
/// the point where it was lifted.
#[test]
fn a_resting_touch_magnifies_and_places_on_lifting() {
    let (mut h, dir) = measuring("loupe");
    let centre = h.state().view.rect.center();
    touch(&mut h, 1, egui::TouchPhase::Start, centre, true, true);
    h.run_steps(2);
    assert!(!h.state().view.magnifying());
    settle(&mut h, "the magnifier", |a| a.view.magnifying());
    shot(&mut h, "tablet-loupe");
    // Held on, past where the window itself takes a resting touch for a right-click.
    for _ in 0..6 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(h.state().view.magnifying());
    assert!(h.state().measure.is_empty());
    // Slid a long way: still aiming, not a drag of the tool.
    let end = centre + egui::vec2(60.0, 30.0);
    for step in 1..=6 {
        let pos = centre + egui::vec2(10.0, 5.0) * step as f32;
        touch(&mut h, 1, egui::TouchPhase::Move, pos, true, true);
        h.run_steps(1);
    }
    assert!(h.state().view.magnifying());
    assert!(h.state().measure.is_empty());
    touch(&mut h, 1, egui::TouchPhase::End, end, true, true);
    h.run_steps(2);
    assert!(!h.state().view.magnifying());
    let placed = h.state().measure.clone();
    assert_eq!(placed.len(), 1);
    let on_screen = h.state().view.to_screen(placed[0]);
    assert!(on_screen.distance(end) < 1.5, "{on_screen:?} {end:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A takeoff is saved by itself soon after a change, under a name of its own beside its
/// first drawing, and then where it is.
#[test]
fn the_takeoff_saves_itself() {
    let (mut h, dir) = measuring("autosave");
    h.state_mut().platform.autosave = Some(0.2);
    let centre = h.state().view.rect.center();
    assert!(h.state().job_path.is_none());
    tap(&mut h, centre + egui::vec2(-80.0, 0.0), false);
    tap(&mut h, centre + egui::vec2(40.0, 0.0), false);
    h.state_mut().finish_measure();
    assert!(h.state().dirty);
    settle(&mut h, "the takeoff to save itself", |a| !a.dirty);
    let saved = h.state().job_path.clone().expect("named");
    assert_eq!(saved.parent(), Some(dir.join("Job 12").as_path()));
    let name = saved.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Takeoff 20") && name.ends_with(".json"),
        "{name}"
    );
    let first = std::fs::read_to_string(&saved).unwrap();

    // The next change goes to the same file.
    tap(&mut h, centre + egui::vec2(-80.0, 60.0), false);
    tap(&mut h, centre + egui::vec2(40.0, 60.0), false);
    h.state_mut().finish_measure();
    settle(&mut h, "it to save itself again", |a| !a.dirty);
    assert_eq!(h.state().job_path.as_ref(), Some(&saved));
    assert_ne!(std::fs::read_to_string(&saved).unwrap(), first);
    std::fs::remove_dir_all(&dir).ok();
}

/// Settings are kept in a file of the app's own and taken up the next time.
#[test]
fn settings_are_kept_in_the_apps_own_file() {
    use estimate_app::keys::Action;
    let (mut h, dir) = tablet("settings");
    let file = dir.join("settings.json");
    h.state_mut().keep_settings_in(file.clone());
    h.run_steps(2);
    h.state_mut().set_dark(true);
    h.state_mut().touch.mode = estimate_app::touch::PencilMode::PencilOnly;
    h.state_mut()
        .keys
        .set(Action::Select, 0, None)
        .expect("cleared");
    h.run_steps(2);
    assert!(file.is_file());

    let mut again = App::new();
    again.platform = Platform::tablet(dir.clone());
    again.keep_settings_in(file);
    assert!(again.dark);
    assert_eq!(
        again.touch.mode,
        estimate_app::touch::PencilMode::PencilOnly
    );
    assert_eq!(again.keys.label(Action::Select), "");
    assert_eq!(again.keys.label(Action::Fit), "F or 0");
    std::fs::remove_dir_all(&dir).ok();
}

/// A box is dragged out by a finger, even one that rested first; a finger is nowhere once
/// lifted, and the box still ends where it was let go.
#[test]
fn a_finger_drags_a_box() {
    let (mut h, dir) = measuring("box");
    h.state_mut().set_tool(Tool::Region);
    h.run_steps(2);
    let centre = h.state().view.rect.center();
    let from = centre + egui::vec2(-90.0, -60.0);
    let to = centre + egui::vec2(70.0, 50.0);
    touch(&mut h, 1, egui::TouchPhase::Start, from, false, true);
    // Rested, past where the window gives up on a touch.
    for _ in 0..6 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        !h.state().view.magnifying(),
        "no magnifier while a box is to be dragged"
    );
    for step in 1..=8 {
        let pos = from + (to - from) * (step as f32 / 8.0);
        touch(&mut h, 1, egui::TouchPhase::Move, pos, false, true);
        h.run_steps(1);
    }
    touch(&mut h, 1, egui::TouchPhase::End, to, false, true);
    h.run_steps(3);
    // The box is drawn: a zone is being named for it.
    let Some(estimate_app::Dialog::Zone {
        target: estimate_app::ZoneTarget::Rect(r),
        ..
    }) = &h.state().dialog
    else {
        panic!("no box was drawn");
    };
    let (a, b) = (h.state().view.to_page(from), h.state().view.to_page(to));
    for (got, want) in r.iter().zip([a[0], a[1], b[0], b[1]]) {
        assert!((got - want).abs() < 1.5, "{r:?} {a:?} {b:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A touch the system takes away places nothing, and neither does one slid off the sheet
/// with the magnifier up; the next tap is an ordinary one.
#[test]
fn a_touch_taken_away_or_slid_off_places_nothing() {
    let (mut h, dir) = measuring("cancel");
    let centre = h.state().view.rect.center();
    // Taken away: the touch is cancelled and the button is never let go.
    h.event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase: egui::TouchPhase::Start,
        pos: centre,
        force: None,
    });
    h.event(egui::Event::PointerMoved(centre));
    h.event(egui::Event::PointerButton {
        pos: centre,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    h.event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase: egui::TouchPhase::Cancel,
        pos: centre,
        force: None,
    });
    h.event(egui::Event::PointerGone);
    for _ in 0..40 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(
        !h.state().view.magnifying(),
        "no magnifier with nothing touching"
    );
    assert!(h.state().measure.is_empty());
    // The system's own release of the button, when the next touch comes.
    h.event(egui::Event::PointerButton {
        pos: centre,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    assert!(h.state().measure.is_empty());

    // Rested, then slid off the sheet onto the toolbar and lifted: called off.
    touch(&mut h, 1, egui::TouchPhase::Start, centre, true, true);
    settle(&mut h, "the magnifier", |a| a.view.magnifying());
    let off = egui::pos2(centre.x, 10.0);
    touch(&mut h, 1, egui::TouchPhase::Move, off, true, true);
    h.run_steps(1);
    touch(&mut h, 1, egui::TouchPhase::End, off, true, true);
    h.run_steps(3);
    assert!(h.state().measure.is_empty());
    assert!(!h.state().view.magnifying());

    tap(&mut h, centre, true);
    assert_eq!(h.state().measure.len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// The toolbar and the status line keep clear of what the iPad draws over the screen's edges.
#[test]
fn the_status_bar_and_home_indicator_are_kept_clear() {
    let (mut h, dir) = tablet("edges");
    h.run_steps(2);
    assert!(h.get_by_label("File").rect().top() < 32.0);
    h.input_mut().safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 {
        left: 0.0,
        right: 0.0,
        top: 32.0,
        bottom: 25.0,
    }));
    h.run_steps(3);
    assert!(h.get_by_label("File").rect().top() >= 32.0);
    assert!(h.get_by_label("100%").rect().bottom() <= 834.0 - 25.0);
    shot(&mut h, "edges");
    std::fs::remove_dir_all(&dir).ok();
}
